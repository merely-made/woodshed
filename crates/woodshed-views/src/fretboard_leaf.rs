use sprigging::{ColorF, Leaf, PaintCx, Size, SizeHint};

pub const FRETBOARD_LEAF_KEY: u64 = 0x5753_4642;

pub const REHEARSAL_FRETBOARD_LEAF_KEY: u64 = 0x5753_4652;

const PAD: f32 = 6.0;
const OPEN_W: f32 = 30.0;
const FRET_W: f32 = 42.0;
const STRING_SP: f32 = 30.0;

#[derive(Clone, Copy)]
pub struct Dot {
    pub string_index: usize,
    pub fret: u8,
    pub is_root: bool,
    pub marked: bool,
    pub excluded: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MarkerStyle {
    Sharp,
    Rounded,
    Circle,
    Diamond,
}

impl MarkerStyle {
    pub fn from_name(name: &str) -> Self {
        match name {
            "Rounded" => Self::Rounded,
            "Circle" => Self::Circle,
            "Diamond" => Self::Diamond,
            _ => Self::Sharp,
        }
    }
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, radius: f32) -> sprigging::PathData {
    let r = radius.min(w / 2.0).min(h / 2.0);
    sprigging::Path::new()
        .move_to(x + r, y)
        .line_to(x + w - r, y)
        .quad_to(x + w, y, x + w, y + r)
        .line_to(x + w, y + h - r)
        .quad_to(x + w, y + h, x + w - r, y + h)
        .line_to(x + r, y + h)
        .quad_to(x, y + h, x, y + h - r)
        .line_to(x, y + r)
        .quad_to(x, y, x + r, y)
        .close()
        .build()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Horizontal,
    Vertical,
}

impl Orientation {
    pub fn from_name(name: &str) -> Self {
        match name {
            "Vertical" => Self::Vertical,
            _ => Self::Horizontal,
        }
    }
}

const C_STRING: ColorF = ColorF {
    r: 0.50,
    g: 0.52,
    b: 0.57,
    a: 0.7,
};
const C_WIRE: ColorF = ColorF {
    r: 0.30,
    g: 0.32,
    b: 0.37,
    a: 0.85,
};
const C_NUT: ColorF = ColorF {
    r: 0.56,
    g: 0.58,
    b: 0.63,
    a: 1.0,
};
const C_INLAY: ColorF = ColorF {
    r: 0.26,
    g: 0.28,
    b: 0.33,
    a: 1.0,
};
const C_NOTE: ColorF = ColorF {
    r: 0.34,
    g: 0.44,
    b: 0.58,
    a: 1.0,
};
const C_ROOT: ColorF = ColorF {
    r: 0.64,
    g: 0.52,
    b: 0.36,
    a: 1.0,
};
const C_ACTIVE: ColorF = ColorF {
    r: 0.97,
    g: 0.80,
    b: 0.44,
    a: 1.0,
};
const C_EXCLUDED: ColorF = ColorF {
    r: 0.28,
    g: 0.30,
    b: 0.35,
    a: 0.55,
};
const C_MARK: ColorF = ColorF {
    r: 0.42,
    g: 0.80,
    b: 0.94,
    a: 1.0,
};
const C_ROOT_RING: ColorF = ColorF {
    r: 0.95,
    g: 0.93,
    b: 0.86,
    a: 1.0,
};
const C_PATH: ColorF = ColorF {
    r: 0.93,
    g: 0.74,
    b: 0.42,
    a: 0.55,
};

pub const MARKER_W: f32 = FRET_W * 0.7;
pub const MARKER_H: f32 = STRING_SP * 0.62;

#[derive(Clone, Copy)]
pub struct BoardGeom {
    pub string_count: usize,
    pub fret_start: u8,
    pub fret_count: u8,
    pub orientation: Orientation,
}

impl BoardGeom {
    fn first_cell_fret(&self) -> f32 {
        self.fret_start.max(1) as f32
    }
    fn open_off(&self) -> f32 {
        if self.fret_start == 0 { OPEN_W } else { 0.0 }
    }
    fn cell_count(&self) -> f32 {
        (self.fret_count as f32 - self.first_cell_fret() + 1.0).max(0.0)
    }
    fn neck_len(&self) -> f32 {
        self.open_off() + self.cell_count() * FRET_W
    }
    fn cross_len(&self) -> f32 {
        self.string_count as f32 * STRING_SP
    }

    pub fn in_window(&self, fret: u8) -> bool {
        fret >= self.fret_start && fret <= self.fret_count
    }

