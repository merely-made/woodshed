//! Musical instructions on an ordered pair of occurrences. Only the enclosing Set owns them.
use crate::{
    identity::{CardId, LineId, VersionId},
    rehearsal::Set,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub pattern: String,
    pub revision: u16,
    pub contacts: Vec<(usize, u8)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Pair {
    pub from: CardId,
    pub to: CardId,
}
impl Pair {
    pub fn reversed(self) -> Self {
        Self {
            from: self.to,
            to: self.from,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    pub pair: Pair,
    pub versions: Vec<Version>,
    pub selected: Option<VersionId>,
}
impl Transition {
    pub fn active(&self) -> Option<&Version> {
        self.versions.iter().find(|v| Some(v.id) == self.selected)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Span {
    Fit {
        tail: u32,
        head: u32,
    },
    Insert {
        length: u32,
        bpm: u16,
        beats_per_bar: u8,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub id: VersionId,
    pub name: String,
    /// Subdivisions per quarter. Event offsets run from the start of the edit.
    pub grid: u16,
    pub span: Span,
    pub replace_all: bool,
    pub lines: Vec<Line>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Part {
    String(usize),
    Voice { event: u32, tone: usize },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reference {
    From,
    To,
    Key(u8),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Binding {
    Contact,
    Pitch,
    Degree(Reference),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub id: LineId,
    pub part: Part,
    pub binding: Binding,
    pub events: Vec<Event>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Note {
    Rest,
    Fret(u8),
    Open,
    Midi(u8),
    Degree { number: u8, alter: i8, octave: i8 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Attack {
    Pick,
    Tie,
    Slide,
    Hammer,
    Pull,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub at: u32,
    pub length: u32,
    pub note: Note,
    pub attack: Attack,
}
impl Version {
    pub fn validate(&self) -> Result<(), String> {
        if !self.id.is_assigned()
            || self.name.trim().is_empty()
            || self.name.len() > 128
            || self.grid == 0
            || self.grid > 9600
            || self.lines.is_empty()
            || self.lines.len() > 128
        {
            return Err("Check version identity, name, subdivision and lines".into());
        }
        let limit = match self.span {
            Span::Fit { tail, head } => tail.checked_add(head),
            Span::Insert {
                length,
                bpm: 1..=999,
                beats_per_bar: 1..=32,
            } => Some(length),
            _ => None,
        }
        .filter(|n| *n > 0 && *n <= u32::from(self.grid) * 1024)
        .ok_or("Check the length, meter and tempo")?;
        let mut ids = BTreeSet::new();
        for l in &self.lines {
            if !l.id.is_assigned()
                || !ids.insert(l.id)
                || l.events.is_empty()
                || l.events.len() > 4096
                || matches!(l.binding, Binding::Degree(Reference::Key(12..)))
            {
                return Err("Missing or invalid line, key or event list".into());
            }
            let mut end = 0;
            for e in &l.events {
                if e.length == 0
                    || e.at < end
                    || e.at.checked_add(e.length).is_none_or(|x| x > limit)
                {
                    return Err(format!(
                        "Check {:?}: overlapping or out-of-window event",
                        l.part
                    ));
                }
                end = e.at + e.length;
                let ok = match (e.note, l.binding, l.part) {
                    (Note::Rest, _, _) => e.attack == Attack::Pick,
                    (Note::Midi(0..=127), Binding::Pitch, _)
                    | (Note::Open | Note::Fret(_), Binding::Contact, Part::String(_))
                    | (
                        Note::Degree {
                            number: 1..=35,
                            alter: -4..=4,
                            octave: -1..=9,
                        },
                        Binding::Degree(_),
                        _,
                    ) => true,
                    _ => false,
                };
                if !ok {
                    return Err(format!("Check note and binding on {:?}", l.part));
                }
            }
        }
        Ok(())
    }
}
impl Set {
    pub fn transition(&self, pair: Pair) -> Option<&Transition> {
        self.transitions.iter().find(|t| t.pair == pair)
    }
    pub fn validate_passages(&self) -> Result<(), String> {
        let mut pairs = BTreeSet::new();
        if self.transitions.len() > 4096 {
            return Err("Too many transitions".into());
        }
        for c in &self.cards {
            if c.setting.position.as_ref().is_some_and(|p| {
                p.revision == 0
                    || p.pattern.is_empty()
                    || p.pattern.len() > 128
                    || p.contacts.is_empty()
                    || p.contacts.len() > 4096
            }) {
                return Err("Invalid saved position".into());
            }
        }
        for t in &self.transitions {
            let p = t.pair;
            if !pairs.insert(p)
                || !p.from.is_assigned()
                || !p.to.is_assigned()
                || p.from == p.to
                || t.versions.len() > 128
            {
                return Err("Invalid or duplicate transition".into());
            }
            let mut ids = BTreeSet::new();
            for v in &t.versions {
                v.validate()?;
                if !ids.insert(v.id) {
                    return Err("Duplicate version identity".into());
                }
            }
            if t.selected.is_some() && t.active().is_none() {
                return Err("Unknown selected passage".into());
            }
        }
        Ok(())
    }
    pub fn replace_transition(
        &mut self,
        old: Option<&Transition>,
        new: Transition,
    ) -> Result<(), String> {
        let key = old.map_or(new.pair, |t| t.pair);
        if self.transition(key) != old || (key != new.pair && self.transition(new.pair).is_some()) {
            return Err("Transition changed or destination occupied".into());
        }
        if self.card(new.pair.from).is_none() || self.card(new.pair.to).is_none() {
            return Err("Missing endpoint: reassign the pair".into());
        }
        let mut next = self.clone();
        next.transitions.retain(|t| t.pair != key);
        next.transitions.push(new);
        next.validate_card_ids()?;
        *self = next;
        Ok(())
    }
}
