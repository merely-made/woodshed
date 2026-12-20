```rust
use woodshedding::pitch::{NoteName, Pitch};
use woodshedding::chord::catalog;

let cmaj7 = catalog().iter().find(|c| c.name == "Major 7").unwrap();
let pitches = cmaj7.apply_to(Pitch::natural(NoteName::C, 4)).unwrap();
```

```rust
use woodshedding::pitch::{NoteName, Pitch};
use woodshedding::tuning::{Instrument, Tuning};
use woodshedding::scale::catalog as scale_catalog;
use woodshedding::fretboard::Fretboard;

let std_guitar = Tuning::find_for("Standard", Instrument::Guitar).unwrap();
let board = Fretboard::new(std_guitar, 22);
let major = scale_catalog().iter().find(|s| s.name == "Major").unwrap();
let positions = board.positions_for_scale(major, Pitch::natural(NoteName::C, 4)).unwrap();
assert!(!positions.is_empty());
```

```rust
use woodshedding::pitch::{NoteName, Pitch};
use woodshedding::scale::catalog as scale_catalog;
use woodshedding::progression::catalog;

let major_scale = scale_catalog().iter().find(|s| s.name == "Major").unwrap();
let prog = catalog().iter().find(|p| p.name == "ii-V-I (Jazz)").unwrap();
let chords = prog.apply_in_key(Pitch::natural(NoteName::C, 4), major_scale).unwrap();
assert_eq!(chords.len(), 3);
```

```rust
use woodshedding::pitch::{NoteName, Pitch};
use woodshedding::scale::{catalog, ScaleFormula};

let major = catalog().iter().find(|s| s.name == "Major").unwrap();
let c_major = major.apply_to(Pitch::natural(NoteName::C, 4)).unwrap();
```

```rust
use woodshedding::{notation::Score, timing::ArrangementSchedule};
let score = Score::rhythm_example();
let schedule = ArrangementSchedule::from_score(&score, 73.5)?;
assert_eq!(score.tempo, 96);
assert_eq!(schedule.measures[1].events[0].gate_ticks, 320);
assert!(schedule.event_at(0, 2880).unwrap().is_rest());
Ok::<(), String>(())
```
