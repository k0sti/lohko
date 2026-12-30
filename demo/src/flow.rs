//! The generator of the huge terrain as a flow of steps, for people: what each does as
//! a function, and what comes out of it along a line on the ground. The numbers come
//! from the generator itself (see [`Terrain::cut`]).

use crate::{
    landscape::{Cut, HEIGHTS, Terrain},
    params::{BANDS, Biome, Param, Params},
    terrain::SEA_METRES,
};

pub struct Card {
    pub title: &'static str,
    /// What it does. `{key}` stands for a setting, and `{@key}` for one of the biome at
    /// the place.
    pub formula: &'static str,
    pub says: &'static str,
    /// Column, row and columns taken, of [`COLUMNS`].
    pub at: [u8; 3],
    pub shows: Shows,
}

/// What a card draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    /// How far places are bent, in metres.
    Bend,
    /// Temperature and moisture, with biomes on the strip.
    Climate,
    /// The spectrum at the place.
    Waves,
    /// Height before and after step `n` of the generator, with its share on the strip.
    Height(usize),
    /// Everything between air and ground.
    Ground,
}

pub const COLUMNS: u8 = 4;
/// Points along the line.
pub const SAMPLES: usize = 160;

const fn card(
    title: &'static str,
    at: [u8; 3],
    shows: Shows,
    formula: &'static str,
    says: &'static str,
) -> Card {
    Card {
        title,
        formula,
        says,
        at,
        shows,
    }
}

/// In the order of the flow. The first three feed the others.
#[rustfmt::skip]
pub const CARDS: [Card; 13] = [
    card("Place", [0, 0, 1], Shows::Bend,
        "x' = x ÷ (size {size} {shift})\nseed {seed}",
        "The world is stretched around the start. Large features are also bent, which hides that they come from a grid. The curve is how far."),
    card("Climate", [1, 0, 2], Shows::Climate,
        "temperature = 0.56 + {temperature} + waves of 655 to 82 km\nmoisture = 0.5 + {moisture} + waves of 459 to 57 km",
        "Together they decide the biome, and where dunes, plateaus and pools can be. The strip shows biomes."),
    card("Waves", [3, 0, 1], Shows::Waves,
        "waves = Σ noise(x' ÷ length)\n            · height · bar³",
        "Each wave is half as long as the one before, and about half as high. The bars are the terrain spectrum, with those of the biome here."),
    card("Land", [0, 1, 1], Shows::Height(0),
        "h = shore(0.12 + {land}\n      + waves of 524 to 4 km)",
        "A curve turns the waves into deep sea, shore, lowland and highland."),
    card("+ Hills", [1, 1, 1], Shows::Height(1),
        "h + {hills} · {@relief} · 25 to 215 m\n   · waves of 3 km to 1.5 m",
        "Higher where the land is rough, lower at coasts, on dunes and by volcanoes. The strip shows how much."),
    card("+ Mountains", [2, 1, 1], Shows::Height(2),
        "h + {mountains} · {@relief} · 3600 m\n   · crests of 16 km to 8 m",
        "A crest is (1 − |noise|)²: sharp where the noise crosses zero. Mountains stand only in ranges, shown on the strip."),
    card("+ Dunes", [3, 1, 1], Shows::Height(3),
        "h + {dunes} · dry · (60 m · crest\n   of 620 m + 14 m · crest of 140 m)",
        "Long crests across the wind, where it is hot and dry."),
    card("Plateaus", [0, 2, 1], Shows::Height(4),
        "steps of 45 m (h + {red-rock} · 420 m\n   · waves), areas {red-rock-size}",
        "Red rock: raised ground, cut into terraces."),
    card("Rivers", [1, 2, 1], Shows::Height(5),
        "min(h, valley) − {rivers} · 11 m\nvalleys {river-size} wide",
        "Rivers run where a noise crosses zero. The strip shows their valleys. The bed is cut only where samples are close enough."),
    card("Pools", [2, 2, 1], Shows::Height(6),
        "{swamps} · wet: 0.7 m + 2.6 m · waves\npools {swamp-size} wide",
        "Wet lowland is levelled to just over the sea, so that waves make pools."),
    card("+ Volcanoes", [3, 2, 1], Shows::Height(7),
        "h + {volcano-height} · 3400 m · (1 − r)²\n{volcanoes} % of places, {volcano-size} wide",
        "Cones with a lava lake. r is the distance from the middle, 1 at the foot."),
    card("× Height", [0, 3, 1], Shows::Height(8),
        "h · {height} {shift}\nlevel in {cities} % of places for a city",
        "Stretches all heights and depths. Then the ground of a city is made level."),
    card("Ground", [1, 3, 3], Shows::Ground,
        "ground is where h(x, y · k, z) > y,   k = {y} + {@y}",
        "With k at 0 each place has one height. Above that the waves change going up too, and ground can be over air: overhangs, arches and holes."),
];

