use super::*;
use crate::StageState;
use woodshedding::{
    identity::{LineId, VersionId},
    passage::*,
};

fn fixture() -> (StageState, PracticeProgram, Version) {
    let stage = StageState::new();
    let mut card = stage.card_from_lens().unwrap();
    card.timing.hold = Hold::Bars(1);
    let set = Set::from_cards([card.clone(), card], Default::default());
    let mut p = stage.practice_program(&set, 120.);
    for (c, frets) in p.cards.iter_mut().zip(["x02010", "xx0211"]) {
        let contacts = frets
            .bytes()
            .enumerate()
            .filter(|(_, b)| *b != b'x')
            .map(|(i, b)| (i, b - b'0'))
            .collect::<Vec<_>>();
        let tuning = stage.tuning();
        let pitches = contacts
            .iter()
            .map(|(s, f)| {
                440. * 2f32.powf((tuning.strings[*s].midi() + i32::from(*f) - 69) as f32 / 12.)
            })
            .collect();
        c.events = vec![PracticeEvent {
            ordinal: 0,
            at: 0.,
            strum_seconds: 0.,
            contacts,
            pitches,
            envelope: None,
        }];
    }
    let line = |s, events| Line {
        id: LineId::fresh(),
        part: Part::String(s),
        binding: Binding::Contact,
        events,
    };
    let bass = [0, 2, 3, 4]
        .into_iter()
        .enumerate()
        .map(|(i, f)| Event {
            at: i as u32,
            length: 1,
            note: Note::Fret(f),
            attack: Attack::Pick,
        })
        .collect();
    let v = Version {
        id: VersionId::fresh(),
        name: "Walk".into(),
        grid: 2,
        span: Span::Fit { tail: 4, head: 2 },
        replace_all: false,
        lines: vec![
            line(1, bass),
            line(
                4,
                vec![Event {
                    at: 0,
                    length: 6,
                    note: Note::Fret(1),
                    attack: Attack::Tie,
                }],
            ),
            line(
                5,
                vec![Event {
                    at: 0,
                    length: 6,
                    note: Note::Fret(3),
                    attack: Attack::Pick,
                }],
            ),
        ],
    };
    (stage, p, v)
}
#[test]
fn walk_keeps_c_and_delays_f_without_retrigger() {
    let (s, mut p, v) = fixture();
    s.resolve_edges(&mut p, &[(0, 1, &v)]).unwrap();
    assert!(p.cards.iter().all(|c| c.hold == PracticeHold::Seconds(2.)));
    let b = &p.cards[1];
    assert!(
        b.events
            .iter()
            .any(|e| e.contacts == [(5, 1)] && e.at == 0.5)
    );
    assert!(
        b.events
            .iter()
            .any(|e| e.contacts == [(5, 3)] && e.at == 0. && e.envelope.unwrap().continued)
    );
    assert!(
        b.events
            .iter()
            .filter(|e| e.contacts == [(4, 1)])
            .all(|e| e.envelope.unwrap().continued)
    );
    assert_eq!(
        p.cards[0]
            .events
            .iter()
            .filter(|e| e.at >= 1. && e.contacts[0].0 == 1)
            .count(),
        4
    );
}
#[test]
fn insertion_and_negative_controls() {
    let (s, mut p, mut v) = fixture();
    let mut bad = v.clone();
    bad.lines[1].events[0].note = Note::Fret(3);
    assert!(s.resolve_edges(&mut p, &[(0, 1, &bad)]).is_err());
    bad = v.clone();
    bad.span = Span::Fit { tail: 10, head: 0 };
    assert!(s.resolve_edges(&mut p, &[(0, 1, &bad)]).is_err());
    v.lines.truncate(1);
    v.span = Span::Insert {
        length: 4,
        bpm: 120,
        beats_per_bar: 4,
    };
    s.resolve_edges(&mut p, &[(0, 1, &v)]).unwrap();
    assert_eq!(p.cards[0].hold, PracticeHold::Seconds(3.));
    assert_eq!(p.cards[1].hold, PracticeHold::Seconds(2.));
}
#[test]
fn passage_follows_occurrences_and_roundtrips() {
    let (s, p, v) = fixture();
    let mut set = Set::from_cards(p.cards.iter().map(|c| c.card.clone()), Default::default());
    let pair = Pair {
        from: set.cards[0].id,
        to: set.cards[1].id,
    };
    let t = Transition {
        pair,
        selected: Some(v.id),
        versions: vec![v],
    };
    set.replace_transition(None, t.clone()).unwrap();
    set.duplicate(0);
    assert!(
        s.practice_program(&set, 120.)
            .cards
            .iter()
            .flat_map(|c| &c.events)
            .all(|e| e.envelope.is_none())
    );
    set.remove(1);
    let saved = serde_json::to_string(&set).unwrap();
    let reopened: Set = serde_json::from_str(&saved).unwrap();
    assert_eq!(reopened.transition(pair), Some(&t));
    let mut copy = Set::default();
    copy.copy_instructions_from(&reopened).unwrap();
    assert_ne!(copy.transitions[0].pair, pair);
    assert_eq!(copy.transitions[0].pair.from, copy.cards[0].id);
    let mut stale = t.clone();
    stale.selected = None;
    assert!(set.replace_transition(Some(&stale), t.clone()).is_err());
    assert_eq!(set.transition(pair), Some(&t));
}
#[test]
fn selected_box_and_rooted_comparison() {
    let mut s = StageState::new();
    let mut boxes = s.positions(5);
    assert!(boxes.len() > 1);
    let path = boxes.remove(0);
    s.choose_position(Some(path.clone()));
    let c = s.card_from_lens().unwrap();
    assert_eq!(s.run_positions(), path.contacts);
    s.choose_position(boxes.pop());
    s.apply_neck(12, None);
    let notes = s.scale_card_realization(&c).unwrap().notes;
    assert_eq!(
        notes
            .iter()
            .map(|n| (n.string_index, n.physical_fret))
            .collect::<Vec<_>>(),
        path.contacts
    );
    let results = crate::comparisons::matches(&c);
    assert!(results.iter().any(|m| m.key.root.value() == 0
        && m.key.formula_id.contains("Major Pentatonic")
        && m.rank.0 == 0));
}

#[test]
fn manual_cue_owns_only_the_walk_not_the_practice_hold() {
    let (s, mut p, v) = fixture();
    p.cards[0].hold = PracticeHold::Manual {
        phrase_beats: 0.,
        tail_seconds: 0.7,
    };
    s.resolve_edges(&mut p, &[(0, 1, &v)]).unwrap();
    let PracticeHold::Cued { preview, seconds } = p.cards[0].hold else {
        panic!()
    };
    assert_eq!(preview, 0.7);
    assert!((seconds - preview - 1.).abs() < 1e-8);
}
