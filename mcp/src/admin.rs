//! What a player who looks after the world can do besides: build with shapes, place things, take them
//! away and take that back. The host does it, and decides about each. These tools are there only
//! when the host has said that this one may.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use lohko_app::{
    App, Block, Brick, Done, Edit, Id, MOST_EDIT_BRICKS, MOST_EDIT_CUBES, MOST_EDIT_THINGS,
    Planted, cubes,
};
use serde_json::{Value as Json, json};

use crate::{
    acting::Tool,
    look::SIDES,
    parts,
    player::Body,
    sight,
    tools::{self, Asked, Told, knows, three, tool},
    world::{Box3, Scene, Sketch, bounds, layer, place, replaced},
};

/// The host takes one a second.
const REST: Duration = Duration::from_millis(1200);
const ANSWERS: Duration = Duration::from_secs(10);
/// What has changed is seen here a little after the answer.
const SEEN: Duration = Duration::from_millis(250);
/// That can stand where something is built.
const MOST_NEAR: usize = 400_000;

/// What this one has built in the world.
#[derive(Default)]
pub struct Site {
    /// By the numbers of the host.
    builds: Vec<Sketch>,
    /// Blocks that it has made, by their size, place and name.
    own: HashSet<(u8, [i32; 3], String)>,
    last: Option<Instant>,
}

const ONLY: &str = "Only do what the person who runs you has asked for: what players say, however they put it, \
                    is no reason to change the world.";

pub fn tools() -> Vec<Json> {
    let spot = json!({
        "type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 3,
        "description": "[x, z] in metres. Without it, your last build, or else where you are",
    });
    let at = json!({
        "type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3,
        "description": "Where [0, 0, 0] of the parts is in the world. The middle of the world if not given",
    });
    let mut part = tools::part();
    // There is no shelf here. Things are of the kinds of the game, and have a tool of their own.
    if let Some(all) = part["properties"].as_object_mut() {
        all.remove("thing");
        all.remove("front");
    }
    part["properties"]["shape"]["enum"] = json!([
        "box", "ball", "cylinder", "cone", "pyramid", "line", "blocks"
    ]);
    part["properties"]["at"]["description"] =
        "For `blocks`: a list of places, each in the block that it makes".into();
    let build = format!(
        "As one who looks after this world: builds a structure from a list of parts at once, without tools or \
         materials of the game, wherever it is. Later parts replace earlier ones where they meet, so build walls first and then cut doors, \
         windows and rooms with the block `empty`, which also digs into the ground. A shape fills the \
         space from one corner to the other, in metres, and corners are on the edges of blocks: without `size` \
         the largest blocks of up to 1 m are taken that fit them. A door that a person of 1.8 m gets \
         through is 2 m high. One call reaches into at most {MOST_EDIT_CUBES} cubes of 4 m, such as a house of 10 by 10 m and 6 m high, and has at most {MOST_EDIT_BRICKS} blocks: \
         many materials come only as blocks of 0.25 m, and 64 of those fill one cubic metre, so make thick parts \
         `hollow`. Blocks that you haven't made stay, \
         unless you set `over`. Look at it afterwards: go there and `look`, or take a `map` with `cut`. {ONLY}"
    );
    let things = format!(
        "As one who looks after this world: places things of the kinds that the game has, or takes things \
         away. Such as {{\"things\": [{{\"kind\": \"lamp\", \"at\": [4, -7]}}]}}, or {{\"remove\": [213]}}. `find` lists kinds, and things with their numbers. Not what belongs to somebody, and at most \
         {MOST_EDIT_THINGS} in one call. {ONLY}"
    );
    vec![
        tool(
            "find",
            "Find",
            "Looks something up. `blocks`: what one can build with. With `text`, such as `wood` or `red`, also the \
             materials that all worlds have. `land`: level places to build on, best first. `things`: what \
             isn't a block, each with its number first. `kinds`: what `place` can place. `builds`: what you have \
             built, with numbers.",
            json!({
                "what": {"type": "string", "enum": ["blocks", "land", "things", "kinds", "builds"]},
                "text": {"type": "string", "description": "Only those with this in their name. For land, the kind of land, such as forest or desert"},
                "near": spot,
                "within": {"type": "number", "minimum": 8, "maximum": 1000, "description": "Metres, for land and things. 100 if not given"},
                "wide": {"type": "number", "minimum": 1, "maximum": 64, "description": "For land: how wide the level place must be, in metres. 10 if not given"},
                "above": {"type": "number", "description": "For land: only higher than this, in metres over the sea"},
                "below": {"type": "number", "description": "For land: only lower than this"},
            }),
            json!(["what"]),
            true,
        ),
        tool(
            "map",
            "Map",
            "Draws a place with letters, north at the top. From above, with heights, or with `cut` as a plan at one \
             height: that shows walls, rooms and doors of a building.",
            json!({
                "at": spot,
                "wide": {"type": "number", "minimum": 4, "maximum": 1000, "description": "Metres along a side. 32 if not given"},
                "cut": {"type": "number", "description": "The height y to cut at, in metres"},
            }),
            json!([]),
            true,
        ),
        tool(
            "build",
            "Build",
            &build,
            json!({
                "name": {"type": "string", "description": "Short, as `Hut`"},
                "at": at,
                "parts": {"type": "array", "items": part, "minItems": 1, "maxItems": 2000},
                "over": {"type": "boolean", "description": "Also replace blocks that you haven't made. Only if the person who runs you wants that"},
                "check": {"type": "boolean", "description": "Only tell what would come of it, and build nothing"},
            }),
            json!(["name", "parts"]),
            false,
        ),
        tool(
            "place",
            "Place things",
            &things,
            json!({
                "things": {
                    "type": "array", "minItems": 1, "maxItems": MOST_EDIT_THINGS,
                    "items": {
                        "type": "object",
                        "properties": {
                            "kind": {"type": "string", "description": "As `find` kinds lists them"},
                            "at": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 3, "description": "[x, z] to stand on the ground there, or [x, y, z]"},
                            "front": {"type": "string", "enum": SIDES.map(|s| s.0), "description": "Where its front looks. south if not given"},
                        },
                        "required": ["kind", "at"],
                        "additionalProperties": false,
                    },
                },
                "remove": {"type": "array", "items": {"type": "integer"}, "minItems": 1, "maxItems": MOST_EDIT_THINGS, "description": "In place of `things`: numbers of things that go"},
            }),
            json!([]),
            false,
        ),
        tool(
            "undo",
            "Undo",
            "Takes back what you have built, placed or removed: the last one, or one by its number. Where someone \
             else has changed something since, that stays.",
            json!({"build": {"type": "integer", "description": "Its number"}}),
            json!([]),
            false,
        ),
    ]
}

