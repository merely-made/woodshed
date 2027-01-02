//! The stored Set (including its arrangement) is the unit of review.
//! Read recordings by digest from the same library, never from an editor.
mod audio;
mod takes;

use super::attached;
use crate::practice_clip::{http_url, parse_score, validate_listening};
use domain_store::{
    RecordMere,
    imports::{Confirmed, Item, Pair, Plan, Service},
};
use music_imports::{Product, Records, choices, digest, label};
use music_records::practice::copies::{self, Entry};
use woodshed_core::{
    saved_arrangements::saved_arrangement_stage,
    storage::{
        PersistedSession, decode_session,
        records::{self, Slot},
    },
    working_sets::WorkingSets,
};
use woodshedding::rehearsal::Set;

const SOURCE: &str = "score-source";
const NOTE: &str = "listening-note";
const WAV_NOTE: &str = "recording-note";
const WAV_PAGE: &str = "recording-web-page";

struct Practice {
    device: Option<(std::path::PathBuf, domain_store::Resident)>,
}

struct CopySet {
    entry: Entry,
    audio: Option<Vec<u8>>,
    takes: Vec<takes::Selected>,
}

pub(crate) fn serve() -> Result<Service, String> {
    let root = super::configured_root()?;
    let device =
        super::follows_the_persona(&root).then(|| (root, domain_store::Resident::configured()));
    music_imports::serve(attached::music(), Practice { device })
}

fn item(entry: &Entry, original: &Records) -> Result<Item, String> {
    let name = label(&entry.name, "Untitled Set");
    let title = match &entry.set.progression_arrangement {
        Some(saved) => format!("{name} · {}", label(&saved.alignment.name, "Arrangement")),
        None => name,
    };
    let kind = if entry.working.is_some() {
        "Working Set"
    } else {
        "Saved Set"
    };
    let mut title = format!("{title} · {kind}");
    if let Some(wav) = &entry.set.wav_phrase {
        let media = format!("{}/{}", music_records::practice::MEDIA, wav.wav_blake3);
        let source = &wav.source;
        title.push_str(&format!(
            " · {} ({}–{} ms)",
            label(&source.title, "Recording"),
            source.start_ms,
            source.end_ms
        ));
        if !original.0.contains_key(&media) {
            title.push_str(" · Device recording: review a portable passage");
        }
    }
    for needed in takes::device_only(entry, original)? {
        title.push_str(" · ");
        title.push_str(&needed);
    }
    Ok(Item {
        key: entry.key.clone(),
        title,
    })
}

fn validate(set: &Set) -> Result<(), String> {
    set.validate_card_ids()?;
    for transition in &set.transitions {
        for id in [transition.pair.from, transition.pair.to] {
            if !set.cards.iter().any(|card| card.id == id) {
                return Err("A transition names a missing Card. Repair the Set first.".into());
            }
        }
    }
    if set.progression_arrangement.is_some() {
        saved_arrangement_stage(set)?;
    }
    if let Some(music) = &set.music {
        music.score()?;
    }
    if let Some(phrase) = &set.listening_phrase {
        validate_listening(phrase)?;
    }
    Ok(())
}

/// Offer provenance separately from the required music and reviewed audio.
fn details(
    set: &mut Set,
    options: &[String],
    required: &mut Vec<String>,
) -> Result<Vec<Item>, String> {
    let mut optional = Vec::new();
    if let Some(phrase) = &mut set.wav_phrase {
        let info = &mut phrase.source;
        if !info.note.is_empty() {
            optional.push(Item {
                key: WAV_NOTE.into(),
                title: "Note on the marked recording".into(),
            });
        }
        if !options.iter().any(|key| key == WAV_NOTE) {
            info.note.clear();
        }
        let url = &mut info.source_page_url;
        if http_url(url).is_ok() {
            optional.push(Item {
                key: WAV_PAGE.into(),
                title: format!("Original web address: {}", label(url, "web page")),
            });
        }
        // Device paths, including file: URLs, are never options.
        if !options.iter().any(|key| key == WAV_PAGE) {
            url.clear();
        }
    }
    if set.music.is_some() {
        required.push("Editable MusicXML score.".into());
    }
    if let Some(source) = &set.music_source {
        optional.push(Item {
            key: SOURCE.into(),
            title: "Original score selection, source page and listening URL".into(),
        });
        if options.iter().any(|option| option == SOURCE) {
            parse_score(source)?;
        } else {
            set.music_source = None;
        }
    }
    if let Some(phrase) = &mut set.listening_phrase {
        required.push(format!(
            "Listening URL, source page and range {}–{} ms.",
            phrase.start_ms, phrase.end_ms
        ));
        if !phrase.note.is_empty() {
            optional.push(Item {
                key: NOTE.into(),
                title: "Note on the listening phrase".into(),
            });
            if !options.iter().any(|option| option == NOTE) {
                phrase.note.clear();
            }
        }
    }
    Ok(optional)
}

