# Appearance

Moved from `README.md` on 2026-11-30. The text is unchanged apart from link paths.

Open **Settings → Appearance** to select Woodshed's named themes, saved authored
copies, and presentation mode. **Edit appearance…** opens the shared Tabard
workshop. Editing a builtin makes a user copy; save the definition, choose
**Apply to Woodshed**, then **Back to Woodshed**. Unsaved work receives the same
Save/Discard/Keep editing guard on Back and native window close.

The authored library defaults to `themes.json` in Woodshed's application
configuration directory. `WOODSHED_THEME_LIBRARY` selects a separate library;
`WOODSHED_DATA_DIR` selects an isolated application root, including its
`themes.json`, persona stores and device-local preferences. Application settings retain the selected theme ID and mode. Existing
named-theme settings remain readable. A missing theme shows a fallback notice,
and an unreadable library disables editing without replacing the file.

Woodshed uses the shared Cambium title bar and native caption controls. The
[adoption plan](../design_docs/2026-11-03_tabard_adoption_plan.md) records ownership
and validation, including the remaining fresh-window native presentation gate.
