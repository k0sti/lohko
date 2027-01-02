# Sightline

Rays find what is visible, and only that becomes polygons. It follows the idea of `viewtree`, Codex's
experiment, in the same gorge, and changes what limited it.

`just sightline` serves it at `/sightline/index.html`. *Step outside* shows what there is to draw.

## How it works

1. **The world** is bricks of 8 × 8 × 8 cells at every level of detail. A coarse cell is solid if anything
   in it is. Rays step over empty ones whole, and stop at the first brick whose cells are small enough
   on the screen.
2. **Rays** go through all pixels in the order of a dither: each pixel once in 64 rounds. A new find sends
   four more around it. When the camera moves, some look from where it will be in four frames.
3. **A hit makes its whole brick live**, with all sides that can face the eye. Faces become rectangles by
   masks of 64 bits. A rectangle may go on behind something solid, where nobody sees it, and over
   different materials, as the shader looks those up in the brick.
4. **Whole tiles join** four by four up a quadtree in their plane, and split again when a part goes.
5. **The oldest are looked at first.** A queue gives bricks that no ray has met for a while. Rays go
   straight at them, and only what is hidden is dropped. Outside the picture, bricks stay while there is room.
6. **Digging** makes the bricks around the hole at once, without waiting for rays.
7. **Shadows** are one height for each line towards the sun, so a change costs one line.

## Against the first version

`cargo run --release -p lohko-sightline --example compare PART RAYS`. A copy of `viewtree` from
2027-01-02, 21:55 is in `examples/first`. Same cells, cameras and number of rays: 4,096 a frame at 1280 × 720.
Numbers are the mean share of pixels where the surface is missing, and both take about 2 ms a frame, or 3 to 4 for the first.

| | viewtree as set | viewtree, 8³ patches, no focus | sightline |
|---|---|---|---|
| First frame | 9.19% | 3.22% | 0.93% |
| Frames 2–10 | 2.05% | 0.76% | 0.15% |
| Still, later | 0.008% | 0.002% | 0 |
| Flying through the cave | 0.134% | 0.034% | 0.008% |
| A full turn in 90 frames | 0.380% | 0.075% | 0.015% |
| Looking back after 300 frames | 1.04% | 0.26% | 0 |
| Just after digging | 0.20% | 0.34% | 0 |
| Sent to the GPU while flying, a frame | 158 KB | 204 KB | 6 KB |

Missing is counted for each pixel's middle, by the face's patch in `viewtree` and by the brick here. The
tests check that a live brick has the face that the ray met.

## Limits

- It draws more rectangles while moving, about 22,000 against 17,000, as it keeps what is out of sight.
- A ray costs about the same as before in a land this small. The coarse levels save little until the
  land is about 1,000 wide.
- Where detail changes, cells change at once, without a blend.
- All cells of the world are in memory. Only what goes to the GPU is limited to what was seen.
- Cells are whole cubes: surfaces inside cells, as in the engine's own octrees, are not drawn.
