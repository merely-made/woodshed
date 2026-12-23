use super::*;
use cambium::text_field_typed;
use woodshed_core::{PracticeHold, PracticeProgram, working_sets::WorkingSetId};
use woodshedding::{
    identity::{LineId, VersionId},
    passage::*,
};

mod controls;
mod inspection;
#[cfg(test)]
mod tests;
pub(super) use controls::panel;

pub(super) fn button(label: impl Into<String>, f: impl Fn(&mut UiState) + 'static) -> UiChild {
    Box::new(clickable(
        el("button", text(label.into())).attr("class", "t-btn"),
        move |u: &mut UiState, _| f(u),
    ))
}
pub(super) fn row(children: Vec<UiChild>) -> UiChild {
    Box::new(el("div", children).attr("class", "cmp-tools"))
}
fn caption(t: impl Into<String>) -> UiChild {
    Box::new(el("div", text(t.into())).attr("class", "cmp-caption"))
}

impl UiState {
    pub(crate) fn passage_name(&self) -> Option<&TextInput> {
        self.desk.draft.as_ref().map(|draft| &draft.name)
    }
    pub(crate) fn passage_name_mut(&mut self) -> Option<&mut TextInput> {
        self.desk.draft.as_mut().map(|draft| &mut draft.name)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Page {
    #[default]
    Inspect,
    Write,
    Practise,
}
#[derive(Default)]
pub(super) struct Desk {
    draft: Option<Draft>,
    page: Page,
    neck: bool,
    undo: Option<(WorkingSetId, Vec<Transition>, Vec<Transition>)>,
    pub(super) epoch: Option<u64>,
    pub(super) snapshot: Option<String>,
    pub(super) marks: Vec<Mark>,
    attempts: BTreeSet<usize>,
    pub(super) heard: BTreeSet<usize>,
    message: String,
}
#[derive(Clone)]
pub(super) struct Mark {
    pub pair: Pair,
    pub version: Option<VersionId>,
    pub name: String,
    pub until: f64,
    pub pass: usize,
    pub destination: usize,
}
struct Draft {
    owner: WorkingSetId,
    original: Option<Transition>,
    pair: Pair,
    endpoints: String,
    version: Version,
    name: TextInput,
    line: usize,
    step: u32,
    length: u32,
    attack: Attack,
    value: u8,
    alter: i8,
    octave: i8,
    compare: Vec<Option<VersionId>>,
    passes: usize,
    rest: u8,
    returning: bool,
    tempo: u16,
    manual: [u8; 2],
    lead: u8,
    landing: u8,
    solo: bool,
}
fn endpoints(set: &Set, p: Pair) -> String {
    serde_json::to_string(&(set.card(p.from), set.card(p.to))).unwrap_or_default()
}
fn blank_line() -> Line {
    Line {
        id: LineId::fresh(),
        part: Part::String(0),
        binding: Binding::Contact,
        events: vec![],
    }
}
impl Draft {
    fn load(&mut self, v: Version) {
        self.line = 0;
        self.step = 0;
        self.name = TextInput::new(v.name.clone());
        self.version = v;
    }
    fn updated(&self) -> Version {
        let mut v = self.version.clone();
        v.name = self.name.text().trim().into();
        v.lines.retain(|l| !l.events.is_empty());
        v
    }
    fn select_part(&mut self, part: Part) {
        if let Some(index) = self.version.lines.iter().position(|l| l.part == part) {
            self.line = index;
        } else if self.line().events.is_empty() {
            self.line().part = part;
        } else {
            let mut line = blank_line();
            line.part = part;
            self.line = self.version.lines.len();
            self.version.lines.push(line);
        }
        self.value = match self.line().binding {
            Binding::Contact => 0,
            Binding::Degree(_) => 1,
            Binding::Pitch => 60,
        };
    }
    fn line(&mut self) -> &mut Line {
        &mut self.version.lines[self.line]
    }
    fn enter(&mut self, note: Note) {
        let e = Event {
            at: self.step,
            length: self.length,
            note,
            attack: if note == Note::Rest {
                Attack::Pick
            } else {
                self.attack
            },
        };
        let l = self.line();
        l.events.retain(|old| old.at != e.at);
        l.events.push(e);
        l.events.sort_by_key(|e| e.at);
        self.step = self.step.saturating_add(self.length);
    }
    fn limit(&self) -> u32 {
        match self.version.span {
            Span::Fit { tail, head } => tail + head,
            Span::Insert { length, .. } => length,
        }
    }
    fn check(&self, ui: &UiState) -> Result<(), String> {
        if self.owner != ui.working_sets.active_id
            || self.endpoints != endpoints(&ui.set, self.pair)
            || ui
                .set
                .transition(self.original.as_ref().map_or(self.pair, |t| t.pair))
                != self.original.as_ref()
        {
            return Err("Set, Cards or versions changed. Reopen this pair.".into());
        }
        Ok(())
    }
    fn proposed(&self) -> Transition {
        let mut next = self.original.clone().unwrap_or(Transition {
            pair: self.pair,
            versions: vec![],
            selected: None,
        });
        next.pair = self.pair;
        next
    }
    fn run(
        &self,
        ui: &UiState,
        choices: &[Option<Version>],
        drill: bool,
    ) -> Result<(PracticeProgram, Vec<Mark>), String> {
        self.check(ui)?;
        let a = ui.set.card(self.pair.from).ok_or("Missing departure")?;
        let b = ui.set.card(self.pair.to).ok_or("Missing destination")?;
        let back = ui
            .set
            .transition(self.pair.reversed())
            .and_then(Transition::active);
        let play_return = drill && self.returning;
        if play_return && back.is_none() {
            return Err("Write and select the return passage first".into());
        }
        let count = if drill {
            self.passes.max(choices.len())
        } else {
            1
        };
        let mut source = Set::default();
        let mut edges = vec![];
        let mut marks = vec![];
        for k in 0..count {
            let i = source.cards.len();
            source.cards.extend([a.clone(), b.clone()]);
            let v = choices[k % choices.len()].as_ref();
            let mut edge = |p: Pair, j: usize, v: Option<&Version>| {
                let until = match v.map(|v| v.span) {
                    Some(Span::Fit { head, .. }) => {
                        f64::from(head) * 60. / f64::from(v.unwrap().grid) / f64::from(self.tempo)
                    },
                    _ => 0.,
                };
                marks.push(Mark {
                    pair: p,
                    version: v.map(|v| v.id),
                    name: v.map_or("Direct".into(), |v| v.name.clone()),
                    until,
                    pass: k + 1,
                    destination: j,
                });
            };
            edge(self.pair, i + 1, v);
            if let Some(v) = v {
                edges.push((i, i + 1, v))
            }
            if play_return {
                edge(self.pair.reversed(), i + 2, back);
                edges.push((i + 1, i + 2, back.unwrap()));
            }
        }
        if play_return {
            source.cards.push(a.clone())
        }
        let mut program = ui.stage.practice_program(&source, self.tempo as f32);
        for c in &mut program.cards {
            if let Some(e) = &c.unavailable {
                return Err(e.clone());
            }
            c.bpm = self.tempo as f32;
            if matches!(c.hold, PracticeHold::Manual { .. }) {
                let n = f64::from(self.manual[usize::from(c.card.id == b.id)]);
                c.hold = PracticeHold::Beats(n);
                let len = c.events.len().max(1) as f64;
                for e in &mut c.events {
                    e.at = n * f64::from(e.ordinal) / len
                }
            }
        }
        ui.stage.resolve_edges(&mut program, &edges)?;
        if self.solo && !drill && choices[0].is_some() {
            let version = &self.version;
            let part = version.lines[self.line].part;
            if let Part::String(string) = part {
                for c in &mut program.cards {
                    c.events
                        .retain(|e| e.contacts.iter().any(|x| x.0 == string))
                }
            } else {
                return Err("Choose a string to audition in isolation".into());
            }
        }
        if drill && (self.lead > 0 || self.landing > 0) {
            for (i, c) in program.cards.iter_mut().enumerate() {
                let first = i % 2 == 0;
                if play_return && i > 0 && i + 1 < 2 * count + 1 {
                    continue;
                }
                let beats = if first && i != 2 * count {
                    self.lead
                } else {
                    self.landing
                };
                if beats == 0 {
                    continue;
                }
                let basis = 60. / f64::from(c.bpm);
                let mut seconds = f64::from(beats) * basis;
                for &(from, to, v) in &edges {
                    match v.span {
                        Span::Fit { tail, head } => {
                            let n = if from == i {
                                tail
                            } else if to == i {
                                head
                            } else {
                                0
                            };
                            seconds = seconds.max(f64::from(n) * basis / f64::from(v.grid))
                        },
                        Span::Insert { length, bpm, .. } if from == i => {
                            seconds += f64::from(length) * 60. / f64::from(bpm) / f64::from(v.grid)
                        },
                        _ => {},
                    }
                }
                woodshed_core::practice_clock::trim_to_change(c, seconds, first && i != 2 * count)?;
            }
        }
        if drill && !play_return && self.rest > 0 {
            for c in program.cards.iter_mut().skip(1).step_by(2).take(count - 1) {
                let rest = f64::from(self.rest) * 60. / f64::from(self.tempo);
                woodshed_core::practice_clock::extend_silence(c, rest)?;
            }
        }
        Ok((program, marks))
    }
}
impl UiState {
    pub(super) fn editing_pair(&self) -> Option<Pair> {
        self.desk
            .draft
            .as_ref()
            .filter(|d| d.owner == self.working_sets.active_id)
            .map(|d| d.pair)
    }
    pub(super) fn write_contact(&mut self, s: usize, f: u8) -> bool {
        if !self.desk.neck {
            return false;
        }
        let Some(d) = self
            .desk
            .draft
            .as_mut()
            .filter(|d| d.owner == self.working_sets.active_id)
        else {
            return false;
        };
        if d.line().binding != Binding::Contact {
            return false;
        }
        d.select_part(Part::String(s));
        if d.line().binding != Binding::Contact {
            self.desk.message = "Choose Contact to enter frets on this string.".into();
            return true;
        }
        d.enter(Note::Fret(f));
        true
    }
    pub(super) fn open_change(&mut self, pair: Pair) {
        self.desk.page = Page::Inspect;
        let original = self.set.transition(pair).cloned();
        let mut version = original
            .as_ref()
            .and_then(Transition::active)
            .cloned()
            .unwrap_or_else(|| Version {
                id: VersionId::fresh(),
                name: "New passage".into(),
                span: Span::Fit { tail: 4, head: 0 },
                grid: 2,
                replace_all: false,
                lines: vec![blank_line()],
            });
        if version.lines.is_empty() {
            version.lines.push(blank_line())
        }
        self.desk.message.clear();
        self.desk.neck = false;
        self.desk.draft = Some(Draft {
            owner: self.working_sets.active_id,
            pair,
            endpoints: endpoints(&self.set, pair),
            original,
            name: TextInput::new(version.name.clone()),
            version,
            line: 0,
            step: 0,
            length: 1,
            attack: Attack::Pick,
            value: 0,
            alter: 0,
            octave: 3,
            compare: vec![],
            passes: 2,
            rest: 0,
            returning: false,
            tempo: self.transport.bpm.round().clamp(1., 999.) as u16,
            manual: [4, 4],
            lead: 0,
            landing: 0,
            solo: false,
        });
    }
    fn commit_change(&mut self, save: bool, select: bool) -> Result<(), String> {
        let d = self.desk.draft.as_ref().ok_or("Choose a pair")?;
        d.check(self)?;
        let mut next = d.proposed();
        let v = d.updated();
        if save {
            d.run(self, &[Some(v.clone())], false)?;
            next.versions.retain(|old| old.id != v.id);
            next.versions.push(v.clone());
        }
        if select {
            next.selected = if save { Some(v.id) } else { None }
        }
        let pair = d.pair;
        let old = self.set.transitions.clone();
        self.set.replace_transition(d.original.as_ref(), next)?;
        self.desk.undo = Some((
            self.working_sets.active_id,
            old,
            self.set.transitions.clone(),
        ));
        let page = self.desk.page;
        self.open_change(pair);
        self.desk.page = page;
        if save {
            self.desk.draft.as_mut().unwrap().load(v)
        }
        Ok(())
    }
    fn run_change(&mut self, drill: bool, direct: bool) -> Result<(), String> {
        if !self.practice_clock_managed {
            return Err("This host does not provide the practice audio clock".into());
        }
        let d = self.desk.draft.as_ref().ok_or("Choose a pair")?;
        let choices = if direct
            || (drill
                && d.compare.is_empty()
                && d.version.lines.iter().all(|l| l.events.is_empty()))
        {
            vec![None]
        } else if drill && !d.compare.is_empty() {
            d.compare
                .iter()
                .map(|id| {
                    d.original
                        .as_ref()
                        .and_then(|t| t.versions.iter().find(|v| Some(v.id) == *id))
                        .cloned()
                })
                .collect()
        } else {
            vec![Some(d.updated())]
        };
        let (program, marks) = d.run(self, &choices, drill)?;
        self.stop_rehearsal();
        self.begin_managed_rehearsal();
        self.desk.epoch = Some(self.rehearsal_epoch);
        self.desk.marks = if drill { marks } else { vec![] };
        self.desk.attempts.clear();
        self.desk.heard.clear();
        self.desk.snapshot = serde_json::to_string(&(&self.set.cards, &self.set.transitions)).ok();
        self.rehearsal_clock_program = Some(program);
        self.rehearsal_clock_start_cursor = 0;
        Ok(())
    }
    pub fn pair_running(&self) -> bool {
        self.rehearsal_running && self.desk.epoch == Some(self.rehearsal_epoch)
    }
    pub(super) fn track_landing(&mut self, index: usize, seconds: f64) {
        if !self.pair_running() {
            return;
        }
        for m in &self.desk.marks {
            let started =
                m.destination == index + 1 && seconds == 0. && self.desk.attempts.insert(index);
            let landed =
                m.destination == index && seconds >= m.until && self.desk.heard.insert(index);
            if started || landed {
                if let (Some(owner), Some(card)) = (
                    self.rehearsal_owner,
                    self.rehearsal_clock_program
                        .as_ref()
                        .and_then(|p| p.cards.get(index)),
                ) {
                    self.practice_history.passages.push(
                        woodshed_core::history::PassageObservation {
                            owner,
                            pair: m.pair,
                            version: m.version,
                            at_ms: self.now_ms,
                            pass: m.pass,
                            landed,
                            bpm: card.bpm,
                            contacts: card
                                .events
                                .iter()
                                .flat_map(|e| e.contacts.iter().copied())
                                .collect(),
                        },
                    )
                }
            }
            if landed {
                self.desk.message = format!(
                    "Pass {} · {} · {} → {} · {} landed",
                    m.pass,
                    m.name,
                    self.rehearsal_set()
                        .card(m.pair.from)
                        .map_or("?", |c| &c.label),
                    self.rehearsal_set()
                        .card(m.pair.to)
                        .map_or("?", |c| &c.label),
                    self.desk
                        .marks
                        .iter()
                        .filter(|x| x.pair == m.pair
                            && x.version == m.version
                            && self.desk.heard.contains(&x.destination))
                        .count()
                );
            }
        }
    }
}
