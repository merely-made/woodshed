//! Copy the saved representation of one recording. Do not instantiate the
//! listening shell: that would also open device state and start workers.
use super::domain;
use domain_store::{
    RecordMere,
    imports::{Confirmed, Item, Pair, Plan, Service},
};
use listening_records::{Device, append_copy, item_node, join, validate};
use music_imports::{Product, Records, choices, digest, label};
use redshank_model::{
    Annotation, AnnotationId, DerivedPosition, ItemId, LibraryItem, MediaSource, NoteBody,
    NotePrivacy, RedshankModel, RepresentationReceipt, SavedTranscript,
};
use uuid::Uuid;

const TRANSCRIPT: &str = "transcript";

mod audio;
pub(crate) use audio::reader;
#[derive(Default)]
struct Listening {
    root: std::path::PathBuf,
}
struct Recording {
    audio: Option<Vec<u8>>,
    voices: std::collections::BTreeMap<String, Vec<u8>>,
    item: LibraryItem,
    transcript: Option<SavedTranscript>,
    notes: Vec<(Annotation, Option<DerivedPosition>)>,
}

pub(crate) fn serve() -> Result<Service, String> {
    music_imports::serve(
        domain(),
        Listening {
            root: crate::data_directory(),
        },
    )
}

fn item(recording: &LibraryItem) -> Item {
    Item {
        key: item_node(recording.id()),
        title: label(recording.title(), "Untitled recording"),
    }
}

fn web(address: &str) -> Result<(), String> {
    if address.chars().any(char::is_control)
        || !url::Url::parse(address).is_ok_and(|address| {
            matches!(address.scheme(), "https" | "http")
                && address.has_host()
                && address.username().is_empty()
                && address.password().is_none()
        })
    {
        return Err("The recording has an unsupported or private address.".into());
    }
    Ok(())
}

fn receipt(receipt: &RepresentationReceipt) -> Result<(), String> {
    for address in receipt.requested_url.iter().chain(&receipt.final_url) {
        web(address)?;
    }
    Ok(())
}

fn recording_details(item: &LibraryItem) -> Result<Vec<String>, String> {
    let MediaSource::Enclosure { url } = item.source() else {
        return Err("A local recording requires a portable, verified source.".into());
    };
    web(url)?;
    let mut required = vec![format!("Recording URL: {url} (no download)")];
    match item {
        LibraryItem::FeedEpisode {
            feed_url, facts, ..
        } => {
            web(feed_url)?;
            for address in facts
                .artwork
                .iter()
                .chain(facts.chapters.iter().map(|chapter| &chapter.url))
                .chain(facts.transcripts.iter().map(|text| &text.url))
            {
                web(address)?;
            }
            required.push(format!(
                "Episode metadata and feed URL: {feed_url} (no subscription)"
            ));
        },
        LibraryItem::DirectAudio { .. } => (),
        LibraryItem::LocalAudio { .. } => return Err("A local file is not a URL entry.".into()),
    }
    Ok(required)
}

fn checked_transcript(held: &SavedTranscript) -> Result<SavedTranscript, String> {
    web(&held.resource.url)?;
    web(&held.final_url)?;
    if held.source.len() as u64 > crate::MAX_TRANSCRIPT_BYTES
        || timed_text::parse(&held.source)?.cues.is_empty()
    {
        return Err("The saved transcript has invalid or missing cues.".into());
    }
    Ok(held.clone())
}

fn attachments(
    model: &RedshankModel,
    recording: &mut Recording,
    selected: &[String],
    widening: bool,
) -> Result<Vec<Item>, String> {
    let mut options = vec![];
    let id = recording.item.id();
    if let Some(held) = model.transcripts.get(id) {
        options.push(Item {
            key: TRANSCRIPT.into(),
            title: "Saved transcript and original URLs".into(),
        });
        if selected.iter().any(|option| option == TRANSCRIPT) {
            recording.transcript = Some(checked_transcript(held)?);
        }
    }
    for (index, note) in model
        .annotations
        .values()
        .filter(|note| &note.target.item_id == id)
        .filter(|note| !widening || note.privacy == NotePrivacy::Shareable)
        .enumerate()
    {
        let key = digest(&("note", &note.id))?;
        let offset = note.target.offset_ms;
        let number = index + 1;
        let privacy = match note.privacy {
            NotePrivacy::Private => "Private",
            NotePrivacy::Shareable => "Shareable",
        };
        let kind = if matches!(&note.body, NoteBody::Text { .. }) {
            "text"
        } else {
            "voice"
        };
        options.push(Item {
            key: key.clone(),
            title: format!(
                "{privacy} {kind} note {number} at {offset} ms with its timing evidence"
            ),
        });
        let picked = selected.contains(&key);
        let mut position = None;
        if let Some(held) = model.derived_positions.get(&note.id) {
            let option = format!("alignment/{key}");
            options.push(Item {
                key: option.clone(),
                title: format!(
                    "Recovered position for note {number} at {offset} ms (requires note)"
                ),
            });
            if selected.contains(&option) {
                if !picked {
                    return Err("Select the note before its recovered position.".into());
                }
                model
                    .validate_derived_position(&note.id, held)
                    .map_err(|error| format!("{error:?}"))?;
                receipt(&held.destination)?;
                position = Some(held.clone());
            }
        }
        if !picked {
            continue;
        }
        receipt(&note.target.representation)?;
        if note.target.end_offset_ms.is_some_and(|end| end < offset) {
            return Err("A note ends before its start.".into());
        }
        if let Some(fingerprint) = &note.target.fingerprint {
            fingerprint
                .validate()
                .map_err(|error| format!("{error:?}"))?;
        }
        recording.notes.push((note.clone(), position));
    }
    Ok(options)
}

