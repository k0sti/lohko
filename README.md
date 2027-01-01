# Lohko

![A mossy boulder by a forest pond. On one side it opens into a grid of light and bright cubes.](web/site/app/screen/art/hero.png)

**Lohko is an engine for games and other apps, in worlds made of blocks of any size.** A world can be
4,194 km wide, and a pebble in it has details of 0.8 cm. An app is a folder of text files: settings in
TOML and scripts in Koto, with nothing to build. It runs in a window and in the browser, alone or
together. Lohko means *block* in Finnish.

**[lohko.app](https://lohko.app)** has the guides, the reference and [what works so far](https://lohko.app/status/).

## Play

[![Happy Planet](web/site/app/screen/apps/maailma.png)](https://happyplanet.lohko.app/)

**[Happy Planet](https://happyplanet.lohko.app/)** is one huge land to explore on foot, by car, by boat or by air.
Make deliveries, spot animals and build together. It’s open to everybody and runs in your browser.

## Make your own

[Make your first app](https://lohko.app/first-app/) is a lamp that lights, in six small files. You can
[open your folder in the browser](https://lohko.app/app.html) with nothing to install, or build the engine
with Rust and open it in a window:

```sh
git clone https://github.com/k0sti/lohko && cd lohko
cargo run --release --locked -p lohko-player -- app/tests/apps/yard
```

[Build the engine](https://lohko.app/install/) tells what your system needs for that. More examples are in
`app/tests/apps`.

## What is where

| Folder | What it is |
|---|---|
| `src/` | The octree, without dependencies |
| `app/` | Opens and runs an app: nodes, scripts, physics, playing together |
| `player/` | An app in a window |
| `web/` | An app in a browser, the server with rooms, and lohko.app in `web/site` |
| `render/`, `physics/`, `terrain/`, `sound/`, `models/` | Pictures, bodies, huge lands from a seed, sound, models |
| `services/` | Speech, language models and voices, for apps that ask for them |
| `mcp/` | Lets an AI such as Claude build in a world: `just mcp` |
| `demo/` | Scenes that show the engine alone |
| `studio/` | Paint ideas over views of a land on your own computer, and have models made of them: `just studio` |

The rest of this page is for those who work on the engine itself.

## Octree

- A node is empty, solid with a material, or eight links to other nodes. All
  nodes are in one table, equal ones only once. A link can also turn or flip its
  node (one of the 48 ways of a cube).
- A node may contain itself. A 45° slope is one node: two solid parts, two empty
  ones and four copies of itself. `convex` makes such nodes for any shape between
  planes with whole-number normals, and `define` for anything else, like the
  Sierpinski tetrahedron. They have no finest level.
- Every node with both solid and empty parts also has a `Surface`: a point, a
  direction, a material, an area and how much is solid, in 10 bytes. It is worked
  out from the eight parts. A generator that stops at some depth gives it
  directly instead (`plane`).
- `set` returns a new root and leaves the old one as it was. `truncate` cuts off
  what is too fine, and `sweep` frees the nodes that no root uses.

`render/src/contour.rs` turns an octree into polygons by dual contouring. It draws
the sides between solid and empty cells, and moves their corners to where the
surfaces around them meet. Slopes come out flat, plain voxels stay cubes, and
the surface is closed also where LODs meet, without skirts. Nothing in the octree
is about polygons, so another renderer could trace rays through it.

## Apps

`app/` opens an app, game or not, from a folder with `app.toml`. What is in the repository
holds nothing of any app. An app is a tree of nodes with properties. Its scripts, in Koto,
are actors on those nodes and send each other messages. The interface is specified in the
Kota space ATOM, `Design/2026-12-25 Engine and app files.md`.

- `Package` is the app and its kits, read and checked. All faults come at once, with file
  and line. So is a component that the engine does not have.
- `App` runs it. An actor handles one message at a time, whole or not at all, and changes
  only its own node and those below it. The order is fixed, time is counted in steps of
  1/60 s, and chance is saved, so every machine gives the same.
- `App::save` has all that the next steps depend on, and `App::open` goes on from it.
- What scripts hold is fixed once the app is loaded. What must change is in properties.
- `models/` turns a model file, `models/*.koto`, into voxels and polygons, once. A model has
  parts and sockets, which become nodes below the node that shows it. Their places count
  from where the model has them, so 0 is as made. `me.play` plays a clip of the file and
  `me.aim` turns a part to a place. Materials are in `data/materials.toml`. The engine has a palette
  of its own, `app/src/palette.toml`, that every app can use: `metal-red`, with the steps `-darkest`,
  `-dark`, `-light` and `-lightest`, or `glass-glow-warm`. `stone = "stone-grey"` gives one of them a
  name in an app, and saves keep the name of the palette. An app can have 14,991 materials of its
  own beside them.
- Round things of a model are drawn with `m.limb from, to, radius, other, material`, a bar that is
  thicker at one end, and in `m.blend 3, || ...`, where shapes that are nearer than 3 voxels flow
  into each other: a neck into shoulders, a nose into a face. A `m.cut` in it is as soft, and
  `m.paint` only colours. `m.fine 2, || ...` makes what is in it of voxels half as long, up to a
  quarter, for eyes and buttons, and as a piece of its own that keeps a sharp edge against others.
- A model can be a body that bends instead of voxels. `m.figure 'people', {shapes: {tall: 0.4},
  wears: {skin: 'pale', shirt: {main: 'red', trim: 'white'}}}` takes `models/people.figure`: a
  mesh on up to 32 bones, with shapes that are mixed and layers that are put on, and what a layer
  hides is left out. Bones become parts, so clips and scripts turn them as those of any model, and
  it comes before other parts. `models/src/figure.rs` says how the file is made. Such a model can't
  become voxels yet.
- `model.seed` is a whole number that a model file has as `m.seed`, and `m.chance 'hair'` is a
  number from 0 to 1 that follows from it and the word, the same on every machine. So one file can
  be as many people, trees or houses as there are numbers.
- `data/blocks.toml` names kinds of blocks, 1 to 256 voxels wide, with states, and
  `rules/*.toml` says when a block becomes another by what is next to it. A node with
  `cells` holds them: `me.put`, `me.block`, `me.fill`, `me.paint` and `me.dig`. All blocks
  look at the world as it was, and then change at once. Only those near a change are looked
  at. `app/src/grid.rs` is an octree that changes in place, which the engine's own doesn't.
  `me.blocks {ball: 1, at}` tells how many m³ of each are in a shape, and `land: true` counts land that
  nobody has touched too.
  `me.people at` tells how many people live at a place of the land, 0 to 1, and `me.spots at, 40` where things
  can stand in the towns around it: in rooms, shops, gardens, parks, on squares and beside streets, each with a
  name that stays the same, a place, a turn and its free width, height and depth. Those of one room share
  its `room`, so that what is put there can belong together.
  A material of `data/materials.toml` can fill cells without being a block, and `me.cell` tells
  the material at a place.
- A block can be made of smaller blocks. With `size = [1, 2, 4, 8, 16]` a kind comes in all of
  these sizes, and `parts` names eight blocks of half the size. `shapes` leaves eighths out, as a slab
  or stairs, or cuts it slanted, as a `slope`, whose parts are slopes again, and `under` it. And `variants` gives blocks that differ a little; which one a place has follows from the
  place, so a large area stays one cell. `me.dig {ball: 0.3, at, size: 4}` breaks blocks down to 4
  voxels. Rules hold in every size, and `{ within = "empty", least = 4 }` asks if half of a cell or
  more is empty. Size, shape and variant are states, for scripts, rules and saves. Each block has a
  hash of 16 digits, `blocks.hash id, states`, and a rule can ask for its beginning:
  `{ hash = "????????6" }` is all that is 16 voxels wide. `catalogue/` keeps the list, and
  `app/tests/apps/masonry` shows it.
- Blocks with `round`, 0 to 1, are smooth ground: where nothing is around them, their corners go
  towards what is there, for eyes, bodies and rays alike. Beside any other block they stay straight.
  `app/src/bends.rs` works out the corners, and for each the light, from two blocks around, and the
  colour that the blocks which meet there have together: steps of a hill are lit as one slope, and
  sand goes over into grass. Only what is seen changes by that. A state with another `round` keeps what people build
  square: `look = [{ when = { laid = true }, round = 0 }]`. Of a kind with several sizes the largest
  is round, and the pieces that break off it are square.
- A block with `pillar = true` is a round trunk that stands in its cell, for eyes, bodies and rays,
  and `ends` is the material of its two ends, with rings as those of a tree. A material with
  `clear`, 0 to 1, lets one see through its blocks and voxels, tinted by its colour: glass, ice and
  water. `waves = true` makes its surface move and shine as water does. What is clear comes last in
  a picture, the farthest first, and throws no shadow.
- Near the eye, blocks have details of 0.8 cm. Each `pattern` of a material has a rule that
  repeats itself in smaller and smaller cells, and `data/details.toml` can have others, which
  `detail` names in a material or a block. `models/src/detail.rs` makes them. Models are as before.
- With the module `terrain`, a node with `cells` and `terrain.seed` has a land under it, 4,194 km
  wide with the sea at height 0. `terrain.at` is the place of it at the node, `terrain.clearings`
  are regions without trees, and smooth where a map makes the ground rough, as towns are; the other
  settings are those of the demo. The same five calls change it. Its cells keep only what was
  changed, so a save and what guests get stay small, and each machine makes the same land from the
  seed. Things fall and roll on it, float in the sea, which what is built at its surface keeps out, and `space.ray` meets it. `app/src/land.rs`
  makes it, as far as someone sees it or something moves there.
- A node with `body` stands, moves by the laws of physics or is driven, and `joint` hangs it on
  another: hinge, slider, ball, fixed or spring, with limits and motors. Its form comes from
  its model, its blocks or `shape`, and its weight from their materials. `area` gives gravity,
  wind or a liquid to a place. `me.push`, `me.kick` and `me.twist` move bodies, and `on_hit`,
  `on_entered`, `on_left` and `on_broke` tell what happened. `app/src/physics.rs` makes all of
  it from the tree, with Rapier, and writes places and speeds back. `app/src/seams.rs` lets
  things slide over blocks without stumbling where two meet.
- A node with `light.form` sun shines on everything, the way that the node looks, so turning
  the node changes the time of day. `sky` has the colour behind all, the light from all around
  and fog. Up to four lights count, and the first two with `light.shadows` throw shadows. An app
  with neither has a clear day. `app/src/lights.rs` reads them, and `render/src/light.rs` draws
  what each light sees in three rings, fine near the viewer and coarse far away.
- A model with many cells also has forms with cells 2, 4 and 8 times as wide. `models/src/mesh.rs`
  makes them, and leaves out those that would change how the model looks from its sides. Each eye
  draws the widest cells that are at most two pixels to it, so that thousands of models fit in view.
- With `sky.form` air, the colours of the sky, the haze and the light follow the height of the
  sun, from blue at noon to red in the evening and stars at night. A node with `light.form` moon
  shines at night, and shows the side that the sun lights. `sky.clouds`, `sky.wind`, `sky.rain`
  and `sky.thunder` make the weather, `sky.volume` its loudness. `sky.aurora` gives northern lights
  from dusk on. `render/src/air.rs` draws the sky
  and the rain, which roofs of blocks and things keep off. `render/src/clouds.rs` grows clouds as
  octrees: heaps, towers, fields and, far up, threads of ice, that change slowly and drift with the
  wind. One sees through them where they are thin, which comes from adding up the way to all sides
  that look away, less that to those that look here. Below them the light of the sun is weaker.
  `app/src/weather.rs` says when lightning strikes, which is the same for everyone, and makes the
  sounds. Thunder comes as late as its sound needs.
- With `light.form` lamp a node lights what is near it on all sides, and with cone only the way that
  it looks, `light.cone` degrees wide. Nothing is left of it after `light.reach` metres. Lamps light
  the ground and plants too, throw no shadows and shine through walls. In each picture the 16
  nearest count. An app with lamps but neither a sun nor a sky keeps its clear day.
- `app/src/input.rs` has the devices: keys, gamepads, a mouse and touch as the host gives them, and
  virtual gamepads that scripts press, which nothing can tell from real ones. `input/actions.toml`
  makes named actions of them, for the nodes with that `input.person`. `[links]` in a node puts
  an action straight into a property, and `[bind]` a sum of other properties. With `ship.charge`
  a sum reads `charge` of the node that the property `ship` holds. A sum is worked out only when
  something that it reads has changed.
- One machine has one mouse, of the person at the keys unless `input.give` gives it to another. With
  `input.mouse = "held"` at that person it has no pointer, and `input.mouse person` tells scripts how
  far it has gone. With `input.split = true` the keyboard is two gamepads, and the right half
  brings one more person, as a real one would. `HALVES` in `app/src/input.rs` has their keys.
- `machine` in scripts is the computer that a person sits at: what it keeps for an app, its screen, its
  clipboard, and going to other worlds. `Session::orders` gives the shells what is to be done, and
  `Session::tell_here` answers. Only `keep`, `louder` and `recall` work without a person pressing something.
- `sound/` reads Ogg Vorbis and WAV files and mixes them for two ears: from the side, from
  behind, with distance, by speed and through groups with filters. It is the same code natively
  and in a page. `app/src/sounds.rs` knows which nodes sound, and tells in the same step
  everywhere when a sound has ended.
- Set `sound.contacts = true` on the root or a body to hear collisions, sliding and water entry.
  `app/src/physics/effects.rs` turns Rapier contacts into positioned sounds. `sound.stride` sets
  metres per footfall. `sound.occlusion` on the root muffles nearby sounds behind blocks.
  An air sky over terrain blends wind, birds, insects and water. Set `sky.nature = 1` for the
  same mix in a hand-built world, or `0` to turn it off. See the [sound guide](web/site/app/data/pages/sound.toml)
  for materials, the built-in clips and examples. Try **S** in Yard to drop a wooden crate,
  or change the time and weather in `app/tests/apps/looks` to hear the land change.
- With `shared = true` in `app.toml`, people on other machines can come in. `app/src/together.rs`
  has both sides: the host runs the app, and a guest gets the files, the whole tree, and then what
  has changed, 20 times a second. A guest sends only what its people press. `node.for` keeps a node
  from all but one person, and `node.near` from those farther away than that. With `input.ahead` on the node of
  a person, their own machine runs its script ahead of the host, so that they move at once
  (`app/src/ahead.rs`), and so do loose bodies near them, such as a ball. `app/src/smooth.rs` draws all
  that moves between its steps, and what others do as much later as the connection is uneven. F3 on a page
  shows how fast it is drawn and how the network goes, with switches for each of these (`web/meter.js`). All panels on a page are in tabs (`web/tabs.js`), also those of the
  app itself whose top node has a `panel.title`: Tab shows them and frees the mouse, and gives it back while what is open stays; Escape puts them away.
  The page tells an app which it is as `on_machine` with `about` 'server' and `play` in its value. A tab
  can be dragged to a column on the left or right, above or below another one, or moved with Alt and an arrow key. Shift+Tab goes
  through them, and Shift with 1 to 9 opens or closes the first nine from the left, unless the app uses Shift itself. The page draws only the frame, and tells the app by `Screen::dock` where its panel is. In a window
  of its own, and where several people share a screen, a panel is where the app has it. A page aims at 60 pictures a second, or what is
  chosen there: when they are slower, it draws fewer pixels and less detail of the land, and more again
  when there is time for it (`easing` in `web/meter.js`). Who loses the connection has 10 seconds to come back. `app/src/wire.rs`
  carries the bytes over WebSockets, and `Session` is an app alone, as host or as guest.
- Nodes in `screen/*.toml` are the 2D tree: boxes, texts, pictures, live models, bars, buttons,
  fields and lists. `app/src/flat.rs` says where everything is, `app/src/screen.rs` has the focus
  and the fields for gamepad, keys, mouse and touch, and `app/src/acts.rs` makes messages of what
  people do. `screen/style.json` changes the colours, and names the app's own
  fonts (`"fonts": {"text": "letters.ttf"}`), which `text.font` picks. An app without models is only this.
  A box with `box.face` has depth: `glass`, `raised` or `sunk`. `render/src/panel.rs` draws those from
  a copy of what is behind them. `picture.icon` is a sign made of lines, and `outline.size` a thin box
  around a node of the world, faint and grey where something covers it (`app/src/outlines.rs`, `render/src/wires.rs`).
- `node.world = true` makes a node a world of its own: scripts at and below it take it for the root, and
  places count from it. So a whole app can be a part of a larger one.
- A node with `camera` is what someone sees the world through, `input.person` or `camera.of` says
  who. People at one screen share it, or `camera.part` puts a view anywhere on it, also over one for all. `camera.fine` and `camera.voxels` say up to how many metres
  blocks have all details and voxels. `app/src/cameras.rs` picks them, and `space.ray` and
  `space.near` in `app/src/space.rs` tell scripts what is in the way and what is around.
- `app/src/cars.rs` drives cars on four tyres, for apps that ask for the module `cars`. The engine,
  gears and tyres are Holodeck's, in `vendor/holodeck-vehicle`, and a file in `data/cars/` of the
  app gives their numbers. `app/src/paths.rs` tells scripts where they are on a road.
- `App::things` lists every stiff piece of the models with its place, and `Picture` draws
  them with `render/`.
- `vendor/koto_runtime` is Koto's runtime with limits that scripts can't get around. Its `PROVENANCE.md` lists
  the changes. `vendor/koto_bytecode` is its compiler, with one fault mended.

`just open app/tests/apps/plaza --host 0.0.0.0:7777` opens a shared app and writes an invitation.
`just play --join INVITATION` goes there, and so does the page. `just play --join
https://play.example.org --sign-in --name Anna` goes to the world that is always open on that server,
as the person who signs in with Kota (`services/src/sign.rs`). The login is kept in
`~/.local/share/lohko/logins` until it ends, and `--card` is what the app gets to know of someone. `just play FOLDER --host ADDRESS`
is a host that plays along. With `--host https://play.example.org`, or `server` in `app.toml`, the
world goes on running here and others come in through that server, after its owner has signed in there
(`app/src/room.rs`). `app.html#visit=INVITATION`, with the invitation written as
`encodeURIComponent` gives it, is a page for that one world: it asks for a name and fills the window.

`web/rooms.ts` is a server for the internet: whoever has an account reserves places in a room there and
shares its link. [How to check and run it](web/rooms-check.md).

Every panel and switch of a page with a game can be reached without a function key. The bar on top begins with
*Everything*: it is a press on Tab, on the button or on the left stick of a gamepad, and then the bar has the name and
the key of each. With a gamepad the cross goes from one to the next, south presses it and east closes it all.

People in a room have a chat over the game, whatever the game is (`web/chat.js`, and `web/chat.ts` on the
server): Enter opens it and P is the microphone, unless the game has a use of its own for those keys, and F2 and F4
do the same. The buttons for them are always there. Who can't use them, as a visitor or playing alone, is told why, with a button for what helps:
the page around says what that is in `globalThis.lohkoWay(alone)`, as `{ text, name, act }`. Both the chat and the list of people are tabs. A bar on top shows who is there: the face of their avatar,
which the page around gives as `globalThis.lohkoFace`, an emoji for what they do, and whether their microphone
is on. F1 opens the list, where one chooses that emoji and, if the page has `globalThis.lohkoGoes`, goes to
someone. Who does nothing for three minutes is away. Visitors of a world for everyone are in the list without
a picture, and neither write nor hear. Text goes through the server, which keeps the last 50
messages in memory for who comes later. Voices and pictures of cameras go from browser to browser (WebRTC),
only between those who have joined the call, and nothing is sent before a person presses for it. With `stun`
in the configuration they find each other also from different networks. There is no relay, so some networks
have no way to each other; they are told so, and text still works. With `hear`, which
names a file with a key for Soniox, what people say is written in the chat while they speak. Each can turn
that off for themselves, and is told where their speech goes. Only speech is sent, and the server keeps none of it. Any other server that has a
page for a world can use `chat.ts`, too: the page takes the address from `globalThis.lohkoChat`.
`bun web/chat.page.ts` tests all of it with two browsers.

`just play app/tests/apps/yard` opens an app in a window, with keys, gamepads and sound.
`just open app/tests/apps/lamp --join 1 --press toggle` opens one without a picture, and
`just web-app` serves a page that opens folders, and draws their models and their tree.
`app/tests/apps/turret` has a model with parts, `app/tests/apps/garden` has blocks and rules, and `app/tests/apps/yard` has bodies,
joints, a sun and a moon, `app/tests/apps/plaza` is for several people,
`app/tests/apps/quarry` is a huge land where several people dig,
`app/tests/apps/guide` has a robot to talk to, `app/tests/apps/range` has cameras and rays, `app/tests/apps/road` has a car, and `app/tests/apps/menu` is only a 2D tree.

An app reaches none of the person's own files unless `[asks]` in its app.toml names a folder and
the person allows it. `just open app/tests/apps/checklist --docs ~/Documents --allow Lists` does so,
and the page has a button for it. `app/src/outside.rs` has what scripts can ask of the world
outside, and `app/src/docs.rs` does it on a disk.

Three modules reach further, and each needs a reason in `[asks]` and the person's yes: `speech`
says things aloud from a node and listens to one person until they stop, `mind` asks a language
model, and `voice` lets people hear each other from where they stand. The engine only passes the
wishes on (`app/src/outside.rs`, `app/src/talk.rs`), and works the same without them.
`services/` does them, with what whoever runs the app has set in `~/.config/lohko/host.toml`:

```toml
most = 300                       # answers in one run, so that nothing gets expensive unseen

[say]                            # Soniox, with the key in SONIOX_API_KEY
voice = "Adrian"
language = "en"                  # if the app says none

[hear]                           # Soniox too
languages = ["fi", "en"]         # those that are likely

[ask]                            # Claude. Without a key: `ant auth login`, or ANTHROPIC_API_KEY
model = "claude-opus-5-5"
effort = "low"
# run = ["my-model", "{about}"]  # or a program: the talk comes in, and its answer goes out

[voice]                          # a server of LiveKit, as guests reach it
address = "wss://livekit.example.org"
key = "$LIVEKIT_KEY"
secret = "$LIVEKIT_SECRET"
```

Speech needs no file: `SONIOX_API_KEY` in the environment is enough. It uses Soniox's servers in the
EU, so the key must be of a project there. For one in the US, set `address` in both parts:
`https://tts-rt.soniox.com/tts` and `wss://stt-rt.soniox.com/transcribe-websocket`.

`just play app/tests/apps/guide --allow speech --allow mind` talks to the guide robot, and
`lohko-host FOLDER 0.0.0.0:7777 --allow voice` (in `services/`) is a host without a window. No app
and no guest ever gets a key: the host makes each guest a token for the room of voices, and the
page asks its own server. A recording goes to whoever runs the app, and from there to the service
in `[hear]`. Everyone in the room of voices gets every voice: how far one is heard is worked out by
each listener, so distance and `node.for` keep nothing secret. Voices need `just voice`, which builds with WebRTC.
In a window the microphone is off until F9 turns it on, and the title tells which. The page of one
world has a button for it. Outside a browser
nothing takes the sound of the speakers out of the microphone, so use headphones there.
`just test-talk` tests all of it in a browser, and with LOHKO_LIVEKIT also the voices.

Another page can open an app in a frame, as Kota could for a space with app.toml: `web/space.js`
gives it the files, and `just build-space` collects what is needed. With `later`, large pictures are
read only when they are to be seen.

`web/page.js` is the page of one app at a web address of its own, as each app of a published Kota
space has. The server tells the app's files and those of its kits at `/_lohko/files?at=FOLDER`, and
what a person did is kept in their browser. `just build-page` collects it in `dist/page`, and `just
test-page` tests it against a server that does as Kota, `web/page.test.ts`.

The pages of lohko.app are an app too, `web/site/app`, with a text for each page in `data/pages/`.
`just site` shows them, and `just build-site` collects them for a web server in `dist/site`, with
each page also as plain text at its own address. `web/site/page.js` gives the app its address, the
size of the window and the clipboard. `just test-site` tests them. `just deploy-site` builds them
and puts them on lohko.app.

An app brings its own tests in `tests/*.koto`, and `just open FOLDER --test` plays them. Real apps
and the kits that they share are in the space ATOM, in `Apps/`: home ship is one of them, and it
has the rules of the game that was first written in Rust. Drift is another, with cars. `just test-apps` plays the tests of all
of them, and checks that the engine has no id of theirs in it.

## Editor

The editor for the worlds of apps is a repository of its own, `lohko-editor`, which stands beside
this one. `app/src/editing.rs` is what the engine lets it do, `player/src/tool.rs` is how it gets
into the window of the player, and `services/src/builder.rs` asks a language model for it. Another
tool can use the same.

## Space

A node can stand at any place and at any power of two of its size, exactly:

- `Octree::window` shows a part of a node in a cell. On the node's own grid that is an
  ordinary child, and elsewhere a `Node::Placed`, which is worked out as it is needed.
  It is a leaf for `get` and `children`; `split`, `reach` and `open` go into it.
- `Octree::paste`, `fill_box` and `paint_box` edit regions, `Octree::cast` follows a
  ray, and `Address::neighbour` gives the cell beside another.
- `World` has a `Frame`: the levels of its root and its unit, where level `n` is `2^n`
  metres, and a corner. It grows and refines as things are put in it.
- `Model`s and their `Instance`s stand beside the octree, at any turn and scale.
- `Names` gives nodes names that do not depend on the octree. The caller brings the
  hash. `Octree::save` can leave out what is far below; `missing` lists the names to
  ask for and `completed` puts the nodes in. Edits made before that are kept.

## Worlds of Kota

`IoWorld` reads `IOWORLD1` files, the worlds that Kota shows today. Each object is
checked against its SHA-256, and a file with anything wrong is refused as a whole.
Files are at most 64 MiB, with at most 15 levels. Shaped cells are not read yet.

`render/src/stored.rs` draws such a world, or any octree. See-through materials are
an octree of their own, drawn last without writing depth, the farthest chunk first. A world of plain
cubes up to 1024 cells and 1 km a side is drawn at once, as few flat rectangles
(`render/src/whole.rs`), unless it has more than 500,000 of them. In others up to 1 km,
flat pieces of a chunk are put together (`patch::merge`): one patch covers up to 32 by 32
cells. Such worlds have ordinary depth, as the logarithmic one is not exact within
large triangles.

`web/compare.ts` serves a page that shows a world with Kota's earlier renderer and with
this one, from the same places, and measures both, on a phone too:

    just build-web
    git -C ~/work/kota archive 8cfd5803 vendor/world-runtime | tar -x -C /tmp
    cd web && bun compare.ts /tmp/vendor/world-runtime some.world

## In Kota

`kota/` is a browser worker that Kota's world-app page can start in place of its own
renderer: the same messages, and the same camera. `just build-kota` makes the bundle
that Kota pins, in `dist/kota`.

## Demo

    just demo          # native window, OpenGL 3.3
    just web           # WebGL2 on http://127.0.0.1:8080

Both shells run the same Rust code. Cells split when nearer than *detail*
times their size. Scenes:

- `huge`: generated terrain, 2^22 metres (4,194 km) per side with cells down to
  ¼ metre, streamed around the camera.
  WASD flies, Space and C go up and down, Shift is faster.
- `terrain`: a small terrain, built whole.
- `sierpinski`: a fractal that is a single node.
- `world`: both of those.
- `shapes`: slopes, a pyramid and other solids that contain themselves, next to
  plain voxels.

In every scene, *smoothing* goes from plain voxels (0) to dual contouring (1), and
V switches between them. O shows the edges of cells and T colours them by LOD. In
the huge scene, P hides plants and L the walls between LODs. The panels have these
too; on the web, V is the only key for them.

`just demo --world FILE` opens a world of Kota, as does dropping one on the web page.

Drag to turn, wheel to zoom; `just demo --help` lists keys and options.

### Surface settings for octrees

[`SurfaceMap`](render/src/surface.rs) keeps shading rules separate from the
octree and finish palette. A root-relative address selects an occurrence
even when several parts of a world share the same node. Existing builders
keep their previous behaviour unless you opt in.

```rust
use lohko::Address;
use lohko_render::{contour, surface::{SurfaceMap, SurfaceStyle}};

let mut styles = SurfaceMap::uniform(SurfaceStyle::smooth([true, true, false], 40.));
let part = Address::root().child(3).unwrap();
styles.set_face(&part, 5, Some(SurfaceStyle::FLAT)); // +Z

let (mut mesh, cache) = contour::editable(&tree, world.root, &view, &finishes);
cache.shade(&mut mesh.vertices, &styles);
cache.recolor(&mut mesh.vertices, &new_finishes);
```

- `set` assigns a subtree. `set_face` assigns one orientation within it,
  ordered −X, +X, −Y, +Y, −Z, +Z. Finer settings win, with faces taking
  precedence at equal depth. Pass `None` to restore inheritance. Overrides
  below the drawn cell's level take effect when that detail becomes visible.
- `set_material_default` is optional and applies only where no setting was
  inherited. Without a setting, faces are flat. Different finishes can share
  smooth normals. Both faces must allow the blend.
- `preserve_planes` keeps uncut voxel sides and axis-aligned contour facets flat. `preserve_edges` enforces
  the degree threshold. Disabled axes keep faces with differing normal
  components on those axes apart. These settings affect lighting only.
- For plane-cut models, `cache.shade_planes(&mut mesh.vertices, &styles, 28.)`
  uses a cut cell’s normal on smooth faces within 28° of that plane before
  blending. Zero restores the standard contour shading. Flat overrides still
  use the original facet normals.
- For a model library, use `Library::add_editable_world` and apply the cache to
  the appended vertex slice. Send changes with `Renderer::update_thing_vertices`.
  Recreate the cache after geometry or LOD changes. Keep the opaque or clear
  classification unchanged during in-place updates.
- `Library::add_fitted_world` accepts a final iteration limit for fitting
  corners to cut planes. The watch uses 32 for its shallow bevels. A fit
  stops early when the displacement converges. Other constructors and
  streamed chunks retain the eight-round default.
- `Stored::with_surfaces` applies the same rules to opaque faces as chunks load.
  Custom generators can implement `chunk::Outside::surface`. Reload affected
  chunks after changes, including neighbours sharing a boundary. Styled chunks
  use per-corner lighting, which limits flat patch merging.

### Happy Planet and other terrain worlds

    just planet --fps 60
    just planet --fps max
    just planet --mute --after 4 --screenshot output/planet.png --bench-light

The quick build opens the local Happy Planet app from
`../lohko-games/built/maailma`, falling back to `output/planet/apps/maailma`.
Keep its kits alongside the app. The player follows the display by default.
`--fps` requests an uncapped swap interval with an optional drawing cap.
Simulation still uses 60 steps per second.

With `--pace` (included in `just planet`), press **F8** to compare lighting
on the same meshes. `--classic-light` starts with the previous lighting.
`--bench-light` alternates both modes for a frozen screenshot view, with
eight warmups and 60 timed draws per mode. It waits for the GPU and excludes
simulation and presentation. Use the live pace reports for frame delivery
while moving and loading terrain.

At detail 0.8 and higher the normal terrain view combines diffuse light and
reflections in linear space. Roughness, metalness and rain control highlights
and fine relief. The reflection uses the sky and lower hemisphere lighting
of the world. Nearby objects are not traced in the reflection. The browser
uses the same path and can disable it with `omit("world-light")`.

An app material in `data/materials.toml` can set these independently.

```toml
[brass]
colour = "#bd954d"
rough = 0.25
metal = 1
wettable = false
crease = 38
```

- `rough` and `metal` are fractions. `wettable` controls rain on upward-facing
  surfaces. Omit it for the pattern-based default. Generated land has its own
  packed finishes in `terrain/src/materials.rs`.
- `crease` is the maximum angle in degrees (0 to 180) for blending lighting
  normals across cut voxels in contoured models. Set it to 0 for flat facets.
  App materials with `metal >= 0.5` default to 38 degrees. The built-in
  palette also uses 38 for metal, alloy, glass and ceramic. Flat caps and
  square sides stay sharp. Shapes explicitly blended by the modeller keep
  their own smooth normals. This setting leaves geometry and physics alone.
- The model builder applies the watch's 28-degree cut-plane test while
  generating each level of detail. It yields between batches and releases
  the temporary surface cache before uploading the model.

### Watch on smoked glass

    just watch                        # octree watch, 60 fps
    just watch --slide                # sweep a cut through the model
    just watch --slide --bench        # time the moving cut
    just watch --morph --bench        # time spoke edits and remeshing
    just watch --native --gears       # close-up of the exposed gears
    just watch --native --morph       # animate the octree gear spokes
    just watch --native --section --grid  # inspect the octree cells
    just watch --native --gears --voxels  # solid octree cubes
    just watch --native --gears --voxels --grid  # cube wireframe
    just watch --native --export output/native-watch
    just watch --compare output/compare  # matched studio and octree PNGs
    just watch --fps max              # or give a rate such as 120
    just watch --still watch.png 3.75 # one view at 3.75 seconds
    just watch --section              # start close to a cut through the face
    just watch --open --still open.png 1.5
    just watch --ad                   # continuous programme, UTC in this window
    just watch --sequence output/frames 480
    just watch --bench                # unpaced, 1280×720
    just watch-check                  # renderer and offscreen picture tests

| Input | Effect |
|---|---|
| Left drag, wheel, middle drag | Orbit, zoom, pan |
| Right drag left or right | Slide a section plane through the casing and front assembly |
| X | Inspect a half section with the gears running |
| G | Lift the face and frame the gears for inspection |
| E | Lift the face off, or refit the same face |
| T, then left drag | Move the crystal and hands aside and melt a groove into the dial. T returns to orbit |
| Shift + left swipe up, then down | Remove the face, then fit a clean one |
| Shift + left swipe sideways | Slide in a new watch and clear all damage |
| H | Toggle spoke flex. Opens the gear view if the watch is closed |
| B | Switch between the fitted surface and solid voxel cubes |
| V | Toggle the surface grid, or show cube wires in voxel mode |
| N | Toggle flat or smooth shading on the fitted surface |
| F | Swap gold and steel on the crown and movement |
| R | Reassemble and return to the automatic camera, preserving any grooves |
| M, S, Escape | Toggle mirror, toggle studio lights, exit |

The window asks the driver for immediate swaps. At a fixed rate it sleeps until
the next tick. A late frame skips missed ticks, so the watch keeps time. Add
`--frames 181` to stop after 181 swaps and print the elapsed time. The driver
and compositor can still limit presentation.

The recipes use the incremental `quick` profile. The still, sequence, benchmark
and picture tests need EGL but no display. PNGs average two by two samples.
The window, stills, sequences, ad and benchmarks all use the octree watch.
The old `--native` flag is optional. Only `--compare` loads the separate studio
reference. Choose `--side`, `--open`, `--gears`, `--morph`, `--slide` or `--section` for a preset.
Use `--ad` on its own for the TV camera.
Offscreen captures start at 10:09:37 for reproducibility.
The sequence writes 60 frames per second of animation. The benchmark draws
each configuration for 12 warmup frames and 360 timed frames, waiting for the
GPU each time. It reports the median, 95th percentile and misses against
16.67 ms. It excludes window swaps and PNG encoding.

[The native watch](watch/src/native.rs) uses a separate `lohko::Model`.
Every watch part is an octree, including the crystal, hands, strap and gears.
`Model::poses` animates its 21 limbs. The renderer contours each limb once and
updates just the dial when the torch removes cells. The floor, broadcast
readout and torch are viewer props drawn by the same Lohko renderer.

Right-drag edits the active model on a 1/128 m grid. The section pass
visits intersected octree branches, keeps unaffected subtrees and removes
the far side of the casing and front assembly. A new mesh closes the exposed
cells using their own materials, with mixed cells sampled down to 1/256 m.
The GPU clips cached outer surfaces at the same plane. Rewinding the
temporary nodes before the next cut preserves the source and any torch
damage. `Native::model()` returns the edited roots after a frame.
`--slide` repeats a six-second sweep. Right-drag takes manual control.

Press **V** for a cyan grid with brass points at major intersections.
The shader intersects the visible surface with each limb’s local voxel planes
at the depth of the source leaf. Finer lines fade to parent lines with distance.
The grid follows rotating parts and dial edits. Transparent glass and the floor
stay clear. Add `--grid` after the view preset for stills
or benchmarks. The grid uses one byte per vertex and no extra draw pass.

Press **B** to inspect the occupied leaves of the same octrees. The first
switch builds and caches the cube meshes. Later switches reuse them. Both
meshes follow the same joints and torch edits. A plane-cut leaf counts as
solid when the contourer's majority test accepts it. The cube faces stay
axis-aligned in each limb, whatever the **N** setting. **V** in this mode
draws the exposed cube edges in brass and cyan with hidden lines suppressed.
The wire spacing follows the solid leaf even beside a finer empty neighbour.
Other models can use `Library::add_voxel_world`, the returned cache's
`grid_levels` and `Renderer::show_voxel_wires` with unit root coordinates.

**H** holds the rig still and replaces the center wheel with a stationary
hub and rim plus a live octree for the six spokes. In each four-second cycle,
the spoke field fills and vacates cells on a fixed 1/128 m lattice at 60 Hz.
It samples one column through four layers of metal and stores vertical cut
planes at the edges. Only the changing limb is meshed and uploaded. Faster
displays reuse the last mesh between updates. The original model is restored
when you press H again. Export writes the original model.

Try `--native --morph --voxels --grid` to see cells appear and disappear.
Compare `--native --morph --bench` with `--native --morph --voxels --bench`.
CPU preparation includes the octree update, meshing, buffer uploads and
scene setup. Total frame time also includes the GPU work and synchronization.

The two builders share case profiles, movement dimensions and finishes.
[`field::bake`](render/src/field.rs) samples a signed distance and material
into standard Lohko solids and plane cuts. It refines near bends and material
boundaries. `field::bake_adaptive` lets other worlds limit subdivision locally.
The wheel tops, bearings and finest markings use 1/512 m cells. Wheel sides
stop at 1/256 m. The screw heads have recessed slots cut into the octree.
At mesh construction the demo aligns the two edges of
each gilt inlay partway to their design radii. The editable dial
stays at 1/128 m. The mainplate’s turning marks are raised rings with
tangent cuts in a single layer of 1/256 m cells. The movement and crown
use stored plane normals within 28° of the contour face. For turned rims,
the demo also uses the shared profiles to aim reflections. The wheels keep flat end caps along Z and the crown uses
X. The crystal has a tapered rim and curved reflection normals. To compare
finishes and surface normals, start in `--native --side` for the bezel and
case, or `--native --section` for the gears. Press F and N in either order.
Flat mode restores the contour's original face normals, including the glass
and dial. Both settings reuse the same geometry and indices. Capture all four
combinations at a fixed time with
`just watch --native --side --surfaces output/shading-side` or replace
`--side` with `--section` or `--gears` for the movement.

`--compare DIR` builds each watch once and writes closed, open, section
and gear views at 1.5 seconds with matching cameras. It prints the mean absolute
difference over all RGB channels of the saved images on a 0 to 1 scale.
Run `just watch --native --section --bench` to time the exposed movement
with and without reflections.

`lohko_watch::native::model()` builds the tree, rig and palette without GL.
The export writes the clean model. Load `watch.lohk` with `Octree::load` using
`Symmetry::None`. Each entry in the accompanying `watch.toml` describes a limb
in root order, including its placement, pivot and motion around Z.
Smoothed limbs also record the default axis mask, crease and plane angles
in degrees, and plane and edge settings. The fourth palette byte encodes the renderer finish. The TOML is specific to this example.

[The studio watch](watch/src/world.rs) builds a library once. The movement's mainplate
and screw seats are a native octree. `Library::add_world` contours it in metres
and keeps a finish per material. The other parts are parametric indexed meshes.
`Bend::section` clips each selected instance in model coordinates in the colour,
mirror and shadow passes. The exposed edges use chords of the turned parts.
The gear train is illustrative. The torch deforms the dial and updates a span
of vertices while it cools. Damage lives in the running demo.

[The TV feed](app/src/picture/television.rs) uses the same watch. Happy Planet's
`thing-tv` selects it on channel 1 (`home-screen-1`). The hands and 24-hour
readout use the root's `clock.hour`, defaulting to 09:30. Camera moves follow
world ticks independently. Each shot number chooses framing, direction and
motion without a fixed playlist. Nearby front-facing TVs in view share one
640×360 texture at up to 24 fps. Other channels keep their regular materials.
`Renderer::another_scene` shares a GL context and `update_display` renders
directly into the texture for instances marked with `Bend::display`.

- `Renderer::set_studio(true)` compiles and caches shaders for opaque and
  transparent models. Enable `effects.surfaces` for reflections and
  `effects.grain` for fine relief. The shader approximates
  [rough reflections](https://learnopengl.com/PBR/IBL/Specular-IBL) by widening
  the edges of virtual light boxes. It applies
  [Narkowicz’s filmic curve](https://knarkowicz.wordpress.com/2016/01/06/aces-filmic-tone-mapping-curve/)
  after lighting opaque surfaces in linear colour.
- `Renderer::mirror` reflects opaque model instances in one infinite plane.
  The reflected pass reverses winding and mirrors the eye. It shares the
  original geometry, shadow maps and depth buffer. A transparent sheet
  over the plane tints the reflection. Keep all models on the viewer’s side
  and include instances visible only in the mirror when submitting them.
  Terrain, figures and other glass do not appear in the reflection.

## Gamepad

Plug one in at any time; it works along with the keys while the window has focus.

| | |
|---|---|
| left stick, right stick | move, look around |
| right and left trigger | up and down |
| A | up; jump when walking |
| LB, or the left stick pressed | faster |
| D-pad up and down | zoom, except when flying |
| X or RB | throw something |
| View (Share, −) | take away all that was thrown |
| B | go to the ground |
| Y | fly, walk or cube |

`pads/src/pad.rs` has this for both shells. The web page reads gamepads that the browser
gives its standard mapping. The native app reads them from `/dev/input` (`pads/src/gamepads.rs`),
so only on Linux.

The marble race and the home ship in Rust are kept in the repository `lohko-games`, under the tag `lohko-apps`.

## Debug panel

Both shells have a panel for the huge scene (F1 hides the native one). It sets
how many times a 1 m voxel is halved (0 to 3), the size and shape of the land,
the density and size of trees, bushes and grass, and what they are grown from. The world
is made anew when a slider is released. Subdivisions show only near the ground;
the panel can take you there. Coarser voxels also bring coarser plants nearby.

    just demo --set subdivisions=3 --set trees=2    # `--help` lists all

All parameters come from the table in `terrain/src/params.rs`. With `size=1` the rest
give the same world as before there were parameters; the default is now 0.25.

### Terrain spectrum

The heights are sums of noise, each level with half the wavelength of the one
before. The spectrum has a bar for each level, from continents on the left to
grain on the right, named by its shortest wave in metres. *Feature size* moves
them all.

- Drag a bar. Halfway up, its waves are as high as usual; at the top, 8 times.
- Click a length to have that bar alone, and again to have all.
- A double click evens out one bar, *Even out* all.
- *Y multiplier*, under the bars, makes the noise change going up as well. At 0 the
  ground has one height at each place. From about 1 there are overhangs, and higher
  up arches, holes and floating rocks. It takes about twice as long to load.
- *Flat* takes away all bars and landforms: the ground is level then.
- *× 2* and *÷ 2* shift everything by an octave, widths and heights alike, so
  slopes stay as steep as they were. *Feature size* changes only the widths.

On the command line, bars go by their waves at feature size 1:

    just demo --set wave-512=2 --set solo=512 --set y=1.5

### Biomes

*All land* holds what is set everywhere. Each biome has a tab with a spectrum and Y
multiplier of its own, on top of those: tundra, taiga, forest, steppe, savanna,
jungle, desert, red rock, swamp and city. Below are its height of mountains and hills, its
trees, bushes and grass, and what only it has: dunes, plateaus or pools. *Find* flies
to the nearest one, and the numbers tell which biome the camera is over. Biomes come
from temperature and moisture and blend into each other, settings included.

    just demo --set taiga.wave-256=2 --set red-rock.y=2 --set savanna.trees=3

Bars scale the noises that raise and lower the ground: continents, mountain
ridges, hills, dunes, red rock plateaus and swamp pools. The noises that decide
where things are (climate, mountain ranges, roughness) do not follow them.
Neither do volcanoes, river valleys, red rock terraces and swamps. They have
their own strength and size under *Landforms* or in their biome's tab, and letters
mark their width among the bars. *Mountains* and *hills* remain as
sliders: their waves overlap from 8 m to 3 km, so bars cannot tell them apart.

### Land from a map

`terrain.draw(map)` lets the land follow a `drawn::Map`: a grid of cells of 32 m that says how
high, warm and wet a place is, and if it has water, sand, red rock, swamp or a volcano
(`terrain/src/drawn.rs`). A small learned function makes hills and shores from it, from cells of
512 m down to 32 m. What is smaller, and trees, are Lohko's own. Beyond its
border the map goes on as it is there, and goes over into the land of the seed within a kilometre, or
as many metres as `with_edge` says. The land's own cities keep off it. Without a map nothing changes.

`with_shares` says for each cell how much the map says there. At 0 the land is just as the seed has it,
its cities too, and between 0 and 1 it is some of both.

A map can have towns (`drawn::Town`): a middle, a radius, and how much is built and how high in each cell of
a grid. Lohko's rule for cities builds them on the learned land. It can also have rivers
(`drawn::River`): a line and half of the width. All water lies at the height of the sea, so a river in
high land gets a deep valley.

`with_own_heights` makes the land as high as every cell says, for real land or land made elsewhere: the
learned function then adds nothing. Beyond its border it goes on as in a mirror, and over into the land of the seed within
8 km. Such a map is packed (`terrain/src/packed.rs`): a cell is expected to
be as the wider cell around it and that one's neighbours say, and only what differs is kept. 32 km by 32 km
within 4 m takes 100 to 130 KB.

`just demo --map FILE` opens one. In a page, `Demo.follow(bytes)` does, and again after each edit: one stays where one is. An app has it as a file in its `data`, and names it in `terrain.map`:
`data/island.land` is `map = "island"`. Guests get it with the app's other files, before any land is
made. A script can set it too, as when a saved world moves to a map (`on_upgrade`). It doesn't go with `terrain.overhangs`. The learned numbers are in `terrain/src/drawn/land.bin`: other
numbers make other land, so they are not to change under a world that somebody has built in.

A map can also be a real place (`terrain/src/real.rs`, a file that begins with `lohko-real/1`), named in
`terrain.map` in the same way. It has measured heights a metre or more apart, what covers the ground in cells
down to half a metre (streets, paving, lawns, fields, rails, water ...), trees one by one, buildings as outlines with a roof
and windows, and bodies of voxels with their own colours for what is made by hand, rooms and all. Nothing grows and no
stones lie on what is bare, as streets are. `terrain/tools/real.py` writes such files from map data, and
`cargo run --release -p lohko-terrain --example pack -- FROM TO` packs them: 4 km by 4 km of a city take 2.4 MB.

## LOD and the huge terrain

`terrain/src/landscape.rs` gives the height and climate at any point from a seed,
and `terrain/src/terrain.rs` makes cells of them at any LOD. Waves too short for a
LOD are left out of it. `terrain/src/world.rs` puts them in one Lohko tree, and
`render/src/stream.rs` streams it:

- An octree node is a chunk, drawn with the cells five levels below it
  (32 per side). Chunks near the camera split into eight, down to ¼-metre cells
  unless the *subdivisions* parameter says otherwise.
- Where a chunk stops, cells that the surface passes through would split forever.
  Each gets the plane of the surface through it instead. A finer chunk asks the
  height function again, so the slopes gain detail as you come closer.
- `render/src/chunk.rs` turns a chunk's cells into polygons by dual contouring, with
  the same rules as the small scenes. It sees two cells beyond the chunk, so
  neighbours of the same LOD join exactly. It knows nothing of heights, so it
  draws overhangs and caves too.
- The GPU builds the surface from patches of 16 bytes (`render/src/patch.rs`): one
  side of a cell as two triangles, whose four corners each move by up to a cell in
  any direction.
- A chunk stays visible until all eight finer ones are ready, so the drawn
  chunks always cover the world exactly once. Loading gets 6 ms per frame,
  nearest first.
- Merging a chunk cuts off its finer cells and frees their patches.
- Where a neighbour has another LOD, a chunk's surface goes on for a cell into it,
  and walls hang from there, as far as the ground goes. Chunk tops have lids where
  the surface goes on above them. This hides the steps between LODs.
- With a Y multiplier, `Terrain::profile` finds every surface on a vertical line. Far
  from them it uses only the long waves. Native spreads this over several threads.
- Chunks are drawn relative to a point near the camera, as f32 is too coarse for
  the world. Logarithmic depth covers 10,000 km.

## Biomes and plants

Continents, temperature and moisture vary over hundreds of kilometres. Together
with height they give ice, tundra, taiga, mixed forest, steppe, savanna, jungle,
swamp and desert, with colours that blend across borders. Some also have their
own landforms: dunes, terraced red rock, swamp pools, and volcanoes with lava
lakes. Rivers cut valleys to the sea.

How many people live at a place is one number, from 0 to 1: `Terrain::people`. It follows from the
seed and the land, and few live in the cold, in dunes and up in the mountains. *People*
(`terrain.cities` in an app) has less or more of them everywhere, and with 0 there are none. What stands there follows
from it: a few houses with gardens, a village, a town with rows of houses, shops and a square with a
clock tower, or a city with towers. Each block is built by its own number, which falls from the middle
to an edge that is not round. Villages have tracks of earth and few lamps, and towns streets with pavements. Large ones are in squares of 8 km, villages in squares of 2 km, all on ground that is
made level for them. `terrain/src/city.rs` invents each from the seed. Parks
lie between them. Buildings are cells of the ground like trees, so one can dig into them, stand on
their roofs and see them from far away. Houses have rooms: one walks in by the open door, and up the
stairs at the back to each floor. That is only in cells of up to a quarter of a metre, and towers are solid. An app can
put cities at places of its own with `terrain.towns`, with a last number, 1 to 100, for how many people live there, and nothing is built in a region of
`terrain.clearings`. A world with overhangs has no cities.

`terrain.island = 6000` makes the land one island around the node, with only sea around it. The seed makes
it, as everything else: each seed gives another coast, but always every biome, with the cold about in the
north, a wet and a dry side, mountains, a volcano and rivers. Its coast is about so many metres from the
middle, 2,000 to 12,000, and `terrain.island_x` and `island_z` say where the middle is from the node. People settle on it as on other land. See `terrain/src/island.rs`.

What is built on a block, and how high, is asked of a `Plan` (`terrain/src/plan.rs`). Cities of the seed
are `Peopled`, and towns of an app without a number of people `Round`, with towers in the middle. `Terrain::draw_city` lets one stand at a place by a `Drawn` plan, a map of how much is built
and how high, so a city can have any shape. Towns of a map stand that way.

`terrain/src/plants.rs` places 15 kinds of trees, bushes, grass and flowers, and rocks.
Each kind is grown from a form (see below), in three individuals. Any form can stand for any kind: *Plants grown from* in the panel
lists them, *Plant as this* in the form scene takes the one shown there, and so does

    just demo --plant oak:tree:3122 --plant jungle-tree:artificial:1777

Trees, bushes, cacti and rocks are cells of the ground. `terrain/src/plants/cells.rs` keeps
how full a form is at each size of cell, and puts the trees that reach into a chunk
into its cells, at any turn and size. So they are drawn, hit and coarsened like the
ground. What stands where depends only on the seed, the place and the size of the cells,
so chunks agree at their edges. Trees a few cells wide are moved to stand in line with
the cells, by less than one, and those smaller than a cell are left out.

Ferns, reeds, grass and flowers are thinner than cells. They are instances, drawn on the
surface, of models in four levels of detail. `terrain/src/plants/models.rs` makes these in
the background, on threads or, on the web, a little in each frame.

Coarser chunks show fewer, larger plants from among those of finer ones. Trees show to
about 6 km; beyond that, forests only colour the ground.

    just map output/map.png                        # the whole world
    just map output/map.png 2100000 2100000 500000 # X Z SPAN, in metres

## Grown forms

`terrain/src/grow.rs` grows forms by a cellular automaton on an octree. The form scene (6)
shows one, and the plants of the huge world are grown so. A step starts from the root: each cell gets a new value from
its parent's new value, its children's last ones, and its depth and place, and may open
one level deeper. Children are heard down to the *form depth* (5). Below it values only
flow down, so finer cells can be made for what is close, and the shape stays the same.

A rule is a `Rule`; there are three kinds, each with numbers that a seed draws:

- `branching`: cells pass on branches, which fork and bear leaves. Children tell how
  leafy they are, and leaves under others wither.
- `table`: cells have one of a few states, and a random table gives the next. For
  crystals, buildings and other artificial forms.
- `living`: plants find their own shape, see below.

`terrain/src/grow/search.rs` scores seeds by how much they are like a tree, conifer, bush,
tuft of grass or artificial form, and has presets that were found so.

The form scene has a wall of pictures: one tree of each species, or many of one. A click shows a tree and
fills the wall with others like it, *Back* goes to the pictures before, and *Others* gives new ones.
`terrain/src/grow/wall.rs` picks them. The panel steps, runs and resets the growth, changes every number,
draws a seed or a random one, searches for good seeds and keeps favourites. WASD, Space
and C move the point that the camera turns around.

*Function* (F3) shows, in place of the pictures, the rule that grows the form: each step as a formula with the numbers of this form,
who works it out (a bud in its cell, the whole plant, all cells) and why. Numbers can be dragged, those that
differ from what the seed drew have another colour, and each tells between what its species draws it.
`terrain/src/grow/rules.rs` has the steps for both the page and the window. A change to a rule needs its place
there, and a test makes sure that every number is in some step.

A form is also a text, such as
`tree:4539,shade=0.8`, to copy or to open with `just demo --form tree:4539,shade=0.8`.
`terrain/src/grow/local.rs` makes its cells finer where the camera is near, a few at a time.
`terrain/src/grow/viewer.rs` does all of that on a thread, up to the mesh, so that drawing never
waits. On the web it is done a little in each frame.

`terrain/src/grow/living.rs` is a rule whose plants find their own shape. Cells that hold a bud
feel the light and what is around: shoots go where it is light, roots go through soil, and both go
around rock. Branches with too little light die. Trunk, limbs and twigs have habits of their own, limbs sag,
and the trunk may lose its lead with age. A plant that gets too large for its cube is made smaller as a whole, so
nothing is cut off. `species.rs` has between what the numbers of oaks, birches, willows and others are drawn. With `clumps`, `tiered.rs` has each leafy end grow
on in finer cells when somebody comes close, while the limbs stay as they are. `--example living`
draws some among rocks and walls. No plant of the land uses it yet.

    just forms output/forms.png presets
    just forms output/forms.png tree 0 5000 18      # the best 18 of 5000 seeds
    just forms output/forms.png oak,willow,spruce 1,2,3
    just forms output/forms.png tree 4539 --set shade=0.8 --depth 6

## Ways to see the huge world

The panel, M and `--mode` choose how the huge scene is seen:

- *fly*, as above;
- *walk*: in first person on the ground, by `physics/`. Space jumps, Shift runs, and too
  steep ground and trunks stop you;
- *cube*: only a cube of 32 m up to the whole world, seen from all sides. WASD moves it.

`World::crop` gives the stream a `Region` for the cube. Chunks across its edge always
split, and those at its edge see nothing beyond, so the ground gets sides there.

    just demo --cube 8 --set size=1 --look 2193000,2152000,0,0,0    # 256 m
    just demo --mode walk

## Physics

B throws a crate, a ball or a barrel into the huge world or a world from a file, and X
takes them all away. `physics/` does this, and walking, with Rapier, in steps of 1/60 s that
come out the same on every machine: see `physics/src/sim.rs`.

- `Ground` gives what is solid in a chunk: `demo/src/solid.rs` takes the surface of the
  finest chunks, made without leaves, and with the sea floor instead of water. Trees and
  rocks are in it.
- What is thrown is made of cells: `demo/src/things.rs` makes each kind as a small octree
  with cells of 1/16 m, in the materials of the ground. Its weight is that of its cells. What
  others bump into is a ball or a smooth hull if it has no hollows, or else boxes.
- A material is solid, liquid or passable (`scene::state`). Things sink into water, slowed,
  and one swims in it. Lava is still as hard as rock, as nothing says how deep it is. In
  worlds from files all is solid, as they do not tell water from glass.
- Only chunks around what moves are solid. They are made when something comes near, on
  the thread that draws, and let go when nothing is there.
- The simulation counts in `f32` around an origin that moves along, 512 m at a time.
- At most 200 things are kept, and those over 2 km away or fallen out of the world
  are dropped.

    just demo --mode walk --things 40

## The generator as a flow

F3 in the native window, `just demo --function`, or the Function button on the web
page shows how the ground is made: 13 cards, from place and climate through land, hills,
mountains and the other landforms to the ground. Each has its formula and a cut through
the ground along your view, faint before the step and bright after it. Numbers in the
formulas can be dragged: the curves follow at once, and the world on release.

`demo/src/flow.rs` describes the cards for both. Their curves come from the generator
itself (`Terrain::cut`), and a check makes sure that each number changes its card. A
new step or setting of the generator needs its place there.

## Testbed

    just test          # everything, natively and in the browser
    just quick         # after each change: lints and the quick tests, without a display
    just slow          # the slow tests alone
    just check         # all of these and the apps in a browser, before a merge or a push
    just demo --testbed

One testbed explains Lohko, shows it and checks it. Its fifteen screens are in
`demo/src/testbed.rs`: each has a text, pictures and checks, and the native window
(F2) and the web page (the Testbed button, or `#testbed-3` in the address) have the
same ones. A new feature gets its text, picture and check there.

`just test` runs all screens in both at once. Checks must pass and report the same
numbers in both. Pictures must be alike, and those that look straight down must show
ground at every pixel. It also tries the controls of the web page. The result is a page
to read, `output/testbed/index.html`.

It needs a display and Chromium (`CHROMIUM=path`; `SOFTWARE_GL=1` for machines
without a GPU).

## Benchmark

    just bench         # native
    just bench-all     # native and WebGL2 side by side, output/benchmark.md

Times are medians of nine samples. The CPU cases also compare checksums of
their results between native and wasm. Frame cases draw 1280×720 offscreen and
read one pixel back to wait for the GPU.

Run it on an idle machine and not right after compiling: loading the huge
terrain has measured 80% slower then.

## Limits

- Chunks load on the main thread, so fast flight at low altitude shows coarse
  ground until loading catches up. LODs switch without a blend.
- Peaks only a cell or two wide come out lower and blockier than the height
  function has them. It shows with the *height* and *mountains* parameters far up.
- With a Y multiplier the huge terrain loads slowly on the web, which has one thread, and plants
  grow only on the topmost ground.
- Only apps can change the land, and at most 100,000 cells of it at once. Water does
  not flow: a hole beside the sea stays dry. An app shows one land, the first one.
- A node with land can't be turned or scaled. If one above it is, the land is solid there, but is
  drawn as if it were not.
- A jungle takes several times as long to load as bare ground, as its trees are cells.
- Changing what plants are grown from makes the whole world anew.
- Rivers run at sea level only; valleys in higher land are dry. There are no
  lakes above the sea.
- Only things and loose triangles throw shadows, on each other and on the terrain. Hills and trees
  throw none, and plants are in none. Everything that throws shadows is drawn three times more for each light:
  1,000 crates took 14 ms with one and 5.5 ms without, on a laptop without its own graphics card.
- See-through materials that touch each other show no border between them.
- In the small scenes, a moved camera rebuilds the whole mesh.
- In the huge terrain and in worlds from files, faces of different sizes meet in T-junctions, which can
  show as single-pixel specks.
- A cell has one surface direction. Where a sharp edge crosses cells at an angle,
  such as on the pyramid in `shapes`, it shows small bumps the size of a cell.
- The wasm-bindgen version in `demo/Cargo.toml` must equal the installed CLI.

## Licence

Lohko is under the MIT licence or the Apache License 2.0, whichever you choose: see `LICENSE-MIT` and
`LICENSE-APACHE`. So are the copies from Holodeck in `vendor/`. What others made keeps its own: the
runtime and compiler of Koto in `vendor/` are MIT, and the fonts in `web/site/app/screen/fonts` are under
the Open Font License, with its texts beside them.
