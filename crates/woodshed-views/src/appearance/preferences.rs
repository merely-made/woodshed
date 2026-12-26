//! Woodshed looks as the system wants, until a person has chosen otherwise for Woodshed alone.

use cambium::preferences::{
    AppPreferences, Contrast, Motion, Preference, PreferenceChoices, Preferences, preference_rows,
};
use cambium_rootstock::AppCtx;
use woodshed_core::settings::AccessibilitySettings;

use crate::stage::{UiChild, UiState};

fn chosen(kept: &AccessibilitySettings) -> PreferenceChoices {
    let pick = |less| if less { Motion::Reduced } else { Motion::Full };
    let contrast = |more| if more { Contrast::More } else { Contrast::Normal };
    PreferenceChoices {
        motion: kept.less_motion.map(pick),
        contrast: kept.more_contrast.map(contrast),
        scheme: None,
        text_scale: kept.text_size,
    }
}

/// The preferences with a row of their own. Light or dark stands with the modes of a theme.
pub(crate) const SHOWN_PREFERENCES: [Preference; 3] = [
    Preference::Contrast,
    Preference::TextScale,
    Preference::Motion,
];

pub(crate) fn held_preferences(
    kept: &AccessibilitySettings,
    system: Preferences,
) -> AppPreferences {
    AppPreferences {
        choices: chosen(kept),
        system,
    }
}

pub(crate) fn keep_preferences(kept: &mut AccessibilitySettings, choices: PreferenceChoices) {
    kept.less_motion = choices.motion.map(|motion| motion == Motion::Reduced);
    kept.more_contrast = choices.contrast.map(Contrast::is_high);
    kept.text_size = choices.text_scale;
}

impl UiState {
    pub fn preferences(&self) -> AppPreferences {
        held_preferences(&self.app_settings.accessibility, self.system_preferences)
    }
}

/// For a host's `frame` and `after_dispatch`. Whether the stylesheet is another one now.
pub fn follow_preferences<Logic>(ctx: &mut AppCtx<'_, UiState, Logic, UiChild>) -> bool
where
    Logic: FnMut(&UiState) -> UiChild,
{
    ctx.follow_preferences(UiState::preferences, |ui, system| {
        ui.system_preferences = system;
    });
    let ui = ctx.runner.state();
    let look = tabard_workshop::system_look(ui.preferences().now());
    let is_new = ui.appearance.look() != look;
    if is_new {
        ctx.runner.update(|ui| ui.appearance.set_look(look));
    }
    is_new
}

pub(crate) fn preference_controls(ui: &UiState) -> UiChild {
    let held = ui.preferences();
    Box::new(preference_rows(
        held.choices,
        held.system,
        &SHOWN_PREFERENCES,
        |ui: &mut UiState, choices| keep_preferences(&mut ui.app_settings.accessibility, choices),
    ))
}

#[cfg(test)]
mod tests;
