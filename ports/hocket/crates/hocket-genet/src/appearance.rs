use std::path::PathBuf;

use cambium::preferences::{AppPreferences, PreferenceChoices, Preferences};
use tabard::theme::choice::{
    FileThemeChoiceStore, InMemoryThemeChoiceStore, ThemeChoice, ThemeChoiceStore,
};
use tabard::theme::registry::Mode;
use tabard::{ResolvedThemeChoice, ThemePresentation};
use tabard_workshop::{
    AppLook, PREFERENCE_FILE, WorkshopState, read_preferences, write_preferences,
};

pub const PRODUCT_DEFAULT: &str = "hocket:default";
pub const MODES: [Mode; 4] = [Mode::Light, Mode::Dark, Mode::HcLight, Mode::HcDark];

pub struct AppearanceState {
    pub workshop: WorkshopState,
    pub open: bool,
    pub editor_open: bool,
    pub close_app: bool,
    pub authoring_available: bool,
    pub notice: Option<String>,
    store: Box<dyn ThemeChoiceStore>,
    selection_path: Option<PathBuf>,
    preferences_path: Option<PathBuf>,
    selection_error: Option<String>,
    library_error: Option<String>,
    preferences_error: Option<String>,
    look: AppLook,
    installed_sheet: Option<String>,
    pending_choice: Option<ThemeChoice>,
}

impl Default for AppearanceState {
    fn default() -> Self {
        Self {
            workshop: WorkshopState::in_memory(),
            open: false,
            editor_open: false,
            close_app: false,
            authoring_available: false,
            notice: None,
            store: Box::new(InMemoryThemeChoiceStore::new(ThemeChoice::new(
                PRODUCT_DEFAULT,
                None,
            ))),
            selection_path: None,
            preferences_path: None,
            selection_error: None,
            library_error: None,
            preferences_error: None,
            look: AppLook::new(crate::theme::builtin()),
            installed_sheet: None,
            pending_choice: None,
        }
    }
}

impl AppearanceState {
    pub fn load(selection: PathBuf, library: PathBuf, protected_files: Vec<PathBuf>) -> Self {
        let mut state = Self {
            selection_path: Some(selection.clone()),
            ..Self::default()
        };
        let preferences = selection.with_file_name(PREFERENCE_FILE);
        let own = [&selection, &library, &preferences];
        let is_shared = own.iter().enumerate().any(|(at, path)| {
            let mut others = own[..at].iter().copied().chain(&protected_files);
            others.any(|other| same_destination(path, other))
        });
        if is_shared {
            let message =
                "Appearance preferences and the theme library need separate paths from each other and application data.".to_string();
            state.selection_error = Some(message.clone());
            state.library_error = Some(message);
            return state;
        }
        match WorkshopState::load(library) {
            Ok(workshop) => {
                if workshop.registry().theme_def(PRODUCT_DEFAULT).is_some() {
                    state.library_error = Some("The theme library contains Hocket's reserved built-in identity. Repair the library before authoring.".into());
                } else {
                    state.workshop = workshop;
                    state.authoring_available = true;
                }
            },
            Err(error) => {
                let message = format!(
                    "The theme library could not be opened: {error}. Appearance authoring is unavailable until it can be read."
                );
                state.library_error = Some(message);
            },
        }
        match read_preferences(&preferences) {
            Ok(choices) => {
                state.preferences_path = Some(preferences.clone());
                state.show(|look| look.choose(choices));
            },
            Err(error) => {
                state.preferences_error = Some(format!(
                    "The preferences could not be read: {error}. Their file is preserved, and what is chosen now holds for this session."
                ))
            },
        }
        let mut protected = protected_files;
        protected.extend([selection.clone(), preferences]);
        state.workshop.set_protected_export_paths(protected);
        let existing = selection.exists();
        match FileThemeChoiceStore::load_strict(selection) {
            Ok(store) => {
                if existing {
                    let registry = state.workshop.registry();
                    match state.look.restored(registry, store.choice().clone()) {
                        Ok(look) => state.look = look,
                        Err(error) => {
                            state.notice = Some(format!(
                                "The saved appearance could not be rendered: {error}. Hocket defaults remain active."
                            ))
                        },
                    }
                }
                state.store = Box::new(store);
            },
            Err(error) => {
                let message = format!(
                    "Appearance preferences could not be read: {error}. The existing file is preserved; repair it before saving an appearance choice."
                );
                state.selection_error = Some(message);
            },
        }
        state
    }

    pub fn protect_media(&mut self, paths: Vec<PathBuf>) {
        let mut paths = paths;
        paths.extend(self.selection_path.clone());
        if let Some(path) = &self.selection_path {
            paths.push(path.with_file_name(PREFERENCE_FILE));
        }
        self.workshop.set_protected_export_paths(paths);
    }

