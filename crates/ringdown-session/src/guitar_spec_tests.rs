use super::*;

/// HyVibe's published file rules, checked on the bytes alone.
fn breaks(bytes: &[u8]) -> Vec<String> {
    use midly::MidiMessage::{Controller, NoteOff, NoteOn};
    let smf = Smf::parse(bytes).unwrap();
    let mut wrong = Vec::new();
    if smf.header.format != midly::Format::SingleTrack || smf.tracks.len() != 1 {
        wrong.push("not format 0".to_string());
    }
    let Timing::Metrical(ppq) = smf.header.timing else {
        return vec!["SMPTE".into()];
    };
    let (mut tick, mut meter, mut last, mut bar_two) = (0, None, 0, false);
    let mut ons = Vec::new();
    for event in &smf.tracks[0] {
        tick += u32::from(event.delta);
        let bar = meter.map_or(u32::MAX, |(beats, _)| {
            u32::from(beats) * u32::from(ppq.as_int())
        });
        match event.kind {
            TrackEventKind::Meta(MetaMessage::EndOfTrack) => {
                if event.delta != 0 {
                    wrong.push("the end of track carries a delta".into());
                }
                continue;
            },
            TrackEventKind::Meta(MetaMessage::TimeSignature(beats, power, ..)) => {
                if tick != 0 || meter.is_some() {
                    wrong.push("a second or late meter".into());
                }
                meter = Some((beats, power));
            },
            TrackEventKind::Meta(_) if tick != 0 => wrong.push(format!("meta at {tick}")),
            TrackEventKind::Meta(_) => {},
            TrackEventKind::Midi { channel, message } => match message {
                NoteOn { key, .. } => {
                    if channel.as_int() != 9 || !guitar_export::KIT.contains(&key.as_int()) {
                        wrong.push(format!("silent note {key}"));
                    }
                    ons.push(tick);
                },
                NoteOff { .. } => {},
                Controller { controller, .. } if controller == 123 && channel == 0 => {},
                other => wrong.push(format!("{other:?}")),
            },
            other => wrong.push(format!("{other:?}")),
        }
        last = tick;
        bar_two |= tick == bar;
    }
    let (beats, power) = meter.unwrap();
    if power != 2 || !(2..=7).contains(&beats) {
        wrong.push(format!("meter {beats}/{}", 1 << power));
    }
    let bar = u32::from(beats) * u32::from(ppq.as_int());
    if last % bar != 0 || (last / bar) < 3 || (last / bar).is_multiple_of(2) {
        wrong.push(format!("ends at {last} with {bar} ticks a bar"));
    }
    if ons.iter().any(|on| *on >= last) {
        wrong.push("a hit at or after the end".into());
    }
    if !bar_two {
        wrong.push("nothing on bar 2's downbeat".into());
    }
    wrong
}

fn load_edited(f: &Fixture, edit: impl FnOnce(&mut serde_json::Value)) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/audio-packs/basic-drums");
    let kit = f._dir.path().join("kit");
    std::fs::create_dir_all(kit.join("samples")).unwrap();
    for name in ["kick.wav", "snare.wav", "hat.wav"] {
        std::fs::copy(
            source.join("samples").join(name),
            kit.join("samples").join(name),
        )
        .unwrap();
    }
    let text = std::fs::read(source.join("audio-pack.json")).unwrap();
    let mut pack = serde_json::from_slice(&text).unwrap();
    edit(&mut pack);
    std::fs::write(
        kit.join("audio-pack.json"),
        serde_json::to_vec(&pack).unwrap(),
    )
    .unwrap();
    f.session.load_kit_folder(&kit);
    assert_eq!(notice(&f.session), "Kit loaded");
}

fn meter(pack: &mut serde_json::Value, numerator: u8, denominator: u8) {
    let pattern = &mut pack["patterns"]["backbeat"];
    pattern["time_signature"] =
        serde_json::json!({"numerator": numerator, "denominator": denominator});
    for track in pattern["tracks"].as_array_mut().unwrap() {
        let steps = track["steps"].as_array_mut().unwrap();
        steps.resize(usize::from(numerator) * 4, "Empty".into());
    }
}

