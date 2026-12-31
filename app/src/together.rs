//! One world for people on several machines. The host runs the app. A guest has the same files and
//! follows: it gets the whole tree when it comes, and then what has changed. It sends only what its
//! people do. How the bytes travel is up to others.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

use glam::DVec3;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    acts::Act,
    ahead::Ahead,
    app::{App, STEPS_A_SECOND},
    cameras,
    cells::{Moving, Place},
    edits::{By, Done, Edit, Edits, REST},
    files::{Fault, Files},
    grid::Corner,
    host::World,
    input::{self, Input, Order, Seats},
    models::Look,
    outside::Answer,
    package::Package,
    place::Frame,
    session::Errand,
    smooth::{Measures, Tuning, is_place},
    sounds::{Fade, Shot, Track},
    talk::{Speaking, Speech},
    tree::{Change, Id},
    value::Value,
};

/// Of what the two say to each other.
/// 10: guests let sleep what stands still. Without that a world full of vehicles is too much for them.
/// 11: the ground under a car, which a page has to know to drive ahead of the host.
/// 12: a person can be called something else in the middle of it.
/// 13: an admin can change the world itself, where the server allows it.
const VERSION: u32 = 13;
/// Steps between two packets.
const PACE: f64 = 3.0;
/// Steps after which something is said even if nothing happens.
const QUIET: f64 = 300.0;
/// Bytes. Smaller ones are not packed.
const SMALL: usize = 256;
/// Larger messages to a guest go in parts, so that it hears something also on a slow line.
const PART: usize = 256 << 10;
/// What a part begins with: more follow, or it is the last one.
const PARTS: [u8; 2] = [2, 3];
const MOST_BYTES: usize = 256 << 20;
/// Of one machine.
const MOST_DEVICES: usize = 64;
const MOST_LINKS: usize = 256;
const MOST_NAME: usize = 64;
const MOST_CARD: usize = 256;
/// Seconds that a connection has to say who it is.
const NAMELESS: f64 = 10.0;
/// Steps of a guest that wait for theirs here, and what may come in one.
const MOST_STEPS: usize = 120;
const MOST_IN_STEP: usize = 1000;
const MOST_WHY: usize = 200;
/// Edits of a guest that wait for an answer.
const MOST_EDITS: usize = 16;
/// What is this many times farther than `node.near` goes, so that nothing flickers at the edge.
const LEAVES: f64 = 1.25;
/// Bytes of what a machine tells its people's nodes.
const MOST_TOLD: usize = 256 << 10;

#[derive(Serialize, Deserialize)]
enum ToHost {
    Hello {
        version: u32,
        invitation: String,
        name: String,
        /// What they say of themselves. The app knows what it means.
        card: String,
        /// Only this machine knows it. Who comes back with it is the same person.
        key: String,
        /// Of the files that it has.
        digest: Option<u64>,
    },
    Sit {
        device: u32,
        kind: String,
        name: String,
    },
    Rise(u32),
    Feel(Vec<(u32, String, f64)>),
    Press {
        person: i64,
        action: String,
        down: bool,
    },
    Act(i64, Id, Act),
    /// What someone there has said, as a WAV file, or why nothing was heard.
    Heard(u64, Result<Vec<u8>, String>),
    /// This person would like to hear the others, and be heard.
    Enter(i64),
    /// How loud someone speaks there.
    Loud(i64, f64),
    /// What the machine of someone tells their nodes, as JSON: that can't be too deep to read.
    Machine(i64, String, String),
    /// So far went the step of the guest with this number. It runs its people ahead.
    Step(u32),
    /// They have another name or card now, as in `Hello`.
    Called {
        name: String,
        card: String,
    },
    /// An admin changes the world. The answer has the same number.
    Edit(u32, Edit),
}

#[derive(Serialize, Deserialize)]
enum ToGuest {
    No(String),
    Files(Files, Vec<Files>),
    /// All there is.
    Whole(Packet),
    Packet(Packet),
    /// The next packet has all until this step of the guest.
    Answer(u32),
    /// Listen to this person until they stop.
    Listen(u64, i64),
    /// Where voices are, and what lets one in.
    Room {
        address: String,
        token: String,
    },
    /// So many bytes come now, until all is there: the files, if the guest needs them, and the world.
    Coming(u64),
    /// This guest may edit.
    MayEdit,
    /// What came of an edit, or why it was refused.
    Edited(u32, Result<Done, String>),
}

#[derive(Default, Serialize, Deserialize)]
struct Packet {
    now: u64,
    /// The number of the next node.
    next: u32,
    gone: Vec<Id>,
    /// Their numbers and kinds.
    made: Vec<(Id, String)>,
    /// Hung last below another, in this order.
    hung: Vec<(Id, Option<Id>)>,
    set: Vec<(Id, Values)>,
    #[serde(with = "beside")]
    blocks: Vec<(Id, Cells)>,
    moving: Vec<(Id, Vec<(Place, Moving)>)>,
    tracks: Option<BTreeMap<Id, Track>>,
    levels: Option<BTreeMap<String, Fade>>,
    speaking: Option<BTreeMap<Id, Speaking>>,
    /// The sounds of those that are new.
    speech: Vec<(u64, Vec<u8>)>,
    shots: Vec<Shot>,
    rumbles: Vec<(i64, [f64; 2], f64)>,
    orders: Vec<Order>,
    focus: Vec<(Id, Option<i64>)>,
    /// Which person has which device of the guest.
    people: Option<Vec<(u32, i64)>>,
}

/// Cells by where they are from the one before, so that a large world is packed to little: most
/// of them are beside each other.
mod beside {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::{Cells, Id};

    pub fn serialize<S: Serializer>(all: &[(Id, Cells)], to: S) -> Result<S::Ok, S::Error> {
        let from = |cells: &Cells| -> Cells {
            let mut last = [0; 3];
            let cell = |&(at, size, number): &([i32; 3], u8, u16)| {
                let far = [0, 1, 2].map(|a| i32::wrapping_sub(at[a], last[a]));
                last = at;
                (far, size, number)
            };
            cells.iter().map(cell).collect()
        };
        let all: Vec<(Id, Cells)> = all.iter().map(|(id, cells)| (*id, from(cells))).collect();
        all.serialize(to)
    }

    pub fn deserialize<'a, D: Deserializer<'a>>(from: D) -> Result<Vec<(Id, Cells)>, D::Error> {
        let mut all = Vec::<(Id, Cells)>::deserialize(from)?;
        for (_, cells) in &mut all {
            let mut last = [0i32; 3];
            for (at, ..) in cells {
                *at = [0, 1, 2].map(|a| last[a].wrapping_add(at[a]));
                last = *at;
            }
        }
        Ok(all)
    }
}

fn pack(message: &impl Serialize) -> Arc<[u8]> {
    pack_to(message, 1)
}

/// The higher the level, the less it is and the longer it takes.
fn pack_to(message: &impl Serialize, level: u8) -> Arc<[u8]> {
    let plain = postcard::to_stdvec(message).expect("all of it can be written");
    let mut all = Vec::with_capacity(plain.len() + 1);
    if plain.len() > SMALL {
        all.push(1);
        all.extend(miniz_oxide::deflate::compress_to_vec(&plain, level));
    } else {
        all.push(0);
        all.extend(plain);
    }
    all.into()
}

fn unpack<T: DeserializeOwned>(bytes: &[u8], most: usize) -> Result<T, String> {
    let odd = || "that is not a message of Lohko".to_owned();
    let (how, rest) = bytes.split_first().ok_or_else(odd)?;
    let plain = match how {
        0 => rest.to_vec(),
        _ => miniz_oxide::inflate::decompress_to_vec_with_limit(rest, most).map_err(|_| odd())?,
    };
    postcard::from_bytes(&plain).map_err(|_| odd())
}

/// What was packed, in parts if it is large.
fn parts(bytes: Arc<[u8]>) -> Vec<Arc<[u8]>> {
    if bytes.len() <= PART {
        return vec![bytes];
    }
    let all = bytes.chunks(PART);
    let last = all.len() - 1;
    let part = |(n, part): (usize, &[u8])| [&[PARTS[usize::from(n == last)]], part].concat().into();
    all.enumerate().map(part).collect()
}