    pub fn applied(&self) -> Option<&ResolvedThemeChoice> {
        self.look.theme()
    }

    pub fn preferences(&self) -> AppPreferences {
        self.look.preferences()
    }

    pub fn is_scheme_by_system(&self) -> bool {
        self.look.choice().scheme_by_system
    }

    fn show(&mut self, how: impl FnOnce(&mut AppLook) -> Result<(), tabard::ModeExportError>) {
        if let Err(error) = how(&mut self.look) {
            self.notice = Some(format!("The appearance stays as it is: {error}"));
        }
    }

    pub fn hear_system(&mut self, system: Preferences) {
        self.show(|look| look.hear(system));
    }

    pub fn choose_preferences(&mut self, choices: PreferenceChoices) {
        let kept = self.preferences_path.as_deref();
        let kept = kept.map_or(Ok(()), |path| write_preferences(path, &choices));
        match kept {
            Ok(()) => self.show(|look| look.choose(choices)),
            Err(error) => self.notice = Some(format!("Preferences were not saved: {error}")),
        }
    }

    pub fn active_id(&self) -> &str {
        self.applied().map_or(PRODUCT_DEFAULT, |resolved| {
            resolved.resolved.theme_id.as_str()
        })
    }

    pub fn modes(&self) -> Vec<Mode> {
        let mut modes = MODES.to_vec();
        if let Some(theme) = self.workshop.registry().theme_def(self.active_id()) {
            for (key, rules) in &theme.mode_sheets {
                if !rules.is_empty() {
                    if let Some(mode @ Mode::Custom(_)) = Mode::from_key(key) {
                        if !modes.contains(&mode) {
                            modes.push(mode);
                        }
                    }
                }
            }
        }
        modes
    }

    fn candidate(&self, choice: ThemeChoice) -> Result<AppLook, String> {
        if let Some(error) = &self.selection_error {
            return Err(error.clone());
        }
        self.look.with(self.workshop.registry(), choice)
    }

    fn choice_of(&self, id: &str, mode: Option<Mode>) -> ThemeChoice {
        ThemeChoice {
            theme_id: id.into(),
            // Another theme leaves light or dark to the system as before; a mode is a decision.
            scheme_by_system: mode.is_none() && self.is_scheme_by_system(),
            theme_mode: mode,
            ..self.store.choice().clone()
        }
    }

    pub fn select(&mut self, id: &str, mode: Option<Mode>) -> Result<(), String> {
        self.apply(self.choice_of(id, mode))
    }

