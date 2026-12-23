use super::*;
use hocket_model::{Edit, History, Layer, MediaRef, Phrase, Session};

fn titled(name: &str, at: u64) -> Title {
    Title {
        name: name.into(),
        named_at_ms: at,
    }
}

fn started() -> Project {
    Project {
        title: titled("untitled", 1),
        bundle: ProjectBundle::new(Session::new_default(), History::new()),
    }
}

fn record(project: &mut Project, sound: u8, at: u64) {
    let ProjectBundle {
        session, history, ..
    } = &mut project.bundle;
    let phrase = Phrase::new(MediaRef([sound; 32]), 4, session.bpm, at);
    let edit = Edit::AppendLayer {
        track_id: session.tracks[0].id,
        layer: Layer::new(phrase.id),
        phrase,
    };
    history.commit(edit, session, at);
}

fn kept(project: &Project, base: &Records) -> Records {
    let mut records = base.clone();
    put_project(&mut records, project).unwrap();
    validate(&records).unwrap();
    records
}

fn sounds(records: &Records) -> Vec<u8> {
    let project = project(records).unwrap().unwrap();
    let layers = &project.bundle.session.tracks[0].layers;
    let sound = |layer: &Layer| project.bundle.session.phrases[&layer.phrase_id].media.0[0];
    layers.iter().map(sound).collect()
}

#[test]
fn a_project_comes_back_whole() {
    let mut project = started();
    record(&mut project, 1, 10);
    let records = kept(&project, &Records::default());
    let back = super::project(&records).unwrap().unwrap();
    assert_eq!(back.bundle, project.bundle);
    assert_eq!(back.title, project.title);
    assert_eq!(id(&records), Some(project.bundle.session.id));
}

#[test]
fn layers_recorded_on_two_devices_both_stay() {
    let base = kept(&started(), &Records::default());
    let device = |sound, name, at| {
        let mut project = project(&base).unwrap().unwrap();
        record(&mut project, sound, at);
        project.title = titled(name, at);
        kept(&project, &base)
    };
    let (here, there) = (device(1, "Here", 10), device(2, "There", 20));
    let shared = [base.clone()];
    let merged = Recording.merge(&shared, &here, &there).unwrap();
    assert_eq!(merged, Recording.merge(&shared, &there, &here).unwrap());
    let mut held = sounds(&merged);
    held.sort_unstable();
    assert_eq!(held, [1, 2]);
    assert_eq!(project(&merged).unwrap().unwrap().title.name, "There");
}

#[test]
fn an_older_copy_opened_from_a_file_joins_what_is_kept() {
    let mut project = started();
    record(&mut project, 1, 10);
    let file = kept(&project, &Records::default());
    record(&mut project, 2, 20);
    let stored = kept(&project, &Records::default());
    let nothing = [Records::default()];
    let merged = Recording.merge(&nothing, &file, &stored).unwrap();
    assert_eq!(sounds(&merged), [1, 2]);
}

#[test]
fn two_projects_do_not_share_one_line() {
    let mut records = kept(&started(), &Records::default());
    assert!(put_project(&mut records, &started()).is_err());
    records
        .0
        .insert("practice/active".into(), Value::Bool(true));
    assert!(validate(&records).is_err());
}