/// FNV-1a.
pub(crate) fn digest(parts: impl IntoIterator<Item = impl AsRef<[u8]>>) -> u64 {
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |byte: u8| sum = (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
    for part in parts {
        let part = part.as_ref();
        // As many bytes on the web as natively.
        let long = part.len() as u64;
        long.to_le_bytes().into_iter().for_each(&mut add);
        part.iter().copied().for_each(&mut add);
    }
    sum
}

/// The same for two that have the same files, whatever their folders are called.
fn digest_of(app: &Files, kits: &[Files]) -> u64 {
    let all = std::iter::once(app).chain(kits);
    digest(all.flat_map(|files| {
        let texts = files.texts.iter().map(|(p, t)| (p, t.as_bytes()));
        let sounds = files.bytes.iter().map(|(p, b)| (p, &b[..]));
        let each = |(p, b): (&String, &[u8])| [p.as_bytes().to_vec(), b.to_vec()];
        texts.chain(sounds).flat_map(each).collect::<Vec<_>>()
    }))
}

type Values = Vec<(String, Option<Value>)>;
/// Cells with one number, of any size.
type Cells = Vec<(Corner, u8, u16)>;

/// What has changed since the last packet. What it is now is looked up when that is sent.
#[derive(Default)]
struct News {
    gone: BTreeSet<Id>,
    made: BTreeSet<Id>,
    /// By when they were hung last.
    hung: BTreeMap<u64, Id>,
    when: BTreeMap<Id, u64>,
    set: BTreeMap<Id, BTreeSet<String>>,
    /// Someone else may see them now.
    seen: BTreeSet<Id>,
    blocks: BTreeMap<Id, Vec<[Corner; 2]>>,
    shots: Vec<Shot>,
    focus: Vec<(Id, Option<i64>)>,
}

impl News {
    fn hang(&mut self, id: Id) {
        let next = self.hung.keys().next_back().map_or(0, |n| n + 1);
        if let Some(old) = self.when.insert(id, next) {
            self.hung.remove(&old);
        }
        self.hung.insert(next, id);
    }

    fn note(&mut self, world: &World, changes: &[Change], private: bool) {
        for change in changes {
            match change {
                Change::Made { id, .. } => {
                    self.made.insert(*id);
                    self.hang(*id);
                }
                Change::Gone { id, .. } => _ = self.gone.insert(*id),
                Change::Moved { id, .. } => {
                    self.hang(*id);
                    if private {
                        self.seen.extend(below(world, *id));
                    }
                }
                Change::Set { id, name, .. } => {
                    self.set.entry(*id).or_default().insert(name.clone());
                    if name == "node.for" {
                        self.seen.extend(below(world, *id));
                    }
                }
                Change::Blocks { id, low, high } => {
                    self.blocks.entry(*id).or_default().push([*low, *high]);
                }
            }
        }
    }
}

/// A node with all below it, from the top.
fn below(world: &World, id: Id) -> Vec<Id> {
    let mut all = vec![id];
    let mut at = 0;
    while at < all.len() {
        all.extend(world.tree.down(all[at]));
        at += 1;
    }
    all
}

/// Is a node there for one of these people?
pub(crate) fn is_for(world: &World, id: Id, people: &dyn Fn(i64) -> bool) -> bool {
    std::iter::successors(Some(id), |id| world.tree.up(*id)).all(|id| {
        match world.tree.get(id, "node.for") {
            Some(Value::Int(person)) => people(*person),
            _ => true,
        }
    })
}

/// Which nodes are only for those near them, and where people are.
#[derive(Default)]
struct Near {
    /// Each with where it is and how far it is known.
    nodes: Vec<(Id, DVec3, f64)>,
    /// Bodies and cameras.
    people: Vec<(Option<i64>, DVec3)>,
}

impl Near {
    fn of(world: &World) -> Self {
        let tree = &world.tree;
        let at = |id| DVec3::from(world.frame(id).at);
        let far = |id| tree.get(id, "node.near").and_then(|v| v.number());
        let nodes: Vec<_> = tree
            .with("node.near")
            .iter()
            .filter_map(|&id| Some((id, at(id), far(id)?)))
            .collect();
        if nodes.is_empty() {
            return Self::default();
        }
        let mut people = Vec::new();
        for &id in tree.with("input.person") {
            if let Some(Value::Int(person)) = tree.get(id, "input.person") {
                people.push((Some(*person), at(id)));
            }
        }
        for &id in tree.with("camera") {
            if tree.get(id, "camera.on") != Some(&Value::Flag(false)) {
                people.push((cameras::person(tree, id), at(id)));
            }
        }
        Self { nodes, people }
    }

    /// The nodes that are too far from all of these people. `before` were so until now.
    fn far(&self, whose: &BTreeSet<i64>, before: &BTreeSet<Id>) -> BTreeSet<Id> {
        // A camera for all doesn't tell where somebody is if they have a place of their own.
        let own = |(p, _): &&(Option<i64>, DVec3)| p.is_some_and(|p| whose.contains(&p));
        let mut from: Vec<DVec3> = self.people.iter().filter(own).map(|(_, at)| *at).collect();
        if from.is_empty() {
            let all = self.people.iter().filter(|(p, _)| p.is_none());
            from.extend(all.map(|(_, at)| *at));
        }
        if from.is_empty() {
            return BTreeSet::new();
        }
        let is_far = |(id, at, near): &&(Id, DVec3, f64)| {
            let most = if before.contains(id) {
                *near
            } else {
                near * LEAVES
            };
            from.iter().all(|f| f.distance(*at) > most)
        };
        self.nodes
            .iter()
            .filter(is_far)
            .map(|(id, ..)| *id)
            .collect()
    }
}

/// Is a node, or one above it, among these?
fn is_in(world: &World, id: Id, all: &BTreeSet<Id>) -> bool {
    !all.is_empty()
        && std::iter::successors(Some(id), |id| world.tree.up(*id)).any(|id| all.contains(&id))
}

/// Not everyone gets nodes that have one of these.
fn is_private(name: &str) -> bool {
    name == "node.for" || name == "node.near"
}

struct Link {
    /// What the room server calls this connection.
    room: String,
    /// None until it has said who it is.
    seats: Option<Seats>,
    /// Is it someone whom the server that brings them doesn't know?
    visitor: bool,
    /// Does that server say that the world is theirs to look after?
    admin: bool,
    /// May they change the world itself too?
    edits: bool,
    /// Their account, if that server tells it.
    account: String,
    /// Seconds until it may edit again.
    rests: f64,
    /// Seconds without that.
    nameless: f64,
    /// Its number of a device, and ours.
    devices: BTreeMap<u32, i64>,
    /// The nodes that it knows, if some are not for all.
    seen: BTreeSet<Id>,
    /// The people that `seen` was worked out for.
    known: BTreeSet<i64>,
    /// The nodes that are too far from them.
    far: BTreeSet<Id>,
    told: Option<Vec<(u32, i64)>>,
    rumbles: Vec<(i64, [f64; 2], f64)>,
    orders: Vec<Order>,
    /// Whom it was asked to listen to, and for what.
    listens: BTreeMap<u64, i64>,
    /// What it knows of sounds and speech, if some are not for all.
    tracks: BTreeMap<Id, Track>,
    speaking: BTreeMap<Id, Speaking>,
    paced: Option<Paced>,
}

/// Steps of a guest that runs ahead. Each counts in one step here, so that both do the same.
#[derive(Default)]
struct Paced {
    /// What has come of the step that is not over.
    open: Vec<ToHost>,
    waits: VecDeque<(u32, Vec<ToHost>)>,
    /// The last one that was taken.
    taken: u32,
    /// How many have waited at least, in so many steps.
    least: usize,
    steps: u32,
}

impl Paced {
    /// What counts now. If more always wait than are needed, some are taken together.
    fn next(&mut self) -> Vec<ToHost> {
        self.least = self.least.min(self.waits.len());
        self.steps += 1;
        let mut count = 1;
        if self.steps >= 60 {
            count += self.least.saturating_sub(2);
            (self.steps, self.least) = (0, usize::MAX);
        }
        count += self.waits.len().saturating_sub(MOST_STEPS);
        let mut all = Vec::new();
        for (number, step) in self.waits.drain(..count.min(self.waits.len())) {
            self.taken = number;
            all.extend(step);
        }
        all
    }
}

/// The side that runs the app.
pub struct Host {
    files: Arc<[u8]>,
    digest: u64,
    invitation: String,
    links: BTreeMap<u32, Link>,
    news: News,
    /// Is anything only for one person, or for those near it?
    private: bool,
    now: u64,
    since: f64,
    fired: u64,
    tracks: BTreeMap<Id, Track>,
    levels: BTreeMap<String, Fade>,
    speaking: BTreeMap<Id, Speaking>,
    pub(crate) errands: Vec<Errand>,
    stamps: BTreeMap<Id, u64>,
    out: Vec<(u32, Arc<[u8]>)>,
    dropped: Vec<u32>,
    edits: Edits,
}

impl Host {
    /// `app` runs these files. Only those who know the invitation come in. It must be made before
    /// anyone sits down here: people in a save have to come back, or they leave.
    pub fn new(
        app: &mut App,
        files: (Files, Vec<Files>),
        invitation: &str,
    ) -> Result<Self, String> {
        if !app.package().manifest.shared {
            return Err("the app is not made to be shared: app.toml has no `shared = true`".into());
        }
        app.nobody_here();
        let world = app.world();
        let (own, kits) = files;
        let uses = &app.package().manifest.uses;
        let kits: Vec<Files> = kits.into_iter().filter(|k| k.is_kit_of(uses)).collect();
        Ok(Self {
            digest: digest_of(&own, &kits),
            // Only once, and sent often.
            files: pack_to(&ToGuest::Files(own, kits), 6),
            invitation: invitation.to_owned(),
            links: BTreeMap::new(),
            news: News::default(),
            private: !world.tree.with("node.for").is_empty()
                || !world.tree.with("node.near").is_empty(),
            now: world.now,
            since: 0.0,
            fired: world.fired,
            tracks: world.tracks.clone(),
            levels: world.levels.clone(),
            speaking: world.talk.speaking.clone(),
            errands: Vec::new(),
            stamps: BTreeMap::new(),
            out: Vec::new(),
            dropped: Vec::new(),
            edits: Edits::default(),
        })
    }

    /// From now on others come in with this one. Those who are here stay.
    pub fn invite(&mut self, invitation: &str) {
        self.invitation = invitation.to_owned();
    }

    /// Someone has a connection, with a new number. False if there are too many.
    pub fn came(&mut self, link: u32) -> bool {
        self.came_from(link, String::new())
    }

    pub(crate) fn came_from(&mut self, link: u32, room: String) -> bool {
        if self.links.len() >= MOST_LINKS {
            return false;
        }
        let new = Link {
            room,
            seats: None,
            visitor: false,
            admin: false,
            edits: false,
            account: String::new(),
            rests: 0.0,
            nameless: 0.0,
            devices: BTreeMap::new(),
            seen: BTreeSet::new(),
            known: BTreeSet::new(),
            far: BTreeSet::new(),
            told: None,
            rumbles: Vec::new(),
            orders: Vec::new(),
            listens: BTreeMap::new(),
            tracks: BTreeMap::new(),
            speaking: BTreeMap::new(),
            paced: None,
        };
        self.links.insert(link, new);
        true
    }

    /// The server that brings this connection doesn't know who it is. The app hears of that.
    pub fn visits(&mut self, link: u32) {
        if let Some(own) = self.links.get_mut(&link) {
            own.visitor = true;
        }
    }

    /// The server that brings this connection says that it is of an admin, and of which account if
    /// it knows that.
    pub fn admits_admin(&mut self, link: u32, account: &str) {
        if let Some(own) = self.links.get_mut(&link) {
            (own.admin, own.account) = (true, account.to_owned());
        }
    }

    /// The same, and that this one may change the world itself. That lasts as long as the connection.
    pub fn admits_editor(&mut self, link: u32, account: &str) {
        self.admits_admin(link, account);
        if let Some(own) = self.links.get_mut(&link) {
            own.edits = true;
        }
    }

    /// A line for each edit of an admin since this was last asked, for whoever runs the host.
    pub fn take_edits(&mut self) -> Vec<String> {
        std::mem::take(&mut self.edits.told)
    }

    /// The connection is gone. Its people stay for a while, in case they come back.
    pub fn left(&mut self, app: &mut App, link: u32) {
        if let Some(seats) = self.links.remove(&link).and_then(|l| l.seats) {
            // Nobody will tell any more that they are silent.
            seats.people().for_each(|person| app.loud(person, 0.0));
            seats.lose(app);
        }
    }

    /// Ends a connection from this side, after what is still to be sent.
    pub fn drop_link(&mut self, app: &mut App, link: u32) {
        self.left(app, link);
        self.dropped.push(link);
    }

    /// Without an invitation nobody comes in.
    pub fn is_shut(&self) -> bool {
        self.invitation.is_empty()
    }

    /// All connections are gone, and their numbers may be used again.
    pub fn drop_all(&mut self, app: &mut App) {
        let links: Vec<u32> = self.links.keys().copied().collect();
        links.into_iter().for_each(|link| self.left(app, link));
        self.dropped.clear();
        self.out.clear();
    }

    /// How many other machines are here.
    pub fn guests(&self) -> usize {
        self.links.values().filter(|l| l.seats.is_some()).count()
    }

    /// What a guest says. After an error, its connection should be closed.
    pub fn hear(&mut self, app: &mut App, link: u32, bytes: &[u8]) -> Result<(), String> {
        let message: ToHost = unpack(bytes, 1 << 20)?;
        let Some(own) = self.links.get_mut(&link) else {
            return Err("it has no connection".into());
        };
        if own.seats.is_some() {
            use ToHost::{Act, Feel, Press, Rise, Sit, Step};
            match (message, &mut own.paced) {
                (Step(number), paced) => {
                    let paced = paced.get_or_insert_default();
                    let step = std::mem::take(&mut paced.open);
                    paced.waits.push_back((number, step));
                    if paced.waits.len() > MOST_STEPS * 2 {
                        return Err("it goes too far ahead".into());
                    }
                    return Ok(());
                }
                (
                    message @ (Sit { .. } | Rise(_) | Feel(_) | Press { .. } | Act(..)),
                    Some(paced),
                ) => {
                    if paced.open.len() >= MOST_IN_STEP {
                        return Err("it does too much at once".into());
                    }
                    paced.open.push(message);
                    return Ok(());
                }
                (message, _) => return self.take(app, link, message),
            }
        }
        self.take(app, link, message)
    }

    /// Must be called before every step.
    pub fn before(&mut self, app: &mut App) {
        let paced = |(link, own): (&u32, &mut Link)| Some((*link, own.paced.as_mut()?.next()));
        let all: Vec<_> = self.links.iter_mut().filter_map(paced).collect();
        for (link, step) in all {
            let taken = step
                .into_iter()
                .try_for_each(|message| self.take(app, link, message));
            if taken.is_err() {
                self.drop_link(app, link);
            }
        }
    }

    fn take(&mut self, app: &mut App, link: u32, message: ToHost) -> Result<(), String> {
        let Some(own) = self.links.get_mut(&link) else {
            return Err("it has no connection".into());
        };
        let long = |text: &str| text.len() > MOST_NAME;
        let seats = match (message, &mut own.seats) {
            (
                ToHost::Hello {
                    version,
                    invitation,
                    name,
                    card,
                    key,
                    digest,
                },
                None,
            ) => {
                let why = if version != VERSION {
                    "The world has another version of Lohko than this page. Reload it, or open the page of the world itself."
                } else if self.is_shut() || invitation != self.invitation {
                    "The invitation is not right."
                } else if long(&name) || key.len() < 16 || long(&key) {
                    "The name is too long."
                } else if card.len() > MOST_CARD {
                    "What it says of itself is too long."
                } else {
                    return self.welcome(app, link, ([name, card, key], digest));
                };
                self.refuse(link, why);
                return Err(why.into());
            }
            (_, None) => return Err("it has not said who it is".into()),
            (ToHost::Hello { .. }, Some(_)) => return Err("it says hello twice".into()),
            (message, Some(seats)) => (message, seats),
        };
        match seats {
            (ToHost::Sit { device, kind, name }, seats) => {
                let known = ["gamepad", "keys", "mouse", "touch"].contains(&kind.as_str());
                if !known || own.devices.len() >= MOST_DEVICES || own.devices.contains_key(&device)
                {
                    return Err("such a device can't be".into());
                }
                let name: String = name.chars().take(MOST_NAME).collect();
                if let Some(id) = seats.sit(app, &kind, &name) {
                    own.devices.insert(device, id);
                }
            }
            (ToHost::Rise(device), seats) => {
                if let Some(id) = own.devices.remove(&device) {
                    seats.rise(app, id);
                }
            }
            (ToHost::Feel(all), _) => {
                for (device, control, far) in all {
                    if !input::is_control(&control) {
                        return Err("there is no such button".into());
                    }
                    if let Some(id) = own.devices.get(&device) {
                        app.feel(*id, &control, far);
                    }
                }
            }
            (
                ToHost::Press {
                    person,
                    action,
                    down,
                },
                seats,
            ) => {
                let known = app.package().actions.iter().any(|a| a.name == action);
                if !known || !seats.people().any(|p| p == person) {
                    return Err("it can't press that".into());
                }
                app.press(person, &action, down);
            }
            (ToHost::Act(person, node, act), seats) => {
                if !seats.people().any(|p| p == person) {
                    return Err("it is not that person".into());
                }
                app.act(person, node, act);
            }
            (ToHost::Heard(number, sound), _) => {
                // Only what was asked for: nobody can speak for others.
                if own.listens.remove(&number).is_some() {
                    match sound {
                        // It may have been given up meanwhile. Then nobody else should get it.
                        Ok(_) if !app.world().waits_for(number) => {}
                        Ok(sound) => self.errands.push(Errand::Transcribe(number, sound)),
                        Err(why) => {
                            let why = why.chars().take(MOST_WHY).collect();
                            app.answer(number, Answer::Refused(why));
                        }
                    }
                }
            }
            (ToHost::Machine(person, what, value), seats) => {
                let fits = what.len() <= MOST_NAME && value.len() <= MOST_TOLD;
                let value = serde_json::from_str::<Value>(&value).ok().filter(|_| fits);
                let Some(value) = value else {
                    return Err("it can't tell that".into());
                };
                if !seats.people().any(|p| p == person) {
                    return Err("it can't tell that".into());
                }
                app.machine_says(person, &what, value);
            }
            (ToHost::Enter(person), seats) => {
                if !seats.people().any(|p| p == person) {
                    return Err("it is not that person".into());
                }
                self.errands.push(Errand::Enter(link, person));
            }
            (ToHost::Called { name, card }, seats) => {
                if long(&name) || card.len() > MOST_CARD {
                    return Err("what it says of itself is too long".into());
                }
                seats.change(app, &name, &card);
            }
            (ToHost::Edit(number, edit), seats) => {
                let person = seats.people().next();
                let done = if own.rests > 0.0 {
                    Err("one edit a second, not more".to_owned())
                } else {
                    // Refused ones count too, as they are work as well.
                    own.rests = REST;
                    let who = match own.account.as_str() {
                        "" => format!("machine {:016x}", seats.key()),
                        account => account.to_owned(),
                    };
                    let person = person.ok_or("nobody is there")?;
                    let may = own.edits;
                    let by = By { who, person, may };
                    self.edits.take(app, &by, edit)
                };
                self.out.push((link, pack(&ToGuest::Edited(number, done))));
            }
            (ToHost::Loud(person, level), seats) => {
                if !seats.people().any(|p| p == person) || !level.is_finite() {
                    return Err("it is not that person".into());
                }
                app.loud(person, level);
            }
            (ToHost::Hello { .. } | ToHost::Step(_), _) => unreachable!("it was seen above"),
        }
        Ok(())
    }

    /// Asks the machine of a person to listen to them. False if nobody there has that number.
    pub(crate) fn listen(&mut self, number: u64, person: i64) -> bool {
        let has = |l: &Link| {
            let seats = l.seats.as_ref();
            seats.is_some_and(|s| s.people().any(|p| p == person))
        };
        let Some((to, link)) = self.links.iter_mut().find(|(_, l)| has(l)) else {
            return false;
        };
        // What was not answered was given up long ago.
        if link.listens.len() >= MOST_DEVICES {
            link.listens.pop_first();
        }
        link.listens.insert(number, person);
        self.out.push((*to, pack(&ToGuest::Listen(number, person))));
        true
    }

    /// Lets a guest into the room where voices are, as `Errand::Enter` asked.
    pub fn room(&mut self, link: u32, address: &str, token: &str) {
        let (address, token) = (address.to_owned(), token.to_owned());
        if self.links.contains_key(&link) {
            self.out
                .push((link, pack(&ToGuest::Room { address, token })));
        }
    }

    fn refuse(&mut self, link: u32, why: &str) {
        self.out.push((link, pack(&ToGuest::No(why.to_owned()))));
    }

    fn welcome(
        &mut self,
        app: &mut App,
        link: u32,
        ([name, card, key], has): ([String; 3], Option<u64>),
    ) -> Result<(), String> {
        let key = digest([key]);
        // The same machine has a new connection, and the old one isn't known to be dead yet.
        let same = |l: &Link| l.seats.as_ref().is_some_and(|s| s.key() == key);
        let old: Vec<u32> = self
            .links
            .iter()
            .filter(|(_, l)| same(l))
            .map(|(n, _)| *n)
            .collect();
        for old in old {
            self.refuse(old, "You have come in from somewhere else.");
            self.drop_link(app, old);
        }
        let own = &self.links[&link];
        let is = [own.visitor, own.admin];
        let mut seats = Seats::far(key, own.room.clone(), &name, &card, is);
        if !seats.enter(app) {
            let why = "The world is full.";
            self.refuse(link, why);
            return Err(why.into());
        }
        let own = self.links.get_mut(&link).expect("it was seen");
        own.seats = Some(seats);
        let whole = pack(&ToGuest::Whole(whole(&app.world(), own, self.private)));
        let files = (has != Some(self.digest)).then(|| self.files.clone());
        let all: Vec<_> = files.into_iter().chain([whole]).collect();
        let bytes = all.iter().map(|m| m.len() as u64).sum();
        self.out.push((link, pack(&ToGuest::Coming(bytes))));
        self.out.extend(all.into_iter().map(|m| (link, m)));
        if self.links.get(&link).is_some_and(|own| own.edits) {
            self.out.push((link, pack(&ToGuest::MayEdit)));
        }
        Ok(())
    }

    /// Must be called after every step, with what that gave.
    pub fn note(&mut self, app: &mut App, changes: &[Change]) {
        let world = &mut *app.world_mut();
        let secret = |c: &Change| matches!(c, Change::Set { name, .. } if is_private(name));
        if !self.private && changes.iter().any(secret) {
            self.private = true;
            let known = world.tree.ids().filter(|id| !self.news.made.contains(id));
            let known: BTreeSet<Id> = known.chain(self.news.gone.iter().copied()).collect();
            for link in self.links.values_mut() {
                link.seen = known.clone();
                link.tracks.clone_from(&self.tracks);
                link.speaking.clone_from(&self.speaking);
            }
            // Those that this step made are not known either.
            let made = |c: &Change| match c {
                Change::Made { id, .. } => Some(*id),
                _ => None,
            };
            for id in changes.iter().filter_map(made) {
                self.links.values_mut().for_each(|l| _ = l.seen.remove(&id));
            }
        }
        self.news.note(world, changes, self.private);
        let new = (world.fired - self.fired).min(world.shots.len() as u64) as usize;
        self.fired = world.fired;
        let first = world.shots.len() - new;
        self.news.shots.extend_from_slice(&world.shots[first..]);
        self.news.focus.extend_from_slice(&world.focus);
        let Input {
            rumbles, orders, ..
        } = &mut world.input;
        for link in self.links.values_mut() {
            let Some(seats) = &link.seats else { continue };
            let own = rumbles.extract_if(.., |(person, ..)| seats.people().any(|p| p == *person));
            link.rumbles.extend(own);
            let own = orders.extract_if(.., |(person, ..)| seats.people().any(|p| p == *person));
            link.orders.extend(own);
        }
        // Nobody would ever take what is for someone who has left, and there is room for only so much.
        let people = &world.people;
        let here = |person: &i64| people.get(person).is_some_and(|p| p.away.is_none());
        rumbles.retain(|(person, ..)| here(person));
        orders.retain(|(person, ..)| here(person));
    }

    /// Lets time go by. Then `take_out` has what is to be sent.
    pub fn pass(&mut self, app: &App, seconds: f64) {
        let dropped = &mut self.dropped;
        self.links.retain(|number, link| {
            link.nameless += seconds;
            link.rests -= seconds;
            let stays = link.seats.is_some() || link.nameless < NAMELESS;
            if !stays {
                dropped.push(*number);
            }
            stays
        });
        self.since += seconds * STEPS_A_SECOND;
        let world = &*app.world();
        // Not later than needed: the next steps come a little early or late.
        if self.since < PACE - 0.5 {
            return;
        }
        let people = |link: &Link| {
            let seats = link.seats.as_ref();
            let all = link.devices.iter();
            all.filter_map(|(own, id)| Some((*own, seats?.person_with(*id)?)))
                .collect::<Vec<_>>()
        };
        let still = self.now == world.now;
        // Now and then a word, so that a guest knows that the host is there.
        if still
            && self.since < QUIET
            && !self
                .links
                .values()
                .any(|l| l.seats.is_some() && l.told.as_ref() != Some(&people(l)))
        {
            return;
        }
        self.since = 0.0;
        self.now = world.now;
        let news = std::mem::take(&mut self.news);
        let mut common = Packet {
            now: world.now,
            next: world.tree.next(),
            ..Packet::default()
        };
        if self.tracks != world.tracks {
            self.tracks.clone_from(&world.tracks);
            common.tracks = Some(world.tracks.clone());
        }
        if self.levels != world.levels {
            self.levels.clone_from(&world.levels);
            common.levels = Some(world.levels.clone());
        }
        if self.speaking != world.talk.speaking {
            let old = std::mem::replace(&mut self.speaking, world.talk.speaking.clone());
            if !self.private {
                common.speech = speech_of(world, new_in(&self.speaking, &old));
                common.speaking = Some(self.speaking.clone());
            }
        }
        common.shots.clone_from(&news.shots);
        common.focus.clone_from(&news.focus);
        for (id, field) in &world.fields {
            let state = &field.state;
            if self.stamps.insert(*id, state.stamp) != Some(state.stamp) {
                let all = state.moving.iter().map(|(p, m)| (*p, m.clone()));
                common.moving.push((*id, all.collect()));
            }
        }
        if !self.private {
            fill(&mut common, world, &news, &news.seen, &|_| Know::Same);
            let bytes = pack(&ToGuest::Packet(common));
            let mut again: Option<Packet> = None;
            for (number, link) in &mut self.links {
                if link.seats.is_none() {
                    continue;
                }
                self.out.extend(answer(*number, link));
                let told = people(link);
                if link.told.as_ref() == Some(&told)
                    && link.rumbles.is_empty()
                    && link.orders.is_empty()
                {
                    self.out.push((*number, bytes.clone()));
                    continue;
                }
                // Only a few packets have more than all others get.
                let own = again
                    .take()
                    .unwrap_or_else(|| match unpack(&bytes, MOST_BYTES) {
                        Ok(ToGuest::Packet(packet)) => packet,
                        _ => unreachable!("it was packed above"),
                    });
                let own = Packet {
                    people: Some(told.clone()),
                    rumbles: std::mem::take(&mut link.rumbles),
                    orders: std::mem::take(&mut link.orders),
                    ..own
                };
                link.told = Some(told);
                self.out.push((*number, pack(&ToGuest::Packet(own))));
            }
            return;
        }
        let near = Near::of(world);
        for (number, link) in &mut self.links {
            let Some(seats) = &link.seats else { continue };
            let is_mine = |p| seats.people().any(|q| q == p);
            let now: BTreeSet<i64> = seats.people().collect();
            let mut shown = news.seen.clone();
            if link.known != now {
                // Others are at that machine now, and other nodes are for them.
                let own = world.tree.with("node.for");
                shown.extend(own.iter().flat_map(|&id| below(world, id)));
                link.known = now;
            }
            let far = near.far(&link.known, &link.far);
            let other = far.symmetric_difference(&link.far);
            let other = other.filter(|id| world.tree.has(**id));
            shown.extend(other.flat_map(|id| below(world, *id)));
            link.far = far;
            let far = &link.far;
            let heard = |shot: &&Shot| shot.whose.iter().all(|p| is_mine(*p));
            let seen = &link.seen;
            let know = |id| match (
                seen.contains(&id),
                world.tree.has(id) && is_for(world, id, &is_mine) && !is_in(world, id, far),
            ) {
                (true, true) => Know::Same,
                (true, false) => Know::Gone,
                (false, true) => Know::New,
                (false, false) => Know::Nothing,
            };
            let mut packet = Packet {
                now: common.now,
                next: common.next,
                levels: common.levels.clone(),
                shots: common.shots.iter().filter(heard).cloned().collect(),
                focus: common.focus.clone(),
                rumbles: std::mem::take(&mut link.rumbles),
                orders: std::mem::take(&mut link.orders),
                ..Packet::default()
            };
            fill(&mut packet, world, &news, &shown, &know);
            let told = people(link);
            if link.told.as_ref() != Some(&told) {
                packet.people = Some(told.clone());
                link.told = Some(told);
            }
            for id in &packet.gone {
                link.seen.remove(id);
            }
            link.seen.extend(packet.made.iter().map(|(id, _)| *id));
            let seen = &link.seen;
            // Also what has sounded for a while, if it can be seen only now.
            let tracks = seen_of(&world.tracks, seen);
            if link.tracks != tracks {
                link.tracks.clone_from(&tracks);
                packet.tracks = Some(tracks);
            }
            let speaking = seen_of(&world.talk.speaking, seen);
            if link.speaking != speaking {
                let old = std::mem::replace(&mut link.speaking, speaking.clone());
                packet.speech = speech_of(world, new_in(&speaking, &old));
                packet.speaking = Some(speaking);
            }
            let moving = common.moving.iter().filter(|(id, _)| seen.contains(id));
            packet.moving = moving.cloned().collect();
            self.out.extend(answer(*number, link));
            self.out.push((*number, pack(&ToGuest::Packet(packet))));
        }
    }

    /// Bytes for connections, in the order that they must be sent in.
    pub fn take_out(&mut self) -> Vec<(u32, Arc<[u8]>)> {
        let all = std::mem::take(&mut self.out).into_iter();
        let each = |(link, bytes)| parts(bytes).into_iter().map(move |part| (link, part));
        all.flat_map(each).collect()
    }

    /// Connections to close.
    pub fn take_dropped(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.dropped)
    }
}

