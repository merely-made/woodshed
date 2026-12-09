//! Tones over the app link (GUI plan R6): per-slot state (local, sent,
//! unknown; never "read from the guitar"), Apply, live edits coalesced per
//! knob, the snapshot file and its restore, and the USB bank import, which
//! fills local only.
use super::*;
use crate::app_link::{SlotOutcome, ToneEdit};
use crate::link::{Answer, Pending, classify};
use ringdown_model::{
    EffectCatalog, TONE_SLOTS, ToneChange, ToneEffect, ToneParam, ToneSlotView, ToneSpec, ToneState,
};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

/// At most one live write per knob (or gain, or sustain) per slot this often,
/// and never while that knob's previous write is unanswered.
pub const LIVE_GAP: Duration = Duration::from_millis(100);

/// The snapshot file's name beside the settings file.
pub const TONES_FILE: &str = "tones.json";

#[derive(Clone, Default)]
pub(crate) struct Slot {
    tone: Option<ToneSpec>,
    state: ToneState,
    /// Bumped by every local change, so an answer to an older write cannot
    /// mark a newer edit sent.
    revision: u64,
    /// The guitar holds this slot as last applied (plus acknowledged live
    /// edits). Live writes address chain positions, so they need it.
    baseline: bool,
    result: Option<String>,
}

#[derive(Default)]
pub(crate) struct Tones {
    slots: [Slot; TONE_SLOTS as usize],
    pub notice: Option<String>,
    last_sent: BTreeMap<(u8, String), Instant>,
    /// Knobs with a newer value waiting for their gap or for their write in
    /// flight to end. The value is the slot's tone when it goes out, so the
    /// latest wins and nothing queues behind it.
    pending: BTreeSet<(u8, String)>,
}
impl Tones {
    /// The link went Off or Lost: waiting writes are dropped, and since the
    /// vendor app may rewrite the profile meanwhile, no slot keeps its
    /// baseline. Live writes after a reconnect need an Apply first.
    pub fn link_lost(&mut self) {
        self.pending.clear();
        for slot in &mut self.slots {
            slot.baseline = false;
        }
    }
    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }
    pub fn view(&self) -> Vec<ToneSlotView> {
        (0..TONE_SLOTS)
            .zip(&self.slots)
            .map(|(slot, s)| ToneSlotView {
                slot,
                state: s.state,
                tone: s.tone.clone(),
                result: s.result.clone(),
            })
            .collect()
    }
    fn drop_pending(&mut self, slot: u8) {
        self.pending.retain(|(s, _)| *s != slot);
    }
    fn local(&mut self, slot: u8, tone: Option<ToneSpec>, result: String) {
        let s = &mut self.slots[usize::from(slot)];
        s.tone = tone;
        s.state = ToneState::Local;
        s.revision += 1;
        s.baseline = false;
        s.result = Some(result);
        self.drop_pending(slot);
    }
}

/// The snapshot file: the nine slots in grid order.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TonesFile {
    version: u32,
    slots: Vec<Option<ToneSpec>>,
}

fn slot_index(slot: u8) -> Result<u8, String> {
    (slot < TONE_SLOTS)
        .then_some(slot)
        .ok_or_else(|| "Tone slot must be 1–9".into())
}

impl Inner {
    fn catalog(&self) -> EffectCatalog {
        self.app
            .link
            .as_ref()
            .map(|link| link.effect_catalog())
            .unwrap_or_default()
    }

    pub(crate) fn tone_command(&mut self, command: Command) {
        if self.app.link.is_none() {
            self.app.tones.notice = Some("No app link in this build".into());
            return;
        }
        let result = match command {
            Command::SwitchToneSlot(slot) => self.switch_slot(slot),
            Command::EditTone { slot, change } => self.edit_tone(slot, &change),
            Command::ApplyTone(slot) => self.apply_tone(slot),
            Command::SnapshotTones { path } => self.snapshot_tones(path),
            Command::RestoreTones { path } => self.restore_tones(path),
            Command::ImportTonesFromUsb => self.import_tones(),
            Command::SetLiveApply(on) => self.settings_edit(|s| {
                s.live_apply_tone_edits = on;
                Ok(())
            }),
            _ => Ok(()),
        };
        if let Err(error) = result {
            self.app.tones.notice = Some(error);
        }
    }

    fn switch_slot(&mut self, slot: u8) -> Result<(), String> {
        let slot = slot_index(slot)?;
        let action = self
            .actions()
            .iter()
            .find(|a| a.kind == ringdown_model::ActionKind::ToneSlot { slot })
            .cloned()
            .unwrap_or_else(|| {
                ringdown_model::Profile::app_link_actions()[usize::from(slot)].clone()
            });
        self.trigger_app(&action);
        Ok(())
    }

