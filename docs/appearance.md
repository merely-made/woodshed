# Appearance

New profiles start in **Walnut**. Existing named themes, Tabard choices
and authored copies keep their identity. The Practice palette uses primary
for note markers and A, secondary for common contacts on the workbench,
and tertiary for roots, B and selections. The swatches in Appearance
show these roles. To change the three colors together, edit the theme
seeds in Tabard. Authored CSS may override UI colors; painted instruments
use the resolved typed palette.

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