/// Goes before a packet to a guest that runs ahead.
fn answer(number: u32, link: &Link) -> Option<(u32, Arc<[u8]>)> {
    let taken = link.paced.as_ref()?.taken;
    Some((number, pack(&ToGuest::Answer(taken))))
}

/// What a guest knows of a node, and should.
#[derive(PartialEq)]
enum Know {
    Same,
    New,
    Gone,
    Nothing,
}

fn all_of(world: &World, id: Id) -> Values {
    let all = world.tree.properties(id);
    all.map(|(name, value)| (name.to_owned(), Some(value.clone())))
        .collect()
}

fn blocks_of(world: &World, id: Id) -> Option<Cells> {
    let grid = &world.fields.get(&id)?.state.grid;
    let mut all = Vec::new();
    grid.each(grid.bounds(), 0, &mut |at, size, number| {
        if number != crate::grid::EMPTY {
            all.push((at, size, number));
        }
    });
    Some(all)
}

/// `shown` are those that a guest may see now and did not, or the other way round.
fn fill(
    packet: &mut Packet,
    world: &World,
    news: &News,
    shown: &BTreeSet<Id>,
    know: &dyn Fn(Id) -> Know,
) {
    let tree = &world.tree;
    let made = |id: &Id| {
        let new = know(*id) == Know::New;
        new || (news.made.contains(id) && tree.has(*id) && know(*id) == Know::Same)
    };
    let others = shown.iter().filter(|id| !news.when.contains_key(id));
    let others: Vec<&Id> = others.filter(|id| know(**id) == Know::New).collect();
    for id in news.hung.values().chain(others.iter().copied()) {
        if !tree.has(*id) || matches!(know(*id), Know::Gone | Know::Nothing) {
            continue;
        }
        if made(id) {
            packet.made.push((*id, tree.kind(*id).to_owned()));
            packet.set.push((*id, all_of(world, *id)));
            if let Some(all) = blocks_of(world, *id) {
                packet.blocks.push((*id, all));
            }
        }
        packet.hung.push((*id, tree.up(*id)));
    }
    // Those have not moved, and are not the last there: what comes after them is hung again.
    let above: BTreeSet<Id> = others.iter().filter_map(|id| tree.up(**id)).collect();
    for up in above {
        let new = |id: &&Id| others.binary_search(id).is_err();
        let after = tree.down(up).iter().skip_while(new);
        let after = after.filter(|id| matches!(know(**id), Know::Same | Know::New));
        packet.hung.extend(after.map(|id| (*id, Some(up))));
    }
    let gone = news.gone.iter().chain(shown);
    let gone = gone.filter(|id| !tree.has(**id) || know(**id) == Know::Gone);
    packet.gone = gone.copied().collect();
    let knows = |id: &Id| tree.has(*id) && !made(id) && know(*id) == Know::Same;
    for (id, names) in news.set.iter().filter(|(id, _)| knows(id)) {
        let now = |name: &String| (name.clone(), tree.get(*id, name).cloned());
        packet.set.push((*id, names.iter().map(now).collect()));
    }
    for (id, boxes) in news.blocks.iter().filter(|(id, _)| knows(id)) {
        let Some(field) = world.fields.get(id) else {
            continue;
        };
        let mut cells = BTreeMap::new();
        for bounds in boxes {
            field.state.grid.each(*bounds, 0, &mut |at, size, number| {
                cells.insert((size, at), number);
            });
        }
        // Large ones first: a smaller one inside is newer than nothing.
        let all = cells.into_iter().rev().map(|((size, at), n)| (at, size, n));
        packet.blocks.push((*id, all.collect()));
    }
}

