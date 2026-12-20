use super::*;
use uuid::Uuid;

fn u(n: u8) -> Uuid {
    Uuid::from_bytes([n; 16])
}

fn id(set: u128, card: u128) -> LoopSegmentId {
    LoopSegmentId {
        set: WorkingSetId(set),
        card: CardId(card),
    }
}

fn bars() -> TakeTiming {
    TakeTiming {
        bpm: 96.0,
        beats: 4,
        bars: 2,
        seconds: None,
        clock: Some(PER_BEAT_CLOCK.into()),
    }
}

fn links() -> TakeLinks {
    TakeLinks {
        session: SessionId(u(7)),
        links: vec![
            TakeLink {
                id: id(1, 2),
                track: TrackId(u(1)),
                phrase: PhraseId(u(2)),
                timing: bars(),
            },
            TakeLink {
                id: id(1, 2),
                track: TrackId(u(1)),
                phrase: PhraseId(u(3)),
                timing: TakeTiming {
                    bpm: 96.0,
                    beats: 4,
                    bars: 0,
                    seconds: Some(3.5),
                    clock: Some(SECONDS_CLOCK.into()),
                },
            },
        ],
        active: vec![ActiveTake {
            id: id(1, 2),
            phrase: PhraseId(u(3)),
        }],
        ..TakeLinks::default()
    }
}

#[test]
fn take_links_round_trip() {
    let links = links();
    links.validate().unwrap();
    let json = serde_json::to_string(&links).unwrap();
    assert_eq!(serde_json::from_str::<TakeLinks>(&json).unwrap(), links);
    assert_eq!(links.active_phrase(id(1, 2)), Some(PhraseId(u(3))));
}

#[test]
fn duplicate_phrase_is_refused() {
    let mut links = links();
    links.links[1].phrase = PhraseId(u(2));
    links.active[0].phrase = PhraseId(u(2));
    assert!(
        links
            .validate()
            .unwrap_err()
            .contains("repeat a Hocket phrase")
    );
}

#[test]
fn duplicate_active_card_is_refused() {
    let mut links = links();
    links.active.push(ActiveTake {
        id: id(1, 2),
        phrase: PhraseId(u(2)),
    });
    assert!(links.validate().unwrap_err().contains("active Card"));
}

#[test]
fn dangling_active_pointer_is_refused() {
    let mut links = links();
    links.active[0].phrase = PhraseId(u(9));
    assert!(links.validate().is_err());
    let mut links = self::links();
    links.active[0].id = id(1, 5);
    assert!(links.validate().is_err());
}

#[test]
fn bad_timing_is_refused() {
    let mut links = links();
    links.links[0].timing.bars = 0;
    assert!(links.validate().is_err());
    let mut links = self::links();
    links.links[1].timing.bars = 1;
    assert!(links.validate().is_err());
    let mut links = self::links();
    links.links[0].timing.bpm = f32::NAN;
    assert!(links.validate().is_err());
}

#[test]
fn guitar_takes_share_the_phrase_space() {
    let mut links = links();
    let take = GuitarTake {
        track: TrackId(u(8)),
        phrase: PhraseId(u(9)),
        timing: bars(),
    };
    links.guitar.push(take.clone());
    links.guitar_active = Some(take.phrase);
    links.validate().unwrap();
    assert_eq!(links.active_guitar(), Some(&take));
    let json = serde_json::to_string(&links).unwrap();
    assert_eq!(serde_json::from_str::<TakeLinks>(&json).unwrap(), links);
    let mut dangling = links.clone();
    dangling.guitar_active = Some(PhraseId(u(10)));
    assert!(dangling.validate().is_err());
    let mut repeated = links.clone();
    repeated.guitar[0].phrase = PhraseId(u(2));
    repeated.guitar_active = Some(PhraseId(u(2)));
    assert!(repeated.validate().is_err());
    let only_guitar = TakeLinks {
        session: SessionId(u(7)),
        guitar: vec![take],
        ..TakeLinks::default()
    };
    assert!(!only_guitar.is_empty());
    only_guitar.validate().unwrap();
}

#[test]
fn session_and_identity_are_required() {
    let mut links = links();
    links.session = SessionId(Uuid::nil());
    assert!(links.validate().is_err());
    let mut links = self::links();
    links.links[0].id = id(0, 2);
    assert!(links.validate().is_err());
    let mut links = self::links();
    links.version = 2;
    assert!(links.validate().is_err());
}

#[test]
fn empty_links_are_skipped() {
    #[derive(Serialize)]
    struct Holder {
        #[serde(skip_serializing_if = "TakeLinks::is_empty")]
        links: TakeLinks,
    }
    let json = serde_json::to_string(&Holder {
        links: TakeLinks::default(),
    })
    .unwrap();
    assert_eq!(json, "{}");
    TakeLinks::default().validate().unwrap();
}