impl Product for Practice {
    type Copy = CopySet;

    fn catalog(&self, original: &Records) -> Result<Vec<Item>, String> {
        copies::entries(original)?
            .iter()
            .map(|entry| item(entry, original))
            .collect()
    }

    fn prepare<M: RecordMere>(
        &self,
        source: &M,
        original: &Records,
        key: &str,
        options: &[String],
        pair: Pair,
    ) -> Result<(Plan, CopySet), String> {
        let mut entry = copies::entries(original)?
            .into_iter()
            .find(|entry| entry.key == key)
            .ok_or("That Set is no longer saved.")?;
        let held = digest(&(&entry.name, &entry.set))?;
        let item = item(&entry, original)?;
        let set = &mut entry.set;
        validate(set)?;
        let kind = if entry.working.is_some() {
            "An inactive working Set. The current Set stays active."
        } else {
            "A new saved Set. The original working session stays behind."
        };
        let mut required = vec![
            kind.into(),
            format!(
                "Set: {} Cards and {} transitions, including saved passage alternatives.",
                set.cards.len(),
                set.transitions.len()
            ),
        ];
        if let Some(saved) = &set.progression_arrangement {
            required.push(format!(
                "Editable arrangement: {} roles, {} Card bindings and {} rests; {}.",
                saved.roles.len(),
                saved.alignment.cards.len(),
                saved.alignment.rests.len(),
                label(&saved.tuning, "saved tuning")
            ));
        }
        let audio = if let Some(phrase) = &mut set.wav_phrase {
            let region = audio::excerpt(self, pair.source, source, original, phrase)
                .map_err(|reason| format!("Cannot copy {}. {reason}", item.title))?;
            required.push(format!(
                "Marked recording: {}–{} ms, {} bytes. Only this passage travels.",
                phrase.source.start_ms,
                phrase.source.end_ms,
                region.len()
            ));
            Some(region)
        } else {
            None
        };
        let mut optional = details(set, options, &mut required)?;
        let takes = takes::offer(self, source, original, &entry, pair, options, &mut optional)?;
        if !takes.is_empty() {
            required.push(format!(
                "{} selected take(s) will be inactive on the copied Cards. Export to Hocket includes them. Purge unused takes removes them.",
                takes.len()
            ));
        }
        let selected = choices(&optional, options)?;
        let plan = Plan {
            version: digest(&(
                "woodshed:set:1",
                key,
                held,
                &entry.set,
                &selected,
                takes::evidence(&takes),
            ))?,
            destination: String::new(),
            item,
            required,
            optional,
            selected,
            source_node: Some(copies::node(key)),
        };
        Ok((
            plan,
            CopySet {
                entry,
                audio,
                takes,
            },
        ))
    }

    fn extends(&self, key: &str, before: &Records, after: &Records) -> Result<bool, String> {
        takes::extends(key, before, after)
    }

    fn append<M: RecordMere + Clone + 'static>(
        &self,
        copy: CopySet,
        destination: &M,
        target: &mut Records,
        guard: &dyn Fn() -> Result<(), String>,
    ) -> Result<Confirmed, String> {
        if records::load(target, Slot::Session, None)?.is_none() {
            let checkpoint = PersistedSession {
                working_sets: WorkingSets::default(),
                ..Default::default()
            }
            .into_local_checkpoint()?;
            *target = records::save(target, Slot::Session, &checkpoint)?.records;
        }
        let CopySet {
            entry,
            audio,
            takes,
        } = copy;
        if let (Some(phrase), Some(bytes)) = (&entry.set.wav_phrase, audio) {
            audio::keep(destination, target, phrase, &bytes, guard)?;
        }
        let key = copies::append(target, entry)?;
        let copied = copies::entries(target)?
            .into_iter()
            .find(|entry| entry.key == key)
            .ok_or("The copied Set could not be read.")?;
        validate(&copied.set)?;
        takes::attach(destination, target, &copied, &takes, guard)?;
        let text = records::load(target, Slot::Session, None)?.ok_or("Missing practice.")?;
        decode_session(&text)
            .map_err(|error| error.to_string())?
            .session
            .validate_music_candidate(&[])?;
        Ok(Confirmed {
            node: Some(copies::node(&key)),
            key,
        })
    }
}

#[cfg(test)]
pub(super) mod tests;
