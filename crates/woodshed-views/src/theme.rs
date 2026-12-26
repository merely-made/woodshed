use tinct::{Palette, Seeds, color_from_hex, color_to_hex, derive_palette};

fn hex(s: &str) -> tinct::Srgb {
    color_from_hex(s).expect("valid seed hex")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Walnut,
    Slate,
    Ember,
    Light,
    Dusk,
    Meadow,
    Parchment,
}

impl ThemeMode {
    pub const ALL: [ThemeMode; 7] = [
        ThemeMode::Walnut,
        ThemeMode::Slate,
        ThemeMode::Ember,
        ThemeMode::Light,
        ThemeMode::Dusk,
        ThemeMode::Meadow,
        ThemeMode::Parchment,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Walnut => "Walnut",
            ThemeMode::Slate => "Slate",
            ThemeMode::Ember => "Ember",
            ThemeMode::Light => "Light",
            ThemeMode::Dusk => "Dusk",
            ThemeMode::Meadow => "Meadow",
            ThemeMode::Parchment => "Parchment",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|m| m.label() == name)
    }

    pub fn theme_id(self) -> &'static str {
        match self {
            Self::Walnut => "woodshed:walnut",
            Self::Slate => "woodshed:slate",
            Self::Ember => "woodshed:ember",
            Self::Light => "woodshed:light",
            Self::Dusk => "woodshed:dusk",
            Self::Meadow => "woodshed:meadow",
            Self::Parchment => "woodshed:parchment",
        }
    }

    pub fn from_theme_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|theme| theme.theme_id() == id.trim().to_ascii_lowercase())
    }

    pub fn definition(self) -> tabard::Theme {
        let mut theme = tabard::Theme::new(self.theme_id(), self.label(), self.seeds());
        theme.source = tabard::theme::registry::ThemeSource::BuiltIn;
        theme
    }

    pub fn seeds(self) -> Seeds {
        match self {
            ThemeMode::Walnut => Seeds {
                primary: hex("#52758f"),
                secondary: hex("#78a499"),
                tertiary: hex("#e9ad45"),
                neutral: hex("#19130e"),
                text_header: Some(hex("#f5ebda")),
                text_body: Some(hex("#e1d6c3")),
                success: hex("#83b077"),
                danger: hex("#e67b54"),
                dark: true,
            },
            ThemeMode::Slate => Seeds {
                primary: hex("#3366c8"),
                secondary: hex("#2e9da6"),
                tertiary: hex("#e0a846"),
                neutral: hex("#101422"),
                text_header: None,
                text_body: None,
                success: hex("#4fb36e"),
                danger: hex("#d54e4e"),
                dark: true,
            },
            ThemeMode::Ember => Seeds {
                primary: hex("#da5e3a"),
                secondary: hex("#c27a3c"),
                tertiary: hex("#ebb046"),
                neutral: hex("#24170f"),
                text_header: None,
                text_body: None,
                success: hex("#6fb36e"),
                danger: hex("#d5554e"),
                dark: true,
            },
            ThemeMode::Light => Seeds {
                primary: hex("#2a55b4"),
                secondary: hex("#1f777f"),
                tertiary: hex("#a86c14"),
                neutral: hex("#dfe3ee"),
                text_header: None,
                text_body: None,
                success: hex("#2f8a4f"),
                danger: hex("#b83333"),
                dark: false,
            },
            ThemeMode::Dusk => Seeds {
                primary: hex("#cc6f8c"),
                secondary: hex("#7c71c4"),
                tertiary: hex("#b28adc"),
                neutral: hex("#191628"),
                text_header: None,
                text_body: None,
                success: hex("#6fb36e"),
                danger: hex("#d5554e"),
                dark: true,
            },
            ThemeMode::Meadow => Seeds {
                primary: hex("#5ba86b"),
                secondary: hex("#3fa89e"),
                tertiary: hex("#e0b84a"),
                neutral: hex("#101e14"),
                text_header: None,
                text_body: None,
                success: hex("#6fc370"),
                danger: hex("#cf5151"),
                dark: true,
            },
            ThemeMode::Parchment => Seeds {
                primary: hex("#8a5a2b"),
                secondary: hex("#4e7c6a"),
                tertiary: hex("#a8731a"),
                neutral: hex("#f0e6ce"),
                text_header: None,
                text_body: None,
                success: hex("#2f8a4f"),
                danger: hex("#b83333"),
                dark: false,
            },
        }
    }

    pub fn css(self) -> String {
        stage_css(&derive_palette(&self.seeds()))
    }
}

pub fn slate_seeds() -> Seeds {
    ThemeMode::Slate.seeds()
}

pub fn stage_css(p: &Palette) -> String {
    stage_css_with_roles(p, false)
}

pub fn stage_css_from_roles(fallback: &Palette) -> String {
    stage_css_with_roles(fallback, true)
}

pub fn slate_stage_css() -> String {
    stage_css(&derive_palette(&slate_seeds()))
}

pub(crate) const LESS_MOTION_CSS: &str = "
@media (prefers-reduced-motion: reduce) { * { transition-duration: 0s !important; } }
";

#[path = "theme/stylesheet.rs"]
mod stylesheet;

#[cfg(test)]
#[path = "theme/tests.rs"]
mod tests;

use stylesheet::stage_css_with_roles;