    fn edit_tone(&mut self, slot: u8, change: &ToneChange) -> Result<(), String> {
        let slot = slot_index(slot)?;
        let catalog = self.catalog();
        let live = self.settings.live_apply_tone_edits && self.app_ready();
        let s = &mut self.app.tones.slots[usize::from(slot)];
        match change {
            ToneChange::New => {
                if s.tone.is_some() {
                    return Err("This slot already has a tone".into());
                }
                let gain = catalog
                    .default_gain_db
                    .ok_or("The app link reports no starting gain")?;
                s.tone = Some(ToneSpec::new(&format!("Tone {}", slot + 1), gain));
            },
            ToneChange::Clear => {
                *s = Slot {
                    revision: s.revision + 1,
                    ..Slot::default()
                };
                self.app.tones.drop_pending(slot);
                return Ok(());
            },
            change => s
                .tone
                .as_mut()
                .ok_or("This slot is empty; start a tone first")?
                .apply(change, &catalog)?,
        }
        s.revision += 1;
        s.state = ToneState::Local;
        s.result = None;
        let Some(key) = live_key(change, s.tone.as_ref()) else {
            // A shape change: chain positions may no longer match the guitar.
            s.baseline = false;
            self.app.tones.drop_pending(slot);
            return Ok(());
        };
        if !live || !s.baseline {
            // This edit stays local, so the guitar no longer holds what the
            // slot shows: only an Apply can make it Sent again.
            s.baseline = false;
            self.app.tones.drop_pending(slot);
            if self.settings.live_apply_tone_edits {
                self.app.tones.notice =
                    Some("Edited locally; Apply the slot before live edits are written".into());
            }
            return Ok(());
        }
        if self.live_due(slot, &key, self.now()) {
            self.send_live(slot, key);
        } else {
            self.app.tones.pending.insert((slot, key));
        }
        Ok(())
    }

    fn send_live(&mut self, slot: u8, key: String) {
        let s = &self.app.tones.slots[usize::from(slot)];
        let Some(tone) = &s.tone else {
            return;
        };
        let edit = match key.as_str() {
            "gain" => ToneEdit::Gain {
                slot,
                gain_db: tone.gain_db,
            },
            "sustain" => ToneEdit::SustainKilled {
                slot,
                killed: tone.sustain_killed.unwrap_or(false),
            },
            fx => {
                let index = fx
                    .strip_prefix("fx")
                    .and_then(|rest| rest.split(':').next())
                    .and_then(|index| index.parse::<usize>().ok());
                let Some((index, effect)) =
                    index.and_then(|i| tone.chain.get(i).map(|fx| (i, fx.clone())))
                else {
                    return;
                };
                ToneEdit::Effect {
                    slot,
                    index,
                    effect,
                }
            },
        };
        let revision = s.revision;
        let now = self.now();
        self.app.tones.last_sent.insert((slot, key.clone()), now);
        self.app_request(
            AppRequest::ApplyEdit(edit),
            Pending::Live {
                slot,
                revision,
                key,
            },
        );
    }

    /// A knob may be written now: its gap has passed and its previous write
    /// was answered (a slow link builds no backlog of stale values).
    fn live_due(&self, slot: u8, key: &str, now: Instant) -> bool {
        let in_flight =
            self.app.outstanding.values().any(
                |p| matches!(p, Pending::Live { slot: s, key: k, .. } if *s == slot && k == key),
            );
        !in_flight
            && self
                .app
                .tones
                .last_sent
                .get(&(slot, key.to_owned()))
                .is_none_or(|at| now.saturating_duration_since(*at) >= LIVE_GAP)
    }

    /// Live writes that waited out their gap and their write in flight.
    pub(crate) fn flush_live(&mut self) {
        let now = self.now();
        let due: Vec<(u8, String)> = self
            .app
            .tones
            .pending
            .iter()
            .filter(|(slot, key)| self.live_due(*slot, key, now))
            .cloned()
            .collect();
        for key in due {
            self.app.tones.pending.remove(&key);
            if self.app_ready() && self.app.tones.slots[usize::from(key.0)].baseline {
                self.send_live(key.0, key.1);
            } else {
                // The waiting edit never went out: the slot needs an Apply.
                let s = &mut self.app.tones.slots[usize::from(key.0)];
                s.baseline = false;
                s.state = ToneState::Local;
            }
        }
    }