fn seen_of<T: Clone>(all: &BTreeMap<Id, T>, seen: &BTreeSet<Id>) -> BTreeMap<Id, T> {
    let all = all.iter().filter(|(id, _)| seen.contains(id));
    all.map(|(id, one)| (*id, one.clone())).collect()
}

/// The numbers of speeches that were not there before.
fn new_in<'a>(
    now: &'a BTreeMap<Id, Speaking>,
    old: &'a BTreeMap<Id, Speaking>,
) -> impl Iterator<Item = u64> + 'a {
    let known = |n: &u64| old.values().any(|s| s.number == *n);
    now.values().map(|s| s.number).filter(move |n| !known(n))
}

fn speech_of(world: &World, all: impl Iterator<Item = u64>) -> Vec<(u64, Vec<u8>)> {
    let bytes = |n| Some((n, world.talk.sounds.get(&n)?.bytes.to_vec()));
    all.filter_map(bytes).collect()
}

/// All that a guest should know.
fn whole(world: &World, link: &mut Link, private: bool) -> Packet {
    let tree = &world.tree;
    let seats = link.seats.as_ref().expect("it has said who it is");
    let is_mine = |p| seats.people().any(|q| q == p);
    let all: Vec<Id> = tree.root().map_or(Vec::new(), |root| below(world, root));
    let people = seats.people().collect();
    link.far = match private {
        true => Near::of(world).far(&people, &BTreeSet::new()),
        false => BTreeSet::new(),
    };
    let gets = |id: &Id| is_for(world, *id, &is_mine) && !is_in(world, *id, &link.far);
    let all: Vec<Id> = all.into_iter().filter(|id| !private || gets(id)).collect();
    if private {
        link.seen = all.iter().copied().collect();
    }
    link.known = people;
    let there: BTreeSet<Id> = all.iter().copied().collect();
    let has = |id: &Id| there.contains(id);
    let blocks = all
        .iter()
        .filter_map(|id| Some((*id, blocks_of(world, *id)?)));
    let fields = world.fields.iter().filter(|(id, _)| has(id));
    let moving = fields.map(|(id, field)| {
        let all = field.state.moving.iter().map(|(p, m)| (*p, m.clone()));
        (*id, all.collect())
    });
    let tracks = seen_of(&world.tracks, &there);
    let speaking = seen_of(&world.talk.speaking, &there);
    link.tracks.clone_from(&tracks);
    link.speaking.clone_from(&speaking);
    Packet {
        now: world.now,
        next: tree.next(),
        made: all
            .iter()
            .map(|id| (*id, tree.kind(*id).to_owned()))
            .collect(),
        hung: all.iter().map(|id| (*id, tree.up(*id))).collect(),
        set: all.iter().map(|id| (*id, all_of(world, *id))).collect(),
        blocks: blocks.collect(),
        moving: moving.collect(),
        tracks: Some(tracks),
        levels: Some(world.levels.clone()),
        speech: speech_of(world, speaking.values().map(|s| s.number)),
        speaking: Some(speaking),
        ..Packet::default()
    }
}

