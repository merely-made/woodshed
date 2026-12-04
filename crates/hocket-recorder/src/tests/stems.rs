// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

use super::*;

fn source() -> (Recorder, StemSource) {
    let mut r = Recorder::default();
    add_layer(&mut r, 0, 48_000);
    let source = r.newest_layer_source(r.session.tracks[0].id).unwrap();
    (r, source)
}

fn stems() -> Vec<(String, Vec<f32>, u32)> {
    vec![
        ("vocals".into(), vec![0.1, 0.25], 44_100),
        ("drums".into(), vec![-0.1, 0.5], 44_100),
    ]
}

#[test]
fn stems_make_named_tracks_stop_source_playback_and_undo_as_individual_edits() {
    let (mut r, source) = source();
    let mut audio = FakeAudio::default();
    r.reconcile_all_playback();
    service(&mut r, &mut audio);
    let key = LayerKey {
        track_id: source.track,
        layer_index: source.layer_index,
    };
    assert!(r.playing.contains(&key));
    let count = r.session.tracks.len();
    let head = r.history.head;
    let source_name = r.session.track(source.track).unwrap().name.clone();
    let stems = stems();
    let ids = r.append_stem_tracks(source, &stems, 200).unwrap();
    assert_eq!(ids.len(), 2);
    assert!(r.session.track(source.track).unwrap().layers[0].muted);
    service(&mut r, &mut audio);
    assert!(audio.stops.contains(&key));
    for (i, (name, pcm, rate)) in stems.iter().enumerate() {
        let t = r.session.track(ids[i]).unwrap();
        assert_eq!(t.name, format!("{source_name} {name}"));
        assert_eq!(t.playback_mode, r.session.default_playback_mode);
        assert_eq!(t.color, TrackColor::from_palette_index(count + i));
        assert_eq!(t.layers.len(), 1);
        let buffer = r
            .store
            .get(&r.session.phrases[&t.layers[0].phrase_id].media)
            .unwrap();
        assert_eq!(&buffer.samples, pcm);
        assert!(audio.plays.contains(&(
            LayerKey {
                track_id: t.id,
                layer_index: 0
            },
            *rate
        )));
    }
    for _ in 0..5 {
        assert!(r.history.undo(&mut r.session));
    }
    assert_eq!(r.history.head, head);
    assert_eq!(r.session.tracks.len(), count);
    assert!(!r.session.track(source.track).unwrap().layers[0].muted);
}

#[test]
fn previously_muted_source_needs_no_extra_edit_and_stems_stay_quiet() {
    let (mut r, source) = source();
    r.history.commit(
        Edit::SetLayerMute {
            track_id: source.track,
            layer_index: 0,
            from: false,
            to: true,
        },
        &mut r.session,
        10,
    );
    let before = r.history.nodes.len();
    let ids = r.append_stem_tracks(source, &stems(), 11).unwrap();
    assert_eq!(r.history.nodes.len(), before + 4);
    assert!(r.session.track(source.track).unwrap().layers[0].muted);
    assert!(
        ids.iter()
            .all(|id| r.session.track(*id).unwrap().layers[0].muted)
    );
}

#[test]
fn changed_source_or_absent_track_refuses_all_stems() {
    let (mut r, source) = source();
    let head = r.history.head;
    for stale in [
        StemSource {
            phrase: PhraseId::new(),
            ..source
        },
        StemSource {
            track: TrackId::new(),
            ..source
        },
    ] {
        assert!(r.append_stem_tracks(stale, &stems(), 1).is_err());
        assert_eq!(head, r.history.head);
    }
}

#[test]
fn recording_refuses_stems_before_committing() {
    let (mut r, mut audio, _) = armed();
    add_layer(&mut r, 0, 48_000);
    let source = r.newest_layer_source(r.session.tracks[0].id).unwrap();
    let head = r.history.head;
    assert!(r.append_stem_tracks(source, &stems(), 1).is_err());
    assert_eq!(r.history.head, head);
    service(&mut r, &mut audio);
    assert!(r.is_recording());
}

#[test]
fn invalid_or_excess_stems_leave_history_media_and_replay_untouched() {
    let (mut r, source) = source();
    let head = r.history.head;
    let media = r.store.len();
    for batch in [
        vec![],
        vec![stems()[0].clone(), ("bad".into(), vec![f32::NAN], 1)],
        vec![stems()[0].clone(); ACTION_BOUND + 1],
    ] {
        assert!(r.append_stem_tracks(source, &batch, 1).is_err());
        assert_eq!(r.history.head, head);
        assert_eq!(r.store.len(), media);
        assert!(r.imported_replay.is_empty());
    }
}

#[test]
fn deeler_stems_select_their_only_variation_and_solo_drops_removed_tracks_on_undo() {
    let mut r = Recorder::new(
        Session::new_deeler_profile(),
        History::new(),
        InMemoryStore::new(),
        BTreeSet::new(),
    );
    let track = r.session.tracks[0].id;
    add_layer(&mut r, 0, 48_000);
    r.history.commit(
        Edit::SelectActiveLayer {
            track_id: track,
            from: None,
            to: Some(0),
        },
        &mut r.session,
        1,
    );
    let source = r.newest_layer_source(track).unwrap();
    let mut audio = FakeAudio::default();
    r.toggle_solo(0);
    service(&mut r, &mut audio);
    let before = r.history.head;
    let ids = r.append_stem_tracks(source, &stems(), 2).unwrap();
    service(&mut r, &mut audio);
    for id in ids {
        assert_eq!(
            r.session.track(id).unwrap().playback_mode.active_layer(),
            Some(0)
        );
        assert!(r.solo.contains(&id));
        assert!(r.playing.contains(&LayerKey {
            track_id: id,
            layer_index: 0
        }));
    }
    r.history.checkout(before, &mut r.session).unwrap();
    r.reconcile_all_playback();
    r.toggle_solo(0);
    service(&mut r, &mut audio);
    assert!(r.solo.is_empty());
    assert_eq!(r.playing.len(), 1);
    assert!(r.playing.contains(&LayerKey {
        track_id: track,
        layer_index: 0
    }));
}