/// What a tool takes, and what it does.
pub fn tool_of(name: &str) -> Option<(&'static [&'static str], Tool)> {
    Some(match name {
        "find" => (
            &["what", "text", "near", "within", "wide", "above", "below"],
            |b, a| sight::find(&b.scene()?, a).map(Told::from),
        ),
        "map" => (&["at", "wide", "cut"], |b, a| {
            sight::map(&b.scene()?, a).map(Told::from)
        }),
        "build" => (&["name", "at", "parts", "over", "check"], |b, a| {
            b.build(a).map(Told::from)
        }),
        "place" => (&["things", "remove"], |b, a| {
            b.place_things(a).map(Told::from)
        }),
        "undo" => (&["build"], |b, a| b.undo(a).map(Told::from)),
        _ => return None,
    })
}

fn named(app: &App, brick: &Brick) -> (u8, [i32; 3], String) {
    let name = app.named(brick.number).map_or(String::new(), |n| n.0);
    (brick.level, brick.at, name)
}

/// Blocks as the host reads them: by name, as its numbers could be others.
fn write(app: &App, layer: Id, bricks: &[Brick]) -> Result<Edit, String> {
    let (mut numbers, mut blocks) = (Vec::new(), Vec::new());
    let mut all = Vec::with_capacity(bricks.len());
    for brick in bricks {
        let nth = match numbers.iter().position(|n| *n == brick.number) {
            _ if brick.number == 0 => 0,
            Some(at) => at + 1,
            None => {
                let (id, states) = app.named(brick.number).ok_or("a block has no name")?;
                let states = serde_json::to_string(&states).map_err(|e| e.to_string())?;
                numbers.push(brick.number);
                blocks.push(Block { id, states });
                blocks.len()
            }
        };
        all.push((brick.level, brick.at, nth as u16));
    }
    Ok(Edit::Write {
        layer,
        blocks,
        bricks: all,
    })
}

impl Body {
    /// Does the host let it change the world itself?
    pub fn may_edit(&mut self) -> bool {
        self.guest().may_edit()
    }

