/// Hosts can inherit their own colors per mount. All selectors are Hocket-specific.
pub fn sheet() -> String {
    [include_str!("app.css"), hocket_views::theme::sheet()].join("\n")
}
