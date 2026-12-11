//! The two composite paint leaves and the Related palette.

use sprigging::{Leaf, PaintCx, Size, SizeHint};

/// A frozen shared ambient frame beneath the interactive session graph.
/// Only the graph publishes accessibility or accepts events. Both shared
/// simulations currently emit rectangles, resized here to the actual leaf box
/// without coupling their coordinates to the graph camera.
pub(super) struct OverviewAmbientLeaf {
    pub(super) graph: sprigging::GraphCanvas,
    pub(super) ambient: Vec<sprigging::PaintCmd>,
    pub(super) source_size: Size,
}

impl Leaf for OverviewAmbientLeaf {
    fn accessibility(&self, node: &mut accesskit::Node) {
        self.graph.accessibility(node);
    }

    fn measure(&mut self, known: SizeHint, available: SizeHint) -> Size {
        self.graph.measure(known, available)
    }

    fn paint(&mut self, cx: &mut PaintCx<'_>) {
        let size = cx.size();
        let sx = size.width / self.source_size.width.max(1.0);
        let sy = size.height / self.source_size.height.max(1.0);
        cx.push_clip_rect(0.0, 0.0, size.width, size.height);
        for command in &self.ambient {
            let mut command = command.clone();
            if let sprigging::PaintCmd::DrawRect(rect) = &mut command {
                let bounds = &mut rect.placement.bounds;
                bounds.min.x *= sx;
                bounds.max.x *= sx;
                bounds.min.y *= sy;
                bounds.max.y *= sy;
            }
            cx.emit(command);
        }
        cx.pop_clip();
        self.graph.paint(cx);
    }

    fn event(&mut self, event: &sprigging::LeafEvent) -> Option<sprigging::LeafAction> {
        self.graph.event(event)
    }

    fn paint_dirty(&self) -> bool {
        self.graph.paint_dirty()
    }

    fn layout_dirty(&self) -> bool {
        self.graph.layout_dirty()
    }
}

pub(super) struct StageGuideSegment {
    pub(super) a: (f32, f32),
    pub(super) b: (f32, f32),
    pub(super) active: bool,
}

pub(super) struct StageGuidesLeaf {
    pub(super) graph: sprigging::GraphCanvas,
    pub(super) segments: Vec<StageGuideSegment>,
    pub(super) viewport: cambium::GraphViewport,
    pub(super) inset: f32,
}

impl Leaf for StageGuidesLeaf {
    fn accessibility(&self, node: &mut accesskit::Node) {
        self.graph.accessibility(node);
    }

    fn measure(&mut self, known: SizeHint, available: SizeHint) -> Size {
        self.graph.measure(known, available)
    }

    fn paint(&mut self, cx: &mut PaintCx<'_>) {
        let size = cx.size();
        cx.push_clip_rect(0.0, 0.0, size.width, size.height);
        let color = sprigging::ColorF {
            r: 0.47,
            g: 0.53,
            b: 0.70,
            a: 0.28,
        };
        let active_color = sprigging::ColorF {
            r: 0.93,
            g: 0.70,
            b: 0.28,
            a: 0.72,
        };
        for segment in &self.segments {
            let a = self.viewport.project(segment.a, size, self.inset);
            let b = self.viewport.project(segment.b, size, self.inset);
            cx.stroke_path(
                sprigging::Path::polyline(&[a, b]),
                sprigging::round_stroke(
                    if segment.active { active_color } else { color },
                    if segment.active { 2.0 } else { 1.0 },
                ),
            );
        }
        cx.pop_clip();
        self.graph.paint(cx);
    }

    fn event(&mut self, event: &sprigging::LeafEvent) -> Option<sprigging::LeafAction> {
        self.graph.event(event)
    }

    fn paint_dirty(&self) -> bool {
        self.graph.paint_dirty()
    }

    fn layout_dirty(&self) -> bool {
        self.graph.layout_dirty()
    }
}

/// The product palette for a Related node kind. Lives host-side so Cambium's
/// graph component stays palette-neutral; the same mapping drove the old glyph.
pub(super) fn related_kind_color(kind: &str) -> sprigging::ColorF {
    let quiet = kind.starts_with("context:");
    let base = kind
        .strip_prefix("staged:")
        .or_else(|| kind.strip_prefix("context:"))
        .unwrap_or(kind);
    let [r, g, b] = match base {
        "Scale" => [0.30, 0.67, 0.76],
        "Chord" => [0.91, 0.38, 0.25],
        "Arpeggio" => [0.70, 0.46, 0.86],
        "Progression" => [0.91, 0.68, 0.28],
        "Exercise" => [0.40, 0.72, 0.42],
        _ => [0.72, 0.74, 0.78],
    };
    let scale = if quiet { 0.62 } else { 1.0 };
    sprigging::ColorF {
        r: r * scale,
        g: g * scale,
        b: b * scale,
        a: if quiet { 0.58 } else { 1.0 },
    }
}