/// The side that follows.
pub struct Guest {
    invitation: String,
    name: String,
    card: String,
    key: String,
    digest: Option<u64>,
    /// The message that the files came in, until someone takes it.
    files: Option<Vec<u8>>,
    app: Option<App>,
    ready: bool,
    /// Is the host there now? What it has sent stays when it is not.
    linked: bool,
    /// Who here was last told to be how loud.
    loud: Option<(i64, f64)>,
    /// Kind and name of each device, and what is held on it.
    devices: BTreeMap<u32, (String, String, BTreeMap<String, f64>)>,
    next: u32,
    people: BTreeMap<u32, i64>,
    feels: Vec<(u32, String, f64)>,
    out: Vec<Arc<[u8]>>,
    /// Of a large message that is still coming.
    parts: Vec<u8>,
    /// Bytes of the files and the world that have come, and how many there are.
    coming: (u64, u64),
    /// Steps since the last packet.
    since: f64,
    news: bool,
    pub(crate) errands: Vec<Errand>,
    ahead: Ahead,
    /// The last step here that the host has heard.
    heard: u32,
    /// Does the host say that they may edit?
    may_edit: bool,
    /// The number of the last edit, and what came of those that nobody has asked for yet.
    edits: u32,
    edited: BTreeMap<u32, Result<Done, String>>,
    packets: u32,
    bytes: u64,
}

