// SPDX-License-Identifier: MPL-2.0
//! Merging a save into a settings file another host changed meanwhile.
//!
//! Both hosts hold the per-machine file in memory (G5). Before a save the
//! session reads the file again; when it changed since this host last read or
//! wrote it, this host's own change (its copy against that earlier read) is
//! applied onto the fresh file, section by section:
//!
//! - profiles by name, and inside a profile actions by id;
//! - setups by id; written files by name; imported personas by name;
//!   capabilities per firmware and action;
//! - every other field (active profile, by name; policy, pairing, live apply,
//!   USB override, export, the seeded flag) as a whole.
//!
//! An entry this host added or changed replaces the file's; one it removed is
//! removed; anything else keeps the file's value, so the other host's edits
//! survive. Entries this host added go after the file's. A list this host
//! reordered keeps its order, with entries only the file has after it. A renamed profile is a removal and an addition.
use crate::{ActionDef, Capabilities, Profile, Settings};

impl Settings {
    /// `ours` applied onto `fresh`, where `base` is what this host last read
    /// or wrote. The result may fail [`Settings::validate`] (two hosts mapped
    /// one key, say); the caller then keeps both copies as they are.
    #[must_use]
    pub fn merged(base: &Settings, ours: &Settings, fresh: &Settings) -> Settings {
        let profiles = merge_keyed(
            &base.profiles,
            &ours.profiles,
            &fresh.profiles,
            |p: &Profile| p.name.clone(),
            |base, ours, fresh| match fresh {
                // A profile only this host has is taken whole.
                None => ours.clone(),
                Some(fresh) => Profile {
                    name: ours.name.clone(),
                    actions: merge_keyed(
                        base.map_or(&[][..], |b| &b.actions),
                        &ours.actions,
                        &fresh.actions,
                        |a: &ActionDef| a.id.clone(),
                        |_, ours, _| ours.clone(),
                    ),
                },
            },
        );
        let active = |s: &Settings| s.active().map(|p| p.name.clone());
        let active_name = pick(&active(base), &active(ours), &active(fresh));
        let active_profile = active_name
            .and_then(|name| profiles.iter().position(|p| p.name == name))
            .unwrap_or(0);
        let flatten = |c: &Capabilities| -> Vec<_> {
            c.0.iter()
                .flat_map(|(key, actions)| {
                    actions
                        .iter()
                        .map(|(id, evidence)| ((key.clone(), id.clone()), evidence.clone()))
                })
                .collect()
        };
        let mut capabilities = Capabilities::default();
        for ((key, id), evidence) in merge_keyed(
            &flatten(&base.capabilities),
            &flatten(&ours.capabilities),
            &flatten(&fresh.capabilities),
            |entry| entry.0.clone(),
            |_, ours, _| ours.clone(),
        ) {
            capabilities.mark(key, id, evidence);
        }
        Settings {
            version: Settings::VERSION,
            profiles,
            active_profile,
            setups: merge_keyed(
                &base.setups,
                &ours.setups,
                &fresh.setups,
                |s| s.id.clone(),
                |_, ours, _| ours.clone(),
            ),
            capabilities,
            link_policy: pick(&base.link_policy, &ours.link_policy, &fresh.link_policy),
            pairing: pick(&base.pairing, &ours.pairing, &fresh.pairing),
            live_apply_tone_edits: pick(
                &base.live_apply_tone_edits,
                &ours.live_apply_tone_edits,
                &fresh.live_apply_tone_edits,
            ),
            usb_volume_override: pick(
                &base.usb_volume_override,
                &ours.usb_volume_override,
                &fresh.usb_volume_override,
            ),
            guitar_export: pick(
                &base.guitar_export,
                &ours.guitar_export,
                &fresh.guitar_export,
            ),
            written_files: merge_keyed(
                &base.written_files,
                &ours.written_files,
                &fresh.written_files,
                |f| f.name.clone(),
                |_, ours, _| ours.clone(),
            ),
            app_actions_seeded: pick(
                &base.app_actions_seeded,
                &ours.app_actions_seeded,
                &fresh.app_actions_seeded,
            ),
            legacy_imports: merge_keyed(
                &base.legacy_imports,
                &ours.legacy_imports,
                &fresh.legacy_imports,
                Clone::clone,
                |_, ours, _| ours.clone(),
            ),
        }
    }
}

/// Ours when this host changed it, else the file's.
fn pick<T: Clone + PartialEq>(base: &T, ours: &T, fresh: &T) -> T {
    if ours == base { fresh } else { ours }.clone()
}

/// Keyed three-way merge of one list. `join(base, ours, fresh)` builds the
/// entry for a key this host added or changed.
fn merge_keyed<T, K>(
    base: &[T],
    ours: &[T],
    fresh: &[T],
    key: impl Fn(&T) -> K,
    join: impl Fn(Option<&T>, &T, Option<&T>) -> T,
) -> Vec<T>
where
    T: Clone + PartialEq,
    K: PartialEq,
{
    let find = |list: &[T], k: &K| list.iter().position(|item| &key(item) == k);
    let mut merged: Vec<T> = fresh
        .iter()
        .filter(|item| {
            let k = key(item);
            // Removed here: present before, gone now.
            !(find(base, &k).is_some() && find(ours, &k).is_none())
        })
        .cloned()
        .collect();
    for item in ours {
        let k = key(item);
        let before = find(base, &k).map(|i| &base[i]);
        if before == Some(item) {
            continue;
        }
        let at = find(&merged, &k);
        let joined = join(before, item, at.map(|i| &merged[i]));
        match at {
            Some(i) => merged[i] = joined,
            None => merged.push(joined),
        }
    }
    // The keys both lists hold, in `list`'s order: unequal means a reorder.
    let common = |list: &[T], other: &[T]| {
        list.iter()
            .map(&key)
            .filter(|k| find(other, k).is_some())
            .collect::<Vec<K>>()
    };
    if common(base, ours) != common(ours, base) {
        // This host's order first, then what only the file holds.
        let mut ordered: Vec<T> = ours
            .iter()
            .filter_map(|item| find(&merged, &key(item)).map(|i| merged[i].clone()))
            .collect();
        ordered.extend(
            merged
                .iter()
                .filter(|item| find(ours, &key(item)).is_none())
                .cloned(),
        );
        merged = ordered;
    }
    merged
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
