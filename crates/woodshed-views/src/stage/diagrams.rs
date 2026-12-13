//! Small physical necks for the position strip, Set and transition endpoints.
//! Card contacts come from standalone playback, not every place a formula fits.
use super::*;
use woodshed_core::comparisons::{cells, pitch_class};

#[derive(Default)]
pub(super) struct Shape {
    pub count: usize,
    pub marks: BTreeMap<(usize, u8), bool>,
}
impl Shape {
    pub fn card(ui: &UiState, c: &Card) -> Self {
        let mut source = Set::default();
        source.cards.push(c.clone());
        let program = ui.stage.practice_program(&source, ui.transport.bpm);
        let root = cells(c).first().map(|n| n.pc);
        let count = woodshedding::card_shapes::ShapeContext {
            tuning: ui.stage.tuning(),
            fret_start: ui.stage.fret_start,
            fret_count: ui.stage.fret_count,
        }
        .resolve_card_tuning(c)
        .map_or(0, |t| t.string_count());
        let mut marks = BTreeMap::new();
        for event in &program.cards[0].events {
            for (i, &pos) in event.contacts.iter().enumerate() {
                marks.insert(
                    pos,
                    root.is_some() && event.pitches.get(i).map(|hz| pitch_class(*hz)) == root,
                );
            }
        }
        Self { count, marks }
    }
    pub fn diagram(&self) -> UiChild {
        let Some(start) = self
            .marks
            .keys()
            .map(|k| k.1)
            .min()
            .filter(|_| self.count > 0)
        else {
            return Box::new(el("div", text("·")).attr("class", "mini-empty"));
        };
        let end = self.marks.keys().map(|k| k.1).max().unwrap_or(start);
        let span = usize::from(end - start) + 1;
        let dx = 72. / span.max(4) as f32;
        let dy = 46. / self.count.max(4) as f32;
        let dot = dx.min(dy).clamp(2., 7.);
        let mut pieces: Vec<UiChild> = Vec::new();
        let mut draw = |class: &'static str, x: f32, y: f32, w: f32, h: f32| {
            pieces.push(Box::new(el("div", ()).attr("class", class).attr(
                "style",
                format!("left:{x:.1}px;top:{y:.1}px;width:{w:.1}px;height:{h:.1}px"),
            )))
        };
        for i in 0..self.count {
            draw("mini-wire", 4., 4. + dy * i as f32, 72., 1.);
        }
        for i in 0..=span.max(4) {
            draw(
                "mini-wire",
                4. + dx * i as f32,
                4.,
                1.,
                dy * (self.count - 1) as f32,
            );
        }
        for (&(s, f), &root) in &self.marks {
            if s >= self.count {
                continue;
            }
            draw(
                if root {
                    "mini-dot mini-root"
                } else {
                    "mini-dot"
                },
                4. + dx * (f32::from(f - start) + 0.5) - dot / 2.,
                4. + dy * (self.count - 1 - s) as f32 - dot / 2.,
                dot,
                dot,
            );
        }
        Box::new(el("div", pieces).attr("class", "mini-neck").attr(
            "aria-label",
            format!("{} strings, frets {start} to {end}", self.count),
        ))
    }
}
