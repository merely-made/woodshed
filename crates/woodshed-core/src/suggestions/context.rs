use crate::{
    StageState,
    history::{PracticeHistory, catalog_id_for_card},
};
use std::collections::BTreeSet;
use woodshedding::{rehearsal::Set, suggestion::MAX_MENU};

pub const MAX_CONTEXT_SUBJECTS: usize = 64;
const MAX_LABEL_CHARS: usize = 160;

#[derive(Clone, Debug, Default)]
pub struct PracticeContext {
    facts: Vec<String>,
    evidence: BTreeSet<String>,
    pub(super) declined: Vec<String>,
}

impl PracticeContext {
    pub fn render(&self) -> String {
        self.facts.join("\n")
    }

    /// Keep older declines which apply to this specific ask. Both the recent
    /// context and the set of matched labels stay bounded by one menu each.
    pub fn for_menu(mut self, menu: &[super::Candidate], declined: &[String]) -> Self {
        let labels: BTreeSet<_> = menu
            .iter()
            .take(MAX_MENU)
            .map(|entry| &entry.card.label)
            .collect();
        for item in declined.iter().filter(|label| labels.contains(label)) {
            if !self.declined.contains(item) {
                self.facts.push(format!("Declined: {}", label(item)));
                self.declined.push(item.clone());
            }
        }
        self
    }

    pub fn evidence(&self) -> Vec<String> {
        self.evidence.iter().cloned().collect()
    }
}

/// Keep each fact on its own line even when an authored Card label has newlines.
fn label(text: &str) -> String {
    text.chars()
        .take(MAX_LABEL_CHARS)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

pub(super) fn days_since(now_ms: u64, then_ms: u64) -> u32 {
    (now_ms.saturating_sub(then_ms) / 86_400_000)
        .try_into()
        .unwrap_or(u32::MAX)
}

pub fn context(
    history: &PracticeHistory,
    set: &Set,
    stage: &StageState,
    context_subjects: usize,
    declined: &[String],
    now_ms: Option<u64>,
) -> PracticeContext {
    let mut out = PracticeContext::default();
    let focus = set.cards.get(set.cursor);
    let focused_id = focus
        .map(catalog_id_for_card)
        .unwrap_or_else(|| stage.catalog_id());
    if let Some(card) = focus {
        out.facts
            .push(format!("Focused Card: {}", label(&card.label)));
    }
    if let Some(id) = focused_id {
        out.facts
            .push(format!("Focused catalog material: {}", label(&id)));
        out.evidence.insert(id);
    }
    for card in set.cards.iter().take(MAX_MENU) {
        out.facts.push(format!("Set Card: {}", label(&card.label)));
        if let Some(id) = catalog_id_for_card(card) {
            out.evidence.insert(id);
        }
    }
    if set.cards.len() > MAX_MENU {
        out.facts.push(format!(
            "Additional Set Cards: {}",
            set.cards.len() - MAX_MENU
        ));
    }

    let mut rows = history.subject_summaries();
    rows.sort_by(|a, b| {
        b.last_seen_ms
            .cmp(&a.last_seen_ms)
            .then_with(|| a.id.cmp(&b.id))
    });
    for row in rows
        .into_iter()
        .filter(|row| stage.related_target_for_id(&row.id).is_some())
        .take(context_subjects.min(MAX_CONTEXT_SUBJECTS))
    {
        let age = now_ms
            .zip(row.last_seen_ms)
            .map(|(now, then)| days_since(now, then).to_string())
            .unwrap_or_else(|| "unknown".into());
        let name = row
            .id
            .split_once(':')
            .map_or(row.id.as_str(), |(_, name)| name);
        out.facts.push(format!(
            "History: {} ({}) | engagements {} | practiced minutes {} | days since last seen {}",
            label(&row.id),
            label(name),
            row.engagement_count,
            row.practiced_ms / 60_000,
            age
        ));
        out.evidence.insert(row.id);
    }
    // The source can skip every entry in one offered menu, including duplicate labels.
    for item in declined.iter().rev().take(MAX_MENU).rev() {
        out.facts.push(format!("Declined: {}", label(item)));
        out.declined.push(item.clone());
    }
    out
}
