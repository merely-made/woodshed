use alloc::{vec, vec::Vec};
use serde::{Deserialize, Serialize};

use crate::effects::BankSpec;
use crate::plan::Edit;

pub const SLOTS: usize = 9;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileError {
    SlotOutOfRange(i64),
    EmptySlot(i64),
    IndexOutOfRange {
        slot: i64,
        index: i64,
        len: usize,
    },
    WrongSlotCount(usize),
}

impl core::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ProfileError::SlotOutOfRange(s) => write!(f, "slot {s} is outside 0..{SLOTS}"),
            ProfileError::EmptySlot(s) => write!(
                f,
                "slot {s} holds no bank the shadow knows of; the firmware would store the \
                 write and never play it (H33, H34)"
            ),
            ProfileError::IndexOutOfRange { slot, index, len } => write!(
                f,
                "effect {index} in slot {slot} is beyond the {len} the shadow believes are there"
            ),
            ProfileError::WrongSlotCount(n) => {
                write!(f, "a profile has {SLOTS} slots, this one has {n}")
            }
        }
    }
}

impl core::error::Error for ProfileError {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Option<BankSpec>>", into = "Vec<Option<BankSpec>>")]
pub struct Profile {
    slots: Vec<Option<BankSpec>>,
}

impl Default for Profile {
    fn default() -> Self {
        Profile::empty()
    }
}

impl TryFrom<Vec<Option<BankSpec>>> for Profile {
    type Error = ProfileError;

    fn try_from(slots: Vec<Option<BankSpec>>) -> Result<Profile, ProfileError> {
        if slots.len() != SLOTS {
            return Err(ProfileError::WrongSlotCount(slots.len()));
        }
        Ok(Profile { slots })
    }
}

impl From<Profile> for Vec<Option<BankSpec>> {
    fn from(profile: Profile) -> Self {
        profile.slots
    }
}

impl Profile {
    pub fn empty() -> Profile {
        Profile {
            slots: vec![None; SLOTS],
        }
    }

    pub fn slots(&self) -> &[Option<BankSpec>] {
        &self.slots
    }

    pub fn slot(&self, slot: i64) -> Option<&BankSpec> {
        self.index(slot).ok().and_then(|i| self.slots[i].as_ref())
    }

    pub fn set_slot(&mut self, slot: i64, bank: Option<BankSpec>) -> Result<(), ProfileError> {
        let i = self.index(slot)?;
        self.slots[i] = bank;
        Ok(())
    }

    pub fn check(&self, edit: &Edit) -> Result<(), ProfileError> {
        self.clone().apply(edit).map(|_| ())
    }

    pub fn apply(&mut self, edit: &Edit) -> Result<Option<BankSpec>, ProfileError> {
        match edit {
            Edit::AddEffect { slot, effect } => {
                self.bank_mut(*slot)?.chain.push(effect.clone());
                Ok(None)
            }
            Edit::UpdateEffect {
                slot,
                index,
                effect,
            } => {
                let bank = self.bank_mut(*slot)?;
                let i = chain_index(*slot, *index, bank.chain.len())?;
                bank.chain[i] = effect.clone();
                Ok(None)
            }
            Edit::RemoveEffect { slot, index } => {
                let bank = self.bank_mut(*slot)?;
                let i = chain_index(*slot, *index, bank.chain.len())?;
                bank.chain.remove(i);
                Ok(None)
            }
            Edit::MoveEffect { slot, from, to } => {
                let bank = self.bank_mut(*slot)?;
                let len = bank.chain.len();
                let f = chain_index(*slot, *from, len)?;
                let t = chain_index(*slot, *to, len)?;
                let effect = bank.chain.remove(f);
                bank.chain.insert(t, effect);
                Ok(None)
            }
            Edit::SetBankName { slot, name } => {
                self.bank_mut(*slot)?.name = name.clone();
                Ok(None)
            }
            Edit::SetGainBank { slot, gain_db } => {
                self.bank_mut(*slot)?.gain_db = *gain_db;
                Ok(None)
            }
            Edit::SustainKiller { slot, killed, .. } => {
                let bank = self.bank_mut(*slot)?;
                if let Some(killed) = killed {
                    bank.sustain_killed = Some(*killed);
                }
                Ok(None)
            }
            Edit::MoveBank { from, to } => {
                let f = self.index(*from)?;
                let t = self.index(*to)?;
                let bank = self.slots.remove(f);
                self.slots.insert(t, bank);
                Ok(None)
            }
            Edit::RemoveBank { slot } => {
                let i = self.index(*slot)?;
                let removed = self.slots.remove(i);
                self.slots.push(None);
                Ok(removed)
            }
            Edit::AddBank { slot, bank } => {
                let i = self.index(*slot)?;
                self.slots.insert(i, Some(bank.clone()));
                Ok(self.slots.pop().flatten())
            }
        }
    }

    fn index(&self, slot: i64) -> Result<usize, ProfileError> {
        usize::try_from(slot)
            .ok()
            .filter(|&i| i < SLOTS)
            .ok_or(ProfileError::SlotOutOfRange(slot))
    }

