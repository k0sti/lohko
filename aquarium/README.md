# Aquarium

A cube of water, 32 cells each way, with rock, sand and small life in it. The life competes for
light, food and room. Nothing says what a reef or a bloom is: they come of cells that take from
each other.

There are two ways to such a tank, and the second is taught by the first.

* **The procedure** makes land from a seed and then runs rules, step after step.
* **The world function** makes the tank from the top down: one cell, its eight parts, theirs,
  until the parts are the cells. It is small and learned. It is taught with tanks of the
  procedure, simple ones first, and gets harder ones when it has learned enough.

```sh
just aquarium run --seed 8 --steps 1600 --every 400 --out output/aquarium   # by the rules
just aquarium make --seed 8 --steps 400 --out output/aquarium               # by the function
just web-aquarium                                                           # in the browser
just aquarium-teach                                                         # teach it anew
cargo test --profile quick -p lohko-aquarium
```

The crate needs nothing but the standard library, also on the web.

## What was there, and what it could not do

This is a fresh start beside the land of `terrain/` and the rules of `app/`. Both were read first.

**Worlds.** Lohko has three things that make worlds, and they do not meet.

| Where | What it is | What it lacks for this |
| --- | --- | --- |
| `terrain/src/landscape.rs` | `Terrain`: 1,800 lines of formulas, height and climate from a place and a seed. Any cell at any size on its own. | Written by hand, not learned. No level hears the one above. |
| `terrain/src/nature.rs` | `Nature`: `sheet(parent, square)`, land under a square given the land under the larger one. Made for "something that learned to grow land". | `Terrain` is the only one, and `hears_parent` is false. The seam is unused. |
| `terrain/src/drawn.rs` | The one learned function: 2,313 numbers, five levels from 512 m to 32 m, a cell remembers 8 numbers for its parts and hears 5 of chance. | Heights only, so no caves and nothing alive. The teaching is not in the repository, so it cannot be taught more or measured. One lesson plan, no stages. |
| `terrain/src/grow.rs` | An automaton on an octree for plants: parent to child, children to parent, no neighbours. | Its rules (`branching`, `living`, `table`) are written by hand, and it makes one form, not a world. |

**Rules.** `rules/*.toml` of an app (`app/src/blocks.rs`, `app/src/cells.rs`) say when a block
becomes another by what is on its six sides, with `chance` and `every`. A round looks at the
world as it was and changes all at once, 20,000 cells a step, only near what changed.

That is enough for grass that spreads and lamps that light. For systems that compete it lacks
three things. A cell has a kind and a few states but no amounts, so there is no food to run out
of. Nothing is kept: sand falls by two rules that must agree, and a third could lose it. And
nothing acts further than a cell, so there is no light and shade.

Rules and land also know nothing of each other. The land is made without rules, and what rules
do to it is not something that the land can be asked for.

**What is kept from them.** A cell hears the level above and chance, never its own level, as in
`grow` and `drawn`. One set of numbers serves all levels. Only sums, products and quotients, so
every computer makes the same. A seed and a cause give one world.

**What is new.** Three dimensions. Amounts that are kept exactly. A function that is taught with
what rules make, in the repository, in stages, with a measure of when a stage is learned.

## The tank and its rules

`src/tank.rs`, `src/rules.rs`, `src/life.rs`. A cell is water, rock, sand or one living cell. Water
holds food and waste as whole numbers, a living cell has a mass and a gene.

A step runs six rules. Each sees a cell and the six beside it, or a column for light.

1. **Light** falls from the top. Water dims it a little, life by how green it is, and under
   rock and sand it is dark.
2. **Food** spreads between cells of water that touch.
3. **Waste** sinks and rots into food.
4. **Sand** falls, and slides off what is steep.
5. **Roots**: a cell that stays in its place is held by rock, sand or a held cell beside it, up
   to 12 cells away. What nothing holds sinks.
6. **Life**: each living cell pays its upkeep, eats, dies, moves or buds.

A gene is eight numbers from 0 to 15.

| Part | What it does | What it costs |
| --- | --- | --- |
| `green` | Builds mass from light and the food in the water beside it. | Upkeep, and it shades what is below. |
| `mouth` | Bites living cells beside it that have less of a mouth. | Twice the upkeep, and less of the light. |
| `gut` | Takes waste from the water beside it. | Half the upkeep. |
| `hold` | From 8 on the cell stays, if something holds it. Below it swims, and sinks when it does not. | Swimming costs. |
| `reach` | Up or down, for buds and for swimming. | |
| `size` | How much mass before it buds. | |
| `armour` | Takes half of itself off a bite. | Upkeep. |
| `hue` | Nothing. It only shows who descends from whom. | |

A bud has its parent's gene, or one number one more or less. No species is written anywhere.
`Gene::way` only names what a cell mostly does, for counting: mats, drifters, grazers, rotters.

**Matter is kept.** Mass, food and waste are whole numbers, and every rule moves them and makes
none. `Tank::matter` is the same at every step, and a test holds the rules to it. So a tank can
only be as full of life as it has food, and what one cell holds another lacks.

