//! Optional local model source. Every turn and replay is synchronous and
//! belongs on the host suggestion worker.
#![forbid(unsafe_code)]

use distillery::decision::{DecideError, ModelDecider};
use std::fmt::Write;
use woodshed_core::suggestions::{Ask, Origin, SourceError, Sourced, SuggestionSource};
use woodshedding::suggestion::{MAX_MENU, Suggestion, schema};

#[cfg(feature = "gpu")]
pub use distillery::decision_checkpoint::Placement;
#[cfg(feature = "gpu")]
pub use distillery::inference::GpuClasses;

#[cfg(any(test, feature = "gpu"))]
const SYSTEM: &str =
    "You help a guitarist choose what to practice next. Choose one of the offered operations.";
#[cfg(any(test, feature = "gpu"))]
const ASK: &str = "Choose one operation and give a one-sentence reason.";

pub struct ModelSource {
    decider: ModelDecider,
    model_id: String,
    max_tokens: usize,
    keep_replay: bool,
}

fn detail(error: DecideError) -> String {
    match error {
        DecideError::Unsupported(message)
        | DecideError::Invalid(message)
        | DecideError::Failed(message) => message,
    }
}

impl ModelSource {
    pub fn new(decider: ModelDecider, model_id: impl Into<String>) -> Self {
        Self {
            decider,
            model_id: model_id.into(),
            max_tokens: 256,
            keep_replay: true,
        }
    }

    pub fn configure(&mut self, max_tokens: usize, keep_replay: bool) {
        self.max_tokens = max_tokens;
        self.keep_replay = keep_replay;
    }

    /// Recheck a recorded turn against this loaded session and its original grammar.
    pub fn verify(&self, replay: &[u8]) -> Result<Suggestion, String> {
        let (schema, checkpoint) = serde_json::from_slice(replay).map_err(|e| e.to_string())?;
        let decision = self.decider.replay(&schema, &checkpoint).map_err(detail)?;
        decode(decision.value)
    }

    /// Load the user-selected checkpoint on the first confirmed GPU that
    /// `classes` allows, discrete first.
    #[cfg(feature = "gpu")]
    pub fn open(
        dir: &std::path::Path,
        model_id: &str,
        placement: Placement,
        classes: GpuClasses,
    ) -> Result<Self, String> {
        let tokenizer = std::fs::read(dir.join("tokenizer_config.json"))
            .map_err(|e| format!("tokenizer_config.json: {e}"))?;
        let prompt = distillery::decision::chat_prompt(
            &tokenizer,
            SYSTEM.into(),
            ASK.into(),
            serde_json::json!({"enable_thinking": false}),
        )
        .map_err(detail)?;
        let (decider, _) = distillery::decision_checkpoint::load_checkpoint_on(
            dir, model_id, placement, prompt, classes,
        )
        .map_err(detail)?;
        Ok(Self::new(decider, model_id))
    }
}

fn decode(value: serde_json::Value) -> Result<Suggestion, String> {
    serde_json::from_value(value).map_err(|error| error.to_string())
}

impl SuggestionSource for ModelSource {
    fn suggest(&self, ask: &Ask<'_>) -> Result<Sourced, SourceError> {
        if (ask.cancelled)() {
            return Err(SourceError::Cancelled);
        }
        if ask.menu.len() > MAX_MENU || (ask.menu.is_empty() && !ask.compose) {
            return Err(SourceError::Failed(
                "No valid suggestion menu or composition operation.".into(),
            ));
        }
        let mut operations = schema(ask.menu.len(), ask.compose);
        operations.sort_all_objects();
        let mut context = ask.context.render();
        for (choice, entry) in ask.menu.iter().enumerate() {
            // Encode the label as a JSON string to keep each menu entry on one line.
            let label = serde_json::to_string(&entry.card.label)
                .map_err(|e| SourceError::Failed(e.to_string()))?;
            write!(context, "\nChoice {choice}: {label}").expect("writing to a String");
        }
        let decision =
            self.decider
                .decide_until(&context, &operations, self.max_tokens, ask.cancelled);
        if (ask.cancelled)() {
            return Err(SourceError::Cancelled);
        }
        let decision = decision.map_err(|error| match error {
            DecideError::Unsupported(reason) => SourceError::Unavailable(reason),
            other => SourceError::Failed(detail(other)),
        })?;
        let suggestion = decode(decision.value).map_err(SourceError::Failed)?;
        let session = decision
            .checkpoint
            .session
            .as_ref()
            .ok_or_else(|| SourceError::Failed("Model turn has no session identity.".into()))?;
        let schema_bytes =
            serde_json::to_vec(&operations).map_err(|e| SourceError::Failed(e.to_string()))?;
        let replay = self
            .keep_replay
            .then(|| serde_json::to_vec(&(&operations, &decision.checkpoint)))
            .transpose()
            .map_err(|e| SourceError::Failed(e.to_string()))?;
        Ok(Sourced {
            suggestion,
            origin: Origin::Model {
                model_id: self.model_id.clone(),
                provider: decision.provider,
                session_id: session.session_id.clone(),
                template_hash: session.prompt_template_hash.clone(),
                schema_blake3: blake3::hash(&schema_bytes).to_hex().to_string(),
                context_blake3: blake3::hash(context.as_bytes()).to_hex().to_string(),
                tokens: decision.tokens,
                replay,
            },
        })
    }
}

#[cfg(test)]
mod tests;
