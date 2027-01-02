//! Read one selected take and verify its source clock and media identity.
//! Do not bring the source recorder, its siblings or its history along.
use super::*;
use crate::capture_persistence::clock_frames;
use crate::hosted_recorder::HostedRecorder;
use crate::storage::practice::PracticeBackend;
use domain_store::OtherDevices;
use hocket_model::MediaRef;
use hocket_project::{
    media::MediaBuffer,
    project_store::{decode_media_buffer, encode_media_buffer},
};
use music_records::recording::{self, LINKS, media_name};
use woodshed_core::{
    loop_capture::{LoopCaptureManifest, TakeLink, TakeLinks, TakeTiming},
    loop_plan::LoopSegmentId,
};

pub(super) struct Selected {
    card: usize,
    timing: TakeTiming,
    reference: MediaRef,
    bytes: std::sync::Arc<[u8]>,
}

impl Selected {
    fn check(&self) -> Result<MediaBuffer, String> {
        let buffer =
            decode_media_buffer(self.reference, &self.bytes).map_err(|error| error.to_string())?;
        let timing = &self.timing;
        timing.validate()?;
        let frames = clock_frames(
            timing.clock.is_none() && timing.seconds.is_none(),
            timing.bpm,
            timing.beats,
            timing.bars,
            timing.seconds,
            buffer.sample_rate,
        )?;
        if frames == 0
            || frames != buffer.samples.len() as u64
            || !buffer.samples.iter().all(|s| s.is_finite())
        {
            return Err("A selected take is damaged or does not match its clock.".into());
        }
        Ok(buffer)
    }
}

fn links(records: &Records) -> Result<TakeLinks, String> {
    if records.0.contains_key(LINKS) {
        records.get(LINKS)
    } else {
        Ok(TakeLinks::default())
    }
}

const CAPTURES: &str = "practice/loop_captures";

/// Only the owner receiving the admitted source builds these labels.
/// The sync refusal and shared graph need no recording names or paths.
pub(super) fn device_only(entry: &Entry, original: &Records) -> Result<Vec<String>, String> {
    let Some(set) = entry.working else {
        return Ok(Vec::new());
    };
    let held = links(original)?;
    let mut result = vec![];
    let unbound = held.links.iter().filter(|l| l.id.set == set);
    if unbound.clone().next().is_some() {
        let bundle = recording::recording(original, held.session)?;
        for (index, card) in entry.set.cards.iter().enumerate() {
            for (n, link) in unbound.clone().filter(|l| l.id.card == card.id).enumerate() {
                let available = bundle
                    .as_ref()
                    .and_then(|b| b.session.phrases.get(&link.phrase))
                    .is_some_and(|p| {
                        original
                            .0
                            .contains_key(&format!("recording-media/{}", media_name(p.media)))
                    });
                if !available {
                    result.push(format!(
                        "Card {} take {} needs a portable copy",
                        index + 1,
                        n + 1
                    ));
                }
            }
        }
    }
    if original.0.contains_key(CAPTURES) {
        let legacy: LoopCaptureManifest = original.get(CAPTURES)?;
        for take in legacy.takes.iter().filter(|t| t.id.set == set) {
            if let Some(index) = entry
                .set
                .cards
                .iter()
                .position(|card| card.id == take.id.card)
            {
                result.push(format!(
                    "Card {} · device take: review a portable copy",
                    index + 1
                ));
            }
        }
    }
    Ok(result)
}

