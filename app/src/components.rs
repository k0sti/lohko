//! The properties that the engine knows. A component is a group of them: `node.place` is one of
//! `node`. All other properties belong to the app.

use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use lohko_terrain::{
    city,
    landscape::START,
    params::{BANDS, BAR_TOP},
    terrain::WORLD_METRES,
};

use crate::{land, package::colour_of, paths::points, value::Value};

pub(crate) enum Holds {
    Flag,
    Text,
    Three,
    List,
    Map,
    Texts,
    Whole,
    /// One of these.
    One(&'static [&'static str]),
    /// As #rrggbb.
    Colour,
    /// Places of a line, at least two.
    Points,
    /// A node, or the name of one.
    Other,
    /// One, two or three numbers, each more than 0.
    Size,
    /// Width and height on the screen.
    Four,
    Two,
    /// A place in the land.
    Land,
    /// Regions of it.
    Clearings,
    Towns,
    /// How high waves are, from the shortest.
    Spectrum,
    /// Settings of a land by name.
    Settings,
    /// From the first to the second.
    Number(f64, f64),
}

/// Who sets a property.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Who {
    Anyone,
    /// Only the files: it can't change while the app runs.
    Files,
    Engine,
}

pub(crate) struct Property {
    pub name: &'static str,
    pub holds: Holds,
    pub who: Who,
    /// What it is when nobody has said.
    first: fn() -> Option<Value>,
}

/// Most instructions for one message, if the script doesn't say.
pub(crate) const MESSAGE: i64 = 20_000;

const fn property(name: &'static str, holds: Holds, first: fn() -> Option<Value>) -> Property {
    Property {
        name,
        holds,
        who: Who::Anyone,
        first,
    }
}

/// A property without a first value.
const fn plain(name: &'static str, holds: Holds) -> Property {
    property(name, holds, || None)
}

/// What the engine tells.
const fn fact(name: &'static str, holds: Holds) -> Property {
    Property {
        who: Who::Engine,
        ..plain(name, holds)
    }
}

/// A setting of the land. It can't change while the app runs, as nothing would fit any more.
const fn land(
    name: &'static str,
    [least, most]: [f64; 2],
    first: fn() -> Option<Value>,
) -> Property {
    Property {
        who: Who::Files,
        ..property(name, Holds::Number(least, most), first)
    }
}

const FAR: f64 = 1e9;

