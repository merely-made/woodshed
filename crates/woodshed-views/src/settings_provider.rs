use cambium::preferences::{AppPreferences, Preference, Preferences};
use surface_api::settings::{
    SettingControl, SettingMovement, SettingMutability, SettingOption, SettingScope,
    SettingSecurity, SettingSpec, SettingValue, SettingsError, SettingsProvider,
};
use woodshed_core::settings::AppSettings;
use workbench::SettingsRef;

use crate::appearance::{SHOWN_PREFERENCES, held_preferences, keep_preferences};
use crate::theme::ThemeMode;

pub const APPEARANCE_REFERENCE: &str = "pelt/appearance";
pub const ACCESSIBILITY_REFERENCE: &str = "pelt/accessibility";

#[derive(Clone, Debug)]
pub struct WoodshedSettingsProvider {
    settings: AppSettings,
    system: Preferences,
}

impl WoodshedSettingsProvider {
    /// `system` is what a preference that nobody has chosen follows.
    pub fn new(settings: AppSettings, system: Preferences) -> Self {
        Self { settings, system }
    }

    fn preferences(&self) -> AppPreferences {
        held_preferences(&self.settings.accessibility, self.system)
    }

    pub fn settings(&self) -> &AppSettings {
        &self.settings
    }

    pub fn into_settings(self) -> AppSettings {
        self.settings
    }
}

fn theme_options() -> Vec<SettingOption> {
    ThemeMode::ALL
        .into_iter()
        .map(|mode| SettingOption {
            value: mode.label().into(),
            label: mode.label().into(),
        })
        .collect()
}

fn ordinary_application(
    control: SettingControl,
    id: &str,
    label: &str,
    value: SettingValue,
) -> SettingSpec {
    SettingSpec {
        id: id.into(),
        label: label.into(),
        scope: SettingScope::Application,
        movement: SettingMovement::LocalOnly,
        mutability: SettingMutability::Live,
        security: SettingSecurity::Ordinary,
        control,
        value,
    }
}

impl SettingsProvider for WoodshedSettingsProvider {
    fn describe(&self, reference: &SettingsRef) -> Result<Vec<SettingSpec>, SettingsError> {
        match reference.0.as_str() {
            APPEARANCE_REFERENCE => Ok(vec![ordinary_application(
                SettingControl::Choice {
                    options: theme_options(),
                },
                "appearance.theme",
                "Theme",
                SettingValue::Text(self.settings.appearance.theme.clone()),
            )]),
            ACCESSIBILITY_REFERENCE => {
                let held = self.preferences();
                let mut rows = SHOWN_PREFERENCES
                    .map(|preference| held.choices.setting(preference, held.system))
                    .to_vec();
                rows.push(ordinary_application(
                    SettingControl::Toggle,
                    "accessibility.distinguish_root",
                    "Distinguish root by outline",
                    SettingValue::Boolean(self.settings.accessibility.distinguish_root),
                ));
                Ok(rows)
            },
            _ => Err(SettingsError::UnsupportedReference(reference.clone())),
        }
    }