impl Guest {
    /// `key` is made by chance, has at least 16 signs, and stays the same on a machine.
    pub fn new(invitation: &str, name: &str, key: &str) -> Self {
        Self {
            invitation: invitation.to_owned(),
            name: name.to_owned(),
            card: String::new(),
            key: key.to_owned(),
            digest: None,
            files: None,
            app: None,
            ready: false,
            linked: false,
            loud: None,
            devices: BTreeMap::new(),
            next: 0,
            people: BTreeMap::new(),
            feels: Vec::new(),
            out: Vec::new(),
            parts: Vec::new(),
            coming: (0, 0),
            since: 0.0,
            news: false,
            errands: Vec::new(),
            ahead: Ahead::default(),
            heard: 0,
            may_edit: false,
            edits: 0,
            edited: BTreeMap::new(),
            packets: 0,
            bytes: 0,
        }
    }

    /// What the host's app should know of this person, now and with each connection after this one.
    pub fn introduce(&mut self, name: &str, card: &str) {
        if (&*self.name, &*self.card) == (name, card) {
            return;
        }
        (self.name, self.card) = (name.to_owned(), card.to_owned());
        if self.ready && self.linked {
            self.say(&ToHost::Called {
                name: self.name.clone(),
                card: self.card.clone(),
            });
        }
    }

    /// The connection is gone. The room of voices belonged to it, and so did what was listened for.
    pub fn lost(&mut self) {
        if std::mem::take(&mut self.linked) {
            self.errands.clear();
            self.errands.push(Errand::Leave);
        }
        self.loud = None;
        self.may_edit = false;
    }

    /// Does the host let this one `edit`?
    pub fn may_edit(&self) -> bool {
        self.may_edit
    }

    /// Asks the host to change the world. `edited` has the answer to this number later. If the
    /// connection goes meanwhile, there is none.
    pub fn edit(&mut self, edit: Edit) -> u32 {
        self.edits += 1;
        self.say(&ToHost::Edit(self.edits, edit));
        self.edits
    }

    /// What came of an edit, once.
    pub fn edited(&mut self, number: u32) -> Option<Result<Done, String>> {
        self.edited.remove(&number)
    }

    /// There is a new connection, the first one or another.
    pub fn connected(&mut self) {
        self.lost();
        self.ready = false;
        self.out.clear();
        self.parts.clear();
        self.coming = (0, 0);
        self.feels.clear();
        self.ahead.reset();
        self.say(&ToHost::Hello {
            version: VERSION,
            invitation: self.invitation.clone(),
            name: self.name.clone(),
            card: self.card.clone(),
            key: self.key.clone(),
            digest: self.digest,
        });
    }

