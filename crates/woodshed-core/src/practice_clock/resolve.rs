//! Resolve adjacent passages in physical seconds. Keep identity and authored
//! grids in the Set, never infer an attack or a connection from shared pitch.
use super::*;
use crate::harmony::KeyedCatalogRef;
use woodshedding::passage::*;

const EPS: f64 = 1.0e-8;
pub use audio_primitives::timing::Envelope;
#[derive(Clone, Debug)]
struct Tone {
    at: f64,
    end: f64,
    contact: (usize, u8),
    hz: f64,
    from: f64,
    phase: f64,
    continued: bool,
    continues: bool,
    voice: Part,
    edited: bool,
}
impl Tone {
    fn phase_at(&self, t: f64) -> f64 {
        let x = t - self.at;
        (self.phase + x * (self.from + (self.hz - self.from) * 0.5 * x / (self.end - self.at)))
            .fract()
    }
    fn matches(&self, part: Part) -> bool {
        match part {
            Part::String(s) => self.contact.0 == s,
            _ => self.voice == part,
        }
    }
    fn overlaps(&self, a: f64, b: f64) -> bool {
        self.at < b - EPS && self.end > a + EPS
    }
    fn slice(&self, a: f64, b: f64) -> PracticeEvent {
        let start = self.at.max(a);
        let end = self.end.min(b);
        let pitch =
            |t: f64| self.from + (self.hz - self.from) * ((t - self.at) / (self.end - self.at));
        PracticeEvent {
            ordinal: 0,
            at: start - a,
            strum_seconds: 0.,
            pitches: vec![pitch(end) as f32],
            contacts: vec![self.contact],
            envelope: Some(Envelope {
                duration: end - start,
                from_hz: pitch(start),
                end_hz: pitch(end),
                phase: self.phase_at(start),
                continued: self.continued || start > self.at + EPS,
                continues: self.continues || end < self.end - EPS,
            }),
        }
    }
}
fn materialize(c: &PracticeCard, start: f64, end: f64) -> Result<Vec<Tone>, String> {
    if let Some(e) = &c.unavailable {
        return Err(e.clone());
    }
    let scale = if matches!(c.hold, PracticeHold::Seconds(_)) {
        1.
    } else {
        60. / f64::from(c.bpm)
    };
    let mut out = Vec::new();
    for e in &c.events {
        for (tone, (&pitch, &contact)) in e.pitches.iter().zip(&e.contacts).enumerate() {
            let at = start + e.at * scale + tone as f64 * e.strum_seconds;
            if at >= end {
                return Err(format!("{}: strum exceeds hold", c.card.label));
            }
            let hz = f64::from(pitch);
            out.push(Tone {
                at,
                end,
                contact,
                hz,
                from: hz,
                phase: 0.,
                continued: false,
                continues: false,
                voice: Part::Voice {
                    event: e.ordinal,
                    tone,
                },
                edited: false,
            });
        }
    }
    Ok(out)
}

fn degree_root(r: Reference, a: &Card, b: &Card) -> Result<i32, String> {
    let c = match r {
        Reference::Key(pc) => return Ok(i32::from(pc)),
        Reference::From => a,
        Reference::To => b,
    };
    let key = KeyedCatalogRef::from_card(c).ok_or("Degree needs a harmonic reference")?;
    Ok((i32::from(key.root.value()) + i32::from(c.setting.capo.unwrap_or(0))) % 12)
}
impl StageState {
    fn locate(
        &self,
        a: &Card,
        b: &Card,
        c: &Card,
        l: &Line,
        n: Note,
        preferred: Option<usize>,
    ) -> Result<((usize, u8), f64), String> {
        let tuning = self.resolve_card_tuning(c).map_err(|e| e.to_string())?;
        let capo = c.setting.capo.unwrap_or_default();
        let limit = tuning.instrument.standard_fret_count();
        let string = match l.part {
            Part::String(s) => Some(s),
            _ => None,
        };
        let wanted = match (n, l.binding) {
            (Note::Midi(m), _) => Some(i32::from(m)),
            (
                Note::Degree {
                    number,
                    alter,
                    octave,
                },
                Binding::Degree(r),
            ) => {
                let d = usize::from(number - 1);
                Some(
                    12 * (i32::from(octave) + 1)
                        + degree_root(r, a, b)?
                        + [0, 2, 4, 5, 7, 9, 11][d % 7]
                        + 12 * (d / 7) as i32
                        + i32::from(alter),
                )
            },
            _ => None,
        };
        let candidates = tuning
            .strings
            .iter()
            .enumerate()
            .filter(|(i, _)| string.is_none_or(|s| s == *i));
        let (i, f, midi) = candidates
            .filter_map(|(i, p)| {
                let f = match n {
                    Note::Open => capo,
                    Note::Fret(f) => f,
                    _ => u8::try_from(wanted? - p.midi()).ok()?,
                };
                let m = p.midi() + i32::from(f);
                (f >= capo && f <= limit && (0..=127).contains(&m)).then_some((i, f, m))
            })
            .min_by_key(|&(i, f, _)| (Some(i) != preferred, f, i))
            .ok_or_else(|| {
                format!(
                    "{:?}: {:?} is outside the available strings, capo or fret range",
                    l.part, n
                )
            })?;
        Ok(((i, f), 440. * 2f64.powf(f64::from(midi - 69) / 12.)))
    }
}