    fn fret_axis(&self, fret: u8) -> f32 {
        if fret == 0 && self.fret_start == 0 {
            OPEN_W / 2.0
        } else {
            self.open_off() + (fret as f32 - self.first_cell_fret() + 0.5) * FRET_W
        }
    }
    fn wire_axis(&self, fret: u8) -> f32 {
        self.open_off() + (fret as f32 - self.first_cell_fret() + 1.0) * FRET_W
    }
    fn string_cross(&self, i: usize) -> f32 {
        let row = match self.orientation {
            Orientation::Horizontal => self.string_count.saturating_sub(1).saturating_sub(i),
            Orientation::Vertical => i,
        };
        row as f32 * STRING_SP + STRING_SP / 2.0
    }

    fn to_xy(&self, along: f32, cross: f32) -> (f32, f32) {
        match self.orientation {
            Orientation::Horizontal => (PAD + along, PAD + cross),
            Orientation::Vertical => (PAD + cross, PAD + along),
        }
    }

    pub fn note_pos(&self, i: usize, fret: u8) -> (f32, f32) {
        self.to_xy(self.fret_axis(fret), self.string_cross(i))
    }

    pub fn size(&self) -> (f32, f32) {
        let (along, cross) = (2.0 * PAD + self.neck_len(), 2.0 * PAD + self.cross_len());
        match self.orientation {
            Orientation::Horizontal => (along, cross),
            Orientation::Vertical => (cross, along),
        }
    }

    pub fn size_u32(&self) -> (u32, u32) {
        let (w, h) = self.size();
        (w.ceil() as u32, h.ceil() as u32)
    }

    pub fn marker_size(&self) -> (f32, f32) {
        match self.orientation {
            Orientation::Horizontal => (MARKER_W, MARKER_H),
            Orientation::Vertical => (MARKER_H, MARKER_W),
        }
    }
}

const INLAY_FRETS: [u8; 8] = [3, 5, 7, 9, 15, 17, 19, 21];
const OCTAVE_FRETS: [u8; 2] = [12, 24];

fn string_thickness(i: usize, n: usize) -> f32 {
    if n <= 1 {
        return 1.4;
    }
    let t = i as f32 / (n - 1) as f32;
    2.2 - t * 1.4
}

pub struct FretboardLeaf {
    note_ink: ColorF,
    root_ink: ColorF,
    string_count: usize,
    fret_start: u8,
    fret_count: u8,
    orientation: Orientation,
    distinguish_root: bool,
    dots: Vec<Dot>,
    marker_style: MarkerStyle,
    active: Vec<(usize, u8)>,
    path: Vec<(usize, u8)>,
    show_path: bool,
    size: Size,
    dirty: bool,
}

impl FretboardLeaf {
    pub fn new(
        string_count: usize,
        fret_start: u8,
        fret_count: u8,
        orientation: Orientation,
        distinguish_root: bool,
        dots: Vec<Dot>,
        marker_style: MarkerStyle,
    ) -> Self {
        let (w, h) = BoardGeom {
            string_count,
            fret_start,
            fret_count,
            orientation,
        }
        .size();
        Self {
            note_ink: C_NOTE,
            root_ink: C_ROOT,
            string_count,
            fret_start,
            fret_count,
            orientation,
            distinguish_root,
            dots,
            marker_style,
            active: Vec::new(),
            path: Vec::new(),
            show_path: false,
            size: Size {
                width: w,
                height: h,
            },
            dirty: true,
        }
    }

    pub(crate) fn themed(mut self, palette: &tinct::Palette) -> Self {
        let ink = |c: tinct::Srgb| ColorF {
            r: c.r as f32 / 255.,
            g: c.g as f32 / 255.,
            b: c.b as f32 / 255.,
            a: 1.,
        };
        self.note_ink = ink(palette.primary);
        self.root_ink = ink(palette.tertiary);
        self
    }
    fn geom(&self) -> BoardGeom {
        BoardGeom {
            string_count: self.string_count,
            fret_start: self.fret_start,
            fret_count: self.fret_count,
            orientation: self.orientation,
        }
    }

    pub fn set_active(&mut self, active: Option<(usize, u8)>) {
        self.set_active_contacts(active.as_slice());
    }

    pub fn set_active_contacts(&mut self, active: &[(usize, u8)]) {
        if self.active != active {
            self.active.clear();
            self.active.extend_from_slice(active);
            self.dirty = true;
        }
    }

    pub fn set_path(&mut self, path: Vec<(usize, u8)>, show: bool) {
        if self.show_path != show || self.path != path {
            self.path = path;
            self.show_path = show;
            self.dirty = true;
        }
    }
}

#[cfg(test)]
#[path = "fretboard_leaf/tests.rs"]
mod tests;

#[path = "fretboard_leaf/render.rs"]
mod render;
