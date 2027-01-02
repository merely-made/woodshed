//! A reviewed recording is a new project, never a merge or a replacement
//! for the recorder's open library. The trusted review keeps the receipt.
use super::*;
use domain_store::{
    Step,
    imports::{self as review, Check, Confirmed, Item, Owner, Pair, Plan},
};
use hocket_model::{History, PhraseId, TrackId};
use music_records::recording::project_node;
pub use review::Service;

const KIT: &str = "drum-kit";

/// Offer reviewed project copies independently of the open recorder.
///
/// # Errors
/// Returns the resident error if the recording worker cannot start.
pub fn serve(app: &'static str, declaration: AppDeclaration) -> Result<Service, String> {
    let endpoint = Resident::configured().endpoint;
    let provider = owner(endpoint.clone(), app, declaration.clone());
    review::serve(endpoint, app, declaration, provider)
}

/// The same recording owner can serve standalone Hocket or an embedded
/// recorder bound to its own admitted music application and endpoint.
pub fn owner(endpoint: String, app: &'static str, declaration: AppDeclaration) -> impl Owner {
    Recorder {
        endpoint,
        used: recordings(app, declaration),
    }
}

struct Recorder {
    endpoint: String,
    used: DomainUse<Recording>,
}

impl Recorder {
    fn at(&self, location: Location) -> Result<Attached, String> {
        require_media(&self.endpoint, &self.used, location)?;
        let mere = Attached::open_in(
            &self.used,
            self.endpoint.clone(),
            location.persona,
            location.home,
            None,
        )?;
        if mere.location()? != location {
            return Err("The music library changed.".into());
        }
        Ok(mere)
    }

    fn libraries(&self, pair: Pair) -> Result<Libraries<Attached>, String> {
        if pair.source == pair.destination || pair.source.persona != pair.destination.persona {
            return Err("Choose two different music libraries for this persona.".into());
        }
        Ok(Libraries {
            pair,
            source: self.at(pair.source)?,
            destination: self.at(pair.destination)?,
        })
    }
}

impl Owner for Recorder {
    fn catalog(&mut self, pair: Pair) -> Result<Vec<Item>, String> {
        self.libraries(pair)?.catalog()
    }

    fn plan(&mut self, pair: Pair, key: &str, selected: &[String]) -> Result<Plan, String> {
        self.libraries(pair)?
            .prepare(key, selected)
            .map(|review| review.plan)
    }

    fn install(&mut self, pair: Pair, plan: &Plan, check: Check) -> Result<Confirmed, String> {
        self.libraries(pair)?.install(plan, check)
    }
}

struct Libraries<M> {
    pair: Pair,
    source: M,
    destination: M,
}

struct Prepared<M> {
    plan: Plan,
    source: M,
    original: Records,
    project: Project,
    media: BTreeMap<MediaRef, Value>,
}

// Titles and track names are data, not new lines in the trusted comparison.
// The copied recording retains the original strings verbatim.
fn label(value: &str) -> String {
    value.replace(char::is_control, " ").trim().to_owned()
}

fn item(project: &Project) -> Item {
    let name = label(&project.title.name);
    Item {
        key: project.bundle.session.id.to_string(),
        title: if name.is_empty() {
            "Untitled recording".into()
        } else {
            name
        },
    }
}

/// One project is one settled session. A merge or fork requires the recorder.
fn read(source: &impl RecordMere) -> Result<Records, String> {
    let mut lines = source.lines()?;
    if lines.len() != 1 || lines[0].retired || lines[0].heads.len() != 1 {
        return Err("Open and resolve this project in Hocket before copying it.".into());
    }
    Ok(lines[0].heads.remove(0))
}

fn unchanged(source: &impl RecordMere, expected: &Records) -> Result<(), String> {
    if read(source)? != *expected {
        return Err("The saved project changed. Review it again.".into());
    }
    Ok(())
}

fn verified(mere: &impl RecordMere, media: MediaRef, reference: &Value) -> Result<Vec<u8>, String> {
    let bytes = mere.body(reference.clone())?;
    decode_media_buffer(media, &bytes).map_err(|error| error.to_string())?;
    Ok(bytes)
}

/// Muted and inactive layers remain editable, unlike history-only phrases.
fn current_layers(session: &mut hocket_model::Session) -> Result<Vec<String>, String> {
    if session.id.0.is_nil() {
        return Err("This project has no recording identity.".into());
    }
    let mut required = vec![format!(
        "Editable recording: {} tracks at {} BPM.",
        session.tracks.len(),
        session.bpm
    )];
    let mut live = BTreeSet::new();
    let mut tracks = BTreeSet::new();
    for (index, track) in session.tracks.iter().enumerate() {
        if track.id.0.is_nil() || !tracks.insert(track.id) {
            return Err("This project has an ambiguous track.".into());
        }
        for (n, layer) in track.layers.iter().enumerate() {
            let id = layer.phrase_id;
            if id.0.is_nil() || session.phrases.get(&id).is_none_or(|p| p.id != id) {
                return Err(format!(
                    "Track {} has a layer without its phrase.",
                    index + 1
                ));
            }
            live.insert(id);
            let state = if layer.muted || track.muted {
                " (muted)"
            } else if matches!(track.playback_mode, hocket_model::PlaybackMode::SelectOne { active } if active.map(usize::from) != Some(n))
            {
                " (inactive)"
            } else {
                ""
            };
            required.push(format!(
                "Track {}: {}, layer {} audio{state}",
                index + 1,
                label(&track.name),
                n + 1
            ));
        }
    }
    // Undo retains phrases for later redo. They do not belong to this copy.
    session.phrases.retain(|id, _| live.contains(id));
    Ok(required)
}

