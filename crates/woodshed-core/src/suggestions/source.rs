use super::{Candidate, PracticeContext};
use woodshedding::suggestion::Suggestion;

pub struct Ask<'a> {
    pub context: &'a PracticeContext,
    pub menu: &'a [Candidate],
    pub compose: bool,
    pub cancelled: &'a dyn Fn() -> bool,
}

#[derive(Clone, Debug)]
pub struct Sourced {
    pub suggestion: Suggestion,
    pub origin: Origin,
}

#[derive(Clone, Debug)]
pub enum Origin {
    Rules {
        version: &'static str,
    },
    Model {
        model_id: String,
        provider: String,
        session_id: String,
        template_hash: String,
        schema_blake3: String,
        context_blake3: String,
        tokens: u64,
        replay: Option<Vec<u8>>,
    },
}

impl Origin {
    pub fn label(&self) -> &str {
        match self {
            Self::Rules { .. } => "Rules",
            Self::Model { model_id, .. } => model_id,
        }
    }

    pub fn replay(&self) -> Option<&[u8]> {
        match self {
            Self::Rules { .. } => None,
            Self::Model { replay, .. } => replay.as_deref(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceError {
    Unavailable(String),
    Failed(String),
    Cancelled,
}

impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(reason) | Self::Failed(reason) => f.write_str(reason),
            Self::Cancelled => f.write_str("Suggestion cancelled."),
        }
    }
}

impl std::error::Error for SourceError {}

pub trait SuggestionSource: Send {
    fn suggest(&self, ask: &Ask<'_>) -> Result<Sourced, SourceError>;
}
