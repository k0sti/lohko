# Lohko studio

A page on your own computer where you paint ideas over views of Lohko, pick the good ones and have
models made of them.

    just studio

Then open http://127.0.0.1:8090/. `PORT` changes the port, and `LOHKO_ROUNDS` the folder of the rounds.

1. **Find a view.** Fly over a land and take the picture. The studio also keeps where the camera is and
   how far away everything in the picture is.
2. **Say what should be there.** FLUX.2 klein 4B paints it over the view, in several pictures. With
   *Mark where* you show where it comes and how large it is. Pick or refuse them, paint on with one (*Paint on
   this*), or let the next ones take something from others too (*Use too*).
3. **Make a model of it.** Drag a box around one thing in a painted picture, with its lower edge where
   the thing stands. Claude writes a Koto model, the engine checks it, and it appears in the same
   view, in the same place and as large as it was painted.
4. **Steer it.** Say what to change, or ask for *More like the picture*: then Claude gets the painting
   and the model side by side.

5. **Put it into a game.** Say that it is *Good*, choose a game of `../lohko-games` (`LOHKO_GAMES` is another
   folder) and *Put into this game*. The model and the materials that it needs are added, and in a game
   with the library of `lohko-decor` it can be placed from there, in the group Studio. A new version takes the place of the
   old one, unless someone has changed that. If the game doesn't open
   with it, all is taken out again. Nothing is committed: look at it, and do that yourself.

*Pictures of it alone* paints the thing by itself, whole and with a clear background, for tools that make
polygon models of a picture. *Take this view* in a round begins a new one there, and the models that you made come along.

## What it needs

- An NVIDIA card with 16 GB, 32 GB of memory, and 16 GB of disk for the painter, which is loaded
  from Hugging Face the first time. Painting then happens on your computer alone. It takes about 13 seconds a picture on an RTX 4080,
  and half a minute or more to begin with.
- The `claude` command, signed in. It writes the models with your account. **The painted picture,
  the picture of the model, your words and the model go to Anthropic.** Claude has no tools there: it
  only answers.

## What is kept

Each round is a folder in `studio/rounds/`, which git leaves out:

| File | What it is |
|---|---|
| `round.json` | All of it: the land, hour, camera and depths, your words, what each picture was painted from, seeds, verdicts, boxes, sizes, the faults that the engine found, and which engine and which AI made what, by which licence |
| `view.png`, `painted-*.png`, `mask-*.png` | What was seen and painted |
| `models/*.koto`, `models/*.toml` | Every version of every model, and materials of its own |
| `seen-*.png`, `thing-*.png` | The model in the view, and what it was made from |
| `alone-*.png`, `alone-*-cut.png` | The thing by itself, as painted and with a clear background |

What you refuse is kept too, with that verdict, as it tells as much as what you pick. `maker` says for
each item who made it: before a model is trained on them, check there what its licence allows. FLUX.2
klein 4B is under Apache 2.0. For what Claude writes, Anthropic's terms count, and they don't allow
training models that compete with Claude.

## Examples to learn from

    just studio-export FOLDER

writes every painted picture, every picture of a thing alone and every version of every model as a folder of
its own, also those that were refused. `about.toml` in it tells what it is:

- `group`: all that came from one round, and from rounds that began in its world. Teach with a whole group or
  keep all of it away.
- `words` and `picked`, each with its own `maker`, and the `maker` of the picture or model with its licence.
- `cells.csv.gz` of a model has a row for each full cell: x, y, z and the number of its material. `[cells]` says
  how many metres a cell is, where 0, 0, 0 is, that y is up and the front is +z, and how many empty cells are
  shut in. `[[materials]]` has their colours, and whether they are solid, see-through or leaves. Leaves are known
  by their names only.
- `taught` is always `undecided`: whoever teaches decides.

Each model also has `drawn.png`, a drawing of its cells with a clear background, from its front corner.

