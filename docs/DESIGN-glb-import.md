# Design: an area from a diorama GLB

Status: being built. Written 2026-12-12 for the maintainer's review before any code; the decisions below were taken the same
day. Steps 1, 2 and 4 and the engine's tests (step 6) are built on the branch `feat/glb-import`: reading the GLB, the top
surface, colour groups, references, the area file with a grown band, `landscaper import glb`, and the route. The features
(step 3) and the dialog (step 5) are being built beside them. The spike behind it is on the branch
[`spike/glb-terrain`](https://github.com/plenarius/nwn-landscaper/tree/spike/glb-terrain) (`research/glb-terrain/`, Python and
one Node script; not for merge).

AI tools such as Meshy make a "diorama" of a landscape from a picture or a prompt: a square block of land with hills, cliffs,
roads, a river, trees and a few buildings, cut off at the sides like a model on a table. This design turns one of those GLB files
into a Landscaper area that a builder finishes by hand: the shape of the land, its paint, its roads, water and woods, and the model
itself as a picture to build by.

Words used here:

- **Diorama:** a GLB of one piece of land, usually one mesh of 1 to 2 million triangles with one baked colour picture on an
  automatic UV atlas. It has no parts with names, no real scale, and sides and a base that are not ground.
- **Top surface:** what a camera straight above sees of the model: the highest triangle at each point.
- **Colour group:** one of the 6 to 8 colours the model's ground falls into (bright grass, dull grass, bare earth, grey rock,
  road, water), found by clustering.

## The short version

- **Tried end to end on a real model:** Meshy's CC0 "Horseshoe Terrain" (2 M triangles), turned into an area file. The editor's
  own Draw tools drew its roads and streams, `landscaper check` walked it, it was exported, and the game client filmed it. The
  shape, the gorge, the cliff band, the roads and the river all came through.
- **Heights are accurate.** A depth buffer over the triangles keeps the top surface and ignores the sides and base: 6 s for
  2 M triangles. A sample area turned into a GLB and back came within 0.19 m on average of its 23 m of relief.
- **Paint by colour groups,** each given a library texture: 88% of points got the right kind of ground (grass, bare or rock) in
  the round trip, against 68% for plain nearest colour. Every model's colours differ, so the import dialog shows the groups and
  lets the builder pick each one's texture (decided).
- **Roads, streams and lakes are drawn with the editor's own commands** (decided), so they are real roads and lakes the builder
  can select, move, undo and redraw. None of the spike's road draws was refused.
- **Rivers on slopes are the weak part.** The Landscaper's water is level, so a river becomes a dry bed with stepped pools; half
  of the spike's steps held water.
- **Everything in one release** (decided): heights, paint, references, roads, lakes, rivers, tree patches and a list of
  buildings. About 15 working days.

![Picture 1: the source GLB rendered in Blender (top left), and the import with three ways of painting it: colour groups with
roads and a stepped river (top right), hand-written rules with a dry river bed (bottom left), nearest colour (bottom
right).](glb-import-1-looks.webp)