    fn apply_tone(&mut self, slot: u8) -> Result<(), String> {
        let slot = slot_index(slot)?;
        if !self.app_ready() {
            return Err("App link not connected; nothing sent".into());
        }
        let s = &self.app.tones.slots[usize::from(slot)];
        let tone = s.tone.clone().ok_or("This slot is empty; nothing sent")?;
        tone.validate(&self.catalog())?;
        let revision = s.revision;
        self.app.tones.drop_pending(slot);
        self.app.tones.slots[usize::from(slot)].result = Some("Applying…".into());
        self.app_request(
            AppRequest::PushSlot { slot, tone },
            Pending::Push { slot, revision },
        );
        Ok(())
    }

    /// An answer to an Apply, a live edit or a restore.
    pub(crate) fn tone_answer(&mut self, pending: Pending, event: &AppEvent) {
        let (slot, revision, live) = match pending {
            Pending::Push { slot, revision } => (slot, revision, false),
            Pending::Live { slot, revision, .. } => (slot, revision, true),
            Pending::Restore { .. } => {
                self.app.tones.notice = Some(match classify(event) {
                    Answer::Applied => "Restore finished; each slot shows its result".into(),
                    Answer::Refused(reason) => format!("Restore refused: {reason}"),
                    Answer::Unknown(detail) => format!("Restore unknown: {detail}"),
                });
                return;
            },
            _ => return,
        };
        let others = self.app.outstanding.values().any(|p| {
            matches!(p, Pending::Live { slot: s, .. } | Pending::Push { slot: s, .. } if *s == slot)
        });
        let tones = &mut self.app.tones;
        let busy = others || tones.pending.iter().any(|(s, _)| *s == slot);
        let s = &mut tones.slots[usize::from(slot)];
        let what = if live { "Live edit" } else { "Apply" };
        match classify(event) {
            Answer::Applied => {
                if !live {
                    s.baseline = revision == s.revision;
                }
                if s.baseline && revision == s.revision && !busy {
                    s.state = ToneState::Sent;
                }
                s.result = Some(format!("{what} parsed by the guitar"));
            },
            Answer::Refused(reason) => {
                s.state = ToneState::Local;
                s.baseline = false;
                s.result = Some(format!("{what} refused: {reason}"));
            },
            Answer::Unknown(detail) => {
                s.state = ToneState::Unknown;
                s.baseline = false;
                s.result = Some(format!("{what} unknown: {detail}; not retried"));
                tones.drop_pending(slot);
            },
        }
    }

    pub(crate) fn restore_slot(&mut self, request_id: u64, slot: u8, outcome: &SlotOutcome) {
        let Some(Pending::Restore { revisions }) = self.app.outstanding.get(&request_id) else {
            return;
        };
        let Some(revision) = revisions.get(usize::from(slot)).copied() else {
            return;
        };
        let Some(s) = self.app.tones.slots.get_mut(usize::from(slot)) else {
            return;
        };
        let current = revision == s.revision;
        s.result = Some(match outcome {
            SlotOutcome::Sent { parsed: true } => {
                if current {
                    s.state = ToneState::Sent;
                    s.baseline = true;
                }
                "Restored (parsed by the guitar)".into()
            },
            SlotOutcome::Sent { parsed: false } => {
                s.state = ToneState::Local;
                s.baseline = false;
                "Restore refused: the guitar answered false".into()
            },
            SlotOutcome::Refused(reason) => {
                s.state = ToneState::Local;
                s.baseline = false;
                format!("Restore refused: {reason}")
            },
            SlotOutcome::Unknown(detail) => {
                s.state = ToneState::Unknown;
                s.baseline = false;
                format!("Restore unknown: {detail}; not retried")
            },
            SlotOutcome::Skipped => "Nothing to restore".into(),
            SlotOutcome::NotSent => "Not sent: an earlier slot's outcome was unknown".into(),
        });
    }

    fn tones_path(&self, path: Option<PathBuf>) -> PathBuf {
        path.unwrap_or_else(|| {
            self.file
                .path
                .parent()
                .map_or_else(|| PathBuf::from(TONES_FILE), |dir| dir.join(TONES_FILE))
        })
    }

    fn snapshot_tones(&mut self, path: Option<PathBuf>) -> Result<(), String> {
        let path = self.tones_path(path);
        let file = TonesFile {
            version: 1,
            slots: self
                .app
                .tones
                .slots
                .iter()
                .map(|s| s.tone.clone())
                .collect(),
        };
        crate::file::write_atomic(&path, &file)?;
        self.app.tones.notice = Some(format!("Saved the nine slots to {}", path.display()));
        Ok(())
    }

