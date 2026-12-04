//! Source-independent practice proposals. Checking a proposal never authors a Card.
mod admission;
mod context;
mod ledger;
mod rules;
mod source;

pub use admission::{Admitted, Refusal, admit};
pub use context::{MAX_CONTEXT_SUBJECTS, PracticeContext, context};
pub use ledger::{
    CatalogPick, RecordedOrigin, ReplayRef, SuggestionLedger, SuggestionRecord, accept,
};
pub use rules::{Candidate, RuleReason, RulesSource, menu};
pub use source::{Ask, Origin, SourceError, Sourced, SuggestionSource};

#[cfg(test)]
mod tests;