impl<M: RecordDomain + 'static> Libraries<M> {
    fn catalog(&self) -> Result<Vec<Item>, String> {
        let mut catalog = BTreeMap::new();
        for line in self.source.only("", Arc::new(|_| true)).lines()? {
            if line.retired {
                continue;
            }
            for records in line.heads {
                if let Some(project) = projects::project(&records)? {
                    catalog.insert(project.bundle.session.id, item(&project));
                }
            }
        }
        Ok(catalog.into_values().collect())
    }

    fn prepare(&self, key: &str, selected: &[String]) -> Result<Prepared<M>, String> {
        let key = key.to_string();
        let source = self.source.only(
            "",
            Arc::new(move |r| projects::id(r).is_some_and(|id| id.to_string() == key)),
        );
        let original = read(&source)?;
        projects::validate(&original)?;
        let mut project =
            projects::project(&original)?.ok_or("That recording is no longer saved.")?;
        let include_kit = match selected {
            [] => false,
            [one] if one == KIT && project.bundle.audio_pack.is_some() => true,
            _ => return Err("Unknown or repeated project option.".into()),
        };
        let mut optional = Vec::new();
        if let Some(pack) = &project.bundle.audio_pack {
            optional.push(Item {
                key: KIT.into(),
                title: format!(
                    "Drum kit: {} (samples and all patterns, including inactive ones)",
                    label(pack.name().map_err(|error| error.to_string())?)
                ),
            });
        }
        if !include_kit {
            project.bundle.audio_pack = None;
        }
        let session = &mut project.bundle.session;
        let required = current_layers(session)?;
        let references = references(&original);
        let mut audio = BTreeMap::new();
        for phrase in session.phrases.values() {
            if audio.contains_key(&phrase.media) {
                continue;
            }
            let reference = references
                .get(media_name(phrase.media).as_str())
                .ok_or("Audio for a current layer has not arrived.")?;
            verified(&source, phrase.media, reference)?;
            audio.insert(phrase.media, (*reference).clone());
        }
        let source_node = Some(project_node(session.id));
        let mut hash = blake3::Hasher::new();
        hash.update(b"hocket:reviewed-recording:1");
        hash.update(&[u8::from(include_kit)]);
        hash.update(original.canonical().as_bytes());
        let target = self.pair.destination;
        let plan = Plan {
            item: item(&project),
            version: hash.finalize().to_hex().to_string(),
            destination: format!("hocket:new/{}/{}", target.persona.as_uuid(), target.home.0),
            required,
            optional,
            selected: selected.to_vec(),
            source_node,
        };
        Ok(Prepared {
            plan,
            source,
            original,
            project,
            media: audio,
        })
    }

    fn install(&self, plan: &Plan, check: Check) -> Result<Confirmed, String> {
        let reviewed = self.prepare(&plan.item.key, &plan.selected)?;
        if reviewed.plan != *plan {
            return Err("The recording comparison changed. Review it again.".into());
        }
        let Prepared {
            source,
            original,
            mut project,
            media,
            ..
        } = reviewed;
        freshen(&mut project);
        let id = project.bundle.session.id;
        let target = self.destination.only(
            &project.title.name,
            Arc::new(move |r| projects::id(r) == Some(id)),
        );
        if !target.lines()?.is_empty() {
            return Err("The new project address is already taken.".into());
        }
        let mut copy = Records::default();
        projects::put_project(&mut copy, &project)?;
        for (name, reference) in media {
            let bytes = verified(&source, name, &reference)?;
            unchanged(&source, &original)?;
            check()?;
            let stored = target.store(bytes)?;
            verified(&target, name, &stored)?;
            put_media(&mut copy, &media_name(name), stored);
        }
        projects::validate(&copy)?;
        let wanted = copy.clone();
        target.update(Box::new(move |lines| {
            // The owner may be called again after a concurrent write. Never merge.
            if !lines.is_empty() {
                return Err("A project appeared at the requested address.".into());
            }
            unchanged(&source, &original)?;
            check()?;
            Ok(Step::Together(wanted.clone()))
        }))?;
        let confirmed =
            read(&target).map_err(|e| format!("Project written, confirmation failed: {e}"))?;
        if confirmed != copy {
            return Err(
                "The saved project could not be confirmed. Check the destination in Hocket.".into(),
            );
        }
        Ok(Confirmed {
            key: id.to_string(),
            node: Some(project_node(id)),
        })
    }
}

fn freshen(project: &mut Project) {
    let bundle = &mut project.bundle;
    let session = &mut bundle.session;
    session.id = SessionId::new();
    let mut ids = BTreeMap::new();
    for (old, mut phrase) in std::mem::take(&mut session.phrases) {
        phrase.id = PhraseId::new();
        ids.insert(old, phrase.id);
        session.phrases.insert(phrase.id, phrase);
    }
    for track in &mut session.tracks {
        track.id = TrackId::new();
        for layer in &mut track.layers {
            layer.phrase_id = ids[&layer.phrase_id];
        }
    }
    bundle.history = History::new();
}

#[cfg(test)]
mod tests;