static KNOWN: &[Property] = &[
    property("node.name", Holds::Text, || Some("".into())),
    property("node.place", Holds::Three, || Some([0.0; 3].into())),
    property("node.turn", Holds::Three, || Some([0.0; 3].into())),
    property("node.scale", Holds::Number(1e-6, 1e6), || Some(1.into())),
    property("node.shown", Holds::Flag, || Some(true.into())),
    // Scripts at and below it take it for the root, and count places from it.
    property("node.world", Holds::Flag, || Some(false.into())),
    // Only this person gets it.
    plain("node.for", Holds::Whole),
    // Only those get it who are, or look from, within so many metres. They keep it for a quarter more.
    plain("node.near", Holds::Number(0.01, FAR)),
    // From [links] and [bind]: which properties follow an action or a sum.
    Property {
        who: Who::Engine,
        ..plain("node.links", Holds::Map)
    },
    Property {
        who: Who::Engine,
        ..plain("node.bind", Holds::Map)
    },
    Property {
        who: Who::Files,
        ..property("script.file", Holds::Text, || None)
    },
    property("script.step", Holds::Number(0.0, 60.0), || Some(0.into())),
    property("script.limit", Holds::Number(1.0, 1e6), || {
        Some(MESSAGE.into())
    }),
    property("input.person", Holds::Whole, || None),
    // While it is held, the mouse of that person has no pointer, and only its movement counts.
    // On their own machine its script also runs ahead of the host, so that they move at once.
    property("input.ahead", Holds::Flag, || Some(false.into())),
    property("input.mouse", Holds::One(&["free", "held"]), || {
        Some("free".into())
    }),
    // Where the words of that person stand, from the node. A page shows there what they write.
    property("input.words", Holds::Three, || Some([0.0, 2.0, 0.0].into())),
    // What that person waits for, in words. A page shows it with a bar.
    plain("input.waits", Holds::Text),
    // The keyboard of that person is two gamepads. Without a person at or above it, each one is.
    property("input.split", Holds::Flag, || Some(false.into())),
    property("model.name", Holds::Text, || None),
    property("model.material", Holds::Text, || None),
    property("model.accent", Holds::Text, || None),
    property("model.seed", Holds::Whole, || None),
    property("model.rough", Holds::Number(0.0, 1.0), || None),
    property("model.metal", Holds::Number(0.0, 1.0), || None),
    property("model.power", Holds::Number(0.0, 1.0), || Some(1.into())),
    // Which part of the model above it a node is.
    Property {
        who: Who::Engine,
        ..property("model.part", Holds::Text, || None)
    },
    // What plays on it, as `clips::Playing`.
    Property {
        who: Who::Engine,
        ..property("model.clips", Holds::List, || None)
    },
    // A node with it can have blocks: how wide the smallest are, in metres.
    Property {
        who: Who::Files,
        ..property("cells.size", Holds::Number(1.0 / 32.0, 8.0), || None)
    },
    // Files in rules/, and rules of scripts.
    Property {
        who: Who::Files,
        ..property("cells.rules", Holds::List, || None)
    },
    property("cells.solid", Holds::Flag, || Some(true.into())),
    // A node with a seed and cells has land. Its cells say what is not as the seed made it. The
    // others are as in the table of the terrain, where they are explained.
    plain("terrain.seed", Holds::Number(1.0, 999.0)),
    // Which place of the land is at the node, in metres from its corner. The sea is at height 0.
    property("terrain.at", Holds::Land, || {
        Some(Value::List(START.map(Value::Float).to_vec()))
    }),
    // Where no trees are, nor their crowns, nor buildings, in metres from the node.
    Property {
        who: Who::Files,
        ..property("terrain.clearings", Holds::Clearings, || None)
    },
    // Cities besides those of the seed.
    Property {
        who: Who::Files,
        ..property("terrain.towns", Holds::Towns, || None)
    },
    // A file data/NAME.land that says what the land is like where it reaches. It is laid over the
    // land of the seed by its own place, not from the node.
    plain("terrain.map", Holds::Text),
    // The land is one island around the node, made from the seed, with every biome on it. Its coast
    // is about so many metres from the middle.
    land("terrain.island", [2000.0, 12000.0], || None),
    // Where its middle is, along x and z from the node. With `terrain.at` it can change while the app runs.
    property("terrain.island_x", Holds::Number(-20000.0, 20000.0), || {
        Some(Value::Float(0.0))
    }),
    property("terrain.island_z", Holds::Number(-20000.0, 20000.0), || {
        Some(Value::Float(0.0))
    }),
    land("terrain.overhangs", [0.0, 4.0], || Some(Value::Float(0.0))),
    land("terrain.size", [0.1, 4.0], || Some(Value::Float(0.25))),
    land("terrain.shift", [-3.0, 3.0], || Some(Value::Float(0.0))),
    land("terrain.height", [0.1, 3.0], || Some(Value::Float(1.0))),
    land("terrain.mountains", [0.0, 2.5], || Some(Value::Float(1.0))),
    land("terrain.hills", [0.0, 2.5], || Some(Value::Float(1.0))),
    land("terrain.land", [-0.4, 0.4], || Some(Value::Float(0.0))),
    land("terrain.temperature", [-0.5, 0.5], || {
        Some(Value::Float(0.0))
    }),
    land("terrain.moisture", [-0.5, 0.5], || Some(Value::Float(0.0))),
    land("terrain.volcanoes", [0.0, 100.0], || {
        Some(Value::Float(40.0))
    }),
    land("terrain.volcano_height", [0.0, 3.0], || {
        Some(Value::Float(1.0))
    }),
    land("terrain.volcano_size", [-3.0, 1.5], || {
        Some(Value::Float(0.0))
    }),
    land("terrain.rivers", [0.0, 3.0], || Some(Value::Float(1.0))),
    land("terrain.river_size", [-2.0, 2.0], || {
        Some(Value::Float(0.0))
    }),
    land("terrain.dunes", [0.0, 3.0], || Some(Value::Float(1.0))),
    land("terrain.red_rock", [0.0, 3.0], || Some(Value::Float(1.0))),
    land("terrain.red_rock_size", [-2.0, 2.0], || {
        Some(Value::Float(0.0))
    }),
    land("terrain.swamps", [0.0, 1.0], || Some(Value::Float(1.0))),
    land("terrain.swamp_size", [-2.0, 2.0], || {
        Some(Value::Float(0.0))
    }),
    // Of a map with heights of its own.
    land("terrain.rough", [0.0, 2.0], || Some(Value::Float(1.0))),
    land("terrain.boulders", [0.0, 4.0], || Some(Value::Float(1.0))),
    land("terrain.bulge", [0.0, 4.0], || Some(Value::Float(0.0))),
    land("terrain.cities", [0.0, 100.0], || Some(Value::Float(50.0))),
    land("terrain.trees", [0.0, 4.0], || Some(Value::Float(1.0))),
    land("terrain.tree_size", [0.25, 4.0], || Some(Value::Float(1.0))),
    land("terrain.bushes", [0.0, 4.0], || Some(Value::Float(1.0))),
    land("terrain.bush_size", [0.25, 4.0], || Some(Value::Float(1.0))),
    land("terrain.grass", [0.0, 4.0], || Some(Value::Float(1.0))),
    land("terrain.grass_size", [0.25, 4.0], || {
        Some(Value::Float(1.0))
    }),
    land("terrain.pebbles", [0.0, 4.0], || Some(Value::Float(1.0))),
    land("terrain.pebble_size", [0.25, 4.0], || {
        Some(Value::Float(1.0))
    }),
    land("terrain.variety", [0.0, 2.0], || Some(Value::Float(1.0))),
    Property {
        who: Who::Files,
        ..property("terrain.soft", Holds::Flag, || Some(true.into()))
    },
    // How high the waves of the ground are, from the shortest to the longest, each about twice as
    // long as the one before. Those that aren't told are as usual, 1.
    Property {
        who: Who::Files,
        ..property("terrain.spectrum", Holds::Spectrum, || None)
    },
    // Any of these by their names without `terrain.`, before what they are themselves. It can
    // change while the app runs: then there is another land.
    plain("terrain.settings", Holds::Settings),
    plain("body.kind", Holds::One(&["fixed", "moving", "driven"])),
    plain("body.mass", Holds::Number(1e-6, FAR)),
    plain("body.friction", Holds::Number(0.0, 10.0)),
    plain("body.bounce", Holds::Number(0.0, 1.0)),
    property("body.drag", Holds::Number(0.0, 1000.0), || Some(0.into())),
    property("body.turn_drag", Holds::Number(0.0, 1000.0), || {
        Some(Value::Float(0.1))
    }),
    property("body.gravity", Holds::Number(-100.0, 100.0), || {
        Some(1.into())
    }),
    property("body.speed", Holds::Three, || Some([0.0; 3].into())),
    property("body.spin", Holds::Three, || Some([0.0; 3].into())),
    plain("body.layer", Holds::Text),
    plain("body.meets", Holds::Texts),
    plain(
        "shape.form",
        Holds::One(&["model", "cells", "ball", "box", "capsule", "none"]),
    ),
    plain("shape.size", Holds::Size),
    plain(
        "joint.form",
        Holds::One(&["hinge", "slider", "ball", "spring", "fixed"]),
    ),
    plain("joint.with", Holds::Other),
    property("joint.axis", Holds::Three, || Some([0.0, 1.0, 0.0].into())),
    plain("joint.least", Holds::Number(-FAR, FAR)),
    plain("joint.most", Holds::Number(-FAR, FAR)),
    plain("joint.speed", Holds::Number(-FAR, FAR)),
    plain("joint.goal", Holds::Number(-FAR, FAR)),
    plain("joint.force", Holds::Number(0.0, FAR)),
    plain("joint.breaks", Holds::Number(0.0, FAR)),
    // Where it is now, in degrees or metres.
    Property {
        who: Who::Engine,
        ..plain("joint.at", Holds::Number(-FAR, FAR))
    },
    // Where the two were from each other when it was made: a place and a turn.
    Property {
        who: Who::Engine,
        ..plain("joint.rest", Holds::List)
    },
    // An area that only tells who comes and goes needs nothing else.
    property("area.on", Holds::Flag, || Some(true.into())),
    plain("area.gravity", Holds::Three),
    plain("area.wind", Holds::Three),
    // Kilograms in a cubic metre: 1000 is water.
    plain("area.liquid", Holds::Number(0.0, 1e5)),
    // With the module `cars`: a body on four tyres. The name is that of a file in data/cars/.
    plain("car.name", Holds::Text),
    property("car.throttle", Holds::Number(0.0, 1.0), || Some(0.into())),
    property("car.brake", Holds::Number(0.0, 1.0), || Some(0.into())),
    // Left is less than 0.
    property("car.steer", Holds::Number(-1.0, 1.0), || Some(0.into())),
    property("car.handbrake", Holds::Number(0.0, 1.0), || Some(0.into())),
    // 1 is pressed down: the engine turns freely.
    property("car.clutch", Holds::Number(0.0, 1.0), || Some(0.into())),
    // Which gear it goes to: -1 is reverse, and 0 none.
    property("car.gear", Holds::Whole, || Some(1.into())),
    // How well its tyres hold on the ground that is under them, where 1 is as its file says, and
    // how much of its weight it has to roll against there, as in sand.
    property("car.grip", Holds::Number(0.02, 3.0), || Some(1.into())),
    property("car.rolls", Holds::Number(0.0, 1.0), || Some(0.into())),
    // As with the computer of a car: no wheel spins or locks, and it does not turn around.
    property("car.helps", Holds::Flag, || Some(false.into())),
    // Names of nodes below that are its wheels: front left and right, rear left and right.
    plain("car.wheels", Holds::Texts),
    // What it does now: metres a second ahead, degrees between where it looks and where it goes,
    // turns of the engine a minute, how much its tyres slide, and how many are on the ground.
    fact("car.speed", Holds::Number(-FAR, FAR)),
    fact("car.slip", Holds::Number(-180.0, 180.0)),
    fact("car.revs", Holds::Number(0.0, FAR)),
    fact("car.in_gear", Holds::Whole),
    fact("car.stalled", Holds::Flag),
    fact("car.skid", Holds::Number(0.0, 1.0)),
    fact("car.on_ground", Holds::Whole),
    fact("car.state", Holds::List),
    // A line through the world, and how wide a road on it is.
    plain("path.points", Holds::Points),
    property("path.closed", Holds::Flag, || Some(false.into())),
    property("path.width", Holds::Number(0.01, 1e4), || Some(6.into())),
    // In sounds/. It plays if it repeats, unless `sound.playing` says otherwise.
    plain("sound.file", Holds::Text),
    plain("sound.playing", Holds::Flag),
    property("sound.repeat", Holds::Flag, || Some(false.into())),
    property("sound.volume", Holds::Number(0.0, 10.0), || Some(1.into())),
    property("sound.pitch", Holds::Number(0.01, 16.0), || Some(1.into())),
    // Metres: loudest up to the first, and silent from the second on.
    property("sound.near", Holds::Number(0.01, FAR), || Some(2.into())),
    property("sound.far", Holds::Number(0.01, FAR), || Some(50.into())),
    // Degrees, if it sounds only ahead.
    plain("sound.cone", Holds::Number(0.0, 360.0)),
    property("sound.flat", Holds::Flag, || Some(false.into())),
    // In sounds/groups.toml.
    plain("sound.group", Holds::Text),
    // On the root for the whole app, or on an individual body.
    plain("sound.contacts", Holds::Flag),
    plain("sound.occlusion", Holds::Number(0.0, 1.0)),
    plain(
        "sound.material",
        Holds::One(&["wood", "stone", "metal", "earth", "soft"]),
    ),
    plain("sound.impact", Holds::Text),
    // Metres travelled on the ground per footfall.
    plain("sound.stride", Holds::Number(0.1, 10.0)),
    // Where the voice of a person comes from, if they are on another machine and speak.
    plain("voice.person", Holds::Whole),
    property("voice.near", Holds::Number(0.01, FAR), || Some(2.into())),
    property("voice.far", Holds::Number(0.01, FAR), || Some(30.into())),
    plain("voice.cone", Holds::Number(0.0, 360.0)),
    property("voice.flat", Holds::Flag, || Some(false.into())),
    plain("voice.group", Holds::Text),
    fact("voice.loudness", Holds::Number(0.0, 1.0)),
    plain("ear.on", Holds::Flag),
    // What a person sees, from this node and ahead. Whose it is comes from the nearest
    // `input.person`, if nobody is said.
    property("camera.on", Holds::Flag, || Some(true.into())),
    plain("camera.of", Holds::Whole),
    // Degrees from top to bottom.
    property("camera.fov", Holds::Number(1.0, 170.0), || Some(50.into())),
    property("camera.near", Holds::Number(1e-3, 1e4), || {
        Some(Value::Float(0.1))
    }),
    property("camera.far", Holds::Number(0.01, 1e6), || Some(2000.into())),
    // Metres up to which blocks have all of their details, and up to which they have voxels, for
    // one that sees 60 degrees. One that sees less sees farther.
    property("camera.fine", Holds::Number(0.0, 1e4), || Some(6.into())),
    property("camera.voxels", Holds::Number(0.0, 1e4), || Some(64.into())),
    // How the picture is drawn: with few steps of light and lines around things, or as a print from
    // wood with few inks.
    property(
        "camera.style",
        Holds::One(&["plain", "cartoon", "woodcut"]),
        || Some("plain".into()),
    ),
    // How much darker it gets where little light from all around comes, as in corners.
    property("camera.corners", Holds::Number(0.0, 1.0), || Some(0.into())),
    // The name of a node beside it or higher that it doesn't show, such as the body it looks out of.
    plain("camera.without", Holds::Text),
    // So that its person is seen among trees and in buildings: how many metres around the way to them
    // are open, and from how high over their feet on nothing is drawn, within so many metres.
    plain("camera.clear", Holds::Number(0.0, 100.0)),
    plain("camera.roof", Holds::Number(0.0, 1e4)),
    property("camera.around", Holds::Number(0.0, 1e4), || Some(20.into())),
    // Left, top, width and height, as shares of the screen. Without it, views share the screen.
    plain("camera.part", Holds::Four),
    // A sun or a moon shines on everything, the way that its node looks. A lamp lights what is near on all
    // sides, and a cone only the way that its node looks.
    plain("light.form", Holds::One(&["sun", "moon", "lamp", "cone"])),
    property("light.colour", Holds::Colour, || Some("#ffffff".into())),
    property("light.strength", Holds::Number(0.0, 10.0), || {
        Some(1.into())
    }),
    property("light.night", Holds::Flag, || Some(false.into())),
    property("light.shadows", Holds::Flag, || Some(true.into())),
    // Of lamps and cones: metres after which nothing is left of the light.
    property("light.reach", Holds::Number(0.01, 1000.0), || {
        Some(10.into())
    }),
    // Degrees from side to side.
    property("light.cone", Holds::Number(1.0, 179.0), || Some(45.into())),
    // What is behind all else, the light from all around, and how far one sees in fog.
    property("sky.colour", Holds::Colour, || Some("#b3c9e0".into())),
    property("sky.light", Holds::Colour, || Some("#ffffff".into())),
    property("sky.strength", Holds::Number(0.0, 10.0), || Some(1.into())),
    property("sky.fog", Holds::Number(0.0, FAR), || Some(0.into())),
    // With air, its colours and those of the light come from how high the sun is, and it has stars
    // and what follows.
    property("sky.form", Holds::One(&["plain", "air"]), || {
        Some("plain".into())
    }),
    // How much of the sky they fill, high above the node.
    property("sky.clouds", Holds::Number(0.0, 1.0), || {
        Some(Value::Float(0.4))
    }),
    // Metres a second. It takes the clouds along, and rain falls with it.
    property("sky.wind", Holds::Three, || Some([5.0, 0.0, 2.0].into())),
    property("sky.rain", Holds::Number(0.0, 1.0), || Some(0.into())),
    // Soft, and without a sound.
    property("sky.snow", Holds::Number(0.0, 1.0), || Some(0.into())),
    property("sky.thunder", Holds::Number(0.0, 1.0), || Some(0.into())),
    // Northern lights, which one sees from dusk on.
    property("sky.aurora", Holds::Number(0.0, 1.0), || Some(0.into())),
    plain("sky.insects", Holds::Flag),
    plain("sky.chimneys", Holds::Flag),
    plain(
        "particles.kind",
        Holds::One(&["bees", "smoke", "fire", "exhaust", "dust", "burst"]),
    ),
    plain("particles.count", Holds::Number(0.0, 16.0)),
    plain("particles.colour", Holds::Colour),
    plain("particles.width", Holds::Number(0.01, 12.0)),
    plain("particles.height", Holds::Number(0.01, 50.0)),
    plain("particles.dust", Holds::Three),
    plain("particles.age", Holds::Number(0.0, 1.0)),
    plain("particles.at", Holds::Three),
    // Defaults to on over generated land.
    plain("sky.nature", Holds::Number(0.0, 10.0)),
    // Of the whole sky, including rain and thunder.
    property("sky.volume", Holds::Number(0.0, 10.0), || Some(1.into())),
    // The edges of a box around the node, in metres, drawn as thin lines over all else in the world.
    plain("outline.size", Holds::Three),
    plain("outline.grid", Holds::Whole),
    plain("outline.colour", Holds::Text),
    // In points.
    property("outline.width", Holds::Number(0.25, 20.0), || {
        Some(Value::Float(1.5))
    }),
    // Radius of its corners, as a share of its smallest side.
    property("outline.round", Holds::Number(0.0, 0.5), || {
        Some(Value::Float(0.1))
    }),
    // The 2D tree. A place and a size are in points, which are pixels on a screen of old.
    property(
        "box.form",
        Holds::One(&["column", "row", "stack", "grid"]),
        || Some("column".into()),
    ),
    property("box.gap", Holds::Number(0.0, 1000.0), || Some(8.into())),
    // Of a grid: all of them are as wide.
    property("box.columns", Holds::Number(1.0, 100.0), || Some(3.into())),
    // Of a grid: its cells are as high as they are wide.
    property("box.square", Holds::Flag, || Some(false.into())),
    plain("box.pad", Holds::Number(0.0, 1000.0)),
    plain("box.at", Holds::One(&PLACES)),
    // In a stack: where its middle is, as shares of the width and height, for a mark on a map.
    plain("box.middle", Holds::Two),
    // 0 is what it needs, and up to 1 a share of the room that there is.
    plain("box.size", Holds::Two),
    // As #rrggbb, or the name of one in the style.
    plain("box.colour", Holds::Text),
    // Flat, or with depth: a pane of glass with a bright edge, a key, or a well.
    property(
        "box.face",
        Holds::One(&["flat", "glass", "raised", "sunk"]),
        || Some("flat".into()),
    ),
    // Radius of its corners.
    property("box.round", Holds::Number(0.0, 200.0), || Some(4.into())),
    // Of one with depth: how much of what is behind is seen, and how wide the line around it is.
    plain("box.clear", Holds::Number(0.0, 1.0)),
    plain("box.edge", Holds::Number(0.5, 60.0)),
    property("text.text", Holds::Text, || Some("".into())),
    property("text.size", Holds::Number(4.0, 400.0), || Some(16.into())),
    plain("text.colour", Holds::Text),
    // One of the `fonts` in screen/style.json.
    plain("text.font", Holds::Text),
    // In screen/, as `icons/drill.png`.
    plain("picture.file", Holds::Text),
    // A category of the style.
    plain("picture.badge", Holds::Text),
    // A sign made of lines, in the colour of the text.
    plain("picture.icon", Holds::One(&ICONS)),
    plain("view.model", Holds::Text),
    plain("view.material", Holds::Text),
    plain("view.rough", Holds::Number(0.0, 1.0)),
    plain("view.metal", Holds::Number(0.0, 1.0)),
    plain("view.accent", Holds::Text),
    plain("view.seed", Holds::Whole),
    property("bar.part", Holds::Number(0.0, 1.0), || Some(0.into())),
    plain("bar.colour", Holds::Text),
    property("button.ready", Holds::Flag, || Some(true.into())),
    plain("button.sends", Holds::Text),
    // The message for when it is dragged onto another button with the same one.
    plain("button.drops", Holds::Text),
    // The words for one that shows only a sign, for those who hear the screen.
    plain("button.says", Holds::Text),
    property("field.text", Holds::Text, || Some("".into())),
    plain("field.hint", Holds::Text),
    property("field.lines", Holds::Number(1.0, 100.0), || Some(1.into())),
    // The name of a property with a list, and the kind of the node for each item.
    plain("list.of", Holds::Text),
    plain("list.kind", Holds::Text),
    Property {
        who: Who::Engine,
        ..plain("list.item", Holds::Whole)
    },
    // In points, from the top.
    property("scroll.at", Holds::Number(0.0, FAR), || Some(0.into())),
    plain("follow.node", Holds::Other),
    // At the top of a 2D tree: it is a panel of this title, which a page can show in a tab.
    plain("panel.title", Holds::Text),
    // What it sends when its tab is opened or closed, with `open`.
    plain("panel.sends", Holds::Text),
    // The action that opens and closes it, for a tab that doesn't wait for the app.
    plain("panel.key", Holds::Text),
    // Is it away while people play with their panels beside them?
    property("panel.leaves", Holds::Flag, || Some(false.into())),
    // Who has the mouse while it is open: the panel, or the app has it `held` or `free`.
    plain("panel.mouse", Holds::Text),
    // The side that its tab is on at first, `left` or `right`, and how high it is at most.
    plain("panel.side", Holds::Text),
    plain("panel.high", Holds::Number(0.0, FAR)),
    // The function key of its tab: 6 is F6. F1 to F4 are the page's, and it finds one for those without.
    plain("panel.number", Holds::Number(6.0, 10.0)),
    // What a page may show in its tab instead, if it has something of this name.
    plain("panel.page", Holds::Text),
    // In a panel: only where no tab says the same, as its title and what closes it.
    property("panel.head", Holds::Flag, || Some(false.into())),
];