fn linked(
    owner: &Practice,
    pair: Pair,
    source: &impl RecordMere,
    original: &Records,
    held: &TakeLinks,
    link: &TakeLink,
    card: usize,
) -> Result<Selected, String> {
    let bundle =
        recording::recording(original, held.session)?.ok_or("The linked recorder is missing.")?;
    let session = &bundle.session;
    let track = session.track(link.track).ok_or("The take has no track.")?;
    if !track
        .layers
        .iter()
        .any(|layer| layer.phrase_id == link.phrase)
    {
        return Err("The linked take is no longer on the recorded track.".into());
    }
    let sound = session
        .phrases
        .get(&link.phrase)
        .ok_or("The take is missing.")?;
    let name = media_name(sound.media);
    let bytes = if let Some((_, reference)) = recording::media(original).find(|(id, _)| *id == name)
    {
        source.body(reference.clone())?
    } else {
        use muniment::Backend;
        let store = audio::device(owner, pair.source)?;
        let key = format!(
            "{}media/{name}.wv",
            crate::hosted_recorder::session_prefix(held.session)
        );
        pollster::block_on(store.backend().get(&key))
            .map_err(|err| err.to_string())?
            .ok_or("The original recording is not on this device.")?
    };
    Ok(Selected {
        card,
        bytes: bytes.into(),
        reference: sound.media,
        timing: link.timing.clone(),
    })
}

pub(super) fn offer(
    owner: &Practice,
    source: &impl RecordMere,
    original: &Records,
    entry: &Entry,
    pair: Pair,
    choices: &[String],
    optional: &mut Vec<Item>,
) -> Result<Vec<Selected>, String> {
    if entry.working.is_none() {
        return Ok(Vec::new());
    }
    let held = links(original)?;
    let mut selected = Vec::new();
    let mut bodies = std::collections::BTreeMap::new();
    let mut total = 0;
    let mut choose = |card: usize,
                      key: String,
                      title: String,
                      sound: &dyn Fn() -> Result<Selected, String>|
     -> Result<(), String> {
        let label = label(&entry.set.cards[card].label, "Untitled");
        optional.push(Item {
            key: key.clone(),
            title: format!("Card {} · {label} · {title}", card + 1),
        });
        if choices.contains(&key) {
            let describe = |reason: String| format!("Card {} · {title}: {reason}", card + 1);
            let mut take = sound().map_err(describe)?;
            let buffer = take.check().map_err(describe)?;
            if let Some(bytes) = bodies.get(&take.reference) {
                take.bytes = std::sync::Arc::clone(bytes);
            } else {
                bodies.insert(take.reference, take.bytes.clone());
                total += buffer.samples.len();
                if total > woodshed_core::loop_capture::MAX_CAPTURE_FRAMES {
                    return Err("The selected takes exceed the recorder's frame budget.".into());
                }
            }
            selected.push(take);
        }
        Ok(())
    };

    for (index, card) in entry.set.cards.iter().enumerate() {
        let belongs = |id: LoopSegmentId| Some(id.set) == entry.working && id.card == card.id;
        for (n, link) in held
            .links
            .iter()
            .filter(|link| belongs(link.id))
            .enumerate()
        {
            let state = if held.active_phrase(link.id) == Some(link.phrase) {
                " (current)"
            } else {
                ""
            };
            choose(
                index,
                digest(&("linked-take", link))?,
                format!("Take {}{state}", n + 1),
                &|| linked(owner, pair, source, original, &held, link, index),
            )?;
        }
    }

    if original.0.contains_key(CAPTURES) {
        let legacy: LoopCaptureManifest = original.get(CAPTURES)?;
        for reference in legacy
            .takes
            .iter()
            .filter(|t| Some(t.id.set) == entry.working)
        {
            let Some(index) = entry
                .set
                .cards
                .iter()
                .position(|card| card.id == reference.id.card)
            else {
                continue;
            };
            choose(
                index,
                digest(&("capture", reference))?,
                "Earlier device recording".into(),
                &|| {
                    let namespace = legacy
                        .namespace
                        .as_deref()
                        .ok_or("This recording has no audio library.")?;
                    let samples = audio::device(owner, pair.source)?
                        .try_read_capture(namespace, reference)?;
                    let timing = TakeTiming::of_ref(reference);
                    let (reference, bytes) = encode_media_buffer(&samples, reference.sample_rate)
                        .map_err(|e| e.to_string())?;
                    Ok(Selected {
                        card: index,
                        timing,
                        reference,
                        bytes: bytes.into(),
                    })
                },
            )?;
        }
    }
    Ok(selected)
}

pub(super) fn evidence(selected: &[Selected]) -> Vec<MediaRef> {
    selected.iter().map(|take| take.reference).collect()
}