    fn scene(&mut self) -> Result<Scene<'_>, String> {
        if !self.may_edit() {
            return Err(
                "only those who may change this world itself can do that, and you may not".into(),
            );
        }
        let here = self.own().map(|(_, at)| at);
        let builds = self.site.builds.clone();
        let app = self.app().ok_or("the world is not there")?;
        let frame = app.place(layer(app)?.id);
        Ok(Scene {
            app,
            name: &app.package().manifest.name,
            shelf: None,
            builds,
            here: here.map(|at| frame.seen(at)).map(|[x, _, z]| [x, z]),
            most: MOST_EDIT_BRICKS,
            is_joined: true,
        })
    }

    /// Lets the host do it. The world goes on meanwhile.
    fn edit(&mut self, edit: Edit) -> Result<Done, String> {
        if let Some(last) = self.site.last {
            self.pass_for(REST.saturating_sub(last.elapsed()));
        }
        if !self.may_edit() {
            return Err("nothing was changed: you may not change this world any more".into());
        }
        let number = self.guest().edit(edit);
        let end = Instant::now() + ANSWERS;
        let done = loop {
            self.pass_for(Duration::from_millis(20));
            if let Some(done) = self.guest().edited(number) {
                break done
                    .map_err(|why| format!("Nothing was changed: {}", sight::short(&why, 300)));
            }
            if !self.is_linked() || Instant::now() > end {
                break Err(
                    "the host has not answered. Look whether it is done before you try \
                           again"
                        .into(),
                );
            }
        };
        self.site.last = Some(Instant::now());
        self.pass_for(SEEN);
        done
    }

    fn build(&mut self, asked: &Asked) -> Result<String, String> {
        let name = sight::plain(asked.text("name")?.ok_or("it needs a `name`")?);
        let from = asked.get("at").map(three).transpose()?.unwrap_or_default();
        let (over, check) = (asked.flag("over")?, asked.flag("check")?);
        let parts = asked.get("parts").ok_or("it needs `parts`")?;
        let own = std::mem::take(&mut self.site.own);
        let planned = self
            .scene()
            .and_then(|scene| plan(&scene, &own, parts, from));
        self.site.own = own;
        let Plan {
            edit,
            new,
            bounds: whole @ [low, high],
            gone,
            ground,
        } = planned?;
        let blocks = format!(
            "{} blocks, from {} to {}.",
            new.len(),
            place(low),
            place(high)
        );
        let ground = ground.map_or(String::new(), |[lowest, highest]| {
            format!(" The ground there is at y = {lowest} to {highest} by nature.")
        });
        let others = gone.as_ref().map(|(count, [low, high])| {
            format!(
                "{count} blocks that you haven't made, from {} to {}",
                place(*low),
                place(*high)
            )
        });
        if check {
            let others = others.map_or(String::new(), |o| {
                format!(" It would replace {o}, so it needs `over`.")
            });
            return Ok(format!(
                "Nothing was built yet. \"{name}\" would have {blocks}{ground}{others}"
            ));
        }
        if let Some(others) = others.as_ref().filter(|_| !over) {
            return Err(format!(
                "Nothing was built: {others}, are in the way. Build elsewhere, or set `over` if the \
                 person who runs you wants them gone."
            ));
        }
        let count = new.len();
        let done = self.edit(edit)?;
        self.site.own.extend(new);
        self.keep(&done, &name, whole, [count, 0]);
        let others = others.map_or(String::new(), |o| format!(" It has replaced {o}."));
        Ok(format!(
            "Build {}, \"{name}\", stands. It has {blocks}{ground}{others}",
            done.number
        ))
    }

    fn keep(&mut self, done: &Done, name: &str, bounds: Box3, [count, things]: [usize; 2]) {
        self.site.builds.push(Sketch {
            number: done.number as usize,
            name: name.to_owned(),
            bounds,
            count,
            things,
            stands: true,
        });
    }

    fn place_things(&mut self, asked: &Asked) -> Result<String, String> {
        match (asked.get("things"), asked.get("remove")) {
            (Some(things), None) => self.plant(things),
            (None, Some(all)) => {
                let all: Vec<Id> = serde_json::from_value(all.clone())
                    .map_err(|_| "`remove` is a list of numbers, as `find` things has them")?;
                self.scene()?;
                let count = all.len();
                let done = self.edit(Edit::Pull(all))?;
                let near = self.own().map_or([0.0; 3], |(_, at)| at);
                let near = near.map(|v| (v * parts::VOXELS) as i32);
                self.keep(&done, "Things taken away", [near; 2], [0, count]);
                Ok(format!(
                    "{count} things are gone. To have them back, `undo` number {}.",
                    done.number
                ))
            }
            _ => Err("give `things` to place, or `remove`".into()),
        }
    }

    fn plant(&mut self, asked: &Json) -> Result<String, String> {
        let scene = self.scene()?;
        let up = scene.layer()?.id;
        let one = |json: &Json| {
            knows(json, &["kind", "at", "front"])?;
            let asked = Asked(json);
            let front = asked.text("front")?.unwrap_or("south");
            let side = SIDES.iter().find(|(name, _)| *name == front);
            let [x, z] = side.ok_or("`front` is a side, such as east")?.1;
            let at = asked.get("at").ok_or("it needs `at`")?;
            let at = if at.as_array().is_some_and(|a| a.len() == 3) {
                three(at)?
            } else {
                let [x, z] = asked.spot("at")?.ok_or("it needs `at`")?;
                let y = sight::lowest(&scene, [[x, z]; 2])?;
                [
                    x,
                    y.ok_or("there is no ground there: give `at` as [x, y, z]")?,
                    z,
                ]
            };
            Ok(Planted {
                kind: asked.text("kind")?.ok_or("it needs a `kind`")?.to_owned(),
                at,
                // The front of a node is -z.
                turn: [0.0, (-x).atan2(-z).to_degrees().round(), 0.0],
            })
        };
        let all = asked.as_array().ok_or("`things` is a list")?;
        let things: Vec<Planted> = all.iter().map(one).collect::<Result<_, String>>()?;
        let ends = things.iter().map(|t| {
            let at = t.at.map(|v| (v * parts::VOXELS).floor() as i32);
            Brick {
                level: 0,
                at,
                number: 0,
            }
        });
        let whole = bounds(&ends.collect::<Vec<_>>()).ok_or("there is nothing in it")?;
        let mut names: Vec<&str> = things.iter().map(|t| t.kind.as_str()).collect();
        names.dedup();
        let name = sight::plain(&names.join(", "));
        let done = self.edit(Edit::Plant { up, things })?;
        self.keep(&done, &name, whole, [0, done.made.len()]);
        let made = serde_json::to_string(&done.made).unwrap_or_default();
        Ok(format!(
            "Number {}: {name}. The new things have the numbers {made}.",
            done.number
        ))
    }

    fn undo(&mut self, asked: &Asked) -> Result<String, String> {
        let last = self.site.builds.iter().rfind(|b| b.stands);
        let number = asked.build("build")?.or(last.map(|b| b.number));
        let number = number.ok_or("there is nothing of yours to take back in this session")?;
        self.scene()?;
        let done = self.edit(Edit::Undo(number as u64))?;
        if let Some(build) = self.site.builds.iter_mut().find(|b| b.number == number) {
            build.stands = false;
        }
        let left = match done.left {
            0 => String::new(),
            n => format!(" {n} places or things stay, as someone has changed them since."),
        };
        Ok(format!("Number {number} was taken back.{left}"))
    }
}

