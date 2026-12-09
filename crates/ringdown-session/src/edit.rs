//! Action, profile, setup and policy edits. Each edit is validated whole
//! against the list it produces, disarms inputs, and is saved. None sends.
use super::*;
use ringdown_model::{ActionKind, Evidence, Profile, Setup};

/// A slug from free text: lowercase letters and digits, single hyphens.
fn slug(text: &str, fallback: &str) -> String {
    let mut slug = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(40);
    let slug = slug.trim_end_matches('-').to_string();
    if slug.is_empty() {
        fallback.into()
    } else {
        slug
    }
}
fn unique(base: String, taken: impl Fn(&str) -> bool) -> String {
    if !taken(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|id| !taken(id))
        .expect("an unused suffix")
}
fn name(text: &str, what: &str) -> Result<String, String> {
    let text = text.trim();
    if ActionDef::LABEL_CHARS.contains(&text.chars().count()) {
        Ok(text.into())
    } else {
        Err(format!("{what} must be 1–40 characters"))
    }
}

impl Inner {
    pub(crate) fn edit(&mut self, command: Command) {
        let result = match command {
            Command::SelectProfile(index) => self.profiles(|s| {
                if index >= s.profiles.len() {
                    return Err("No such profile".into());
                }
                s.active_profile = index;
                Ok(())
            }),
            Command::AddProfile { name: text } => self.profiles(|s| {
                let mut profile = Profile {
                    name: name(&text, "Profile name")?,
                    ..Profile::seed()
                };
                // A new profile matches the others once app actions joined.
                if s.app_actions_seeded {
                    crate::link::add_app_actions(&mut profile);
                }
                s.profiles.push(profile);
                s.active_profile = s.profiles.len() - 1;
                Ok(())
            }),
            Command::RenameProfile { index, name: text } => self.profiles(|s| {
                let profile = s.profiles.get_mut(index).ok_or("No such profile")?;
                profile.name = name(&text, "Profile name")?;
                Ok(())
            }),
            Command::DeleteProfile(index) => self.profiles(|s| {
                if s.profiles.len() <= 1 {
                    return Err("Keep at least one profile".into());
                }
                if index >= s.profiles.len() {
                    return Err("No such profile".into());
                }
                s.profiles.remove(index);
                if s.active_profile >= index && s.active_profile > 0 {
                    s.active_profile -= 1;
                }
                Ok(())
            }),
            Command::AddSetup { name: text } => self.settings_edit(|s| {
                let name = name(&text, "Setup name")?;
                let id = unique(slug(&name, "setup"), |id| {
                    s.setups.iter().any(|setup| setup.id.as_str() == id)
                });
                s.setups.push(Setup {
                    id: SetupId::new(id)?,
                    name,
                    tone_slot: None,
                    bpm: None,
                    meter: None,
                    pattern: None,
                    note: String::new(),
                });
                Ok(())
            }),
            Command::EditSetup(setup) => self.settings_edit(|s| {
                let slot = s
                    .setups
                    .iter_mut()
                    .find(|old| old.id == setup.id)
                    .ok_or("No such setup")?;
                *slot = setup;
                Ok(())
            }),
            Command::DeleteSetup(id) => self.settings_edit(|s| {
                let before = s.setups.len();
                s.setups.retain(|setup| setup.id != id);
                (s.setups.len() < before)
                    .then_some(())
                    .ok_or_else(|| "No such setup".into())
            }),
            Command::LoadSetup(id) => return self.load_setup(&id),
            Command::NextSetup => return self.step_setup(true),
            Command::PreviousSetup => return self.step_setup(false),
            Command::MarkEvidence { action, evidence } => {
                let key = self.app.firmware.clone();
                self.settings_edit(|s| {
                    s.capabilities.mark(key, action, evidence);
                    Ok(())
                })
            },
            Command::SetLinkPolicy(policy) => self.settings_edit(|s| {
                s.link_policy = policy;
                Ok(())
            }),
            Command::SetPairing(pairing) => self.settings_edit(|s| {
                s.pairing = pairing;
                Ok(())
            }),
            action_edit => self.action_edit(action_edit),
        };
        if let Err(error) = result {
            self.input_notice = Some(error);
        }
    }