Who wrote words and who picked is `person`. An agent that uses the page starts it with `LOHKO_WHO=agent`,
so that its picks don't count as those of a person. In older rounds it is `not known`.

    just studio-things studio/first-ten.toml FOLDER

makes such examples of single things from a list: from models of any app, or painted from words.

## Pictures and models without the page

    just studio-picture OUT.png "A small wooden boat" [--old photo.jpg] [--seed 3] [--tries 3]
    just studio-model OUT.png 0.8 FOLDER

The first paints one thing with a clear background, from words or also after another picture. With `--tries` there
come more of them, `OUT-2.png` and so on. The second makes a
model of cells from such a picture, so many metres high. In Python they are `picture` and `models` of `make.py`,
and `models` takes many at once, since loading takes longer than a shape. A fault ends the program with a code
other than 0, and is told in one sentence.

A model is a folder as below, with `drawn.png` and `behind.png` to judge it by, and with three files for an app:
`model.koto` goes to `models/NAME.koto`, `materials.toml` to `data/materials/NAME.toml`, and `node.json` has what its node
needs, as large things have larger cells.

- Colours are those of the picture, also on the sides it doesn't show. The background throws coloured light on a thing,
  which `without_light` in `painter.py` takes away again.
- Pictures should be smooth and simple, like a wooden toy: that is the style `simple`. Bricks in a picture become
  part of the shape, and ropes and thin sails fall apart in cells. A photo of a whole room does not work.
- Shapes are made by [Pixal3D](https://github.com/TencentARC/Pixal3D), which is not part of the studio. `LOHKO_PIXAL3D` is
  its folder, with `env.sh`, `venv`, `Pixal3D`, `NAF`, `models` and `naf_release.pth`. `shape/` has our programs that run
  there: `generate.py` makes a shape on the card, with up to 13 GB, and `cells.py` makes cells of it. Another maker of shapes can take
  its place behind `models`.
- A picture takes 10 seconds and a shape 20 to 160, and loading one to five minutes for each of the two.
- Only one program uses the card at a time, by a lock. The painter has it until it has been idle for 10 minutes.

`world-set.toml` is a list of things for the world that were made this way.

## Things from elsewhere

    just studio-take EXAMPLE GAME

puts any folder with such an `about.toml` and `cells.csv.gz` into a game, as the button does with models of the
studio, whoever made it. The cells become boxes in a Koto file (`shapes.py`), exactly the same ones. It reads
`thing`, `words.text`, `maker.model`, of `[cells]` `file`, `metres` and `front`, and of each of `[[materials]]`
`number`, `name`, `srgb`, and if they are there `clear`, `glows`, `pattern` and `spread`.

- The engine takes 250 cells along a side, 2^23 in the box around it, and 64 KiB in a file: about 7,000 boxes. A
  round thing 80 cells across in 8 materials has 6,000 boxes and 53,000 triangles, as many as the heaviest model
  of porukka. One of 64 cells has 32,000 triangles.
- Colours that change from cell to cell make many boxes: give a surface one material, and let `spread` and
  `pattern` make it lively. Eight to twelve materials are enough for most things.
- It is one stiff piece. What should move has to be made in Koto.

## Limits

- What nobody sees in the picture, Claude makes up. How deep a thing is, is a guess.
- A thing over 7 m is made of larger voxels, since a part of a model can be 256 of them wide.
- A thing that is painted behind a bush can come to stand too far back, or too near. Mark open ground.
- Things farther than 600 m have no known place.
- The library of a game knows no scale, so a thing over 7 m is smaller there than it was painted.
- Pictures of a thing alone can still have a little of its shadow, and what was hidden is made up.

## How it is made

`server.py` answers the page and has a queue for each AI, `rounds.py` keeps the rounds and finds where a box
is in the world, `painter.py` paints, `writer.py` asks Claude, `games.py` puts models into games and `export.py` writes the examples, `shapes.py` makes models of cells and `make.py` is all of it without the page. `place/` is the Lohko app that is shown in the
player of `web/`. `just test-studio` tests what needs neither card nor account.
