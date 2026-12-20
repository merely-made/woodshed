use ringdown_model::{ActionDef, Settings, Setup, WrittenFile};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

pub(crate) fn decode(value: &Value) -> Settings {
    let Some(object) = value.as_object() else {
        return Settings::default();
    };
    let mut accepted = Map::new();
    accepted.insert("version".into(), Settings::VERSION.into());
    for (key, section) in object {
        if key == "version" {
            continue;
        }
        let section = match key.as_str() {
            "profiles" => profiles(section),
            "setups" => keep::<Setup>(section),
            "written_files" => keep::<WrittenFile>(section),
            _ => section.clone(),
        };
        let mut trial = accepted.clone();
        trial.insert(key.clone(), section);
        if serde_json::from_value::<Settings>(Value::Object(trial.clone())).is_ok() {
            accepted = trial;
        }
    }
    let mut settings: Settings =
        serde_json::from_value(Value::Object(accepted)).unwrap_or_default();
    if settings.validate().is_err() {
        settings.active_profile = 0;
    }
    if settings.validate().is_err() {
        return Settings::default();
    }
    settings
}

fn keep<T: DeserializeOwned>(list: &Value) -> Value {
    let Some(items) = list.as_array() else {
        return list.clone();
    };
    Value::Array(
        items
            .iter()
            .filter(|item| serde_json::from_value::<T>((*item).clone()).is_ok())
            .cloned()
            .collect(),
    )
}

fn profiles(list: &Value) -> Value {
    let Some(items) = list.as_array() else {
        return list.clone();
    };
    Value::Array(
        items
            .iter()
            .map(|profile| {
                let mut kept = Map::new();
                if let Some(name) = profile.get("name") {
                    kept.insert("name".into(), name.clone());
                }
                kept.insert(
                    "actions".into(),
                    profile
                        .get("actions")
                        .map_or(Value::Array(Vec::new()), keep::<ActionDef>),
                );
                Value::Object(kept)
            })
            .collect(),
    )
}