![Picture 2: the colour-group import exported and filmed in the game client: the river's pools beside the road, and the ring
fort's slopes.](glb-import-2-game.webp)

## How it works

### Reading the GLB

`src/import/glb.rs` reads the file with the `gltf` crate, applies the nodes' transforms, and decodes the base colour picture
(PNG or JPEG). It keeps no normal or roughness maps: the ground's look comes from the library.

### Height

- **Footprint:** the bounding box of the base (the lowest 2% of vertices), less a margin of 1% for the diorama's rim. The whole
  mesh's box is wrong: trees and roofs hanging past the sides shifted the grid and left 5% holes in the spike.
- **Top surface:** each triangle is drawn into a depth buffer at the area's sample spacing (0.625 m), keeping the highest, in
  parallel by rows (rayon). The colour at each sample comes from the same triangle's UVs. An overhang becomes its top, a tunnel
  disappears, and a hole takes the nearest height.
- **Scale:** the builder picks the tiles (default 16, 160 m across: decided). Height uses the same metres per model unit as the
  footprint, times an exaggeration (default 1, the model's own proportions: decided). The Horseshoe gives 40 m of relief at 16
  tiles and 80 m at 32.
- **Things on the ground:** trees and roofs are not ground. A grey-scale opening about 8 m across gives the bare ground. Samples
  over 1 m above it in tree or roof colours take that ground's height, blurred in. Meshy's ground has its own bumps under 1 m, so
  the thresholds stay above that.
- **Smoothing:** a light pass (off, light, medium) for the 1 m lumps that made 6% of the Horseshoe too steep to walk. The dialog
  shows `check`'s count of routes before and after.

### Paint

- **Colour groups:** k-means in Lab over the ground's samples, 8 groups by default (about 50 lines; no crate). Each group gets
  the library texture nearest in hue, with lightness weighed 0.35, and steep groups get rock only.
- **The builder's say:** the dialog shows each group as a swatch, the share of ground it covers and where it is on a small map,
  with its suggested texture in a picker. The command line takes the suggestions as they are.
- **Edges:** group boundaries go through the soft paint's own edges (`edge` per texture), as hand paint does.
- **The model's own picture** is not paint. The library's textures repeat every 4 m, Meshy's atlas is blurry at about 6 cm a
  pixel at 16 tiles, and its lighting is baked in. It becomes a reference instead.

### References

The model's top-down picture goes over the area as a map (`add_reference`, `look: false`), and two renders of the model from
low angles as looks to match. They come from the depth buffer and the colour picture, so the engine needs no renderer of its own.

### Roads

The road colour group, where it is even and gentle, gives a mask. Its skeleton gives the longest paths, simplified to lines with
their widths, and the editor draws each with `draw_road`. The spike drew 10 to 11 roads on the Horseshoe and none was refused.
What it lacked, and the build adds: joining pieces broken by shadows and junctions into one road with branches, and widths
scaled to the tiles (Meshy's roads are 1 to 3 m wide at 16 tiles).

### Lakes

Level pieces of the water group become an outline for `draw_lake`, which digs the bed and sets the water as hand drawing does.
The spike's round trip found its lake again.

### Rivers

The Landscaper's water is level, so a river running downhill is drawn as a stream bed (`draw_stream`, dry) with level pools in
steps down it, each no deeper than 0.8 m at its low end, lowest first. In the spike 5 of 10 steps held their water; the rest were
refused because the water would spill over a low bank. The build fits each step to its banks (shorter steps where the banks are
low, and the bank raised where it is lower than the bed's sides by a little), and where a step can't hold water it stays a dry
bed with `draw_waterfall` where the river drops. White water in the model's picture marks rapids and falls.

### Trees

Lumps of duller green standing over 1 m above the ground become patches, not fixed trees: the import hands each patch to
Scatter as a region, and the builder picks the plants for it in the dialog (a default from the area's tileset). The spike placed
fixed tree models, which came out tropical in an Irish valley, and its count drifted (380 found for 274 in the round trip), but
the patches sat in the right places.

### Buildings

Small blue-grey lumps over 1 m high are listed with their place, size and height, and the ground under them is flattened. The
import places nothing: choosing placeables is the builder's or the AI's job. The list shows in the dialog's result and as map
pins.

### The edge band

The band past the area's edge carried the diorama's cut side outward in long stripes (picture 2, the slopes behind). The import
asks the band for an eased start from the area's edge (`refill_band`), as a new area has.

## Where each part runs

- **Engine:** reading, height, paint groups, features. `landscaper import glb MODEL.glb NAME --tiles N [--exaggerate X]
  [--smooth light]` writes the area file with heights and paint (the suggested textures), and a features file of roads, lakes,
  river steps, tree patches and buildings. An engine route takes an uploaded GLB and answers with the groups and a preview, then
  with the area and features once the builder confirms.
- **Editor:** the import dialog (File > New area from a 3D model): the file, tiles, exaggeration, smoothing, a preview (top
  picture and heights), the colour groups with their texture pickers, and tick boxes for roads, water, trees and buildings. On OK
  it opens the area and draws the features with its own commands, so every one of them can be undone and edited. The same steps
  are an MCP tool (`import_model`), so an AI can do it in a shared session.
- **Command line alone:** the area file has the paint and the lakes as water bodies; roads and rivers are painted, not drawn,
  since drawing them needs the editor's commands. The handbook says so.

## Build order

Each step is one pull request in each repository it touches. Days are the spike's estimates of working days.

| # | Step | Repository | Days |
|---|---|---|---|
| 0 | Spike: the Horseshoe end to end, a round trip, pictures. **Done** (`spike/glb-terrain`) | engine | done |
| 1 | Read the GLB, top surface, height, footprint, scale, things off the ground, smoothing; `import glb` writes an area file | engine | 4 |
| 2 | Colour groups and suggested textures, paint, references | engine | 2 |
| 3 | Features: roads joined, lakes, river steps fitted to their banks, tree patches, buildings; the features file | engine | 3 |
| 4 | The engine route (upload, preview, confirm); the eased edge band | engine | 1 |
| 5 | The dialog, drawing the features with the editor's commands, tree patches to Scatter, building pins; `import_model` | web | 3 |
| 6 | Tests (a small synthetic GLB made from a sample area; the round-trip score as a check), handbook page, changelog | both | 2 |

About 15 working days in all. Steps 1, 3 and 5 can be built side by side once the engine's output (the features file and the
route's answers) is fixed in writing first. They ship together in one release (decided).

## Decisions

### 1. Scope of the first release

**Decided (2026-12-12): everything at once,** heights, paint, references, roads, lakes, rivers, tree patches and buildings in one
release.

Considered and not chosen: heights, paint and references first (about 6 days by the spike's estimate), then roads and lakes,
then rivers and trees.

### 2. How features come in

**Decided (2026-12-12): drawn by the editor's own commands,** so they are editable and undoable.

Considered and not chosen: the engine writes everything into the area file, which is simpler, but then a road is only painted
ground.

### 3. Paint

**Decided (2026-12-12): colour groups with a texture picker each** in the dialog; the command line takes the suggestions.

Considered and not chosen: fully automatic paint, repainted by hand afterwards.

### 4. Default size

**Decided (2026-12-12): 16 tiles at the model's own proportions,** the builder free to change both.

Considered and not chosen: 24 tiles (softer detail), or heights 1.5 times as tall.

### 5. Trees

**Recommended: patches handed to Scatter, the builder picking the plants.** Fixed tree models were the wrong kind and the
wrong count.

### 6. The test model

**Recommended: a small synthetic GLB made from a sample area** (`area_to_glb.py` in Rust) in `tests/data`, and no third-party
model in the repository. The Horseshoe is CC0 but 66 MB.

## What this design could not check

- One Meshy model only. Other generators (and Meshy's other styles) may bake their colours or scale differently.
- The game client's pictures were software renders, so colours and light are not final.
- The references were accepted by the engine but not looked at in the editor's Underlay panel.
- The river refusals were read from the editor's message, not traced in its code.

The Horseshoe model is "Horseshoe Terrain" by ttribute01 on Meshy, CC0.
