use std::path::PathBuf;

use cambium::preferences::{AppPreferences, PreferenceChoices, Preferences};
use redshank_surfaces::Mode as OwnMode;
use tabard::theme::choice::{
    FileThemeChoiceStore, InMemoryThemeChoiceStore, ThemeChoice, ThemeChoiceStore,
};
use tabard::theme::registry::{Mode, ThemeSource};
use tabard::{ResolvedThemeChoice, ThemePresentation};
use tabard_workshop::{
    AppLook, PREFERENCE_FILE, WorkshopState, read_preferences, system_look, write_preferences,
};

pub const PRODUCT_DEFAULT: &str = "redshank:default";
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
            look: AppLook::new(own_theme(Default::default())),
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
        match WorkshopState::load(library) {
            Ok(workshop) => {
                state.workshop = workshop;
                state.authoring_available = true;
            },
            Err(error) => {
                let message = format!(
                    "The theme library could not be opened: {error}. Appearance authoring is unavailable until it can be read."
                );
                state.library_error = Some(message);
            },
        }
        let preferences = selection.with_file_name(PREFERENCE_FILE);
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
                                "The saved appearance could not be rendered: {error}. Redshank defaults remain active."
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

    /// The theme in place of Redshank's own look.
    pub fn applied(&self) -> Option<&ResolvedThemeChoice> {
        let theme = self.look.theme();
        theme.filter(|theme| theme.theme.id != PRODUCT_DEFAULT)
    }

    /// The mode of Redshank's own look: that of its settings, with the contrast that is wanted, and
    /// light or dark as in the system where that is left to it.
    pub fn own_mode(&self, surface: &redshank_surfaces::RedshankSurfaceState) -> OwnMode {
        let wanted = system_look(self.preferences().now());
        let (dark, contrast) = match surface.mode {
            OwnMode::Light => (false, false),
            OwnMode::Dark => (true, false),
            OwnMode::HcLight => (false, true),
            OwnMode::HcDark => (true, true),
        };
        let by_system = wanted.dark.filter(|_| self.is_scheme_by_system());
        match (by_system.unwrap_or(dark), contrast || wanted.high_contrast) {
            (false, false) => OwnMode::Light,
            (true, false) => OwnMode::Dark,
            (false, true) => OwnMode::HcLight,
            (true, true) => OwnMode::HcDark,
        }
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
            // The own look has its mode in Redshank's settings.
            theme_mode: mode.filter(|_| id != PRODUCT_DEFAULT),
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
                        "Saved appearance applied to Redshank."
                    } else {
                        "Appearance applied for this session."
                    }
                    .into(),
                ),
                Err(error) => Some(error),
            };
        }
    }

    pub fn begin_edit(
        &mut self,
        surface: &redshank_surfaces::RedshankSurfaceState,
    ) -> Result<(), String> {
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
        let (theme, mode) = if let Some(applied) = self.applied() {
            (applied.theme.clone(), applied.resolved.theme_mode.clone())
        } else {
            let mode = match self.own_mode(surface) {
                OwnMode::Light => Mode::Light,
                OwnMode::Dark => Mode::Dark,
                OwnMode::HcLight => Mode::HcLight,
                OwnMode::HcDark => Mode::HcDark,
            };
            (own_theme(surface.seed), Some(mode))
        };
        self.workshop.edit_definition(&theme, mode)?;
        self.workshop.cancel_close();
        self.editor_open = true;
        Ok(())
    }

    pub fn apply_workshop(&mut self) -> Result<(), String> {
        let choice = self.workshop.saved_choice()?;
        if choice.theme_id == PRODUCT_DEFAULT {
            return Err("This theme identity belongs to Redshank's built-in appearance. Make a new copy before applying it.".into());
        }
        self.request_select(&choice.theme_id, choice.theme_mode)
    }

    pub fn stylesheet(&self, surface: &redshank_surfaces::RedshankSurfaceState) -> String {
        if self.editor_open {
            return format!(
                "{}\n{}\n{}\n{}",
                tabard_workshop::workshop_stylesheet(),
                cambium::TITLE_BAR_CSS,
                crate::appearance_view::APPEARANCE_CSS,
                crate::appearance_view::EDITOR_CSS
            );
        }
        let chrome = format!(
            "{}{}{}",
            cambium::TITLE_BAR_CSS,
            cambium::SETTING_ROWS_CSS,
            crate::appearance_view::APPEARANCE_CSS
        );
        let roles = redshank_surfaces::theme::host_role_css(surface.seed, self.own_mode(surface));
        let inherited = roles.replace(".rs-app", ".redshank-desktop");
        let base = format!("{}\n{inherited}", redshank_surfaces::sheet());
        let Some(applied) = self.applied() else {
            return format!("{base}\n{roles}\n{chrome}");
        };
        match &applied.presentation {
            ThemePresentation::Derived(mode) => format!(
                "{base}\n{}\n{roles}\n{chrome}",
                mode.css_custom_properties()
            ),
            ThemePresentation::AuthoredStylesheet(rules) => {
                format!("{base}\n{roles}\n{chrome}\n{}", rules.join("\n"))
            },
        }
    }

    pub fn take_stylesheet_change(
        &mut self,
        surface: &redshank_surfaces::RedshankSurfaceState,
    ) -> Option<String> {
        let sheet = self.stylesheet(surface);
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
            diagnostics.push("Authored CSS controls Redshank's appearance. Omitted roles retain the selected legacy seed and mode colors.".into());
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

fn own_theme(seed: redshank_surfaces::Seed) -> tabard::Theme {
    let seeds = redshank_surfaces::theme::seeds(seed);
    let mut theme = tabard::Theme::new(PRODUCT_DEFAULT, "Redshank", seeds);
    theme.source = ThemeSource::BuiltIn;
    if seed == redshank_surfaces::Seed::Wetland {
        let dark = redshank_surfaces::theme::tabard_role_css(seed, OwnMode::Dark);
        theme.mode_sheets.insert("dark".into(), vec![dark]);
    }
    theme
}

#[derive(Default)]
pub struct DesktopState {
    pub window_commands: cambium_genet_winit_host::WindowCommands,
    pub surface: redshank_surfaces::RedshankSurfaceState,
    pub appearance: AppearanceState,
}
pub type Child =
    Box<dyn cambium::AnyView<DesktopState, (), cambium::GenetCtx, cambium::GenetElement>>;
pub type Logic = fn(&DesktopState) -> Child;

pub fn root(state: &DesktopState) -> Child {
    let mut children: Vec<Child> = vec![crate::appearance_view::chrome(state)];
    if state.appearance.editor_open {
        children.push(crate::appearance_view::editor(state));
        return Box::new(cambium::el("div", children).attr("class", "redshank-desktop"));
    }
    if state.appearance.open {
        children.push(crate::appearance_view::panel(state));
    }
    children.push(Box::new(cambium::lens(
        |surface: &mut redshank_surfaces::RedshankSurfaceState| redshank_surfaces::surface(surface),
        |state: &mut DesktopState| &mut state.surface,
    )));
    Box::new(cambium::el("div", children).attr("class", "redshank-desktop"))
}
