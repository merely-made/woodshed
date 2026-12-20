use crate::tuning::Tuning;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ExerciseCategory {
    Chromatic,
    Spider,
    Trill,
    Ladder,
    XPattern,
    Pentatonic,
    StringPair,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExerciseStep {
    pub string_index: usize,
    pub fret: u8,
    pub finger: u8,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExerciseDirection {
    Ascending,
    Descending,
    Both,
}

#[derive(Copy, Clone, Debug)]
pub struct ExerciseParams {
    pub starting_fret: u8,
    pub direction: ExerciseDirection,
    pub trill_repeats: u8,
}

impl Default for ExerciseParams {
    fn default() -> Self {
        Self {
            starting_fret: 1,
            direction: ExerciseDirection::Both,
            trill_repeats: 8,
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub struct Exercise {
    pub name: &'static str,
    pub description: &'static str,
    pub category: ExerciseCategory,
    pub generator: fn(&Tuning, &ExerciseParams) -> Vec<ExerciseStep>,
}

impl Exercise {
    pub fn generate(&self, tuning: &Tuning, params: &ExerciseParams) -> Vec<ExerciseStep> {
        (self.generator)(tuning, params)
    }
}

pub fn catalog() -> &'static [Exercise] {
    CATALOG
}

pub fn catalog_in_category(category: ExerciseCategory) -> impl Iterator<Item = &'static Exercise> {
    catalog().iter().filter(move |e| e.category == category)
}

fn chromatic_1234(tuning: &Tuning, params: &ExerciseParams) -> Vec<ExerciseStep> {
    let n = tuning.string_count();
    let s = params.starting_fret;
    let mut steps = Vec::new();
    let asc = matches!(
        params.direction,
        ExerciseDirection::Ascending | ExerciseDirection::Both
    );
    let desc = matches!(
        params.direction,
        ExerciseDirection::Descending | ExerciseDirection::Both
    );

    if asc {
        for str_idx in 0..n {
            for f in 0u8..4 {
                steps.push(ExerciseStep {
                    string_index: str_idx,
                    fret: s + f,
                    finger: f + 1,
                });
            }
        }
    }
    if desc {
        for str_idx in (0..n).rev() {
            for f in (0u8..4).rev() {
                steps.push(ExerciseStep {
                    string_index: str_idx,
                    fret: s + f,
                    finger: f + 1,
                });
            }
        }
    }
    steps
}

fn spider_1324(tuning: &Tuning, params: &ExerciseParams) -> Vec<ExerciseStep> {
    let n = tuning.string_count();
    let s = params.starting_fret;
    let order_asc: [u8; 4] = [0, 2, 1, 3];
    let order_desc: [u8; 4] = [3, 1, 2, 0];
    let mut steps = Vec::new();
    let asc = matches!(
        params.direction,
        ExerciseDirection::Ascending | ExerciseDirection::Both
    );
    let desc = matches!(
        params.direction,
        ExerciseDirection::Descending | ExerciseDirection::Both
    );

    if asc {
        for str_idx in 0..n {
            for &offset in &order_asc {
                steps.push(ExerciseStep {
                    string_index: str_idx,
                    fret: s + offset,
                    finger: offset + 1,
                });
            }
        }
    }
    if desc {
        for str_idx in (0..n).rev() {
            for &offset in &order_desc {
                steps.push(ExerciseStep {
                    string_index: str_idx,
                    fret: s + offset,
                    finger: offset + 1,
                });
            }
        }
    }
    steps
}

fn trill_1_2(tuning: &Tuning, params: &ExerciseParams) -> Vec<ExerciseStep> {
    let n = tuning.string_count();
    let s = params.starting_fret;
    let reps = params.trill_repeats.max(1);
    let mut steps = Vec::new();
    let asc = matches!(
        params.direction,
        ExerciseDirection::Ascending | ExerciseDirection::Both
    );
    let desc = matches!(
        params.direction,
        ExerciseDirection::Descending | ExerciseDirection::Both
    );
    let do_string = |steps: &mut Vec<ExerciseStep>, str_idx: usize| {
        for _ in 0..reps {
            steps.push(ExerciseStep {
                string_index: str_idx,
                fret: s,
                finger: 1,
            });
            steps.push(ExerciseStep {
                string_index: str_idx,
                fret: s + 1,
                finger: 2,
            });
        }
    };
    if asc {
        for str_idx in 0..n {
            do_string(&mut steps, str_idx);
        }
    }
    if desc {
        for str_idx in (0..n).rev() {
            do_string(&mut steps, str_idx);
        }
    }
    steps
}

fn ladder(tuning: &Tuning, params: &ExerciseParams) -> Vec<ExerciseStep> {
    let n = tuning.string_count();
    let s = params.starting_fret;
    let mut steps = Vec::new();
    let asc = matches!(
        params.direction,
        ExerciseDirection::Ascending | ExerciseDirection::Both
    );
    let desc = matches!(
        params.direction,
        ExerciseDirection::Descending | ExerciseDirection::Both
    );

    if asc {
        for str_idx in 0..n {
            steps.push(ExerciseStep {
                string_index: str_idx,
                fret: s + str_idx as u8,
                finger: 0,
            });
        }
    }
    if desc {
        for str_idx in (0..n).rev() {
            steps.push(ExerciseStep {
                string_index: str_idx,
                fret: s + str_idx as u8,
                finger: 0,
            });
        }
    }
    steps
}

fn pentatonic_box_shift(tuning: &Tuning, params: &ExerciseParams) -> Vec<ExerciseStep> {
    let n = tuning.string_count();
    let s = params.starting_fret;
    let mut steps = Vec::new();
    let asc = matches!(
        params.direction,
        ExerciseDirection::Ascending | ExerciseDirection::Both
    );
    let desc = matches!(
        params.direction,
        ExerciseDirection::Descending | ExerciseDirection::Both
    );

    let box_offsets: [(u8, u8); 2] = [(0, 1), (3, 4)];
    let upper_offsets: [(u8, u8); 2] = [(0, 1), (2, 3)];

    let render_box = |steps: &mut Vec<ExerciseStep>, base: u8| {
        for str_idx in 0..n {
            let pattern = if str_idx == 0 {
                box_offsets
            } else {
                upper_offsets
            };
            for &(off, finger) in &pattern {
                steps.push(ExerciseStep {
                    string_index: str_idx,
                    fret: base + off,
                    finger,
                });
            }
        }
    };

    if asc {
        render_box(&mut steps, s);
        render_box(&mut steps, s + 3);
    }
    if desc {
        for &base in &[s + 3, s] {
            for str_idx in (0..n).rev() {
                let pattern = if str_idx == 0 {
                    box_offsets
                } else {
                    upper_offsets
                };
                for &(off, finger) in pattern.iter().rev() {
                    steps.push(ExerciseStep {
                        string_index: str_idx,
                        fret: base + off,
                        finger,
                    });
                }
            }
        }
    }
    steps
}

fn two_string_climb(tuning: &Tuning, params: &ExerciseParams) -> Vec<ExerciseStep> {
    let n = tuning.string_count();
    if n < 2 {
        return Vec::new();
    }
    let s = params.starting_fret;
    let mut steps = Vec::new();
    let asc = matches!(
        params.direction,
        ExerciseDirection::Ascending | ExerciseDirection::Both
    );
    let desc = matches!(
        params.direction,
        ExerciseDirection::Descending | ExerciseDirection::Both
    );
    let reps = 4u8;
    let do_pair = |steps: &mut Vec<ExerciseStep>, lower: usize, upper: usize, base: u8| {
        for i in 0..reps {
            let f = base + i;
            steps.push(ExerciseStep {
                string_index: lower,
                fret: f,
                finger: 1,
            });
            steps.push(ExerciseStep {
                string_index: lower,
                fret: f + 1,
                finger: 2,
            });
            steps.push(ExerciseStep {
                string_index: upper,
                fret: f,
                finger: 1,
            });
            steps.push(ExerciseStep {
                string_index: upper,
                fret: f + 1,
                finger: 2,
            });
        }
    };
    if asc {
        do_pair(&mut steps, 0, 1, s);
    }
    if desc {
        for i in (0..reps).rev() {
            let f = s + i;
            steps.push(ExerciseStep {
                string_index: 1,
                fret: f + 1,
                finger: 2,
            });
            steps.push(ExerciseStep {
                string_index: 1,
                fret: f,
                finger: 1,
            });
            steps.push(ExerciseStep {
                string_index: 0,
                fret: f + 1,
                finger: 2,
            });
            steps.push(ExerciseStep {
                string_index: 0,
                fret: f,
                finger: 1,
            });
        }
    }
    steps
}

fn x_pattern(tuning: &Tuning, params: &ExerciseParams) -> Vec<ExerciseStep> {
    let n = tuning.string_count();
    let s = params.starting_fret;
    let mut steps = Vec::new();
    let mut low = 0usize;
    let mut high = n - 1;
    let mut fret_offset: u8 = 0;
    while low <= high {
        steps.push(ExerciseStep {
            string_index: low,
            fret: s + fret_offset,
            finger: (fret_offset + 1).min(4),
        });
        if low != high {
            steps.push(ExerciseStep {
                string_index: high,
                fret: s + fret_offset,
                finger: (fret_offset + 1).min(4),
            });
        }
        if high == 0 {
            break;
        }
        low += 1;
        high -= 1;
        fret_offset = (fret_offset + 1) % 4;
    }
    steps
}

static CATALOG: &[Exercise] = &[
    Exercise {
        name: "Chromatic 1-2-3-4",
        description: "Each string ascending fingers 1, 2, 3, 4 across four \
                      consecutive frets, then descending. The canonical \
                      warmup.",
        category: ExerciseCategory::Chromatic,
        generator: chromatic_1234,
    },
    Exercise {
        name: "Spider 1-3-2-4",
        description: "Same four-fret position as chromatic, but the finger \
                      order is 1, 3, 2, 4 ascending and the reverse \
                      descending. Builds independence between adjacent \
                      fingers.",
        category: ExerciseCategory::Spider,
        generator: spider_1324,
    },
    Exercise {
        name: "Trill 1-2",
        description: "Alternate fingers 1 and 2 (adjacent frets) on each \
                      string. Builds finger speed and even tone.",
        category: ExerciseCategory::Trill,
        generator: trill_1_2,
    },
    Exercise {
        name: "Ladder",
        description: "Diagonal staircase across strings — one fret up per \
                      string. Trains string crossing and position shifts.",
        category: ExerciseCategory::Ladder,
        generator: ladder,
    },
    Exercise {
        name: "X-Pattern",
        description: "Alternates between outer and inner strings, working \
                      inward. Trains wide string skips.",
        category: ExerciseCategory::XPattern,
        generator: x_pattern,
    },
    Exercise {
        name: "Pentatonic Box Shift",
        description: "Pebber Brown: play box-1 minor pentatonic shape, \
                      then shift up a minor third (3 frets) and repeat. \
                      Builds shape recognition and position shifting.",
        category: ExerciseCategory::Pentatonic,
        generator: pentatonic_box_shift,
    },
    Exercise {
        name: "Two-String Climb",
        description: "Pebber Brown: four-note pattern confined to two \
                      adjacent strings, climbing up the neck one fret \
                      per repetition. Picking + string-crossing drill.",
        category: ExerciseCategory::StringPair,
        generator: two_string_climb,
    },
];

#[cfg(test)]
mod tests;