pub(crate) const ICONS: [&str; 16] = [
    "back", "bag", "close", "copy", "cube", "door", "home", "info", "keys", "less", "more", "on",
    "people", "person", "play", "settings",
];

pub(crate) const PLACES: [&str; 9] = [
    "top-left",
    "top",
    "top-right",
    "left",
    "middle",
    "right",
    "bottom-left",
    "bottom",
    "bottom-right",
];

pub(crate) enum Owner {
    Engine(&'static Property),
    App,
}

// Scripts ask about these on every get and set, including names of their own.
static PROPERTIES: LazyLock<HashMap<&str, &Property>> =
    LazyLock::new(|| KNOWN.iter().map(|p| (p.name, p)).collect());

pub(crate) fn is_component(name: &str) -> bool {
    static COMPONENTS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
        KNOWN
            .iter()
            .filter_map(|p| p.name.split('.').next())
            .collect()
    });
    COMPONENTS.contains(name)
}

pub(crate) fn no_component(name: &str) -> String {
    format!("there is no component `{name}`")
}

/// What a component is that has nothing said about it, as `[button]` alone.
pub(crate) fn bare(name: &str) -> Option<(&'static str, Value)> {
    if ![
        "area", "bar", "box", "button", "camera", "field", "scroll", "text",
    ]
    .contains(&name)
    {
        return None;
    }
    let own = |p: &&Property| p.who == Who::Anyone && p.name.split('.').next() == Some(name);
    KNOWN
        .iter()
        .filter(own)
        .find_map(|p| Some((p.name, p.first()?)))
}