    fn action_edit(&mut self, command: Command) -> Result<(), String> {
        self.actions_edit(|actions| {
            let find = |actions: &mut Vec<ActionDef>, id: &ActionId| {
                actions
                    .iter()
                    .position(|action| &action.id == id)
                    .ok_or_else(|| format!("No action `{id}`"))
            };
            match command {
                Command::AddAction { label } => {
                    let label = name(&label, "Label")?;
                    let id = unique(slug(&label, "action"), |id| {
                        actions.iter().any(|action| action.id.as_str() == id)
                    });
                    actions.push(ActionDef::pedal(&id, &label));
                },
                Command::RemoveAction(id) => {
                    let index = find(actions, &id)?;
                    actions.remove(index);
                },
                Command::RenameAction { action, label } => {
                    let index = find(actions, &action)?;
                    actions[index].label = name(&label, "Label")?;
                },
                Command::MoveAction { action, to } => {
                    let index = find(actions, &action)?;
                    let moved = actions.remove(index);
                    actions.insert(to.min(actions.len()), moved);
                },
                Command::SetHidden { action, hidden } => {
                    let index = find(actions, &action)?;
                    actions[index].hidden = hidden;
                },
                Command::SetBinding { action, binding } => {
                    let index = find(actions, &action)?;
                    match &mut actions[index].kind {
                        ActionKind::Pedal { binding: old } => *old = binding,
                        _ => return Err("Only pedal actions have a MIDI binding".into()),
                    }
                },
                Command::SetPress { action, press } => {
                    let index = find(actions, &action)?;
                    actions[index].press = press;
                },
                Command::SetRisk { action, risk } => {
                    let index = find(actions, &action)?;
                    actions[index].risk = risk;
                },
                Command::SetKeyboard { action, key } => {
                    let index = find(actions, &action)?;
                    actions[index].mapping.keyboard = key;
                },
                Command::SetController { action, controller } => {
                    let index = find(actions, &action)?;
                    actions[index].mapping.controller = controller;
                },
                Command::SetMappingTarget { action, target } => {
                    let index = find(actions, &action)?;
                    actions[index].mapping_target = target;
                },
                other => return Err(format!("{other:?} is not an action edit")),
            }
            Ok(())
        })
    }

    /// Apply to a copy, validate the whole list, then commit and save.
    fn actions_edit(
        &mut self,
        edit: impl FnOnce(&mut Vec<ActionDef>) -> Result<(), String>,
    ) -> Result<(), String> {
        let linked = self.app.link.is_some();
        let clashed = ringdown_model::duplicate_mapping(&self.live()).is_some();
        self.settings_edit(|settings| {
            let profile = settings.active_mut().ok_or("No active profile")?;
            edit(&mut profile.actions)?;
            ringdown_model::validate_actions(&profile.actions)
                .map_err(|error| error.to_string())?;
            // The saved list lets an app action share an input with another
            // action (a host without the link cannot see it). This host
            // refuses an edit that makes a clash among what it acts on.
            match ringdown_model::duplicate_mapping(&ringdown_model::live_actions(
                &profile.actions,
                linked,
            )) {
                Some(conflict) if !clashed => Err(conflict.to_string()),
                _ => Ok(()),
            }
        })?;
        self.input_notice = Some("Edited; inputs disarmed".into());
        Ok(())
    }
    fn profiles(
        &mut self,
        edit: impl FnOnce(&mut Settings) -> Result<(), String>,
    ) -> Result<(), String> {
        self.settings_edit(edit)?;
        self.input_notice = Some("Profile changed; inputs disarmed".into());
        Ok(())
    }
    pub(crate) fn settings_edit(
        &mut self,
        edit: impl FnOnce(&mut Settings) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut settings = self.settings.clone();
        edit(&mut settings)?;
        settings.validate().map_err(|error| error.to_string())?;
        self.disarm();
        self.settings = settings;
        self.save();
        Ok(())
    }

    fn step_setup(&mut self, next: bool) {
        let count = self.settings.setups.len();
        if count == 0 {
            self.notice = Some("No setups yet".into());
            return;
        }
        let current = self.current_setup.as_ref().and_then(|id| {
            self.settings
                .setups
                .iter()
                .position(|setup| &setup.id == id)
        });
        let index = match (next, current) {
            (true, Some(i)) => (i + 1) % count,
            (false, Some(i)) => (i + count - 1) % count,
            (true, None) => 0,
            (false, None) => count - 1,
        };
        let id = self.settings.setups[index].id.clone();
        self.load_setup(&id);
    }

    pub(crate) fn evidence(&self, action: &ActionId) -> Evidence {
        self.settings
            .capabilities
            .evidence(&self.app.firmware, action)
    }
}
