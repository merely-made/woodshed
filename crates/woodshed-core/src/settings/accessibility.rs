use serde::{Deserialize, Serialize};

/// What a person has chosen for Woodshed alone. `None` leaves it to the system.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Stored")]
pub struct AccessibilitySettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub less_motion: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more_contrast: Option<bool>,
    /// How many times its usual size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_size: Option<f32>,
    pub distinguish_root: bool,
}

/// `reduce_motion` and `text_scale` are from when nothing was left to the system. What was off or
/// normal then need not have been anybody's choice.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Stored {
    less_motion: Option<bool>,
    more_contrast: Option<bool>,
    text_size: Option<f32>,
    distinguish_root: bool,
    reduce_motion: bool,
    text_scale: String,
}

impl From<Stored> for AccessibilitySettings {
    fn from(stored: Stored) -> Self {
        let named_size = match stored.text_scale.as_str() {
            "Large" => Some(1.15),
            "Larger" => Some(1.3),
            _ => None,
        };
        Self {
            less_motion: stored
                .less_motion
                .or_else(|| stored.reduce_motion.then_some(true)),
            more_contrast: stored.more_contrast,
            text_size: stored.text_size.or(named_size),
            distinguish_root: stored.distinguish_root,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::AppSettings;
    use serde_json::json;

    #[test]
    fn earlier_choices_are_kept_and_what_was_never_chosen_follows_the_system() {
        for (stored, less_motion, text_size) in [
            (json!({}), None, None),
            (
                json!({"reduce_motion": false, "text_scale": "Normal"}),
                None,
                None,
            ),
            (
                json!({"reduce_motion": true, "text_scale": "Large"}),
                Some(true),
                Some(1.15),
            ),
            (json!({"text_scale": "Larger"}), None, Some(1.3)),
            (
                json!({"reduce_motion": true, "less_motion": false, "text_size": 2.0}),
                Some(false),
                Some(2.0),
            ),
        ] {
            let settings: AppSettings = serde_json::from_value(stored.clone()).unwrap();
            let read = &settings.accessibility;
            assert_eq!(
                (read.less_motion, read.text_size),
                (less_motion, text_size),
                "{stored}"
            );
            let again = serde_json::to_string(&settings).unwrap();
            assert!(!again.contains("reduce_motion") && !again.contains("text_scale"));
            assert_eq!(
                serde_json::from_str::<AppSettings>(&again).unwrap(),
                settings
            );
        }
    }
}
