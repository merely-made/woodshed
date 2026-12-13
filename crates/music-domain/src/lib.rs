//! Side-effect-free admission of a complete candidate for the shared music domain.
//! References are checked against the candidate snapshot, never against a live host.
#![forbid(unsafe_code)]

pub mod arrangement;
pub mod capture;
pub mod retained_sets;
pub mod working_sets;

use std::collections::BTreeSet;
use woodshedding::{
    identity::{BarId, WorkingSetId},
    rehearsal::Set,
};

pub use hocket_model::ProjectBundle;

/// All the Woodshed owners and the records that refer to them. Bar identifiers
/// belong to the saved song; take references always belong to a working Set.
pub struct WoodshedCandidate<'a> {
    pub active: &'a Set,
    pub working: &'a working_sets::WorkingSets,
    pub retained: &'a retained_sets::RetainedSets,
    pub looper_source: Option<WorkingSetId>,
    pub song_bars: Vec<BarId>,
    pub captures: &'a capture::LoopCaptureManifest,
    pub take_links: &'a capture::TakeLinks,
    pub audio_pack: Option<&'a audio_packs::PackSelection>,
}

#[derive(Clone, Copy)]
enum Admission {
    Shared,
    LocalCheckpoint,
}

fn validate_set(set: &Set, admission: Admission) -> Result<(), String> {
    set.validate_passages()?;
    match (admission, &set.progression_arrangement) {
        (Admission::Shared, Some(saved)) => arrangement::validate_retained_alignment(set, saved),
        _ => set.validate_card_ids(),
    }
}

impl WoodshedCandidate<'_> {
    fn validate(&self, admission: Admission) -> Result<(), String> {
        let mut owners = BTreeSet::new();
        let active = (self.working.active_id, self.active);
        let inactive = self
            .working
            .inactive
            .iter()
            .map(|entry| (entry.id, &entry.set));
        for (owner, set) in std::iter::once(active).chain(inactive) {
            if !owner.is_assigned() || !owners.insert(owner) {
                return Err("Missing or duplicate working Set identity.".into());
            }
            validate_set(set, admission).map_err(|e| format!("Working Set {}: {e}", owner.0))?;
        }
        let mut retained_ids = BTreeSet::new();
        for saved in &self.retained.entries {
            if !saved.id.is_assigned() || !retained_ids.insert(saved.id) {
                return Err("Missing or duplicate saved Set identity.".into());
            }
            if saved
                .source_working_set_id
                .is_some_and(|source| !source.is_assigned())
            {
                return Err("Saved Set names an unassigned source working Set.".into());
            }
            validate_set(&saved.set, admission)
                .map_err(|e| format!("Saved Set {}: {e}", saved.id.0))?;
        }

        if let Some(source) = self.looper_source {
            if !source.is_assigned() {
                return Err("Looper source has no working Set identity.".into());
            }
            if matches!(admission, Admission::Shared) && !owners.contains(&source) {
                return Err("Looper source is a missing working Set.".into());
            }
        }
        let mut bars = BTreeSet::new();
        if self
            .song_bars
            .iter()
            .any(|id| !id.is_assigned() || !bars.insert(*id))
        {
            return Err("Missing or duplicate saved song bar identity.".into());
        }
        // Take IDs name the occurrence that recorded the PCM. A deleted owner
        // or Card stays referencable for inspection/clear and cannot retarget.
        match admission {
            Admission::Shared => self.captures.validate()?,
            Admission::LocalCheckpoint => self.captures.validate_retained()?,
        }
        // Links stay valid when their Set or Card is deleted, like legacy refs.
        self.take_links.validate()?;
        if let Some(pack) = &self.audio_pack {
            pack.validate()
                .map_err(|e| format!("Woodshed audio pack: {e}"))?;
        }
        Ok(())
    }
}

/// Validate the local ownership and capture resource bounds while retaining
/// unavailable attachments for repair or explicit clearing in Woodshed.
pub fn validate_checkpoint(woodshed: &WoodshedCandidate<'_>) -> Result<(), String> {
    woodshed.validate(Admission::LocalCheckpoint)
}

/// Validate a whole snapshot before publishing or adopting any of its records.
/// A Hocket-only snapshot does not need a fabricated Woodshed working Set.
pub fn validate_candidate(
    woodshed: Option<&WoodshedCandidate<'_>>,
    projects: &[ProjectBundle],
) -> Result<(), String> {
    if let Some(woodshed) = woodshed {
        woodshed.validate(Admission::Shared)?;
    }
    let mut project_ids = BTreeSet::new();
    for project in projects {
        if project.session.id.0.is_nil() || !project_ids.insert(project.session.id) {
            return Err("Missing or duplicate Hocket project identity.".into());
        }
        project
            .validate()
            .map_err(|e| format!("Hocket project {}: {e}", project.session.id))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