/// The words that a property of the 2D tree is one of.
pub(crate) fn words_of(name: &str) -> Option<&'static [&'static str]> {
    match owner(name) {
        Ok(Owner::Engine(Property {
            holds: Holds::One(all),
            name,
            ..
        })) if name.starts_with("box.") || name.starts_with("picture.") => Some(all),
        _ => None,
    }
}

/// Can text be put there by the engine?
pub(crate) fn holds_text(name: &str) -> bool {
    matches!(owner(name), Ok(Owner::Engine(p)) if matches!(p.holds, Holds::Text))
}

/// Can two numbers be put there by the engine, as the place of a mark?
pub(crate) fn holds_two(name: &str) -> bool {
    matches!(owner(name), Ok(Owner::Engine(p)) if matches!(p.holds, Holds::Two))
}

/// Whose a property is. `name` is short for `node.name`.
pub(crate) fn owner(name: &str) -> Result<Owner, String> {
    let name = if name == "name" { "node.name" } else { name };
    if let Some(property) = PROPERTIES.get(name) {
        return Ok(Owner::Engine(property));
    }
    match name.split_once('.') {
        Some((component, _)) if is_component(component) => {
            Err(format!("there is no property `{name}`"))
        }
        _ if name.is_empty() => Err("a property needs a name".into()),
        _ => Ok(Owner::App),
    }
}