/// A part of a formula.
pub enum Piece<'a> {
    Text(&'a str),
    /// The key of a setting.
    Setting(String),
}

/// A line of a formula in parts, for a place in this biome.
pub fn pieces(line: &str, biome: Biome) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    for part in line.split('{') {
        let Some((key, text)) = part.split_once('}') else {
            pieces.push(Piece::Text(part));
            continue;
        };
        pieces.push(Piece::Setting(match key.strip_prefix('@') {
            Some(own) => format!("{}.{own}", biome.key()),
            None => key.into(),
        }));
        pieces.push(Piece::Text(text));
    }
    pieces.retain(|p| !matches!(p, Piece::Text("")));
    pieces
}

/// A line on the ground, seen from the side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// Its middle.
    pub place: [f64; 2],
    /// Of length 1: from the left end to the right.
    pub along: [f64; 2],
    pub metres: f64,
}

/// What a card draws, in its own unit, for each sample.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plot {
    pub before: Vec<f32>,
    pub after: Vec<f32>,
    /// Parts of the ground: sample, bottom and top.
    pub solid: Vec<[f32; 3]>,
    /// Lowest and highest to draw.
    pub range: [f32; 2],
    /// Where the step acts, 0 to 1, or biomes by number for [`Shows::Climate`].
    pub strip: Vec<f32>,
}

pub struct Flow {
    /// At the middle.
    pub biome: Biome,
    /// For each of [`CARDS`].
    pub plots: Vec<Plot>,
}

/// Lowest and highest, a little apart.
fn range(values: impl Iterator<Item = f32>, least: f32) -> [f32; 2] {
    let (lo, hi) = values.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
    let more = (hi - lo) * 0.06 + (least - (hi - lo)).max(0.0) / 2.0;
    [lo - more, hi + more]
}

