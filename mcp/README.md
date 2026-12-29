# Lohko MCP

Lets an AI look at a world, build in it and take that back, over the [Model Context
Protocol](https://modelcontextprotocol.io). It has no body there. It reads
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
its materials. So the player and the editor have it too, and it stays there when the build is taken back.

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
- An app has at most 128 text files and each thing brings three, so a world has room for about 40 different
  ones. Taking them back frees no room: delete their files by hand.
- Names on the shelf begin with a small letter. Others aren't listed.
- Blocks that it hasn't made in the session are only replaced with `over`.
- The list of its builds ends with the program. The blocks stay in the save.
- It writes as the world itself, past the rules of a game. So it is for worlds of one's own.
- Pictures are drawn without a window, by EGL. They need a graphics card with OpenGL 3.3. This was tried on
  Linux only. Where it doesn't work `look` says so, and the rest works.
- The first picture of a place takes some seconds, as its land is made. After that it is fast.
- `src/shapes.rs` is a copy from lohko-editor, until both take it from one place.
