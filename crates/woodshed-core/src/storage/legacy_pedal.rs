use ringdown_model::legacy::Bindings;
use serde_json::Value;

const KEY: &str = "midi_pedal";

pub(super) fn take(checkpoint: &mut Value) -> Option<Value> {
    checkpoint
        .get_mut("authored")?
        .get_mut("audio_midi")?
        .as_object_mut()?
        .remove(KEY)
}

pub(super) fn restore(flat: &mut Value, old: Option<Value>) {
    if let (Some(old), Some(fields)) = (old, flat.as_object_mut()) {
        fields.insert(KEY.into(), old);
    }
}

pub fn read(settings: &str) -> Option<Bindings> {
    let mut value: Value = serde_json::from_str(settings).ok()?;
    let old = match value.get(KEY) {
        Some(old) => old.clone(),
        None => take(&mut value)?,
    };
    serde_json::from_value::<Bindings>(old)
        .ok()
        .filter(|bindings| *bindings != Bindings::default())
}

fn stored(contents: &str) -> Option<Value> {
    if !contents.contains(KEY) {
        return None;
    }
    let value: Value = serde_json::from_str(contents).ok()?;
    let old = match value.get(KEY) {
        Some(old) => old.clone(),
        None => value.get("authored")?.get("audio_midi")?.get(KEY)?.clone(),
    };
    serde_json::from_value::<Bindings>(old.clone())
        .ok()
        .filter(|bindings| *bindings != Bindings::default())
        .map(|_| old)
}

pub(super) fn keep(previous: Option<&str>, contents: &str) -> String {
    let Some(old) = previous.and_then(stored) else {
        return contents.to_owned();
    };
    if stored(contents).is_some() {
        return contents.to_owned();
    }
    let Ok(mut value) = serde_json::from_str::<Value>(contents) else {
        return contents.to_owned();
    };
    let fields = if value.get("woodshed_checkpoint").is_some() {
        value
            .get_mut("authored")
            .and_then(|authored| authored.get_mut("audio_midi"))
            .and_then(Value::as_object_mut)
    } else {
        value.as_object_mut()
    };
    match fields {
        Some(fields) => {
            fields.insert(KEY.into(), old);
            value.to_string()
        },
        None => contents.to_owned(),
    }
}

pub(super) fn remove(contents: &str) -> Option<String> {
    if !contents.contains(KEY) {
        return None;
    }
    let mut value: Value = serde_json::from_str(contents).ok()?;
    let removed = match value.as_object_mut()?.remove(KEY) {
        Some(_) => true,
        None => take(&mut value).is_some(),
    };
    removed.then(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::AppSettings;
    use crate::storage::partition::decode_settings;
    use ringdown_model::{ActionId, MessageKind};

    fn old_checkpoint() -> Value {
        let mut wire: Value =
            serde_json::from_str(&AppSettings::default().into_local_checkpoint().unwrap()).unwrap();
        wire["authored"]["audio_midi"] = serde_json::json!({ "midi_pedal": {
            "inputs": {"effect_next": {"keyboard": {"key": "n", "shift": false, "alt": true}}},
            "effect_next": {"enabled": true, "channel": 16, "kind": "note-on", "number": 127,
                "value": 64, "release": 0},
            "effect_previous": {"enabled": false, "channel": 1, "kind": "control-change",
                "number": 0, "value": 127, "release": 0}
        }});
        wire["authored"]["metronome"]["bpm"] = serde_json::json!(96.0);
        wire
    }

    #[test]
    fn old_checkpoint_decodes_and_its_bindings_are_read_once() {
        let wire = old_checkpoint().to_string();
        assert_eq!(decode_settings(&wire).unwrap().metronome.bpm, 96.0);
        let bindings = read(&wire).unwrap();
        let next = bindings.effect_next.clone();
        assert!(next.enabled);
        assert_eq!((next.channel, next.kind), (16, MessageKind::NoteOn));
        assert_eq!(
            next.release_ms, 50,
            "delays that were a constant load as 50 ms"
        );
        let profile = bindings.profile();
        let action = profile
            .action(&ActionId::new("effect-next").unwrap())
            .unwrap();
        assert_eq!(action.binding(), Some(&next));
        assert_eq!(action.mapping.keyboard.as_ref().unwrap().key, "n");
        let saved = decode_settings(&wire)
            .unwrap()
            .into_local_checkpoint()
            .unwrap();
        assert!(read(&saved).is_none());
        assert!(!saved.contains("midi_pedal"));
    }

    #[test]
    fn the_unfolded_flat_slot_still_carries_them_and_defaults_are_not_imported() {
        let flat = super::super::partition::unfold_local(
            super::super::SETTINGS_SLOT,
            old_checkpoint().to_string(),
        )
        .unwrap();
        assert!(read(&flat).is_some());
        let settings: AppSettings = serde_json::from_str(&flat).unwrap();
        assert_eq!(settings.metronome.bpm, 96.0);
        let mut defaults = old_checkpoint();
        defaults["authored"]["audio_midi"]["midi_pedal"] =
            serde_json::to_value(Bindings::default()).unwrap();
        assert!(read(&defaults.to_string()).is_none());
        assert!(read("{}").is_none());
    }

    #[test]
    fn settings_saves_keep_the_old_bindings_until_the_host_clears_them() {
        use crate::storage::SessionStore;
        let store = SessionStore::new(muniment::MemoryBackend::default());
        store.save_settings(&old_checkpoint().to_string());
        let current = AppSettings::default().into_local_checkpoint().unwrap();
        store.save_settings(&current);
        let stored = store.load_settings().unwrap();
        assert!(read(&stored).unwrap().effect_next.enabled);
        assert!(decode_settings(&stored).is_ok());
        store.clear_legacy_pedal().unwrap();
        assert!(read(&store.load_settings().unwrap()).is_none());
        store.save_settings(&current);
        assert!(read(&store.load_settings().unwrap()).is_none());
        store.clear_legacy_pedal().unwrap();
        let mut flat: Value = serde_json::to_value(AppSettings::default()).unwrap();
        flat[KEY] = old_checkpoint()["authored"]["audio_midi"][KEY].clone();
        store.save_settings(&flat.to_string());
        store.save_settings(&serde_json::to_string(&AppSettings::default()).unwrap());
        assert!(read(&store.load_settings().unwrap()).is_some());
    }
}