    fn apply(&mut self, choice: ThemeChoice) -> Result<(), String> {
        let candidate = self.candidate(choice)?;
        if let Some(parent) = self.selection_path.as_ref().and_then(|path| path.parent()) {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("Appearance preferences were not saved: {error}"))?;
        }
        self.store
            .set_choice(candidate.choice().clone())
            .map_err(|error| format!("Appearance preferences were not saved: {error}"))?;
        self.look = candidate;
        self.notice = None;
        Ok(())
    }

    pub fn request_select(&mut self, id: &str, mode: Option<Mode>) -> Result<(), String> {
        let choice = self.choice_of(id, mode);
        self.candidate(choice.clone())?;
        self.pending_choice = Some(choice);
        Ok(())
    }

    /// Leaves light or dark to the system.
    pub fn request_scheme_by_system(&mut self) {
        self.pending_choice = Some(self.look.choice_by_system());
    }

    pub fn commit_requested(&mut self) {
        if let Some(choice) = self.pending_choice.take() {
            self.notice = match self.apply(choice) {
                Ok(()) => Some(
                    if self.store.is_persistent() {
                        "Saved appearance applied to Hocket."
                    } else {
                        "Appearance applied for this session."
                    }
                    .into(),
                ),
                Err(error) => Some(error),
            };
        }
    }

    pub fn begin_edit(&mut self) -> Result<(), String> {
        if !self.authoring_available {
            return Err(
                "Appearance authoring is unavailable until the theme library can be read.".into(),
            );
        }
        if self.editor_open {
            return Ok(());
        }
        if self.workshop.has_changes() || self.workshop.has_pending_fields() {
            self.editor_open = true;
            return Err(
                "Save or discard the current workshop changes before opening another theme.".into(),
            );
        }
        let (theme, mode) = self.applied().map_or_else(
            || (crate::theme::builtin(), Some(Mode::Dark)),
            |applied| {
                let theme = self
                    .workshop
                    .registry()
                    .theme_def(&applied.resolved.theme_id)
                    .cloned()
                    .unwrap_or_else(|| applied.theme.clone());
                (theme, applied.resolved.theme_mode.clone())
            },
        );
        self.workshop.edit_definition(&theme, mode)?;
        self.workshop.cancel_close();
        self.editor_open = true;
        Ok(())
    }

    pub fn apply_workshop(&mut self) -> Result<(), String> {
        let choice = self.workshop.saved_choice()?;
        if choice.theme_id == PRODUCT_DEFAULT {
            return Err("This theme identity belongs to Hocket's built-in appearance. Make a new copy before applying it.".into());
        }
        self.request_select(&choice.theme_id, choice.theme_mode)
    }

    pub fn stylesheet(&self) -> String {
        if self.editor_open {
            return format!(
                "{}\n{}\n{}\n{}",
                tabard_workshop::workshop_stylesheet(),
                cambium::TITLE_BAR_CSS,
                crate::appearance_view::APPEARANCE_CSS,
                crate::appearance_view::EDITOR_CSS
            );
        }
        let base = format!(
            "{}\n{}\n{}\n{}",
            crate::theme::sheet(),
            cambium::TITLE_BAR_CSS,
            cambium::SETTING_ROWS_CSS,
            crate::appearance_view::APPEARANCE_CSS
        );
        match self.applied().map(|applied| &applied.presentation) {
            None => base,
            Some(ThemePresentation::Derived(mode)) => format!(
                "{base}\n{}\n{}",
                mode.css_custom_properties(),
                crate::theme::role_css()
            ),
            Some(ThemePresentation::AuthoredStylesheet(rules)) => {
                format!(
                    "{base}\n{}\n{}\n{}",
                    crate::theme::default_tokens(),
                    crate::theme::role_css(),
                    rules.join("\n")
                )
            },
        }
    }

    pub fn take_stylesheet_change(&mut self) -> Option<String> {
        let sheet = self.stylesheet();
        if self.installed_sheet.as_ref() == Some(&sheet) {
            return None;
        }
        self.installed_sheet = Some(sheet.clone());
        Some(sheet)
    }

    pub fn diagnostics(&self) -> Vec<String> {
        let mut diagnostics: Vec<_> = self
            .applied()
            .into_iter()
            .flat_map(|resolved| resolved.diagnostics.iter().map(ToString::to_string))
            .collect();
        if self.applied().is_some_and(|resolved| {
            matches!(
                resolved.presentation,
                ThemePresentation::AuthoredStylesheet(_)
            )
        }) {
            diagnostics.push("Authored CSS controls Hocket's appearance. Omitted roles retain the warm recorder colors.".into());
        }
        let errors = [
            &self.selection_error,
            &self.library_error,
            &self.preferences_error,
            &self.notice,
        ];
        for diagnostic in errors.into_iter().flatten() {
            if !diagnostics.contains(diagnostic) {
                diagnostics.push(diagnostic.clone());
            }
        }
        diagnostics
    }
}

fn same_destination(left: &std::path::Path, right: &std::path::Path) -> bool {
    fn identity(path: &std::path::Path) -> Option<PathBuf> {
        let mut ancestor = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().ok()?.join(path)
        };
        let mut suffix = Vec::new();
        let mut result = loop {
            if let Ok(path) = ancestor.canonicalize() {
                break path;
            }
            suffix.push(
                ancestor
                    .components()
                    .next_back()?
                    .as_os_str()
                    .to_os_string(),
            );
            if !ancestor.pop() {
                return None;
            }
        };
        for segment in suffix.iter().rev() {
            match std::path::Path::new(segment).components().next()? {
                std::path::Component::CurDir => {},
                std::path::Component::ParentDir => {
                    result.pop();
                },
                _ => result.push(segment),
            }
        }
        if cfg!(any(target_os = "macos", target_os = "windows")) {
            result = PathBuf::from(result.as_os_str().to_string_lossy().to_lowercase());
        }
        Some(result)
    }
    left == right
        || matches!((identity(left), identity(right)), (Some(left), Some(right)) if left == right)
}

pub fn load() -> AppearanceState {
    let settings = crate::update::settings_path();
    let selection = std::env::var_os("HOCKET_APPEARANCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| settings.with_file_name("appearance.json"));
    let library = std::env::var_os("HOCKET_THEME_LIBRARY")
        .map(PathBuf::from)
        .unwrap_or_else(|| selection.with_file_name("themes.json"));
    let mut protected = vec![settings];
    protected.extend(crate::identity::protected_appearance_destinations());
    AppearanceState::load(selection, library, protected)
}

pub fn device_free_receipt() -> bool {
    std::env::var("HOCKET_APPEARANCE_RECEIPT").as_deref() == Ok("1")
        && std::env::var_os("HOCKET_SCENARIO").is_some()
}

#[cfg(test)]
mod tests;
