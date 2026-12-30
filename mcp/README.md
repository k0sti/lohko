# Lohko MCP

Lets an AI look at a world, build in it and take that back, over the [Model Context
Protocol](https://modelcontextprotocol.io). It has no body there, unless it joins [as a player](#as-a-player). It reads
places as words and maps of letters, and sees pictures of them.

```sh
just mcp
```

opens Claude Code with a copy of the meadow in `world/`. Say *"Build a small hut where the ground is
level"*. What it builds is kept in `output/meadow.json`. To see it:

```sh
just play output/meadow --save output/meadow.json
```

It can also place finished models, such as trees and boats. It finds them on a shelf, the folder
`output/shelf`, which this fills:

```sh
just studio-model boat.png 2 output/shelf
```

An AI can fill it by itself too, with `paint` and `make`. The studio does that work (see
`studio/README.md`), one thing after the other, while the AI goes on. If the studio with its graphics card is on
another computer that `ssh` gets into, say where: `LOHKO_STUDIO=HOST:FOLDER just mcp`. What was begun ends
with the server. Pictures are kept in `output/shelf/pictures`.

A model that is placed is written into the folder of the world, as a kind of node with its shape and
its materials, if it has any of its own. So the player and the editor have it too, and it stays there when the
build is taken back.

Blocks can also be of the materials that all worlds have, such as `wood-brown-dark`. `find` tells of them when it
is asked with a text, as there are many.

The player and the editor write the same file. Close them before the AI builds on, or one takes the
place of the other. What they have saved, the AI sees at its next call.

Any other AI that starts programs of its own can use it too: `lohko-mcp FOLDER [--save FILE]
[--shelf FOLDER] [--studio FOLDER]` runs the world of an app and speaks MCP on its standard input and output. It listens at no address.

| Tool | | |
|---|---|---|
| `around` | reads | The ground, blocks, things and its own builds near a place |
| `find` | reads | Blocks to build with, level land, things in the world and on the shelf, its own builds |
| `map` | reads | A place from above in letters, or a plan at one height |
| `look` | reads | A picture of a place or a build, from a side, from four at once, or from a place that it names |
| `build` | changes | A list of shapes and things in one call, also in place of an earlier build, or only to check |
| `paint` | makes | Pictures of one thing, from words or after an older picture |
| `make` | makes | A thing for the shelf, from such a picture |
| `wait` | reads | Shows what has been painted or made, as soon as it is ready |
| `undo` | changes | Its own builds, back or again. What others have changed since stays, and it is told where |

- One call builds at most 100,000 blocks and 200 things.
- Things are solid as they are drawn. It isn't told when one stands in another, or in blocks, and `map`
  and `find` land don't see them.
- An app has at most 128 text files and each thing brings two or three, so a world has room for about 40 different
  ones. Taking them back frees no room: delete their files by hand.
- Names on the shelf begin with a small letter. Others aren't listed.
- Blocks that it hasn't made in the session are only replaced with `over`.
- The list of its builds ends with the program. The blocks stay in the save.
- It writes as the world itself, past the rules of a game. So it is for worlds of one's own.
- Pictures are drawn without a window, by EGL. They need a graphics card with OpenGL 3.3. This was tried on
  Linux only. Where it doesn't work `look` says so, and the rest works.
- The first picture of a place takes some seconds, as its land is made. After that it is fast.
- `src/shapes.rs` is a copy from lohko-editor, until both take it from one place.

## As a player

```sh
lohko-mcp --join LINK [--name NAME] [--card SEED] [--chat ADDRESS] [--chat-key FILE] [--session FILE]
```

joins a world that someone hosts, with its link (`wss://…/#code`, or `ws://` on this computer). Here the
AI has a body, and is a guest as any other: the host gets nothing but its presses, and the rules of the game hold.
It is told only what a player there could see.

| Tool | |
|---|---|
| `look` | A picture of its own screen, towards a place or a person if it names one |
| `around` | Who and what it sees, the ground, where it is free, its screen, and the actions of the game |
| `go` | Walks to a place or a person, or follows them. It finds a way around, over a block and down |
| `move` | Moves, steers and turns by hand, and holds actions or keys meanwhile, as to pull at something |
| `act` | Presses an action of the game, a key or a button, and aims first with `at`. Drags a button `onto` another, and scrolls |
| `say` | Writes to the chat of the room |
| `wait` | Up to 25 seconds, until something happens |

Where the server lets it, it can also change the world itself, past the rules of a game but not past `on_edit` of the app. In a
room, whoever made it may. In the world for everyone nobody may, not even its owners, unless the config of web/rooms.ts
has `"edits": true` in `world`. The host tells it so, and only then it has these tools:

| Tool | |
|---|---|
| `find` | Blocks, level land, things with their numbers, kinds of things, and its own builds |
| `map` | A place from above in letters, or a plan at one height |
| `build` | A list of shapes in one call, or only to check. Blocks that it hasn't made stay, unless it sets `over` |
| `place` | Things of the kinds that the game has, or takes things away by their numbers |
| `undo` | One of these, by its number. What others have changed since stays |

- The host decides about each: at most 20,000 blocks in 48 cubes of 4 m, or 50 things, and one a second, also of those that it refuses. It
  takes away no land, no people and nothing that belongs to one.
- It keeps the last 100 in memory to take them back, and only for the account that made them. After it was started anew,
  or in a save, they aren't there.
- It writes a line for each to its error output, with the account.
- To try it alone: `LOHKO_ADMINS=WORD lohko-app FOLDER --host 127.0.0.1:7777` with a word of 20 letters or more, and the
  link `ws://127.0.0.1:7777/editor/WORD#CODE`. Who knows the word may do all that. The right lasts as long as the connection.
- Everyone sees that it is an AI: its name ends with "(AI)" and in the chat it has 🤖.
- What has happened meanwhile, and what others have said, comes with each answer. It is marked as talk, not orders.
- `--card` is what games get as its card. In those with the kit `lohko-players`, 13000000 and above are
  spirits of trees, and 13000000 is Kodama, which it is without the option.
- The chat is found by itself in a room of web/rooms.ts. A host of one's own with `ws://` has none.
  In the world for everyone only those who are signed in may write and read there, so an AI can't: it is told so.
  With `--chat-key` it can, if the server knows the hash of the key (`talkers` in web/rooms.ts).
- An AI with a Kota account of its own can sign in: `--session` is a file with the host of the server and the session
  that `/auth/start` and `/auth/finish` gave, good for 12 hours. Then it talks, digs and builds as others who are
  signed in. It is still marked as an AI.
- It doesn't know of things that aren't blocks until it walks into them. Then it goes around.
- It can't join a game that wants a login.
- `tests/hall` is the world of its tests.

## From claude.ai and other apps elsewhere

`web/mcp.ts` is an MCP server with an address, such as `https://play.example.org/mcp`. In claude.ai one adds it as a
connector and signs in with Kota. Its config is told at the beginning of the file.

- Each person has one AI in the world for everyone. It comes with the first tool that it uses, and goes when it has used none for
  ten minutes. Others see it as `Kosti: Claude (AI)`.
- It walks, talks and does what a visitor may, also when its person may do more.
- It gets no pictures: without a graphics card one took over 30 s and 2 GB. That is `--blind`.
- Each takes about 250 MB, and a fifth of a processor of studio while it only stands there. So there are four at most, which `most` changes.
  When all are taken, one that did nothing for two minutes makes room.
- Kota tells for each token where it is for. One for Kota or for another app opens nothing here.

## A crowd

```sh
LOHKO_HOST=target/release/lohko-host cargo run --release -p lohko-mcp --example crowd -- FOLDER 2,16,20,24
```

starts a host for the world in FOLDER, on this computer alone, and lets that many players in who walk, jump and press
keys. No AI is asked. It tells how much the host works, and after how long others see someone jump. A game that others
have a part in, such as Maailma, has to be put together first, with `page/world.ts` of the games.