impl Flow {
    pub fn new(params: &Params, line: &Line) -> Self {
        let terrain = Terrain::new(params);
        // As the ground looks from where the line is this long.
        let step = line.metres / SAMPLES as f64;
        let inside = |v: f64| v.clamp(1.0, 2.0 * SEA_METRES - 1.0);
        let cuts: Vec<Cut> = (0..SAMPLES)
            .map(|i| {
                let t = (i as f64 + 0.5 - SAMPLES as f64 / 2.0) * step;
                let [x, z] = [0, 1].map(|a| inside(line.place[a] + t * line.along[a]));
                terrain.cut(x, z, step)
            })
            .collect();
        let of = |value: &dyn Fn(&Cut) -> f64| -> Vec<f32> {
            cuts.iter().map(|c| value(c) as f32).collect()
        };
        let biome = cuts[SAMPLES / 2].biome;
        // The same scale for all steps but the last, to compare them.
        let steps = cuts.iter().flat_map(|c| &c.heights[..HEIGHTS - 1]);
        let shared = range(steps.map(|h| *h as f32), 20.0);
        let ends = |c: &Cut| {
            let tops = c.surfaces.iter().map(|s| *s as f32);
            tops.collect::<Vec<_>>()
        };
        let last = range(cuts.iter().flat_map(ends), 20.0);
        let plot = |shows| match shows {
            Shows::Bend => {
                let after = of(&|c| c.bend);
                Plot {
                    range: range(after.iter().copied(), 20.0),
                    after,
                    ..Plot::default()
                }
            }
            Shows::Climate => Plot {
                before: of(&|c| c.temperature),
                after: of(&|c| c.moisture),
                range: [0.0, 1.0],
                strip: of(&|c| c.biome as usize as f64),
                ..Plot::default()
            },
            Shows::Waves => Plot {
                after: (0..BANDS)
                    .rev()
                    .map(|b| (params.bar(None, b) * params.bar(Some(biome), b)) as f32)
                    .collect(),
                range: [0.0, 2.0],
                ..Plot::default()
            },
            Shows::Height(n) => Plot {
                before: if n > 0 {
                    of(&|c| c.heights[n - 1])
                } else {
                    Vec::new()
                },
                after: of(&|c| c.heights[n]),
                range: if n == HEIGHTS - 1 {
                    range(
                        cuts.iter()
                            .flat_map(|c| [c.heights[n - 1] as f32, c.heights[n] as f32]),
                        20.0,
                    )
                } else {
                    shared
                },
                strip: if (1..HEIGHTS - 1).contains(&n) {
                    of(&|c| c.shares[n])
                } else {
                    Vec::new()
                },
                ..Plot::default()
            },
            Shows::Ground => Plot {
                after: of(&|c| c.surfaces[0]),
                solid: cuts
                    .iter()
                    .enumerate()
                    .flat_map(|(i, c)| {
                        // Tops and ceilings take turns, and the last top goes down on.
                        c.surfaces.chunks(2).map(move |s| {
                            let bottom = s.get(1).map_or(last[0], |v| *v as f32);
                            [i as f32, bottom, s[0] as f32]
                        })
                    })
                    .collect(),
                range: last,
                ..Plot::default()
            },
        };
        Self {
            biome,
            plots: CARDS.iter().map(|c| plot(c.shows)).collect(),
        }
    }

    /// For the web page.
    pub fn json(&self) -> String {
        let list = |v: &[f32]| {
            let v: Vec<_> = v.iter().map(|v| format!("{v:.3}")).collect();
            v.join(",")
        };
        let plots: Vec<_> = self
            .plots
            .iter()
            .map(|p| {
                format!(
                    "{{\"before\":[{}],\"after\":[{}],\"solid\":[{}],\"range\":[{}],\"strip\":[{}]}}",
                    list(&p.before), list(&p.after), list(p.solid.as_flattened()), list(&p.range), list(&p.strip)
                )
            })
            .collect();
        format!(
            "{{\"biome\":{:?},\"plots\":[{}]}}",
            self.biome.key(),
            plots.join(",")
        )
    }
}

/// For signs, sky and rock in both apps.
pub const BIOME_COLORS: [[u8; 3]; Biome::ALL.len()] = [
    [170, 175, 150],
    [60, 110, 85],
    [75, 145, 65],
    [165, 170, 85],
    [205, 180, 80],
    [25, 105, 45],
    [235, 190, 115],
    [195, 95, 60],
    [90, 120, 105],
    [150, 146, 150],
];

/// The cards for the web page, without what they draw.
pub fn json() -> String {
    let cards = CARDS.each_ref().map(|c| {
        let shows = match c.shows {
            Shows::Bend => "bend",
            Shows::Climate => "climate",
            Shows::Waves => "waves",
            Shows::Height(_) => "height",
            Shows::Ground => "ground",
        };
        format!(
            "{{\"title\":{:?},\"formula\":{:?},\"says\":{:?},\"at\":{:?},\"shows\":{shows:?}}}",
            c.title, c.formula, c.says, c.at
        )
    });
    format!(
        "{{\"cards\":[{}],\"colors\":{BIOME_COLORS:?}}}",
        cards.join(",")
    )
}

/// Not of a setting that formulas may leave out: those of what stands on the ground, and those that only
/// a map with heights of its own has.
pub fn is_shape(param: Param) -> bool {
    let others = [
        Param::Subdivisions,
        Param::Rough,
        Param::Boulders,
        Param::Bulge,
    ];
    !others.contains(&param) && (param as usize) < Param::Trees as usize
}