    fn say(&mut self, message: &ToHost) {
        self.out.push(pack(message));
    }

    /// What the host says. After an error, there is no point in trying again.
    pub fn hear(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.take_in(bytes)?;
        self.settle();
        Ok(())
    }

    /// The same for one of many that have come. `settle` is due after the last one, before anything
    /// else happens here: what is run ahead takes long, and is needed only once.
    pub fn take_in(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.bytes += bytes.len() as u64;
        // What each part begins with isn't counted by the host.
        let mark = usize::from(bytes.first().is_some_and(|how| PARTS.contains(how)));
        self.coming.0 = (self.coming.0 + (bytes.len() - mark) as u64).min(self.coming.1);
        let whole;
        let bytes = match bytes.split_first() {
            Some((how, part)) if PARTS.contains(how) => {
                if self.parts.len() + part.len() > MOST_BYTES {
                    return Err("the host has sent too much at once".into());
                }
                self.parts.extend_from_slice(part);
                if *how == PARTS[0] {
                    return Ok(());
                }
                whole = std::mem::take(&mut self.parts);
                &whole
            }
            _ => bytes,
        };
        match unpack(bytes, MOST_BYTES)? {
            ToGuest::No(why) => return Err(why),
            ToGuest::Files(own, kits) => {
                self.load(own, kits)?;
                self.files = Some(bytes.to_vec());
            }
            ToGuest::Whole(packet) => {
                let app = self.app.as_mut().ok_or("there are no files")?;
                app.clear();
                app.apply(packet)?;
                app.world_mut().tree.take_changes();
                (self.ready, self.news, self.since) = (true, true, PACE);
                self.linked = true;
                self.people.clear();
                let all: Vec<_> = self.devices.clone().into_iter().collect();
                for (device, (kind, name, held)) in all {
                    self.say(&ToHost::Sit { device, kind, name });
                    let held = held
                        .into_iter()
                        .map(|(control, far)| (device, control, far));
                    self.feels.extend(held);
                }
            }
            ToGuest::Packet(packet) => {
                let app = self.app.as_mut().filter(|_| self.ready);
                let app = app.ok_or("a packet came too early")?;
                if let Some(people) = &packet.people {
                    self.people = people.iter().copied().collect();
                    let here = self.people.values().copied().collect();
                    app.here = Some(here);
                    self.ahead.people(&self.people);
                }
                let mine = self.people.values().copied().collect();
                self.ahead
                    .answered(app, self.heard, &mine, |app| app.apply(packet))?;
                self.packets += 1;
                (self.news, self.since) = (true, 0.0);
            }
            ToGuest::Answer(number) => self.heard = number,
            ToGuest::MayEdit => self.may_edit = true,
            ToGuest::Edited(number, done) => {
                self.edited.insert(number, done);
                if self.edited.len() > MOST_EDITS {
                    self.edited.pop_first();
                }
            }
            ToGuest::Coming(bytes) => self.coming = (0, bytes),
            ToGuest::Listen(number, person) => {
                // Only who is here decides about the microphone here.
                let allowed = self.app.as_ref().is_some_and(|a| a.allows("speech"));
                if allowed && self.people().any(|p| p == person) {
                    self.errands.push(Errand::Listen(number, person));
                } else {
                    let why = "the person has not allowed `speech`".to_owned();
                    self.say(&ToHost::Heard(number, Err(why)));
                }
            }
            ToGuest::Room { address, token } => {
                if self.app.as_ref().is_some_and(|a| a.allows("voice")) {
                    self.errands.push(Errand::Room { address, token });
                }
            }
        }
        Ok(())
    }

    /// Runs ahead again after what was taken in.
    pub fn settle(&mut self) {
        if let Some(app) = &mut self.app {
            self.ahead.catch_up(app);
        }
    }

    fn load(&mut self, own: Files, kits: Vec<Files>) -> Result<(), String> {
        let lines = |faults: Vec<Fault>| {
            let lines: Vec<String> = faults.iter().map(Fault::to_string).collect();
            lines.join("\n")
        };
        let digest = digest_of(&own, &kits);
        let package = Package::load(own, kits).map_err(lines)?;
        self.app = Some(App::load_for_guest(package).map_err(lines)?);
        self.digest = Some(digest);
        Ok(())
    }

    /// The files of the host as they came, once, to be kept for another time: see `remember`.
    pub fn take_files(&mut self) -> Option<Vec<u8>> {
        self.files.take()
    }

    /// Before there is a connection: files that `take_files` gave another time. If the host has
    /// the same ones still, it doesn't send them. False if they are of no use.
    pub fn remember(&mut self, files: &[u8]) -> bool {
        match unpack(files, MOST_BYTES) {
            Ok(ToGuest::Files(own, kits)) => self.load(own, kits).is_ok(),
            _ => false,
        }
    }

    /// Bytes of the files and the world that have come, and how many there are. Both are 0 until the
    /// host has said it.
    pub fn coming(&self) -> (u64, u64) {
        self.coming
    }

    /// The app as the host has it, once it is there.
    pub fn app(&self) -> Option<&App> {
        self.app.as_ref().filter(|_| self.ready)
    }

    pub fn app_mut(&mut self) -> Option<&mut App> {
        self.app.as_mut().filter(|_| self.ready)
    }

    /// Lets time go by. Has anything changed since this was last asked?
    pub fn pass(&mut self, seconds: f64) -> bool {
        self.since = (self.since + seconds * STEPS_A_SECOND).min(PACE * 2.0);
        self.flush();
        if let Some(app) = &mut self.app {
            app.smooth.pass();
        }
        if let Some(app) = self.app.as_mut().filter(|_| self.ready && self.linked)
            && let Some(number) = self.ahead.pass(app)
        {
            self.news = true;
            self.say(&ToHost::Step(number));
        }
        std::mem::take(&mut self.news)
    }

    /// Does anything still move towards where the last packet has it?
    pub fn awake(&self) -> bool {
        let late = self.app().is_some_and(|app| {
            let smooth = &app.smooth;
            !smooth.trails.is_empty() || !smooth.nudges.is_empty()
        });
        late || self.news || self.since < PACE || self.ahead.is_on()
    }

    pub(crate) fn tune(&mut self, tuning: Tuning) {
        if let Some(app) = &mut self.app {
            app.smooth.tuning = tuning;
        }
    }

    pub(crate) fn measures(&mut self) -> Measures {
        let ms = 1000.0 / STEPS_A_SECOND;
        let mut all = Measures {
            answer: self.ahead.waits() as f64 * ms,
            mistake: self.ahead.take_mistake(),
            packets: std::mem::take(&mut self.packets),
            bytes: std::mem::take(&mut self.bytes),
            ..Measures::default()
        };
        if let Some(app) = &self.app {
            let clock = &app.smooth.clock;
            all.buffer = clock.buffer() * ms;
            all.uneven = clock.uneven() * ms;
            all.host = clock.host();
        }
        all
    }

    /// For `App::things` and `App::sky`: steps since the last packet.
    pub fn between(&self, part: f64) -> f64 {
        (self.since + part).min(PACE)
    }

    pub fn sit(&mut self, kind: &str, name: &str) -> u32 {
        self.next += 1;
        let device = (kind.to_owned(), name.to_owned(), BTreeMap::new());
        self.devices.insert(self.next, device);
        self.ahead.sit(self.next, kind, name);
        if self.ready {
            let device = self.next;
            let (kind, name) = (kind.to_owned(), name.to_owned());
            self.say(&ToHost::Sit { device, kind, name });
        }
        self.next
    }

    pub fn rise(&mut self, device: u32) {
        self.flush();
        self.ahead.rise(device);
        if self.devices.remove(&device).is_some() && self.ready {
            self.say(&ToHost::Rise(device));
        }
    }

    pub fn feel(&mut self, device: u32, control: &str, far: f64) {
        let Some((.., held)) = self.devices.get_mut(&device) else {
            return;
        };
        self.ahead.feel(device, control, far);
        // How far a mouse goes is added up by the host. On the way there, once a packet is enough.
        let motion = input::MOTION.contains(&control);
        if motion {
            let own = |f: &&mut (u32, String, f64)| f.0 == device && f.1 == control;
            if let Some((.., sum)) = self.feels.iter_mut().find(own) {
                *sum += far;
                return;
            }
        } else if far == 0.0 {
            held.remove(control);
        } else {
            held.insert(control.to_owned(), far);
        }
        if self.ready && self.feels.len() < 1000 {
            self.feels.push((device, control.to_owned(), far));
        }
    }

