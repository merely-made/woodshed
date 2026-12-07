use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SuggestionSourceChoice {
    #[default]
    Rules,
    Model,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SuggestionPlacement {
    #[default]
    ResidentQ8,
    ResidentF32,
    StreamedF32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SuggestionSettings {
    pub suggestions_enabled: bool,
    pub suggestion_source: SuggestionSourceChoice,
    pub suggestion_menu_size: usize,
    pub suggestion_compose: bool,
    pub suggestion_context_subjects: usize,
    /// Days since material was last seen before the rules offer it as stale.
    pub suggestion_stale_after_days: usize,
    pub suggestion_model_dir: Option<std::path::PathBuf>,
    pub suggestion_model_placement: SuggestionPlacement,
    /// Let the model run on a confirmed integrated GPU when there is no
    /// discrete one. Off by default; an unconfirmed adapter is always refused.
    pub suggestion_allow_integrated_gpu: bool,
    pub suggestion_max_tokens: usize,
    pub suggestion_keep_replay: bool,
}

/// Material seen within this many days is recent, not stale.
pub fn default_stale_after_days() -> usize {
    7
}

impl Default for SuggestionSettings {
    fn default() -> Self {
        Self {
            suggestions_enabled: true,
            suggestion_source: SuggestionSourceChoice::Rules,
            suggestion_menu_size: 12,
            suggestion_compose: true,
            suggestion_context_subjects: 16,
            suggestion_stale_after_days: default_stale_after_days(),
            suggestion_model_dir: None,
            suggestion_model_placement: SuggestionPlacement::ResidentQ8,
            suggestion_allow_integrated_gpu: false,
            suggestion_max_tokens: 256,
            suggestion_keep_replay: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{settings::AppSettings, storage::partition::decode_settings};
    use serde_json::Value;
    #[test]
    fn suggestions_settings_keep_local_placement_and_read_pre_suggestion_checkpoints() {
        let mut settings = AppSettings::default();
        settings.suggestions.suggestion_source = SuggestionSourceChoice::Model;
        settings.suggestions.suggestion_model_dir = Some("/models/practice".into());
        settings.suggestions.suggestion_model_placement = SuggestionPlacement::StreamedF32;
        settings.suggestions.suggestion_allow_integrated_gpu = true;
        let mut wire: Value =
            serde_json::from_str(&settings.clone().into_local_checkpoint().unwrap()).unwrap();
        assert_eq!(
            wire["authored"]["suggestions"]["suggestion_source"],
            "Model"
        );
        assert!(
            wire["authored"]["suggestions"]
                .get("suggestion_model_dir")
                .is_none()
        );
        assert_eq!(
            wire["device"]["suggestions"]["suggestion_model_placement"],
            "StreamedF32"
        );
        assert_eq!(
            wire["device"]["suggestions"]["suggestion_allow_integrated_gpu"],
            true
        );
        assert_eq!(decode_settings(&wire.to_string()).unwrap(), settings);
        // A device checkpoint written before the integrated-GPU setting reads as off.
        let mut older = wire.clone();
        older["device"]["suggestions"]
            .as_object_mut()
            .unwrap()
            .remove("suggestion_allow_integrated_gpu");
        assert!(
            !decode_settings(&older.to_string())
                .unwrap()
                .suggestions
                .suggestion_allow_integrated_gpu
        );
        for owner in ["authored", "device"] {
            wire[owner].as_object_mut().unwrap().remove("suggestions");
        }
        assert_eq!(
            decode_settings(&wire.to_string()).unwrap().suggestions,
            SuggestionSettings::default()
        );
    }
}