The competition is for three things. Light: whoever is higher takes it first. Food: a mat on the
floor is near the waste that rots there, a drifter near the light is not. Room: a bud needs a cell
of water.

What comes of it differs from tank to tank, with the same rules: see the results below.

## The land of the procedure

`src/land.rs`. Every level of the tank has chance of its own, a number for each of its cells,
that goes evenly from one cell to the next. Rock is where the sum of them is more than the height
takes off. The chance of the two coarsest levels makes hills, that of the three finer ones
arches, caves and stones. Sand lies in a layer on the rock and slides until it is still. Then
one cell of water in 48 gets a living cell with any gene at all, and the rules run for 400 steps.

A `Cause` of eight numbers says why a tank is as it is: `floor`, `rough`, `detail`, `sand`, `sun`,
`rich`, `green`, `beasts`. A seed draws them, and anyone may set them.

## The world function

`src/function.rs`. One function makes every cell of every level. A cell hears

* what the cells of the level above remember, 12 numbers, mixed evenly between the eight nearest,
* the same one cell higher, so that it knows what is over it and takes its light,
* which part of its parent it is, how high in the tank, and its level,
* the chance of its own level and of every level above, each as loud as the cause makes it,
* the cause.

It says 12 numbers that its parts will hear, and 15 about itself: the shares of rock, sand and
life in it, seven parts of the genes of that life, how much of it stays in its place, its mass,
food, waste and light. These are means over all cells inside it. So every level is a whole
picture of the tank, only coarser. Food is said as a share of what the water had at first, and
light of what is over the water, so the function need not multiply by how rich or bright a tank
is.

That is 48 numbers in, two layers of 48, and 27 out. With 45 for how loud the cause makes the
chance of each level it is 6,072 numbers for all levels together, 24 kB in
`src/function/world.bin`.

![Five levels of one tank as the function makes them, the tank that comes of the last, and the same seed by the procedure](pictures/made-14.png)

Seed 14, from the left: the function at levels 1 to 5, where life is a haze as thick as its
share. Then the tank that `World::tank` makes of level 5, and last what the procedure made of
the same seed in 400 steps.

* `World::levels` makes whole levels, and `World::tank` a tank that the rules can run on with.
  Rock and sand are where they are likelier than not, and life is sown by its share.
* `Lone` makes single cells. A cell of the finest level needs only those that it hears at each
  level, a few hundred of 37,448. A test holds it to the same bits as the whole.

## Teaching, simple worlds first

`src/teach.rs`. A lesson is one tank of the procedure. The function makes it from the top down,
each level is held against what the tank really is at that size of cell, and the blame goes back
up: to the numbers, and through what cells remembered to the levels above. A test compares the
blame with the real slope.

| Stage | What a tank has | Taught down to |
| --- | --- | --- |
| `floor` | A smooth floor of rock under still water, light and food. | 8 cells a side |
| `rock` | Rough rock, with arches and caves. | 16 |
| `sand` | Sand that has slid to where it can lie. | 32 |
| `green` | Life that lives on light, and shades. | 32 |
| `beasts` | Life that also eats life and the dead. | 32 |

A stage ends when the function has **learned enough**. Its skill is measured on 32 tanks that it
never learned from: 0 is one who knows only what tanks hold at each height in the mean, 1 is
one who is never off. The stage ends when the skill reaches its goal. If it stops getting better
first, the steps get smaller once, and then the stage ends anyway and says so. From the second
stage on, a quarter of every step is tanks of the earlier stages, so that nothing is forgotten.

## What came of it

### The rules

The same rules, six seeds, 1,600 steps each (`just aquarium run --seed N --steps 1600`):

| Seed | Living cells | Mats | Drifters | Grazers | Kinds of genes |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 8 | 1,466 | 1,238 | 228 | 0 | 204 |
| 11 | 1,084 | 0 | 844 | 240 | 142 |
| 12 | 531 | 263 | 268 | 0 | 100 |
| 13 | 1,937 | 0 | 1,937 | 0 | 138 |
| 14 | 1,498 | 454 | 1,044 | 0 | 192 |
| 15 | 1,848 | 1,274 | 574 | 0 | 211 |

In seed 8 mats slowly take over from the drifters. In seed 13 the mats die out under them. In
seed 11 grazers come up among the drifters. Rotters appear and go, and never become many. Matter
was the same wherever a run printed it, and a test checks every step of three tanks.

![Seed 8 at steps 0, 400, 800, 1,200 and 1,600](pictures/grown-8.png)

Seed 8 at steps 0, 400, 800, 1,200 and 1,600. Seed 11, with its grazers, is in
[pictures/grown-11.png](pictures/grown-11.png).

### The teaching

One run of `just aquarium-teach` on 32 processors, 128 tanks to learn from at each stage. The
whole log is in [teaching.txt](teaching.txt).

