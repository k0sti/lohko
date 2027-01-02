# Sightline

Rays find what is visible, and only that becomes polygons. Land is made where rays look, without an end.
It follows the idea of `viewtree`, Codex's experiment, and has its gorge too.

`just sightline` serves it and prints the address. A click takes the mouse, and Tab frees it and shows the
settings. *Show the rays* has those at holes in cyan and finds in orange. *Step outside* shows what there is
to draw. `?seed=7` is another land.

## How it works

1. **Land** is tiles of 64 × 64 columns in four levels of detail, in bricks of 8 × 8 × 8 cells. Each cell
   follows from its place alone, so workers make tiles in any order. The coarsest are made all around, and
   finer ones where a ray asked for them, the most wanted first. Until one comes, the next coarser is drawn.
2. **Rays** step over empty bricks, by how far it is empty around them. Most go through all pixels in the
   order of a dither: each pixel once in 64 rounds. A new find sends four more around it. When the camera
   moves, some look from where it will be in four frames.
3. **Holes** get rays of their own. The surface of anything solid is closed, so where it isn't known, the gap
   has known bricks at its edge. Each brick beside a live one that is not live itself is in a list, and rays
   go at a face of it that could be seen. What they meet on the way is found too.
4. **A hit makes its whole brick live**, with all sides that can face the eye. Faces become rectangles by
   masks of 64 bits. They may go on behind something solid, where nobody sees it, and over different
   materials, as the shader looks those up in the brick. One is four bytes.
5. **The oldest are looked at first.** Rays go straight at bricks that none has met for a while, and only
   what is hidden is dropped. Outside the picture, bricks stay while there is room.
6. **Digging** makes the bricks around the hole at once, without waiting for rays.
7. Nothing nearer than the picture's near plane is drawn, so rays go through that as well.

The first version joined whole rectangles four by four up a quadtree. That saved 0.1% of them, so it is gone.

## What is kept

- Tiles, 256 MB of them at most. Those that no ray met for longest go first.
- Changes, which are made again when their tile comes back.
- Live bricks, 8,000, also behind the eye.
- For each empty brick, how far it is empty around.
- Sunlight of each face, from rays sent once, and light of the sky.
- On the graphics card everything. Only parts that changed are sent.

## Numbers

`cargo run --release -p lohko-sightline --example compare PART RAYS`. A copy of `viewtree` from
2027-01-02, 21:55 is in `examples/first`. In the gorge, with the same cells, cameras and 4,096 rays a frame
at 1280 × 720, this is the mean share of pixels where the surface is missing:

| | viewtree as set | sightline without rays at holes | sightline |
|---|---|---|---|
| First frame | 9.19% | 0.93% | 0.93% |
| Frames 2–10 | 2.05% | 0.149% | 0.099% |
| Still, later | 0.008% | 0 | 0 |
| Flying through the cave | 0.134% | 0.0081% | 0.0064% |
| A full turn in 90 frames | 0.380% | 0.0154% | 0.0070% |
| Looking back after 300 frames | 1.04% | 0 | 0 |
| Just after digging | 0.20% | 0 | 0 |
| Sent while flying, a frame | 158 KB | 8 KB | 8 KB |
| Time of a frame's rays, flying | 2.0 ms | 3.1 ms | 3.2 ms |

Endless land, seen for 2 km, with 8,192 rays (`PART` is `endless`, then speed and the share of rays at holes):

| | 30 m/s, none at holes | 30 m/s | 100 m/s |
|---|---|---|---|
| Missing | 0.050% | 0.025% | 0.056% |
| Coarser than it should be | 0 | 0 | 0 |
| Tiles needed a second | 12 | 13 | 30 |

A tile takes 2 to 5 ms, so one worker makes 200 or more a second. Times were measured while other
programs used most of the processor, which makes them about twice as long as they would be.

Missing is counted for each pixel's middle, by the face's patch in `viewtree` and by the brick here. The
tests check that a live brick has the face that the ray met.

## Limits

- It draws more rectangles than `viewtree` while moving, as it keeps what is out of sight, and its rays take
  longer, as they also work out sunlight.
- Where detail changes, cells change at once, without a blend.
- Land is 128 high.
- A change to a coarse cell far away is made in the fine cell in its middle and those around it.
- Cells are whole cubes: surfaces inside cells, as in the engine's own octrees, are not drawn.
