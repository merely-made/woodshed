use woodshed_core::{
    settings::{SuggestionSettings, SuggestionSourceChoice},
    suggestions::{Ask, RulesSource, SourceError, Sourced, SuggestionSource},
};
use woodshedding::suggestion::Suggestion;

#[derive(Default)]
pub(super) struct Sources;
impl Sources {
    pub fn suggest(
        &mut self,
        settings: &SuggestionSettings,
        ask: &Ask<'_>,
    ) -> Result<(Sourced, String), SourceError> {
        let notice = if settings.suggestion_source == SuggestionSourceChoice::Model {
            "Model unavailable: This build has no model source. Using Rules.".into()
        } else {
            String::new()
        };
        RulesSource.suggest(ask).map(|sourced| (sourced, notice))
    }
    pub fn verify(&mut self, _: &SuggestionSettings, _: &[u8]) -> Result<Suggestion, String> {
        Err("This build has no model source.".into())
    }
}