impl Product for Listening {
    type Copy = Recording;

    fn catalog(&self, original: &Records) -> Result<Vec<Item>, String> {
        validate(original)?;
        let model = join(original, &Device::default())?;
        Ok(model.library.values().map(item).collect())
    }

    fn prepare<M: RecordMere>(
        &self,
        source: &M,
        original: &Records,
        key: &str,
        options: &[String],
        pair: Pair,
    ) -> Result<(Plan, Recording), String> {
        validate(original)?;
        let model = join(original, &Device::default())?;
        let held = model
            .library
            .values()
            .find(|held| item_node(held.id()) == key)
            .ok_or("The recording is no longer in this library.")?;
        let audio = audio::recording(&self.root, pair, source, original, held)?;
        let mut imported = held.clone();
        let mut required = if let Some(bytes) = &audio {
            let hash = blake3::hash(bytes).to_hex();
            if !matches!(
                held,
                LibraryItem::LocalAudio { .. } | LibraryItem::DirectAudio { .. }
            ) {
                return Err("This recording needs a verifiable feed URL.".into());
            }
            imported.replace_source(MediaSource::HostBlob {
                id: format!("{}{hash}", listening_records::STORED_AUDIO),
            });
            vec![format!(
                "Transfer the complete verified recording: {} bytes ({hash}). Device paths stay here.",
                bytes.len()
            )]
        } else {
            recording_details(held)?
        };
        if pair.widening
            && model
                .annotations
                .values()
                .any(|a| &a.target.item_id == held.id() && a.privacy == NotePrivacy::Private)
        {
            required.push("Private notes stay here. To copy them to more readers, change them to Shareable in Redshank first.".into());
        }
        let mut copy = Recording {
            item: imported,
            audio,
            voices: Default::default(),
            transcript: None,
            notes: vec![],
        };
        let optional = attachments(&model, &mut copy, options, pair.widening)?;
        for (note, _) in &copy.notes {
            if let NoteBody::Audio { blob_id, .. } = &note.body {
                let bytes = audio::voice(source, original, &note.body)?;
                required.push(format!(
                    "Selected voice recording: {} verified bytes.",
                    bytes.len()
                ));
                copy.voices.insert(blob_id.clone(), bytes);
            }
        }
        let selected = choices(&optional, options)?;
        let plan = Plan {
            item: item(held),
            version: digest(&(
                "redshank:item:1",
                held,
                &copy.item,
                &copy.transcript,
                &copy.notes,
                &selected,
            ))?,
            destination: String::new(),
            required,
            optional,
            selected,
            source_node: Some(item_node(held.id())),
        };
        Ok((plan, copy))
    }

    fn append<M: RecordMere>(
        &self,
        mut copy: Recording,
        destination: &M,
        target: &mut Records,
        guard: &dyn Fn() -> Result<(), String>,
    ) -> Result<Confirmed, String> {
        let fresh = ItemId(format!("import:{}", Uuid::new_v4()));
        match &mut copy.item {
            LibraryItem::FeedEpisode { id, .. }
            | LibraryItem::LocalAudio { id, .. }
            | LibraryItem::DirectAudio { id, .. } => *id = fresh.clone(),
        }
        for (note, position) in &mut copy.notes {
            note.id = AnnotationId(format!("import:{}", Uuid::new_v4()));
            note.target.item_id = fresh.clone();
            if let Some(position) = position {
                position.original_target.item_id = fresh.clone();
            }
        }
        audio::keep(&mut copy, destination, target, guard)?;
        let node = item_node(&fresh);
        Ok(Confirmed {
            key: node.clone(),
            node: Some(node),
        })
    }
}

#[cfg(test)]
mod tests;
