use woodshed_core::{
    settings::{SuggestionSettings, SuggestionSourceChoice},
    suggestions::{Ask, RulesSource, SourceError, Sourced, SuggestionSource},
};
use woodshedding::suggestion::Suggestion;

#[derive(Default)]
pub(super) struct Sources {
    #[cfg(feature = "model-suggestions")]
    model: Option<(
        std::path::PathBuf,
        woodshed_core::settings::SuggestionPlacement,
        bool,
        woodshed_suggest_model::ModelSource,
    )>,
    /// The last folder, placement and GPU allowance that failed to open, with the reason.
    /// Asking again reports it without probing the GPU; a settings change
    /// resets the worker's sources and allows a fresh attempt.
    #[cfg(feature = "model-suggestions")]
    failed: Option<(
        std::path::PathBuf,
        woodshed_core::settings::SuggestionPlacement,
        bool,
        String,
    )>,
}

impl Sources {
    pub fn suggest(
        &mut self,
        settings: &SuggestionSettings,
        ask: &Ask<'_>,
    ) -> Result<(Sourced, String), SourceError> {
        let mut notice = String::new();
        if settings.suggestion_source == SuggestionSourceChoice::Model {
            match self.model_suggestion(settings, ask) {
                Ok(sourced) => return Ok((sourced, notice)),
                Err(SourceError::Unavailable(reason)) => {
                    notice = format!("Model unavailable: {reason} Using Rules.")
                },
                Err(error) => return Err(error),
            }
        }
        RulesSource.suggest(ask).map(|sourced| (sourced, notice))
    }

    #[cfg(feature = "model-suggestions")]
    fn model(
        &mut self,
        settings: &SuggestionSettings,
    ) -> Result<&mut woodshed_suggest_model::ModelSource, String> {
        use woodshed_core::settings::SuggestionPlacement;
        use woodshed_suggest_model::{GpuClasses, ModelSource, Placement};
        let dir = settings
            .suggestion_model_dir
            .as_ref()
            .ok_or("Choose a model folder in Suggestions settings.")?;
        let placement = settings.suggestion_model_placement;
        let integrated = settings.suggestion_allow_integrated_gpu;
        if self
            .model
            .as_ref()
            .is_none_or(|(opened, kind, allowed, _)| {
                opened != dir || *kind != placement || *allowed != integrated
            })
        {
            self.model = None;
            if let Some((_, _, _, reason)) =
                self.failed.as_ref().filter(|(failed, kind, allowed, _)| {
                    failed == dir && *kind == placement && *allowed == integrated
                })
            {
                return Err(reason.clone());
            }
            let model_id = dir
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or("The model folder needs a name.")?;
            let loader_placement = match placement {
                SuggestionPlacement::ResidentQ8 => Placement::ResidentQ8,
                SuggestionPlacement::ResidentF32 => Placement::ResidentF32,
                SuggestionPlacement::StreamedF32 => Placement::StreamedF32,
            };
            let classes = if integrated {
                GpuClasses::DiscreteOrIntegrated
            } else {
                GpuClasses::DiscreteOnly
            };
            let opened = ModelSource::open(dir, model_id, loader_placement, classes).inspect_err(
                |reason| {
                    self.failed = Some((dir.clone(), placement, integrated, reason.clone()));
                },
            )?;
            self.failed = None;
            self.model = Some((dir.clone(), placement, integrated, opened));
        }
        let model = &mut self.model.as_mut().expect("opened above").3;
        model.configure(
            settings.suggestion_max_tokens,
            settings.suggestion_keep_replay,
        );
        Ok(model)
    }

    #[cfg(feature = "model-suggestions")]
    fn model_suggestion(
        &mut self,
        settings: &SuggestionSettings,
        ask: &Ask<'_>,
    ) -> Result<Sourced, SourceError> {
        self.model(settings)
            .map_err(SourceError::Unavailable)?
            .suggest(ask)
    }
    #[cfg(not(feature = "model-suggestions"))]
    fn model_suggestion(
        &mut self,
        _: &SuggestionSettings,
        _: &Ask<'_>,
    ) -> Result<Sourced, SourceError> {
        Err(SourceError::Unavailable(
            "This build has no model source.".into(),
        ))
    }

    #[cfg(feature = "model-suggestions")]
    pub fn verify(
        &mut self,
        settings: &SuggestionSettings,
        bytes: &[u8],
    ) -> Result<Suggestion, String> {
        self.model(settings)?.verify(bytes)
    }
    #[cfg(not(feature = "model-suggestions"))]
    pub fn verify(&mut self, _: &SuggestionSettings, _: &[u8]) -> Result<Suggestion, String> {
        Err("This build has no model source.".into())
    }
}