    fn apply(
        &mut self,
        reference: &SettingsRef,
        setting_id: &str,
        value: SettingValue,
    ) -> Result<(), SettingsError> {
        if reference.0 == APPEARANCE_REFERENCE && setting_id == "appearance.theme" {
            let SettingValue::Text(theme) = value else {
                return Err(SettingsError::InvalidValue {
                    setting_id: setting_id.into(),
                    message: "expected Text".into(),
                });
            };
            if ThemeMode::from_name(&theme).is_none() {
                return Err(SettingsError::InvalidValue {
                    setting_id: setting_id.into(),
                    message: format!("unknown theme {theme}"),
                });
            }
            let fonts = self
                .settings
                .appearance
                .theme_choice
                .as_ref()
                .map(|choice| choice.fonts.clone())
                .unwrap_or_default();
            let mode = ThemeMode::from_name(&theme).expect("validated named theme");
            self.settings.appearance.theme = theme;
            self.settings.appearance.theme_choice = if fonts.is_empty() {
                None
            } else {
                let mut choice = tabard::theme::choice::ThemeChoice::new(mode.theme_id(), None);
                choice.fonts = fonts;
                Some(choice)
            };
            return Ok(());
        }

        if reference.0 == ACCESSIBILITY_REFERENCE {
            let shown = Preference::of_setting(setting_id)
                .filter(|preference| SHOWN_PREFERENCES.contains(preference));
            if shown.is_some() {
                let mut choices = self.preferences().choices;
                choices.apply(setting_id, &value)?;
                keep_preferences(&mut self.settings.accessibility, choices);
                return Ok(());
            }
            match (setting_id, value) {
                ("accessibility.distinguish_root", SettingValue::Boolean(value)) => {
                    self.settings.accessibility.distinguish_root = value;
                    return Ok(());
                },
                (_, value) => {
                    return Err(SettingsError::InvalidValue {
                        setting_id: setting_id.into(),
                        message: format!("unsupported value {value:?}"),
                    });
                },
            }
        }

        if reference.0 != APPEARANCE_REFERENCE && reference.0 != ACCESSIBILITY_REFERENCE {
            return Err(SettingsError::UnsupportedReference(reference.clone()));
        }
        Err(SettingsError::UnknownSetting(setting_id.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_theme_and_accessibility_with_axes() {
        let provider = WoodshedSettingsProvider::new(AppSettings::default(), Preferences::default());
        let appearance = provider
            .describe(&SettingsRef(APPEARANCE_REFERENCE.into()))
            .unwrap();
        assert_eq!(
            appearance[0].control,
            SettingControl::Choice {
                options: theme_options(),
            }
        );
        assert_eq!(appearance[0].scope, SettingScope::Application);
        assert_eq!(appearance[0].movement, SettingMovement::LocalOnly);

        let accessibility = provider
            .describe(&SettingsRef(ACCESSIBILITY_REFERENCE.into()))
            .unwrap();
        assert_eq!(accessibility.len(), 4);
    }

    #[test]
    fn a_preference_is_the_systems_until_it_is_set() {
        let mut provider =
            WoodshedSettingsProvider::new(AppSettings::default(), Preferences::default());
        let reference = SettingsRef(ACCESSIBILITY_REFERENCE.into());
        let size = Preference::TextScale.setting_id();
        let shown = |provider: &WoodshedSettingsProvider| {
            let rows = provider.describe(&reference).unwrap();
            rows.into_iter().find(|row| row.id == size).unwrap().value
        };
        assert_eq!(shown(&provider), SettingValue::Text("system".into()));
        for (value, kept) in [("1.5", Some(1.5)), ("system", None)] {
            let value = SettingValue::Text(value.into());
            provider.apply(&reference, size, value.clone()).unwrap();
            assert_eq!(shown(&provider), value);
            assert_eq!(provider.settings().accessibility.text_size, kept);
        }
        for (id, value) in [
            (size, SettingValue::Text("enormous".into())),
            (Preference::Scheme.setting_id(), SettingValue::Text("dark".into())),
        ] {
            assert!(provider.apply(&reference, id, value).is_err(), "{id}");
        }
    }

    #[test]
    fn applies_typed_writes_to_product_settings() {
        let mut settings = AppSettings::default();
        settings.appearance.theme_choice = Some(tabard::theme::choice::ThemeChoice::new(
            "theme:authored",
            Some(tabard::theme::registry::Mode::HcDark),
        ));
        let mut provider = WoodshedSettingsProvider::new(settings, Preferences::default());
        let reference = SettingsRef(APPEARANCE_REFERENCE.into());
        provider
            .apply(
                &reference,
                "appearance.theme",
                SettingValue::Text("Ember".into()),
            )
            .unwrap();
        assert_eq!(provider.settings().appearance.theme, "Ember");
        assert!(provider.settings().appearance.theme_choice.is_none());
        assert!(matches!(
            provider.apply(&reference, "appearance.theme", SettingValue::Boolean(true)),
            Err(SettingsError::InvalidValue { .. })
        ));
    }

    #[test]
    fn typed_named_theme_write_preserves_ordered_font_requests() {
        let mut settings = AppSettings::default();
        let mut choice = tabard::theme::choice::ThemeChoice::new("theme:authored", None);
        let fonts: tabard::typography::FontPreferences =
            serde_json::from_str(r#"{"label":["Missing first","IBM Plex Mono","sans-serif"]}"#)
                .unwrap();
        choice.fonts = fonts.clone();
        settings.appearance.theme_choice = Some(choice);
        let mut provider = WoodshedSettingsProvider::new(settings, Preferences::default());
        provider
            .apply(
                &SettingsRef(APPEARANCE_REFERENCE.into()),
                "appearance.theme",
                SettingValue::Text("Ember".into()),
            )
            .unwrap();
        let retained = provider
            .settings()
            .appearance
            .theme_choice
            .as_ref()
            .unwrap();
        assert_eq!(retained.theme_id, ThemeMode::Ember.theme_id());
        assert_eq!(retained.fonts, fonts);
    }
}