struct Window<'a> {
    a: &'a Card,
    b: &'a Card,
    version: &'a Version,
    start: f64,
    change: f64,
    end: f64,
}
impl Window<'_> {
    fn time(&self, n: u32) -> f64 {
        let v = self.version;
        match v.span {
            Span::Fit { tail, head } if n > tail => {
                self.change + (self.end - self.change) * f64::from(n - tail) / f64::from(head)
            },
            Span::Fit { tail: 0, .. } => self.change,
            Span::Fit { tail, .. } => {
                self.start + (self.change - self.start) * f64::from(n) / f64::from(tail)
            },
            Span::Insert { length, .. } => {
                self.start + (self.end - self.start) * f64::from(n) / f64::from(length)
            },
        }
    }
    fn apply(
        &self,
        stage: &StageState,
        tones: &mut Vec<Tone>,
        claims: &mut Vec<(f64, f64, Option<Part>)>,
    ) -> Result<(), String> {
        let v = self.version;
        let parts = if v.replace_all {
            vec![None]
        } else {
            v.lines.iter().map(|l| Some(l.part)).collect()
        };
        for part in parts {
            if claims.iter().any(|&(start, end, p)| {
                start < self.end - EPS
                    && end > self.start + EPS
                    && (p == part || p.is_none() || part.is_none())
            }) {
                return Err(format!(
                    "Overlapping instructions for {part:?} at {:.3}s",
                    self.start
                ));
            }
            claims.push((self.start, self.end, part));
        }
        let mut kept = vec![];
        for mut t in tones.drain(..) {
            let affected = v.replace_all || v.lines.iter().any(|l| t.matches(l.part));
            if !affected || !t.overlaps(self.start, self.end) {
                kept.push(t);
                continue;
            }
            if t.edited {
                return Err(format!("Conflicting edits on string {}", t.contact.0 + 1));
            }
            if t.end > self.end + EPS {
                let mut landing = t.clone();
                landing.at = self.end;
                kept.push(landing);
            }
            if t.at < self.start - EPS {
                t.end = self.start;
                kept.push(t)
            }
        }
        *tones = kept;
        for l in &v.lines {
            for e in &l.events {
                let at = self.time(e.at);
                let end = self.time(e.at + e.length);
                if e.note == Note::Rest {
                    continue;
                }
                let c = if at < self.change - EPS {
                    self.a
                } else {
                    self.b
                };
                let prev = tones
                    .iter()
                    .rposition(|t| t.matches(l.part) && (t.end - at).abs() < EPS);
                let preferred = prev.map(|i| tones[i].contact.0);
                let (contact, hz) = stage.locate(self.a, self.b, c, l, e.note, preferred)?;
                if at < self.change - EPS && end > self.change + EPS {
                    let other = stage.locate(self.a, self.b, self.b, l, e.note, Some(contact.0))?;
                    if other != (contact, hz) {
                        return Err("A sustained contact cannot change setup mid-note".into());
                    }
                }
                let mut t = Tone {
                    at,
                    end,
                    contact,
                    hz,
                    from: hz,
                    phase: 0.,
                    continued: false,
                    continues: false,
                    voice: l.part,
                    edited: true,
                };
                if e.attack != Attack::Pick {
                    let i = prev.ok_or_else(|| {
                        format!("{:?}: missing source for {:?}", l.part, e.attack)
                    })?;
                    let source = &mut tones[i];
                    let valid = source.contact.0 == contact.0
                        && match e.attack {
                            Attack::Tie => {
                                source.contact == contact && (source.hz - hz).abs() < 0.02
                            },
                            Attack::Slide => {
                                source.contact != contact
                                    && source.contact.1 > c.setting.capo.unwrap_or(0)
                                    && contact.1 > c.setting.capo.unwrap_or(0)
                            },
                            Attack::Hammer => source.contact.1 < contact.1,
                            Attack::Pull => source.contact.1 > contact.1,
                            _ => false,
                        };
                    if !valid {
                        return Err(format!("{:?}: impossible {:?}", l.part, e.attack));
                    }
                    if e.attack == Attack::Slide {
                        t.from = source.hz
                    }
                    t.phase = source.phase_at(at);
                    t.continued = true;
                    source.continues = true;
                }
                if tones
                    .iter()
                    .any(|x| x.contact.0 == contact.0 && x.overlaps(at, end))
                {
                    return Err(format!(
                        "String {} already sounding at {:.3}s",
                        contact.0 + 1,
                        at
                    ));
                }
                if (end - self.end).abs() < EPS {
                    if let Some(landing) = tones.iter_mut().find(|x| {
                        x.matches(l.part)
                            && (x.at - end).abs() < EPS
                            && x.contact == contact
                            && (x.hz - hz).abs() < 0.02
                    }) {
                        landing.phase = t.phase_at(end);
                        landing.continued = true;
                        t.continues = true;
                    }
                }
                tones.push(t);
            }
        }
        Ok(())
    }
}
impl StageState {
    pub fn resolve_edges(
        &self,
        program: &mut PracticeProgram,
        edges: &[(usize, usize, &Version)],
    ) -> Result<(), String> {
        if edges.is_empty() {
            return Ok(());
        }
        let cards = &program.cards;
        let mut spans = vec![0.; cards.len()];
        let mut extras = spans.clone();
        let mut previews = vec![None; cards.len()];
        let mut tails = spans.clone();
        let mut touched = vec![false; cards.len()];
        for &(i, j, v) in edges {
            v.validate()?;
            if i >= cards.len() || j >= cards.len() || i == j || j != (i + 1) % cards.len() {
                return Err("Missing endpoint".into());
            }
            for k in [i, j] {
                let c = &cards[k];
                touched[k] = true;
                spans[k] = match c.hold {
                    PracticeHold::Beats(n) => n * 60. / f64::from(c.bpm),
                    PracticeHold::Seconds(n) => n,
                    PracticeHold::Manual {
                        phrase_beats,
                        tail_seconds,
                    } => {
                        previews[k]
                            .get_or_insert(phrase_beats * 60. / f64::from(c.bpm) + tail_seconds);
                        0.
                    },
                    PracticeHold::Cued { .. } => return Err("Passage was already resolved".into()),
                };
            }
            if let Span::Fit { tail, head } = v.span {
                tails[i] = f64::from(tail) * 60. / f64::from(v.grid) / f64::from(cards[i].bpm);
                if let Some(before) = &mut previews[j] {
                    *before = f64::max(
                        *before,
                        f64::from(head) * 60. / f64::from(v.grid) / f64::from(cards[j].bpm),
                    )
                }
            }
            if let Span::Insert { length, bpm, .. } = v.span {
                extras[i] = f64::from(length) * 60. / f64::from(v.grid) / f64::from(bpm)
            }
        }
        for (i, p) in previews.iter().enumerate() {
            if let Some(n) = p {
                spans[i] = n + tails[i]
            }
        }
        let mut offsets = vec![0.];
        let mut tones = vec![];
        for (k, c) in cards.iter().enumerate() {
            let start = offsets[k];
            if touched[k] {
                tones.extend(materialize(c, start, start + spans[k])?)
            }
            offsets.push(start + spans[k] + extras[k]);
        }
        let mut claims: Vec<(f64, f64, Option<Part>)> = vec![];
        // Resolve wrap last, against a translated copy of the initial span.
        // Only the head crosses the seam. Split its phase at the loop point.
        let cycle = offsets[cards.len()];
        if edges.iter().any(|&(_, j, _)| j == 0) {
            let mut first = materialize(&cards[0], cycle, cycle + spans[0])?;
            tones.append(&mut first);
        }
        for &(i, j, version) in edges {
            let a = &cards[i];
            let b = &cards[j];
            let change = offsets[i + 1];
            let (start, end) = match version.span {
                Span::Fit { tail, head } => {
                    let beats = 60. / f64::from(version.grid);
                    let tail = f64::from(tail) * beats / f64::from(a.bpm);
                    let head = f64::from(head) * beats / f64::from(b.bpm);
                    if tail > spans[i] + EPS || head > spans[j] + EPS {
                        return Err(format!(
                            "{} exceeds the available hold by {:.3}s",
                            version.name,
                            (tail - spans[i]).max(head - spans[j])
                        ));
                    }
                    (change - tail, change + head)
                },
                Span::Insert { .. } => (change - extras[i], change),
            };
            if j == 0 {
                let prev: Vec<_> = claims
                    .iter()
                    .copied()
                    .filter(|&(a, _, _)| a < spans[0])
                    .map(|(a, b, p)| (a + cycle, b + cycle, p))
                    .collect();
                claims.extend(prev);
            }
            Window {
                a: &a.card,
                b: &b.card,
                version,
                start,
                end,
                change,
            }
            .apply(self, &mut tones, &mut claims)
            .map_err(|e| {
                format!(
                    "{} → {} · {}: {e}",
                    a.card.label, b.card.label, version.name
                )
            })?;
        }
        tones.sort_by(|a, b| a.at.total_cmp(&b.at));
        let wrap = edges
            .iter()
            .find(|e| e.1 == 0)
            .and_then(|(_, _, v)| match v.span {
                Span::Fit { head, .. } if head > 0 => {
                    Some(f64::from(head) * 60. / f64::from(v.grid) / f64::from(cards[0].bpm))
                },
                _ => None,
            });
        for (i, c) in program.cards.iter_mut().enumerate() {
            if !touched[i] {
                continue;
            }
            let a = offsets[i];
            let b = offsets[i + 1];
            c.hold =
                previews[i].map_or(PracticeHold::Seconds(b - a), |preview| PracticeHold::Cued {
                    preview,
                    seconds: b - a,
                });
            if let Some(head) = wrap.filter(|_| i == 0) {
                let mut initial = Vec::new();
                for t in tones.iter().filter(|t| t.overlaps(cycle, cycle + head)) {
                    let mut e = t.slice(cycle, cycle + head);
                    e.ordinal = initial.len() as u32;
                    initial.push(e);
                }
                for t in tones.iter().filter(|t| t.overlaps(head, b)) {
                    let mut e = t.slice(head, b);
                    e.at += head;
                    e.ordinal = initial.len() as u32;
                    if t.at < head - EPS {
                        let env = e.envelope.as_mut().unwrap();
                        if let Some(prior) = initial.iter().find(|x| {
                            x.contacts == e.contacts
                                && (x.at + x.envelope.unwrap().duration - head).abs() < EPS
                                && (x.pitches[0] - e.pitches[0]).abs() < 0.02
                        }) {
                            let prev = prior.envelope.unwrap();
                            env.phase = (prev.phase
                                + prev.duration * (prev.from_hz + prev.end_hz) * 0.5)
                                .fract();
                        } else {
                            env.continued = false;
                            env.phase = 0.
                        }
                    }
                    initial.push(e)
                }
                c.events = initial;
                continue;
            }
            c.events = tones
                .iter()
                .filter(|t| t.overlaps(a, b))
                .enumerate()
                .map(|(index, t)| {
                    let mut e = t.slice(a, b);
                    e.ordinal = index as u32;
                    e
                })
                .collect();
        }
        Ok(())
    }
}