/// Open a separate read of the target recorder. Loading the destination
/// editor would also switch its live workspace and change its play state.
fn recorder(
    destination: &(impl RecordMere + Clone + 'static),
    records: &Records,
) -> Result<HostedRecorder, String> {
    let held = links(records)?;
    if held.is_empty() {
        return Ok(HostedRecorder::default());
    }
    let backend = PracticeBackend::open(muniment::MemoryBackend::new(), destination.clone())?;
    let incoming = backend.practice();
    if incoming.waiting()? {
        incoming.admit(&mut || Ok(()))?;
    }
    let recorder = HostedRecorder::open(&backend, held)?;
    if !recorder.unavailable_media().is_empty() {
        return Err("The destination needs its existing takes before adding these.".into());
    }
    Ok(recorder)
}

/// Supply a verified body once. A shared digest may belong to several
/// different phrases without sharing any of their editable identities.
fn keep(
    destination: &impl RecordMere,
    target: &mut Records,
    take: &Selected,
    guard: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let name = media_name(take.reference);
    let prior = recording::media(target)
        .find(|(id, _)| *id == name)
        .map(|(_, body)| body.clone());
    let stored = if let Some(existing) = prior {
        existing
    } else {
        guard()?;
        let written = destination.store(take.bytes.to_vec())?;
        recording::put_media(target, &name, written.clone());
        written
    };
    decode_media_buffer(take.reference, &destination.body(stored)?)
        .map_err(|err| format!("Unable to verify the copied take: {err}"))?;
    Ok(())
}

pub(super) fn extends(key: &str, before: &Records, after: &Records) -> Result<bool, String> {
    let old = links(before)?;
    if key == LINKS {
        let mut added = links(after)?;
        added.links.truncate(old.links.len());
        return Ok(added == old);
    }
    if key != format!("recording/{}", old.session) {
        return Ok(false);
    }
    let Some(original) = recording::recording(before, old.session)? else {
        return Ok(false);
    };
    let Some(mut extended) = recording::recording(after, old.session)? else {
        return Ok(false);
    };
    extended
        .session
        .tracks
        .truncate(original.session.tracks.len());
    extended
        .session
        .phrases
        .retain(|id, _| original.session.phrases.contains_key(id));
    // The prior undo head must remain an ancestor, not merely an
    // available branch on a different active history.
    let mut cursor = extended.history.head;
    while cursor != original.history.head {
        if original.history.nodes.contains_key(&cursor) {
            return Ok(false);
        }
        let Some(parent) = extended
            .history
            .nodes
            .get(&cursor)
            .and_then(|node| node.parent)
        else {
            return Ok(false);
        };
        cursor = parent;
    }
    extended
        .history
        .nodes
        .retain(|id, _| original.history.nodes.contains_key(id));
    extended.history.head = original.history.head;
    Ok(extended == original)
}

/// Attach only to newly minted Cards. Resolve by the previously reviewed
/// position in the exact copied Set, never by matching labels or bytes.
pub(super) fn attach(
    destination: &(impl RecordMere + Clone + 'static),
    target: &mut Records,
    entry: &Entry,
    chosen: &[Selected],
    guard: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    if chosen.is_empty() {
        return Ok(());
    }
    let set = entry.working.ok_or("This copy has no working Cards.")?;
    let mut next = recorder(destination, target)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_millis()
        .try_into()
        .map_err(|_| "Invalid recorder time.")?;
    for take in chosen {
        let card = entry
            .set
            .cards
            .get(take.card)
            .ok_or("The copied Card is missing.")?;
        let id = LoopSegmentId { set, card: card.id };
        let audio = take.check()?;
        next.accept_take(
            id,
            &card.label,
            &audio.samples,
            audio.sample_rate,
            take.timing.clone(),
            now,
        )?;
        next.clear(id, now);
    }
    next.links().validate()?;
    for take in chosen {
        keep(destination, target, take, guard)?;
    }
    recording::put_recording(target, next.bundle())?;
    target.0.insert(
        LINKS.into(),
        serde_json::to_value(next.links()).map_err(|error| error.to_string())?,
    );
    music_records::practice::validate(target)
}