/// What a property of the engine is when nobody has said.
pub(crate) fn first(name: &str) -> Option<Value> {
    PROPERTIES.get(name)?.first()
}

impl Property {
    pub fn first(&self) -> Option<Value> {
        (self.first)()
    }

    /// A number as what it holds, within what it can be. None if it holds something else.
    pub fn fit(&self, number: f64) -> Option<Value> {
        match self.holds {
            Holds::Number(least, most) => Some(Value::Float(number.clamp(least, most))),
            Holds::Flag => Some(Value::Flag(number >= 0.5)),
            Holds::Whole => Some(Value::Int(number.round() as i64)),
            _ => None,
        }
    }

    pub fn check(&self, value: &Value) -> Result<(), String> {
        let (fits, expected) = match self.holds {
            Holds::Flag => (matches!(value, Value::Flag(_)), "true or false".into()),
            Holds::Text => (matches!(value, Value::Text(_)), "text".into()),
            Holds::Three => (value.three().is_some(), "a list of three numbers".into()),
            Holds::List => (matches!(value, Value::List(_)), "a list".into()),
            Holds::Map => (matches!(value, Value::Map(_)), "a map".into()),
            Holds::Texts => {
                let texts = |list: &Vec<Value>| list.iter().all(|v| v.text().is_some());
                let fits = matches!(value, Value::List(list) if texts(list));
                (fits, "a list of texts".into())
            }
            Holds::Points => (
                points(value).is_some(),
                "a list of 2 to 1000 places that are apart, as [[0, 0, 0], [0, 0, 20]]".into(),
            ),
            Holds::One(all) => {
                let fits = value.text().is_some_and(|t| all.contains(&t));
                (fits, all.join(", "))
            }
            Holds::Colour => {
                let fits = value.text().is_some_and(|t| colour_of(t).is_some());
                (fits, "a colour as #rrggbb".into())
            }
            Holds::Other => {
                let fits = matches!(value, Value::Node(_) | Value::Text(_));
                (fits, "a node or the name of one".into())
            }
            Holds::Four => (
                four(value).is_some(),
                "a list of four numbers from 0 to 1: left, top, width and height".into(),
            ),
            Holds::Two => (
                two(value).is_some(),
                "a list of two numbers, from 0 to 10000".into(),
            ),
            Holds::Land => (
                land::place(value).is_some(),
                format!("a list of two numbers, from 0 to {WORLD_METRES}"),
            ),
            Holds::Clearings => (
                land::clearings(value).is_some(),
                "a list of regions, each [x, z, radius] or [x, z, half its width, half its depth]"
                    .into(),
            ),
            Holds::Towns => (
                land::towns(value).is_some(),
                format!(
                    "a list of cities, each [x, z, radius, height of its streets, seed] in whole numbers, with a radius from {} to {}, and if wanted how many people live there, 1 to 100, when the radius can be from {}",
                    city::SMALLEST,
                    city::LARGEST,
                    city::VILLAGES[0]
                ),
            ),
            Holds::Spectrum => (
                land::spectrum(value).is_some(),
                format!("a list of at most {BANDS} numbers, each from 0 to {BAR_TOP}"),
            ),
            Holds::Settings => (
                land::settings(value).is_some(),
                "a map of settings of the land by their names without `terrain.`, such as `{hills: 1.5}`, each as its property holds it, without `seed` and `overhangs`".into(),
            ),
            Holds::Size => (
                sizes(value).is_some(),
                "a number, or a list of two or three, each more than 0".into(),
            ),
            Holds::Whole => (matches!(value, Value::Int(_)), "a whole number".into()),
            Holds::Number(least, most) => {
                let fits = value.number().is_some_and(|n| (least..=most).contains(&n));
                (fits, format!("a number from {least} to {most}"))
            }
        };
        if fits {
            return Ok(());
        }
        let got = match (value.number(), value.text(), &self.holds) {
            (Some(n), ..) => n.to_string(),
            (None, Some(text), Holds::One(_) | Holds::Colour) => format!("`{text}`"),
            _ => value.kind().into(),
        };
        Err(format!("`{}` is {expected}, not {got}", self.name))
    }
}