pub fn extend_silence(card: &mut PracticeCard, rest: f64) -> Result<(), String> {
    let seconds = match card.hold {
        PracticeHold::Beats(n) => n * 60. / f64::from(card.bpm),
        PracticeHold::Seconds(n) => n,
        _ => return Err("Rest requires a measured pair".into()),
    };
    if !card.events.iter().any(|e| e.envelope.is_some()) {
        card.events = materialize(card, 0., seconds)?
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let mut e = t.slice(0., seconds);
                e.ordinal = i as u32;
                e
            })
            .collect();
    }
    card.hold = PracticeHold::Seconds(seconds + rest);
    Ok(())
}

/// Bound a rehearsal excerpt without restarting notes where the internal
/// downbeat lies. The exterior edges are freshly attacked/released.
pub fn trim_to_change(card: &mut PracticeCard, seconds: f64, tail: bool) -> Result<(), String> {
    extend_silence(card, 0.)?;
    let PracticeHold::Seconds(end) = card.hold else {
        return Err("Missing passage time".into());
    };
    if end <= seconds {
        return Ok(());
    }
    let start = if tail { end - seconds } else { 0. };
    card.events.retain_mut(|e| {
        let Some(line) = e.envelope.as_mut() else {
            return false;
        };
        let a = e.at.max(start);
        let b = (e.at + line.duration).min(start + seconds);
        if b - a <= EPS {
            return false;
        }
        let slope = (line.end_hz - line.from_hz) / line.duration;
        line.end_hz = line.from_hz + slope * (b - e.at);
        line.from_hz += slope * (a - e.at);
        line.duration = b - a;
        if tail && (a - start).abs() < EPS {
            line.continued = false
        }
        if !tail && (b - seconds).abs() < EPS {
            line.continues = false
        }
        e.at = a - start;
        e.pitches = vec![line.end_hz as f32];
        true
    });
    card.hold = PracticeHold::Seconds(seconds);
    Ok(())
}
