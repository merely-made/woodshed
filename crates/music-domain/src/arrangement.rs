//! Validate the stored alignment against the Card occurrences owned by its Set.
use std::collections::HashSet;
use woodshedding::rehearsal::{
    Set,
    arrangement::{SavedProgressionArrangement, Span},
};

pub fn validate_alignment(set: &Set, saved: &SavedProgressionArrangement) -> Result<(), String> {
    validate_retained_alignment(set, saved)?;
    let ids = set.cards.iter().map(|card| card.id).collect::<HashSet<_>>();
    for binding in &saved.alignment.cards {
        if !ids.contains(&binding.card) {
            return Err(format!(
                "Unresolved arrangement: Card {} is missing; repair its alignment explicitly",
                binding.card.0
            ));
        }
    }
    Ok(())
}

/// Bindings can survive removal of their Card. Keep the old identity so only an
/// explicit repair can attach this saved arrangement to another occurrence.
pub fn validate_retained_alignment(
    set: &Set,
    saved: &SavedProgressionArrangement,
) -> Result<(), String> {
    let a = &saved.alignment;
    if saved.version != 1 {
        return Err("Unsupported saved arrangement version; attachment retained".into());
    }
    if saved.root_pc >= 12
        || saved.fret_start > saved.fret_end
        || saved.fret_end == 0
        || saved.fret_end > 30
    {
        return Err("Saved arrangement has an invalid root or neck window".into());
    }
    if a.name.trim().is_empty()
        || a.name.len() > 1024
        || a.extent == 0
        || a.extent > 1_000_000
        || a.role_spans.len() != saved.roles.len()
        || saved.roles.is_empty()
        || saved.roles.len() > 512
        || set.cards.len() > 512
        || a.cards.len() > 512
        || a.rests.len() > 512
    {
        return Err("Arrangement requires a named, bounded template with one span per role".into());
    }
    woodshedding::rehearsal::arrangement::bars::validate_groups(a)?;
    let valid_span = |s: Span| {
        s.length > 0
            && s.start
                .checked_add(s.length)
                .is_some_and(|end| end <= a.extent)
    };
    let valid_role = |role: Option<usize>| role.is_none_or(|i| i < saved.roles.len());
    let valid_placement =
        |p: &woodshedding::rehearsal::arrangement::Placement| p.lane == 0 && valid_span(p.span);
    if a.role_spans.iter().any(|s| !valid_span(*s)) {
        return Err("Expectation span lies outside the arrangement".into());
    }
    set.validate_card_ids()?;
    let mut bound = HashSet::new();
    for b in &a.cards {
        if !b.card.is_assigned()
            || !bound.insert(b.card)
            || !valid_role(b.role)
            || b.placement.as_ref().is_some_and(|p| !valid_placement(p))
        {
            return Err("Card alignment is duplicated or outside the template".into());
        }
    }
    let mut rests = HashSet::new();
    if a.rests.iter().any(|r| {
        r.key.trim().is_empty()
            || r.key.len() > 1024
            || !rests.insert(&r.key)
            || !valid_role(r.role)
            || !valid_placement(&r.placement)
    }) {
        return Err("Rest needs a unique identity and valid placement".into());
    }
    Ok(())
}
