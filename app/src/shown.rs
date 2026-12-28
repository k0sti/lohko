//! An app as plain JSON, for people to read and for pages to show.

use serde_json::{Map, Value as Json, json};

use crate::{app::App, host::World, package::Package, tree::Id, value::Value};

impl App {
    /// The tree from the root: `{id, kind, name, properties, down}`, with
    /// `blocks` for those that have some: how many of each kind. A node in a property is shown
    /// as `{node: id}`.
    pub fn shown(&self) -> Json {
        let world = self.world();
        let root = world.tree.root();
        root.map_or(Json::Null, |root| node(&world, root))
    }
}

impl App {
    /// One property of a node, as JSON.
    pub fn property(&self, node: u32, name: &str) -> Option<Json> {
        self.world().tree.get(Id(node), name).map(plain)
    }
}

impl Package {
    pub fn shown(&self) -> Json {
        let actions = self.actions.iter().map(|a| {
            json!({"name": a.name, "hint": a.hint, "axis": a.axis, "keys": a.keys, "pad": a.pad, "touch": a.touch, "mouse": a.mouse})
        });
        let m = &self.manifest;
        json!({
            "id": m.id, "name": m.name, "version": m.version, "people": m.people, "shared": m.shared, "uses": m.uses,
            "reads": m.reads, "writes": m.writes, "notes": self.notes,
            "sounds": self.sounds.files.len(),
            "actions": actions.collect::<Vec<_>>(),
        })
    }
}

fn node(world: &World, id: Id) -> Json {
    let tree = &world.tree;
    let mut properties = Map::new();
    for (name, value) in tree.properties(id).filter(|(name, _)| *name != "node.name") {
        properties.insert(name.to_owned(), plain(value));
    }
    let down: Vec<Json> = tree.down(id).iter().map(|d| node(world, *d)).collect();
    let name = tree.get(id, "node.name").map_or(Json::Null, plain);
    let mut shown = json!({"id": id.0, "kind": tree.kind(id), "name": name, "properties": properties, "down": down});
    let blocks = world.count(id);
    if !blocks.is_empty() {
        shown["blocks"] = json!(blocks);
    }
    shown
}

fn plain(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Flag(flag) => (*flag).into(),
        Value::Int(n) => (*n).into(),
        Value::Float(n) => (*n).into(),
        Value::Text(text) => text.as_str().into(),
        Value::Node(id) => json!({"node": id.0}),
        Value::List(list) => list.iter().map(plain).collect(),
        Value::Map(map) => {
            let all = map.iter().map(|(k, v)| (k.clone(), plain(v)));
            Json::Object(all.collect())
        }
    }
}