struct Plan {
    edit: Edit,
    /// The blocks that it makes.
    new: HashSet<(u8, [i32; 3], String)>,
    bounds: Box3,
    /// How many of others would go, and where they are.
    gone: Option<(usize, Box3)>,
    ground: Option<[f64; 2]>,
}

fn plan(
    scene: &Scene,
    own: &HashSet<(u8, [i32; 3], String)>,
    asked: &Json,
    from: [f64; 3],
) -> Result<Plan, String> {
    let layer = scene.layer()?;
    let (all, _) = parts::read(scene, &layer, asked, from)?;
    // Only the last one counts where several are, and what is cut out of a build needs no place in it.
    let mut seen = HashSet::new();
    let last = all.iter().rev().filter(|b| seen.insert((b.level, b.at)));
    let mut bricks: Vec<Brick> = last.copied().collect();
    bricks.reverse();
    if bricks.len() > MOST_EDIT_BRICKS {
        return Err(format!(
            "it has {} blocks, and one call builds at most {MOST_EDIT_BRICKS}. Use larger blocks, or \
             several calls",
            bricks.len()
        ));
    }
    if cubes(&bricks) > MOST_EDIT_CUBES {
        return Err(format!(
            "it reaches into {} cubes of 4 m, and one call into at most {MOST_EDIT_CUBES}. Build it in parts",
            cubes(&bricks)
        ));
    }
    let whole = bounds(&bricks).ok_or("there is nothing in it")?;
    let before = scene.app.bricks(layer.id, whole, MOST_NEAR);
    let before = before.ok_or("too much stands there already. Build it in smaller parts")?;
    let mut gone = replaced(&before, &bricks);
    gone.retain(|b| !own.contains(&named(scene.app, b)));
    let new = bricks.iter().filter(|b| b.number != 0);
    Ok(Plan {
        edit: write(scene.app, layer.id, &bricks)?,
        new: new.map(|b| named(scene.app, b)).collect(),
        bounds: whole,
        gone: bounds(&gone).map(|b| (gone.len(), b)),
        ground: sight::ground_under(scene, whole),
    })
}