| Stage | Goal | Steps | Seconds | Skill at its end | Why it ended |
| --- | ---: | ---: | ---: | ---: | --- |
| `floor` | 0.92 | 525 | 3 | 0.921 | Goal |
| `rock` | 0.90 | 100 | 2 | 0.905 | Goal |
| `sand` | 0.88 | 1,400 | 234 | 0.874 | No better |
| `green` | 0.75 | 900 | 150 | 0.404 | No better |
| `beasts` | 0.75 | 675 | 112 | 0.403 | No better |

The first two stages met their goals. `rock` needed only 100 steps after `floor`: what it had
learned of coarse land carried over. `sand` stopped a little short of its goal. The two stages
with life stopped far short, and the goals of 0.75 were set too high: see below for why.

Nothing was forgotten. At the end, on all five levels, the skill at `floor` was 0.912 and at
`rock` 0.896, though three of four tanks in the last 2,975 steps were of later stages.

Skill at the end by level, on the 32 tanks of the last stage that it never learned from
(`just aquarium ask`). Level 1 has cells of 16, level 5 the cells of the tank.

| Level | Rock | Sand | Life | Green | Mass | Food | Waste | Light |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 0.97 | 0.52 | 0.52 | 0.44 | 0.52 | 0.72 | 0.03 | 0.56 |
| 2 | 0.95 | 0.67 | 0.32 | 0.26 | 0.38 | 0.70 | 0.01 | 0.64 |
| 3 | 0.95 | 0.81 | 0.20 | 0.16 | 0.23 | 0.68 | 0.11 | 0.60 |
| 4 | 0.94 | 0.80 | 0.09 | 0.07 | 0.09 | 0.65 | 0.07 | 0.49 |
| 5 | 0.91 | 0.72 | 0.02 | 0.02 | 0.02 | 0.49 | 0.02 | 0.26 |

* **Land is learned.** Rock is 0.91 to 0.97 at every level. Of the cells of three tanks that it
  never saw, a test asks that 90% are the same rock, sand or water as by the procedure.
* **Life is learned in the large and not in the small.** In cells of 16 the function gets half
  of what there is to know about how much life a tank has where. In single cells it gets 2%.
  That is as it must be: which cell a drifter is in after 400 steps is chance that the function
  never hears. The skill of a whole stage counts every level and every part of a gene alike, so
  it stays near 0.4.
* **Waste is not learned.** It is rare and lies where something just died.
* Against one who knows each tank's own layers, which nobody can before the tank is made, the
  function is 0.55 at `sand` and 0.05 at `beasts`. So within a layer it knows where land is, and
  not where life is.

### Made tanks

What the function makes at once, beside what the procedure grows in 400 steps
(`just aquarium make --seed N`):

| Seed | Made: living, mats, drifters | Grown: living, mats, drifters | Matter made | Matter grown |
| ---: | --- | --- | ---: | ---: |
| 8 | 558, 82, 476 | 392, 166, 224 | 47,123 | 45,581 |
| 14 | 1,275, 202, 1,073 | 1,180, 87, 1,093 | 55,425 | 56,384 |
| 15 | 930, 112, 818 | 996, 144, 850 | 76,590 | 81,267 |
| 21 | 1,334, 218, 1,116 | 970, 239, 651 | 67,683 | 70,499 |
| 22 | 721, 113, 608 | 172, 106, 65 | 40,325 | 39,905 |
| 23 | 806, 78, 728 | 999, 63, 935 | 75,795 | 82,526 |

The amounts are of the right size, and the matter within 9%. The made tanks differ less from each
other than the grown ones do: the function says the usual tank for a cause, and seed 22, where
life nearly died out, it cannot know. No made tank has a grazer or a rotter, since a mean of few
mouths is no mouth. When the rules go on with a made tank, it stays alive and keeps its matter,
which a test holds it to.

A cell alone takes 49 cells to make, of the 37,448 of all levels.

The rules and the function give the same numbers as WebAssembly and on this machine: the same
living cells, kinds, mass and matter for seed 8, grown for 200 steps and made.

## What is not there yet

* **Life is said as a share and a mean.** The function knows how much life a cell likely has,
  not which single cell lives, and one mean gene for it. So made tanks have no rare kinds, and
  are more alike than grown ones. Saying a few kinds with a share each would mend the first.
  For the second the function would need to hear chance that stands for how a tank's history
  went.
* **The goals of the stages with life were guesses.** They should be set by level: much is
  learnable of life in large cells and little in small ones, and one number for both hides it.
* **Tanks are taught at one age.** All lessons are 400 steps old. A made tank is a tank of that
  age, and the function knows nothing of younger or older ones.
* **The levels are made whole.** `Lone` shows that a cell needs few others, but nothing yet
  stops at cells that are all rock or all water, as `grow` does.
* **One size.** The tank is 32 cells wide. Levels share their numbers, so a sixth level costs
  lessons, not a new function.
* **Not in the engine yet.** The tank is its own grid. The ways in are a node with `cells` that
  shows a tank, rules with amounts beside the `rules/*.toml` of today, and `Nature` for a land
  that hears its parent.
