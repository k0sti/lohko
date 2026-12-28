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

*Take this view* in a round begins a new one there, and the models that you made come along.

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

What you refuse is kept too, with that verdict, as it tells as much as what you pick. `maker` says for
each item who made it: before a model is trained on them, check there what its licence allows. FLUX.2
klein 4B is under Apache 2.0. For what Claude writes, Anthropic's terms count, and they don't allow
training models that compete with Claude.

## Limits

- What nobody sees in the picture, Claude makes up. How deep a thing is, is a guess.
- A thing over 7 m is made of larger voxels, since a part of a model can be 256 of them wide.
- A thing that is painted behind a bush can come to stand too far back, or too near. Mark open ground.
- Things farther than 600 m have no known place.
- Models that you like are taken into a game by hand: copy the `.koto`, and the materials that it names
  from `place/data/materials.toml` or its own `.toml`.

## How it is made

`server.py` answers the page and has a queue for each AI, `rounds.py` keeps the rounds and finds where a box
is in the world, `painter.py` paints and `writer.py` asks Claude. `place/` is the Lohko app that is shown in the
player of `web/`. `just test-studio` tests what needs neither card nor account.