/// Four shares of a screen that are within it.
pub(crate) fn four(value: &Value) -> Option<[f64; 4]> {
    let Value::List(list) = value else {
        return None;
    };
    let all: Vec<f64> = list.iter().filter_map(Value::number).collect();
    let [x, y, w, h] = <[f64; 4]>::try_from(all).ok()?;
    let fits = x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0;
    (fits && x + w <= 1.0 + 1e-6 && y + h <= 1.0 + 1e-6).then_some([x, y, w, h])
}

/// Width and height on the screen.
pub(crate) fn two(value: &Value) -> Option<[f64; 2]> {
    let Value::List(list) = value else {
        return None;
    };
    let [a, b] = list.as_slice() else { return None };
    let both = [a.number()?, b.number()?];
    both.iter().all(|n| (0.0..=1e4).contains(n)).then_some(both)
}

/// One, two or three sizes, in metres.
pub(crate) fn sizes(value: &Value) -> Option<Vec<f64>> {
    let all: Vec<f64> = match value {
        Value::List(list) => list.iter().map(Value::number).collect::<Option<_>>()?,
        other => vec![other.number()?],
    };
    let fits = (1..=3).contains(&all.len()) && all.iter().all(|n| (1e-3..=1e5).contains(n));
    fits.then_some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_engine_names_are_indexed() {
        for p in KNOWN {
            let Owner::Engine(found) = owner(p.name).unwrap() else {
                panic!("{}", p.name)
            };
            assert!(std::ptr::eq(p, found));
            let (component, _) = p.name.split_once('.').unwrap();
            assert!(owner(&format!("{component}.unknown")).is_err());
        }
        assert!(matches!(owner("custom.unknown"), Ok(Owner::App)));
        assert!(matches!(owner("name"), Ok(Owner::Engine(p)) if p.name == "node.name"));
    }
}