    pub fn press(&mut self, action: &str, down: bool) {
        self.flush();
        if let (true, Some(person)) = (self.ready, self.people.values().next().copied()) {
            self.ahead.press(person, action, down);
            let action = action.to_owned();
            self.say(&ToHost::Press {
                person,
                action,
                down,
            });
        }
    }

    pub(crate) fn act(&mut self, person: i64, node: Id, act: Act) {
        self.flush();
        if self.ready {
            self.ahead.act(person, node, &act);
            self.say(&ToHost::Act(person, node, act));
        }
    }

    pub(crate) fn machine_says(&mut self, person: i64, what: &str, value: Value) {
        if self.ready {
            let value = serde_json::to_string(&value).expect("all of it can be written");
            self.say(&ToHost::Machine(person, what.to_owned(), value));
        }
    }

    pub(crate) fn listened(&mut self, number: u64, sound: Result<Vec<u8>, String>) {
        if self.linked {
            self.say(&ToHost::Heard(number, sound));
        }
    }

    pub(crate) fn loud(&mut self, person: i64, level: f64) {
        if self.linked && self.loud != Some((person, level)) {
            self.loud = Some((person, level));
            self.say(&ToHost::Loud(person, level));
        }
    }

    /// Asks the host for the room where voices are. The answer is `Errand::Room`. False if it is
    /// too early for that, or the host is not there.
    pub fn enter(&mut self) -> bool {
        let person = self.people().min().filter(|_| self.linked);
        if let Some(person) = person {
            self.say(&ToHost::Enter(person));
        }
        person.is_some()
    }

    pub(crate) fn people(&self) -> impl Iterator<Item = i64> {
        self.people.values().copied()
    }

    pub fn person_of(&self, device: u32) -> Option<i64> {
        self.people.get(&device).copied()
    }

    fn flush(&mut self) {
        if !self.feels.is_empty() {
            let feels = std::mem::take(&mut self.feels);
            self.say(&ToHost::Feel(feels));
        }
    }

    /// Bytes for the host, in the order that they must be sent in.
    pub fn take_out(&mut self) -> Vec<Arc<[u8]>> {
        self.flush();
        std::mem::take(&mut self.out)
    }
}

impl App {
    /// As before anything was there. The files stay.
    fn clear(&mut self) {
        self.smooth.clear();
        let world = &mut *self.world_mut();
        world.tree = Default::default();
        world.fields.clear();
        world.tracks.clear();
        world.levels.clear();
        world.shots.clear();
        world.talk.speaking.clear();
        world.talk.sounds.clear();
        drop(std::mem::take(&mut world.queue));
    }

    /// Takes in what the host has sent.
    fn apply(&mut self, packet: Packet) -> Result<(), String> {
        let odd = || "the host has sent a tree that can't be".to_owned();
        let moves = |(name, _): &(String, _)| is_place(name);
        let mut slides = BTreeMap::new();
        let times = [self.world().now as f64, packet.now as f64];
        {
            let world = self.world();
            for (id, _) in packet.set.iter().filter(|(_, all)| all.iter().any(moves)) {
                if world.tree.has(*id) {
                    slides.insert(*id, Frame::own(&world.tree, *id));
                }
            }
        }
        {
            let world = &mut *self.world_mut();
            world.now = packet.now;
            for id in packet.gone {
                world.tree.cut(id);
                world.fields.remove(&id);
                world.tracks.remove(&id);
                world.talk.forget(id);
            }
            for (id, kind) in packet.made {
                world.tree.put(id, &kind);
            }
            // Some may change places, and must not be below each other on the way.
            for (id, _) in &packet.hung {
                world.tree.unhook(*id);
            }
            for (id, up) in packet.hung {
                if !world.tree.hang_last(id, up) {
                    return Err(odd());
                }
            }
            world.tree.set_next(packet.next);
            for (id, all) in packet.set {
                let looks = all.iter().any(|(name, _)| name.starts_with("model."));
                for (name, value) in all {
                    world.tree.set(id, &name, value);
                }
                // The host makes a model when a node gets another look. What has no model is not seen.
                let looks = looks && !world.models.waiting;
                if let Some(look) = looks.then(|| Look::of(&world.tree, id)).flatten() {
                    _ = world.models.get(&look);
                }
            }
            // Those near each other are told as one, or a new land would be a long list.
            let mut told: BTreeMap<(Id, Corner), [Corner; 2]> = BTreeMap::new();
            let mut lay_changed = Vec::new();
            let mut tell = |key: (Id, Corner), [low, high]: [Corner; 2]| {
                let bounds = told.entry(key).or_insert([low, high]);
                *bounds = [
                    std::array::from_fn(|a| bounds[0][a].min(low[a])),
                    std::array::from_fn(|a| bounds[1][a].max(high[a])),
                ];
            };
            for (id, cells) in packet.blocks {
                let has_lay = world.lands.borrow().contains_key(&id)
                    || world.grids.borrow().values().any(|g| g.layer == id);
                // Most cells are beside the one before.
                let mut last: Option<(Corner, [Corner; 2])> = None;
                let field = world.fields.entry(id).or_default();
                for &(at, size, _) in &cells {
                    if !crate::grid::is_cell(at, size) {
                        return Err(odd());
                    }
                    let (own, high) = (at.map(|v| v >> 6), at.map(|v| v + (1 << size)));
                    if has_lay {
                        lay_changed.push((id, [at, high]));
                    }
                    match &mut last {
                        Some((key, bounds)) if *key == own => {
                            for a in 0..3 {
                                bounds[0][a] = bounds[0][a].min(at[a]);
                                bounds[1][a] = bounds[1][a].max(high[a]);
                            }
                        }
                        _ => {
                            if let Some((key, bounds)) = last.replace((own, [at, high])) {
                                tell((id, key), bounds);
                            }
                        }
                    }
                }
                field.state.grid.set_all(&cells);
                if let Some((key, bounds)) = last {
                    tell((id, key), bounds);
                }
                world.stamp += 1;
                field.state.stamp = world.stamp;
            }
            for (id, bounds) in lay_changed {
                world.cells_changed(id, bounds);
            }
            for ((id, _), bounds) in told {
                world.tree.blocks(id, bounds);
            }
            for (id, all) in packet.moving {
                if let Some(field) = world.fields.get_mut(&id) {
                    field.state.moving = std::sync::Arc::new(all.into_iter().collect());
                    world.stamp += 1;
                    field.state.stamp = world.stamp;
                }
            }
            if let Some(tracks) = packet.tracks {
                world.tracks = tracks;
            }
            if let Some(levels) = packet.levels {
                world.levels = levels;
            }
            for (number, bytes) in packet.speech {
                // One that can't be read is silent.
                if let Ok(speech) = Speech::read(bytes.into()) {
                    world.talk.sounds.insert(number, speech);
                }
            }
            if let Some(speaking) = packet.speaking {
                let sounds = &mut world.talk.sounds;
                sounds.retain(|n, _| speaking.values().any(|s| s.number == *n));
                world.talk.speaking = speaking;
            }
            for shot in packet.shots {
                world.shoot(shot);
            }
            world.input.rumbles.extend(packet.rumbles);
            world.input.orders.extend(packet.orders);
            world.focus.extend(packet.focus);
        }
        self.smooth.clock.heard(times[1]);
        if times[0] < times[1] {
            for (id, from) in slides {
                let to = Frame::own(&self.world().tree, id);
                self.smooth.trail(id, times, [from, to]);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_beside_each_other_are_packed_to_little() {
        let floor = (0..10_000).map(|n| ([n % 100 - 50, 3, n / 100 - 50], 0, 7));
        let ends = [([i32::MIN; 3], 0, 1), ([i32::MAX, 0, i32::MIN], 9, 2)];
        let blocks = vec![
            (Id(3), floor.chain(ends).collect::<Cells>()),
            (Id(9), Vec::new()),
            (Id(4), vec![([64, 0, -64], 6, 3)]),
        ];
        let packet = Packet {
            blocks: blocks.clone(),
            ..Packet::default()
        };
        let packed = pack(&packet);
        assert!(packed.len() < 1000, "{}", packed.len());
        let back: Packet = unpack(&packed, MOST_BYTES).unwrap();
        assert!(back.blocks == blocks);
    }
}
