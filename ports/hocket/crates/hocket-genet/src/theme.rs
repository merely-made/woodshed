pub fn sheet() -> String {
    format!(
        "{}\n{}",
        r#".hocket-desktop {
    --ground: #17130e; --surface: #201a12; --surface-2: #2b2318; --raised: #342a1c;
    --line: #3a3020; --line-soft: #2e2619;
    --text: #ece3d2; --text-dim: #a3937a; --text-faint: #6f6350;
    --voice-amber: #e0a64b; --voice-teal: #56b3a8; --voice-coral: #e0796a; --voice-sage: #a9b96b;
    --record: #e2493a; --record-glow: rgba(226,73,58,0.28); }
.hocket-desktop > .hocket-editor { flex:1; height:auto; min-height:0; }

.hocket-update-status { color: var(--voice-amber); font-size: 11px; padding-left: 16px;
                 flex-shrink: 0; max-width: 330px; overflow: hidden;
                 white-space: nowrap; text-overflow: ellipsis; }
.hocket-update-action { border: 1px solid var(--voice-amber); border-radius: 7px;
                 padding: 5px 10px; margin-left: 10px; }
.hocket-update-action:hover { background-color: var(--raised, #342a1c); }

.hocket-audio-devices { display: flex; flex-direction: column; align-items: flex-end; margin-right: 14px; }
.hocket-device-select { display: flex; align-items: center; margin-bottom: 3px; }
.hocket-device-label { color: var(--text-faint); font-size: 9px; width: 24px; text-transform: uppercase; }
.hocket-device-select .select { min-width: 154px; z-index: 2; }
.hocket-device-select .select-box { height: 20px; box-sizing: border-box; overflow: hidden; white-space: nowrap;
                             text-overflow: ellipsis; background-color: var(--raised, #342a1c); color: var(--text-dim);
                             border: 1px solid var(--line-soft); border-radius: 4px; font-size: 10px;
                             line-height: 18px; padding: 0 8px; }
.hocket-device-select .select-box:hover { color: var(--text); border-color: var(--line); }
.hocket-device-select .select-list { max-width: 240px; max-height: 170px; overflow: scroll; z-index: 3;
                              background-color: var(--surface-2); border: 1px solid var(--line);
                              box-sizing: border-box; }
.hocket-device-select .select-option { color: var(--text-dim); font-size: 11px; padding: 5px 8px; }
.hocket-device-select .select-option:hover, .hocket-device-select .select-option.highlighted {
    color: var(--text); background-color: var(--raised, #342a1c); }
.hocket-device-select .select-option.highlighted { box-shadow: inset 3px 0 0 var(--tabard-color-primary, var(--voice-amber)); }
"#,
        hocket_app::theme::sheet()
    )
}
pub fn builtin() -> tabard::Theme {
    let mut theme = tabard::Theme::new(
        crate::appearance::PRODUCT_DEFAULT,
        "Hocket warm",
        tinct::Seeds {
            primary: tinct::Srgb::rgb(0xe0, 0xa6, 0x4b),
            secondary: tinct::Srgb::rgb(0x56, 0xb3, 0xa8),
            tertiary: tinct::Srgb::rgb(0xe0, 0x79, 0x6a),
            neutral: tinct::Srgb::rgb(0x20, 0x1a, 0x12),
            text_header: None,
            text_body: None,
            success: tinct::Srgb::rgb(0xa9, 0xb9, 0x6b),
            danger: tinct::Srgb::rgb(0xe2, 0x49, 0x3a),
            dark: true,
        },
    );
    theme.source = tabard::theme::registry::ThemeSource::BuiltIn;
    theme.mode_sheets.insert(
        "dark".into(),
        vec![format!(
            "{}\n.hocket-desktop, .hocket-app, .hocket-recorder {{ --line:#3a3020; --line-soft:#2e2619; }}",
            DEFAULT_TOKENS
        )],
    );
    theme
}

const DEFAULT_TOKENS: &str = ":root { --tabard-color-bg:#17130e; --tabard-color-surface:#201a12; --tabard-color-surface-2:#2b2318; --tabard-color-surface-hover:#342a1c; --tabard-color-text:#ece3d2; --tabard-color-text-dim:#a3937a; --tabard-color-text-disabled:#6f6350; --tabard-color-text-header:#ece3d2; --tabard-color-primary:#e0a64b; --tabard-color-on-primary:#17130e; --tabard-syntax-link:#56b3a8; --tabard-syntax-emphasis:#ece3d2; --tabard-syntax-keyword:#e0a64b; --tabard-syntax-string:#a9b96b; --tabard-syntax-number:#e0796a; }";

pub fn role_css() -> &'static str {
    ".hocket-desktop, .hocket-app, .hocket-recorder { --ground:var(--tabard-color-bg); --surface:var(--tabard-color-surface); --surface-2:var(--tabard-color-surface-2); --raised:var(--tabard-color-surface-hover); --line:var(--tabard-color-surface-hover); --line-soft:var(--tabard-color-surface-hover); --text:var(--tabard-color-text); --text-dim:var(--tabard-color-text-dim); --text-faint:var(--tabard-color-text-disabled); }"
}

pub fn default_tokens() -> &'static str {
    DEFAULT_TOKENS
}