#[test]
fn every_offered_shape_keeps_the_published_rules() {
    let f = fixture();
    for beats in [2, 3, 4, 5, 7] {
        load_edited(&f, |pack| meter(pack, beats, 4));
        for body_bars in ringdown_model::GUITAR_BODY_BARS {
            for intro in [Intro::FirstBar, Intro::CountIn, Intro::Silent] {
                f.session
                    .send(Command::SetGuitarExport(GuitarExport { intro, body_bars }));
                let file = f.session.guitar_file().unwrap();
                assert_eq!(file.refusal, None);
                assert_eq!(
                    breaks(&file.bytes),
                    Vec::<String>::new(),
                    "{beats}/4, {body_bars} bars, {intro:?}"
                );
            }
        }
    }
}

fn edit(f: &Fixture, edit: audio_packs::PackEdit) {
    let revision = f.session.kit().unwrap().revision();
    f.session.edit_pattern(&revision, edit);
}

/// Every snare the file plays, as (bar, step) with the lead-in as bar 0.
fn snares(file: &GuitarFile) -> Vec<(u32, u32)> {
    let (_, events, _) = events(&file.bytes);
    let step = file.bar_ticks / 16;
    let hit = |e: &String| e.contains("NoteOn") && e.contains("key: u7(38)");
    let hits = events.iter().filter(|(_, e)| hit(e));
    hits.map(|(tick, _)| (tick / file.bar_ticks, tick % file.bar_ticks / step))
        .collect()
}

#[test]
fn a_fill_plays_once_each_time_the_pattern_comes_round() {
    use audio_packs::PackEdit;
    let f = fixture();
    edit(&f, PackEdit::ExtendTo(4));
    edit(
        &f,
        PackEdit::CycleStep {
            track: 1,
            step: 3 * 16 + 15,
        },
    );
    f.session.send(Command::SetGuitarExport(GuitarExport {
        intro: Intro::CountIn,
        body_bars: 8,
    }));
    let file = f.session.guitar_file().unwrap();
    assert_eq!((file.bars, breaks(&file.bytes)), (9, Vec::new()));
    let fills: Vec<_> = snares(&file)
        .into_iter()
        .filter(|(_, step)| *step == 15)
        .collect();
    assert_eq!(fills, [(4, 15), (8, 15)]);
}

#[test]
fn every_pattern_length_fills_a_count_the_guitar_repeats_or_is_refused() {
    use audio_packs::PackEdit;
    let f = fixture();
    for (pattern, body) in [
        (1, 4),
        (2, 4),
        (3, 12),
        (4, 4),
        (5, 10),
        (6, 12),
        (12, 12),
        (16, 16),
    ] {
        f.session.load_bundled_kit();
        if pattern > 1 {
            edit(&f, PackEdit::ExtendTo(pattern));
        }
        let file = f.session.guitar_file().unwrap();
        assert_eq!(file.refusal, None, "{pattern} bars");
        assert_eq!(file.bars, 1 + body, "{pattern} bars");
        assert_eq!(breaks(&file.bytes), Vec::<String>::new(), "{pattern} bars");
    }
    f.session.load_bundled_kit();
    edit(&f, PackEdit::ExtendTo(9));
    let before = files(&f.session);
    send(&f.session, "Nine");
    assert!(
        notice(&f.session).contains("needs 18"),
        "{}",
        notice(&f.session)
    );
    assert_eq!(files(&f.session), before);
}

