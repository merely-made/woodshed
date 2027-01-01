//! Private admission, validation and undo for the working Set's Card alignment.
//! The host only passes the intervals in an Offer to the portable component.
use super::*;
use mere_source_edit::authoring::{Outcome, Owner, Rejection, Request};
use std::{
    ops::Range,
    sync::atomic::{AtomicU64, Ordering},
};

const SCHEMA: &str = "mere.authoring.arrangement/1";
const DOMAIN: &str = "woodshed.arrangement";
static NEXT: AtomicU64 = AtomicU64::new(1);

/// Host-only correlation. Slots and ticks in operations are always relative.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    serial: u64,
    ticks: u64,
}
impl Target {
    pub fn ticks(&self) -> u64 {
        self.ticks
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval {
    pub start: u64,
    pub end: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacementEdit {
    pub slot: u32,
    pub interval: Interval,
}

pub type Offer = Request<Target, u64, Vec<Interval>>;
pub type Proposal = Request<Target, u64, Vec<PlacementEdit>>;

#[derive(Debug, PartialEq, Eq)]
pub struct Applied {
    pub request_id: String,
    pub changed: usize,
}

struct Grant {
    observation: ArrangementObservation,
    selected_bars: Vec<usize>,
    revision: u64,
    target: Target,
    author: String,
    origin: u32,
    slots: Vec<String>,
}

#[derive(Default)]
pub struct Timing {
    #[cfg(not(target_arch = "wasm32"))]
    live: Option<live::Prompt>,
    picker: bool,
    grant: Option<Grant>,
    review: Option<Proposal>,
}

impl Timing {
    pub fn chooser_requested(&self) -> bool {
        self.picker
    }

    pub fn revoke(&mut self) {
        *self = Self::default();
    }

    /// A worker from an earlier invocation must not replace a new comparison.
    pub fn awaiting(&self, target: &Target) -> bool {
        self.review.is_none() && self.grant.as_ref().is_some_and(|g| g.target == *target)
    }

    pub fn reviewing(&self) -> bool {
        self.review.is_some()
    }
}

fn request_id(serial: u64) -> String {
    format!("woodshed.timing:{serial}")
}

impl UiState {
    fn editable_timing(&self) -> Result<&Draft, String> {
        let state = &self.arrangement_editor;
        let draft = state
            .drafts
            .get(&self.working_sets.active_id)
            .ok_or("Open a Card alignment")?;
        if self.workspace.active_panel() != Some(WorkspacePanel::Arrangement)
            || self.section != woodshed_core::storage::AppSection::Stage
            || !self.music_editor.legacy
            || self.set.music.is_some()
            || self.music_draft().is_some()
            || self.set.wav_phrase.is_some()
            || self.set.listening_phrase.is_some()
            || self.persona.is_some()
            || self.persona_switch_requested
            || self.pending_persona_switch.is_some()
            || self.practice_close_pending
            || self.appearance.workshop_open
            || state.close_pending
            || state.preview_active()
            || draft.grouping_preview.is_some()
            || draft
                .fields
                .values()
                .any(|field| field.composition().is_some())
        {
            return Err("Finish other edits or previews and return to the Card alignment.".into());
        }
        if draft.base != self.set.progression_arrangement {
            return Err("Saved arrangement changed. Reload before using a tool.".into());
        }
        Ok(draft)
    }

    fn current_timing_grant(&self, grant: &Grant, live: &ArrangementObservation) -> bool {
        self.editable_timing()
            .is_ok_and(|draft| grant.selected_bars == draft.selected_bars)
            && grant.revision == self.arrangement_editor.surfaces.borrow().revision
            && &grant.observation == live
    }

    pub(super) fn expire_timing_grant(&mut self, live: &ArrangementObservation) {
        if self
            .arrangement_editor
            .timing
            .grant
            .as_ref()
            .is_some_and(|g| !self.current_timing_grant(g, live))
        {
            self.arrangement_editor.timing.revoke();
            self.arrangement_editor.notice =
                Some("Timing review expired. Run the tool again.".into());
        }
    }

    /// The caller has admitted these specific occurrences and this tick
    /// window. Capture both the text of the draft and the saved working Set.
    ///
    /// # Errors
    /// Reject hidden editors, provisional drafts, invalid windows or unplaced occurrences.
    pub fn offer_timing(
        &mut self,
        author: String,
        slots: Vec<String>,
        window: Range<u32>,
    ) -> Result<Offer, String> {
        self.arrangement_editor.timing.revoke();
        let draft = self.editable_timing()?;
        if author.trim().is_empty()
            || slots.is_empty()
            || slots.len() > draft.placed.len() + draft.rests.len()
            || window.is_empty()
            || window.end > draft.number("extent")?
        {
            return Err("Choose placed occurrences within a nonempty tick window.".into());
        }
        let candidate = draft.candidate(&self.set)?;
        saved_arrangement_scene(&candidate, "timing-grant")?;
        let mut seen = BTreeSet::new();
        let mut operations = Vec::new();
        for key in &slots {
            if !seen.insert(key) {
                return Err("Repeated occurrence in timing grant".into());
            }
            operations.push(relative_interval(draft, key, &window)?);
        }
        let serial = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| "Timing call IDs exhausted")?;
        let target = Target {
            serial,
            ticks: u64::from(window.end - window.start),
        };
        let revision = self.arrangement_editor.surfaces.borrow().revision;
        self.arrangement_editor.timing.grant = Some(Grant {
            observation: self.arrangement_observation(),
            selected_bars: draft.selected_bars.clone(),
            revision,
            target: target.clone(),
            author: author.clone(),
            origin: window.start,
            slots,
        });
        Ok(Offer {
            request_id: request_id(serial),
            author,
            owner: DOMAIN.into(),
            target,
            expected: revision,
            schema: SCHEMA.into(),
            operations,
        })
    }

    /// Native button: only the selected occurrence is disclosed. Selected
    /// bars narrow the permitted destination and change the local time origin.
    ///
    /// # Errors
    /// Refuse a missing selection or nonconsecutive bar window.
    pub fn offer_selected_timing(&mut self, author: String) -> Result<Offer, String> {
        self.arrangement_editor.timing.revoke();
        let key = self
            .arrangement_editor
            .surfaces
            .borrow()
            .primary
            .as_ref()
            .and_then(|s| s.selected())
            .map(str::to_owned)
            .ok_or("Select a Card or rest first.")?;
        let window = window(self.editable_timing()?)?;
        self.offer_timing(author, vec![key], window)
    }

    fn lower_timing(&self, r: &Proposal) -> Result<Vec<(String, Span)>, Rejection<String>> {
        let grant = self
            .arrangement_editor
            .timing
            .grant
            .as_ref()
            .ok_or(Rejection::Stale)?;
        if r.target != grant.target
            || r.expected != grant.revision
            || !self.current_timing_grant(grant, &self.arrangement_observation())
        {
            return Err(Rejection::Stale);
        }
        let refused = |why: &str| Rejection::Refused(why.to_owned());
        if r.owner != DOMAIN
            || r.schema != SCHEMA
            || r.author != grant.author
            || r.request_id != request_id(grant.target.serial)
            || r.operations.len() > grant.slots.len()
        {
            return Err(refused(
                "Wrong timing request, component or operation count.",
            ));
        }
        let draft = self.editable_timing().map_err(Rejection::Refused)?;
        let mut next = draft.candidate(&self.set).map_err(Rejection::Refused)?;
        let alignment = &mut next
            .progression_arrangement
            .as_mut()
            .ok_or(Rejection::Stale)?
            .alignment;
        let mut edits = Vec::new();
        let mut seen = BTreeSet::new();
        for op in &r.operations {
            let key = grant
                .slots
                .get(op.slot as usize)
                .ok_or_else(|| refused("Unknown occurrence."))?;
            let Interval { start, end } = op.interval;
            if !seen.insert(op.slot) || start >= end || end > grant.target.ticks {
                return Err(refused("Duplicate or out-of-grant timing edit."));
            }
            let span = Span {
                start: u32::try_from(u64::from(grant.origin) + start)
                    .map_err(|_| refused("Tick overflow"))?,
                length: u32::try_from(end - start).map_err(|_| refused("Tick overflow"))?,
            };
            let placement = alignment
                .cards
                .iter_mut()
                .find(|c| key == &format!("card-{}", c.card.0))
                .and_then(|c| c.placement.as_mut())
                .or_else(|| {
                    alignment
                        .rests
                        .iter_mut()
                        .find(|rest| key == &format!("rest-{}", rest.key))
                        .map(|rest| &mut rest.placement)
                })
                .ok_or(Rejection::Stale)?;
            if placement.span != span {
                placement.span = span;
                edits.push((key.clone(), span));
            }
        }
        if edits.is_empty() {
            return Err(refused("Tool proposed no timing changes."));
        }
        // Admit the complete candidate once. Overlap and musical validity
        // are owner rules, not assumptions about what a tool might do.
        saved_arrangement_scene(&next, "timing-candidate").map_err(Rejection::Refused)?;
        Ok(edits)
    }

    /// Keep a checked proposal private until Apply or Cancel.
    ///
    /// # Errors
    /// Refuse a duplicate reply or invalid timing proposal.
    pub fn review_timing(&mut self, proposal: Proposal) -> Result<(), Rejection<String>> {
        if !self.arrangement_editor.timing.awaiting(&proposal.target) {
            return Err(Rejection::Stale);
        }
        if let Err(why) = self.lower_timing(&proposal) {
            self.arrangement_editor.timing.revoke();
            return Err(why);
        }
        self.arrangement_editor.timing.review = Some(proposal);
        Ok(())
    }

    // Preflight must refuse anything we already know we cannot submit,
    // before a compound command has touched another owner.
    fn checked_review(&self, r: &Proposal) -> Result<Vec<(String, Span)>, Rejection<String>> {
        match &self.arrangement_editor.timing.review {
            Some(review) if review == r => self.lower_timing(r),
            Some(review) if review.target == r.target => {
                Err(Rejection::Refused("The reviewed timing changed.".into()))
            },
            _ => Err(Rejection::Stale),
        }
    }

    pub fn apply_reviewed_timing(&mut self) -> Outcome<Applied, String> {
        let Some(review) = self.arrangement_editor.timing.review.clone() else {
            return Outcome::Stale;
        };
        self.submit(&review)
    }
}

impl Owner<Proposal> for UiState {
    type Receipt = Applied;
    type Failure = String;

    fn check(&self, r: &Proposal) -> Result<(), Rejection<String>> {
        self.checked_review(r).map(|_| ())
    }

    fn submit(&mut self, r: &Proposal) -> Outcome<Applied, String> {
        let check = self.checked_review(r);
        if self
            .arrangement_editor
            .timing
            .grant
            .as_ref()
            .is_some_and(|g| g.target == r.target)
        {
            self.arrangement_editor.timing.revoke();
        }
        let edits = match check {
            Ok(edits) => edits,
            Err(why) => return why.into(),
        };
        let owner = self.working_sets.active_id;
        self.capture_arrangement_history(owner);
        let Some(draft) = self.arrangement_editor.drafts.get_mut(&owner) else {
            return Outcome::Stale;
        };
        for (key, span) in &edits {
            draft.span_fields(key, *span);
        }
        draft.observe_edit();
        draft.history.break_run();
        self.sync_arrangement_scene();
        Outcome::Applied(Applied {
            request_id: r.request_id.clone(),
            changed: edits.len(),
        })
    }
}

fn relative_interval(draft: &Draft, key: &str, window: &Range<u32>) -> Result<Interval, String> {
    let span = draft
        .occurrence_span(key)
        .ok_or("Select a placed Card or rest.")?;
    let end = span.start.checked_add(span.length).ok_or("Tick overflow")?;
    if span.start < window.start || end > window.end || span.length == 0 {
        return Err("The granted window must contain each complete placement.".into());
    }
    Ok(Interval {
        start: u64::from(span.start - window.start),
        end: u64::from(end - window.start),
    })
}

fn window(draft: &Draft) -> Result<Range<u32>, String> {
    let Some(&first) = draft.selected_bars.first() else {
        return Ok(0..draft.number("extent")?);
    };
    if draft
        .selected_bars
        .windows(2)
        .any(|p| p[0].checked_add(1) != Some(p[1]))
    {
        return Err("Select consecutive bars to limit the timing window.".into());
    }
    let bars = woodshedding::rehearsal::arrangement::bars::bars(&draft.alignment()?)?;
    let start = bars.get(first).ok_or("Missing first bar")?.start;
    let last = bars
        .get(*draft.selected_bars.last().ok_or("Missing bar")?)
        .ok_or("Missing last bar")?;
    Ok(start
        ..last
            .start
            .checked_add(last.length)
            .ok_or("Bar time overflow")?)
}

#[cfg(not(target_arch = "wasm32"))]
mod controls;
#[cfg(not(target_arch = "wasm32"))]
mod live;
#[cfg(not(target_arch = "wasm32"))]
pub(super) use controls::controls;
#[cfg(test)]
mod tests;