    fn bank_mut(&mut self, slot: i64) -> Result<&mut BankSpec, ProfileError> {
        let i = self.index(slot)?;
        self.slots[i].as_mut().ok_or(ProfileError::EmptySlot(slot))
    }
}

fn chain_index(slot: i64, index: i64, len: usize) -> Result<usize, ProfileError> {
    usize::try_from(index)
        .ok()
        .filter(|&i| i < len)
        .ok_or(ProfileError::IndexOutOfRange { slot, index, len })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{Effect, EffectKind};
    use alloc::string::String;

    fn octave() -> Effect {
        Effect::new(EffectKind::Pitch).with("Shift", -12.0).unwrap()
    }

    fn nine_tiles() -> Profile {
        let mut p = Profile::empty();
        for (i, name) in [
            "b0", "b1", "b2", "b3", "Tremolo", "Octaver", "Disto", "Boost", "ringdown",
        ]
        .iter()
        .enumerate()
        {
            p.set_slot(i as i64, Some(BankSpec::new(name))).unwrap();
        }
        p
    }

    fn names(p: &Profile) -> Vec<Option<String>> {
        p.slots()
            .iter()
            .map(|s| s.as_ref().map(|b| b.name.clone()))
            .collect()
    }

    #[test]
    fn add_bank_inserts_shifts_and_returns_the_bank_pushed_off() {
        let mut p = nine_tiles();
        let displaced = p
            .apply(&Edit::AddBank {
                slot: 4,
                bank: BankSpec::new("octave"),
            })
            .unwrap();
        assert_eq!(displaced.unwrap().name, "ringdown");
        assert_eq!(
            names(&p),
            [
                "b0", "b1", "b2", "b3", "octave", "Tremolo", "Octaver", "Disto", "Boost"
            ]
            .map(|s| Some(String::from(s)))
        );
        assert_eq!(p.slots().len(), SLOTS);
    }

    #[test]
    fn remove_bank_shifts_down_and_leaves_the_last_slot_empty() {
        let mut p = nine_tiles();
        let removed = p.apply(&Edit::RemoveBank { slot: 4 }).unwrap();
        assert_eq!(removed.unwrap().name, "Tremolo");
        assert_eq!(names(&p)[4].as_deref(), Some("Octaver"));
        assert_eq!(names(&p)[8], None);
        assert_eq!(p.slots().len(), SLOTS);
    }

    #[test]
    fn chain_edits_track_what_was_sent() {
        let mut p = nine_tiles();
        p.apply(&Edit::AddEffect {
            slot: 4,
            effect: octave(),
        })
        .unwrap();
        p.apply(&Edit::AddEffect {
            slot: 4,
            effect: Effect::new(EffectKind::Reverb),
        })
        .unwrap();
        assert_eq!(p.slot(4).unwrap().chain.len(), 2);
        assert_eq!(p.slot(4).unwrap().chain[0].kind, "Pitch");

        p.apply(&Edit::MoveEffect {
            slot: 4,
            from: 0,
            to: 1,
        })
        .unwrap();
        assert_eq!(p.slot(4).unwrap().chain[1].kind, "Pitch");

        p.apply(&Edit::UpdateEffect {
            slot: 4,
            index: 0,
            effect: Effect::new(EffectKind::Chorus),
        })
        .unwrap();
        assert_eq!(p.slot(4).unwrap().chain[0].kind, "Chorus");

        p.apply(&Edit::RemoveEffect { slot: 4, index: 0 }).unwrap();
        assert_eq!(p.slot(4).unwrap().chain.len(), 1);

        p.apply(&Edit::SetBankName {
            slot: 4,
            name: "trem".into(),
        })
        .unwrap();
        p.apply(&Edit::SetGainBank {
            slot: 4,
            gain_db: -5.0,
        })
        .unwrap();
        p.apply(&Edit::SustainKiller {
            slot: 4,
            killed: None,
            reset: Some(true),
        })
        .unwrap();
        let b = p.slot(4).unwrap();
        assert_eq!(b.name, "trem");
        assert_eq!(b.gain_db, -5.0);
        assert_eq!(b.sustain_killed, None, "reset alone leaves no state");
    }

    #[test]
    fn edits_that_the_shadow_cannot_honestly_record_are_refused() {
        let mut p = nine_tiles();
        p.set_slot(8, None).unwrap();
        let add = |slot| Edit::AddEffect {
            slot,
            effect: octave(),
        };
        assert_eq!(p.check(&add(8)), Err(ProfileError::EmptySlot(8)));
        assert_eq!(p.check(&add(9)), Err(ProfileError::SlotOutOfRange(9)));
        assert_eq!(p.check(&add(-1)), Err(ProfileError::SlotOutOfRange(-1)));
        assert_eq!(
            p.check(&Edit::SetBankName {
                slot: 8,
                name: "x".into()
            }),
            Err(ProfileError::EmptySlot(8))
        );
        assert_eq!(
            p.check(&Edit::RemoveEffect { slot: 4, index: 0 }),
            Err(ProfileError::IndexOutOfRange {
                slot: 4,
                index: 0,
                len: 0
            })
        );
        assert!(
            p.check(&Edit::AddBank {
                slot: 8,
                bank: BankSpec::new("new")
            })
            .is_ok()
        );
        let before = p.clone();
        assert!(p.apply(&add(8)).is_err());
        assert_eq!(p, before);
    }

    #[test]
    fn a_profile_round_trips_through_serde_in_its_own_vocabulary() {
        let mut p = Profile::empty();
        p.set_slot(
            4,
            Some(BankSpec::new("Tremolo").gain_db(-5.0).with_effect(octave())),
        )
        .unwrap();
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(
            text,
            r#"[null,null,null,null,{"name":"Tremolo","gain_db":-5.0,"fbk_onoff":true,"fbk_params":[],"chain":[{"preset":"default","type":"Pitch","bypass":false,"params":[{"key":"Shift","value":-12.0}]}],"sustain_killed":null},null,null,null,null]"#
        );
        let back: Profile = serde_json::from_str(&text).unwrap();
        assert_eq!(back, p);

        let short: Result<Profile, _> = serde_json::from_str("[null,null]");
        assert!(short.is_err());
    }
}