#[test]
fn a_pattern_starting_on_a_rest_marks_the_second_bar() {
    let f = fixture();
    let plain = f.session.guitar_file().unwrap();
    let markers = |bytes: &[u8]| -> Vec<u32> {
        let (_, events, _) = events(bytes);
        let found = events.into_iter().filter(|(_, e)| e.contains("Controller"));
        found.map(|(tick, _)| tick).collect()
    };
    assert_eq!(markers(&plain.bytes), [5 * plain.bar_ticks]);
    load_edited(&f, |pack| {
        for track in pack["patterns"]["backbeat"]["tracks"]
            .as_array_mut()
            .unwrap()
        {
            track["steps"][0] = "Empty".into();
        }
    });
    let file = f.session.guitar_file().unwrap();
    assert_eq!(
        markers(&file.bytes),
        [file.bar_ticks, 5 * file.bar_ticks],
        "the guitar jumps to the first event of bar 2"
    );
    assert_eq!(breaks(&file.bytes), Vec::<String>::new());
}

#[test]
fn the_closed_hat_rings_for_a_triplet_eighth_or_to_the_next_hit() {
    let f = fixture();
    let lengths = |bytes: &[u8]| {
        let (_, events, _) = events(bytes);
        let at = |kind: &str| -> Vec<u32> {
            let of = |e: &String| e.contains(kind) && e.contains("key: u7(42)");
            events
                .iter()
                .filter(|(_, e)| of(e))
                .map(|(t, _)| *t)
                .collect()
        };
        let (on, off) = (at("NoteOn"), at("NoteOff"));
        assert_eq!(on.len(), off.len());
        on.iter()
            .zip(off)
            .map(|(on, off)| off - on)
            .collect::<Vec<_>>()
    };
    let eighths = lengths(&f.session.guitar_file().unwrap().bytes);
    assert!(eighths.iter().all(|ticks| *ticks == 160), "{eighths:?}");
    load_edited(&f, |pack| {
        let steps = &mut pack["patterns"]["backbeat"]["tracks"][2]["steps"];
        steps
            .as_array_mut()
            .unwrap()
            .fill(serde_json::json!({"Active": {"accent": false}}));
    });
    let sixteenths = lengths(&f.session.guitar_file().unwrap().bytes);
    assert_eq!(
        &sixteenths[4..],
        [120; 64],
        "four count-in hits, then sixteenths"
    );
}

#[test]
fn shapes_the_guitar_plays_wrongly_are_refused_but_still_export() {
    let f = fixture();
    let before = files(&f.session);
    f.session.send(Command::SetGuitarExport(GuitarExport {
        intro: Intro::CountIn,
        body_bars: 3,
    }));
    send(&f.session, "Odd");
    assert!(
        notice(&f.session).contains("even number of bars"),
        "{}",
        notice(&f.session)
    );
    f.session.send(Command::SetGuitarExport(GuitarExport {
        intro: Intro::CountIn,
        body_bars: 4,
    }));
    load_edited(&f, |pack| meter(pack, 6, 8));
    send(&f.session, "Six");
    assert!(
        notice(&f.session).contains("not 6/8"),
        "{}",
        notice(&f.session)
    );
    assert_eq!(files(&f.session), before);
    let path = f._dir.path().join("six.mid");
    f.session
        .send(Command::ExportPattern { path: path.clone() });
    assert!(path.exists(), "{}", notice(&f.session));
}

#[test]
fn sounds_the_guitar_lacks_are_named() {
    let f = fixture();
    assert!(f.session.snapshot().patterns.silent.is_empty());
    load_edited(&f, |pack| {
        pack["voices"]["snare"]["midi"]["note"] = 45.into()
    });
    assert_eq!(f.session.snapshot().patterns.silent, ["Snare"]);
}

#[test]
fn file_names_fit_the_guitars_twenty_five_characters() {
    let f = fixture();
    send(&f.session, "A very long name for one groove");
    let long = "04-A_very_long_name_f.mid";
    assert_eq!(long.len(), 25);
    assert!(f.drums.join(long).exists(), "{}", notice(&f.session));
    std::fs::write(f.drums.join("99-Last.mid"), b"last").unwrap();
    send(&f.session, "Another very long name");
    assert!(
        notice(&f.session).contains("25 characters"),
        "{}",
        notice(&f.session)
    );
    send(&f.session, "Short");
    assert!(f.drums.join("100-Short.mid").exists());
}