    fn restore_tones(&mut self, path: Option<PathBuf>) -> Result<(), String> {
        let path = self.tones_path(path);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let file: TonesFile =
            serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        if file.version != 1 || file.slots.len() != usize::from(TONE_SLOTS) {
            return Err(format!("{} is not a nine-slot tones file", path.display()));
        }
        let catalog = self.catalog();
        for (slot, tone) in file.slots.iter().enumerate() {
            if let Some(tone) = tone {
                tone.validate(&catalog)
                    .map_err(|e| format!("Slot {}: {e}; nothing loaded", slot + 1))?;
            }
        }
        for (slot, tone) in (0..TONE_SLOTS).zip(file.slots.iter().cloned()) {
            self.app.tones.local(slot, tone, "Loaded from file".into());
        }
        if !self.app_ready() {
            self.app.tones.notice =
                Some("Loaded into local; connect the app link to restore. Nothing sent.".into());
            return Ok(());
        }
        let revisions = self.app.tones.slots.iter().map(|s| s.revision).collect();
        self.app_request(
            AppRequest::RestoreProfile(file.slots),
            Pending::Restore { revisions },
        );
        self.app.tones.notice = Some("Restoring slot by slot…".into());
        Ok(())
    }

    /// The banks in the volume's `config_user.json`, into local only.
    fn import_tones(&mut self) -> Result<(), String> {
        let volume = crate::usb::find_volume(self.settings.usb_volume_override.as_deref())
            .ok_or_else(|| format!("No {} volume found", crate::usb::LABEL))?;
        let banks = read_banks(&volume)?;
        let catalog = self.catalog();
        let mut imported = 0;
        for (slot, bank) in (0..TONE_SLOTS).zip(banks.iter().chain(std::iter::repeat(&Value::Null)))
        {
            match bank_tone(bank).and_then(|tone| tone.validate(&catalog).map(|()| tone)) {
                Ok(tone) => {
                    imported += 1;
                    self.app
                        .tones
                        .local(slot, Some(tone), "Imported from USB; not sent".into());
                },
                Err(reason) => {
                    self.app.tones.slots[usize::from(slot)].result =
                        Some(format!("Not imported: {reason}"));
                },
            }
        }
        self.app.tones.notice = Some(format!(
            "Imported {imported} of 9 banks from {} into local; nothing sent",
            volume.display()
        ));
        Ok(())
    }
}

fn read_banks(volume: &Path) -> Result<Vec<Value>, String> {
    let path = volume.join("config_user.json");
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let config: Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    config
        .get("user_banks")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| format!("{} has no user_banks list", path.display()))
}

/// A stored bank in the shape the app writes (`name`, `gain`, `effects`,
/// `fbk_onoff`). Anything else is refused by name rather than guessed at.
fn bank_tone(bank: &Value) -> Result<ToneSpec, String> {
    if bank.is_null() {
        return Err("empty slot".into());
    }
    let text = |v: &Value, key: &str| {
        v.get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("no {key}"))
    };
    let number = |v: &Value, key: &str| {
        v.get(key)
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("no {key}"))
    };
    let chain = bank
        .get("effects")
        .and_then(Value::as_array)
        .ok_or("no effects")?
        .iter()
        .map(|effect| {
            let params = match effect.get("params") {
                None => Vec::new(),
                Some(params) => params
                    .as_array()
                    .ok_or("params is not a list")?
                    .iter()
                    .map(|p| {
                        Ok(ToneParam {
                            key: text(p, "key")?,
                            value: number(p, "value")?,
                        })
                    })
                    .collect::<Result<_, String>>()?,
            };
            Ok(ToneEffect {
                kind: text(effect, "type")?,
                preset: text(effect, "preset").unwrap_or_else(|_| "default".into()),
                bypass: effect
                    .get("bypass")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                params,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(ToneSpec {
        name: text(bank, "name")?,
        gain_db: number(bank, "gain")? as f32,
        feedback_suppression: bank
            .get("fbk_onoff")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        chain,
        sustain_killed: None,
    })
}

/// The coalescing key, with the knob in its canonical spelling.
fn live_key(change: &ToneChange, tone: Option<&ToneSpec>) -> Option<String> {
    if let ToneChange::Param { index, key, .. } = change {
        let canonical = tone?
            .chain
            .get(*index)?
            .params
            .iter()
            .find(|p| p.key.eq_ignore_ascii_case(key))?
            .key
            .clone();
        return Some(format!("fx{index}:{canonical}"));
    }
    change.live_key()
}
