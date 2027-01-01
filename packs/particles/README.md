# The particle pack

Eleven particle kinds for the Ambience tool ([DESIGN-ambience.md, "The particle pack"](../../docs/DESIGN-ambience.md#the-particle-pack)):
mist, spray, fireflies, motes, leaves, snow, sand, embers, light shafts and ground fog; and a flock of birds, the murmuration
(below). This is the first cut: written as ASCII
models, tuned against stills from the game client, and left for an artist to tune by eye in NeverBlender.

Each kind is used two ways:

- **Baked into the tiles** (the default, step 5 of the design): the export copies the kind's emitter nodes from its model into the
  tile under each placement, and writes the day and night values below into the tile's `day` and `night` animations.
- **As a placeable,** for a kind a script must switch off: the same model, with a sample `placeables.2da` row for a team to merge
  into its own table.

## Files

- `models/<model>.mdl`: one ASCII model a kind, written for this pack. The model's root is the placement's point; emitters sit
  above it. Its static values are the kind's look as a placeable: the night look for fireflies, the day look for the others.
- `pack.json`: the kinds, their day and night values, their live particle counts and budgets, and the textures.
- `placeables.2da`: the sample rows, one a kind.
- `textures/`: the pack's own textures, **placeholders** (below), and `placeholders.py`, which writes them.

`tests/particle_pack.rs` keeps these in step: every model compiles, carries the look `pack.json` names, stays within its budget
by day and by night, and switches off as a placeable.

## The kinds

*Live* is the number of particles one placement keeps alive: each emitter's birth rate times its particles' life, added up. Every
kind stays within the design's budget and under 60 a placement.

| Kind | Model | Shows | Live by day | Live at night | Budget | Derived from | Texture |
|---|---|---|---|---|---|---|---|
| `mist` | `lsp_mist` | always, thicker at night | 18 | 18 | 18 | `tnp_gmist`, `dag_fog_med` | `fxpa_mist` |
| `waterfall` | `lsp_fallspray` | always | 33 | 33 | 34 | the waterfall tiles' splash, `plc_shrine`'s mist | `fxpa_splash`, `fxpa_mist` |
| `rapids` | `lsp_rapids` | always | 6 | 6 | 6 | `plc_j02`'s small fountain | `fxpa_splash` |
| `fireflies` | `lsp_fireflies` | night only | 0 | 18 | 18 | `c_fairy`'s fairy dust | `lspt_firefly` |
| `motes` | `lsp_motes` | day only | 30 | 0 | 30 | `c_drgfaerie`'s fairy dust, slowed | `lspt_motes` |
| `leaves` | `lsp_leaves` | always | 9 | 9 | 9 a tree | `fx_leaf`, falling as `fx_snow` does | `fxpa_leaf` |
| `snow` | `lsp_snowgust` | always | 56 | 56 | 60 | `fx_snow`, blown sideways | `fxpa_dot01` |
| `sand` | `lsp_sandblow` | always | 18 | 18 | 18 | `fx_step_dust`'s tinted smoke | `lspt_sandstrk` |
| `embers` | `lsp_embers` | always | 15 | 15 | 15 | `c_fire`'s sparks | `fxpa_flare` |
| `shafts` | `lsp_lightshaft` | day only | 24 | 0 | 30 | `tnp_gsol1`, as two crossed quads | `lspt_shaft`, `lspt_motes` |
| `groundfog` | `lsp_groundfog` | always, thicker at night | 10 | 10 | 10 | `silm_fog_50_lo`, flat and fewer | `silm_fog_cloud` |

The models are written from scratch: no stock model is copied. *Derived from* names the stock model whose emitter settings
(update, render, blend, texture, sizes, speeds) each kind started from. The stock textures are the game's own, used by name.

- **Direction:** snow and sand blow along the model's +x, and the light shafts lean towards it. A placement's bearing turns them
  downwind, or away from the sun.
- **Mist and spray** float at the placement's height: place them on the water's surface.
- **Leaves** start 6 m up, or where a placement's `lift` puts them: the editor lifts each into its tree's crown, 1.5 m over
  its lowest leaves. They sink at steady speeds of their own, as `fx_snow` falls: pulled down by `mass`, they fell together, one
  band a second. **Embers** start 0.6 m up, over
  a fire's flames. **Ground fog** lies flat 1 m up: lower, rolling ground hid most of each 10 m sprite.
- **Sand** is small (half a metre to a metre), starts 0.6 m up and is drawn with motion blur, stretched along its travel, so
  it streams downwind in streaks. Drawn as a camera-facing puff a metre or two across, half of it sunk in the ground, each
  particle read as a pale oval on the sand.
- **Birth rates are whole numbers:** in the client, an emitter at 0.5 a second drew nothing. A kind gets a small count from a short
  life instead.

## Mist sheets

**Water mist and ground fog are baked as mist sheets, not particles.** From the player's camera their flat sprites read as bright
slabs that cut through rocks, and they glowed at night. A kind with `sheets` in `pack.json` gets, over every tile its placements
reach, a few faint meshes stacked from the ground (or the water) up to chest height, drawn by the shader `ls_mist_fs`: drifting
wisps, thicker at a slant and from high above, soft where they meet the ground, rocks or bodies, and clear at the camera.
The sheets add their light rather than blend: the client has each see-through tile mesh hide what lies behind it, so blended
sheets on neighbouring tiles cut into each other in stepped shapes. Each sheet adds only the difference between its colour and
the scene under it, which looks like blending, and an invisible mesh per tile (`ls_mistgate`) makes the client copy the
scene before the sheets draw. Its model stays the placeable version. The engine's `src/mist.rs` has the details.

```json
"sheets": {
  "reach": 16,
  "layers": [0.15, 0.35, 0.6, 0.9, 1.2, 1.55, 1.9],
  "day":   { "color": [0.84, 0.86, 0.88], "density": 0.06 },
  "night": { "color": [0.25, 0.28, 0.36], "density": 0.08 }
}
```

- `reach`: metres of mist around each placement (times its scale), thinning over its outer part; ground climbing 0.5 to 2 m above a
  placement's own or dropping 3 to 6 m below it thins it too, so fog stays in its hollow, and none hangs in the air past a
  cliff's edge.
- `layers`: the sheets' heights over the ground or the water, lowest first (at most 8, up to 6 m). Upper sheets are thinner.
- `color` and `density` by day and at night: the mist's colour, and how much one sheet hides seen from straight above at its
  thickest wisp (0 to 1). They are keyed in the tile's `day` and `night` animations, as the particles' looks are. Keep the night
  colour dark: it is drawn as it is, not lit.

## Flocks

**Birds are baked as keyed meshes, not particles.** Four kinds: `murmuration`, `skein` (geese in a V), `crows` and `hawk`. A
kind with `flock` in `pack.json` has no model:
the export flies the flock once (`src/flock.rs`) and hangs each bird, a small dark two-sided wing shape, under the `<tile>a`
dummy of the placement's tile, with its position and turn keyed over the tile's `animloop01`. The tile's `default` animation
keeps the birds at scale 0, so a player who switches tile animations off sees none.

```json
"flock": { "birds": 240, "seconds": 40, "span": 0.6, "radius": 12, "height": 22, "floor": 14, "ceiling": 30, "texture": "lspt_bird" }
```

- `style`: `murmuration` (the default, below), `vee` or `loose` (crossing) or `soaring`.
- `birds` (1 to 400) and `span`: how many, and each bird's wingspan in metres.
- `seconds` (12 to 120): the loop. The flight is flown longer and its last 6 s blend into its first, so it loops without a jump.
- `radius` and `height`: the flock wheels around a slow figure of that radius, that high over the ground under it; `floor` and
  `ceiling` keep every bird between those heights above the ground. A placement's scale scales the figure and heights.
- Each bird follows its 7 nearest flockmates (aligning, keeping 2 m apart) and is pulled back towards the whole flock; a hawk
  dives through it three times a loop, which splits and re-forms it. The placement's seed picks the flight.
- **A crossing** (`vee`, `loose`) flies once a loop from `reach` metres (40 to 300, default 150) behind the placement to `reach`
  past it, at `speed` (4 to 25 m/s, default 12), along the placement's bearing: the editor's **Wind blows towards**. It shows
  only while it crosses; out of sight it is scaled to nothing and jumps back to its start, so the jump never shows. A V's birds
  trail its leader in two arms; a loose band's are scattered over `radius` metres and weave on their own. It rides `height`
  over the ground, eased over rises and kept between `floor` and `ceiling`. The crossing must fit the loop with 2 s to spare.
- **Soaring** birds each circle `radius` metres (at least 5) round a centre that drifts round the placement, a whole number of
  turns a loop at about `speed`, banked into the turn as a gliding bird is, rising and sinking a few metres.
- One tile plays one `animloop01`, so flocks sharing a tile all fly the longest loop among them.
- The birds don't flap: each is one rigid shape. At 50 m and more, the flight reads; the wingbeat wouldn't.

**Where:** the game's camera can't look above level, so a player sees only about 22 degrees of sky. The flock reads at 50 to 80 m
away and 14 to 30 m up: nearer, it climbs out of frame; farther than about 100 m, dusk fog hides it. Place one over open ground
across a valley or lake from where players stand. In the trial a flock of 240 birds cost about 1.7% more late frames.

## Day and night

Particles don't take the area's light: the trial's white mist was as bright at midnight as at noon. So each emitter has a day
and a night look in `pack.json`, which the export writes as keys of the tile's `day` and `night` animations:

```json
"emitters": {
  "mist": {
    "day":   { "birthrate": 1.5, "colorStart": [0.92, 0.94, 0.96], "colorEnd": [0.85, 0.87, 0.9], "alphaStart": 0.35, "alphaEnd": 0 },
    "night": { "birthrate": 1.5, "colorStart": [0.3, 0.34, 0.43], "colorEnd": [0.26, 0.3, 0.38], "alphaStart": 0.45, "alphaEnd": 0 }
  }
}
```

- A kind that shows only by day or only at night has a birth rate of 0 in the other. The light shafts' quads also have an
  `alpha` a mesh, 0 at night.
- The names are the ASCII model's controller names. Each look gives the same five values, so a key in one animation always has
  its partner in the other.
- **Glowing kinds keep their colour at night.** Embers and fireflies make their own light, so their night colour isn't darker.
  Every other kind's is.
- On a baked tile the emitters switch by the rule spike 0 found (the design's "Spike 0" section,
  [DESIGN-ambience.md](../../docs/DESIGN-ambience.md)): they hang under the tile's `<tile>a` dummy, and the static values are the
  look the tile starts in.

## `pack.json`

The format the export (step 5) and the editor's Ambience tool (step 7) read. `format` is 1; a change that breaks a reader raises it.

| Field | What it is |
|---|---|
| `id`, `version`, `name`, `description` | The pack |
| `prefix` | `lsp`: every model and texture of the pack starts with it |
| `textures[]` | The pack's own textures: `name` (the resref), `file` (under this folder), `placeholder`, `use` |
| `stock_textures[]` | The game's textures the emitters draw, by resref |
| `kinds[].id` | The kind, as an area's `ambience` list names it (`"kind": "mist"`) |
| `kinds[].name`, `where` | For people: the palette's label, and where the kind belongs |
| `kinds[].model` | The model under `models/`, without `.mdl` |
| `kinds[].shows` | `always`, `day` (off at night) or `night` (off by day) |
| `kinds[].loops` | `true`: a script may switch it for a whole tile, so the export keys it on in `animloop01` and off in `tiledefault`, and `SetTileAnimationLoops` switches it. Mist and ground fog, which a quest might clear |
| `kinds[].budget` | The design's live particle budget for one placement |
| `kinds[].live` | `{ "day": n, "night": n }`: the particles one placement keeps alive in each look, for the editor's count |
| `kinds[].stock` | The stock model it was derived from, and how |
| `kinds[].sheets` | Baked as mist sheets instead of particles ("Mist sheets" above): `reach`, `layers`, and a `day` and a `night` look, each `color` and `density` |
| `kinds[].emitters` | By the emitter's node name in the model: `{ "day": look, "night": look }`, each look `birthrate`, `colorStart`, `colorEnd`, `alphaStart`, `alphaEnd` |
| `kinds[].meshes` | The light shafts only: by mesh node name, `{ "day": { "alpha": 1 }, "night": { "alpha": 0 } }` |

Everything else about an emitter (texture, render, sizes, speeds, spawn area, life) is in its model and the same by day and by
night. Node names repeat between kinds (`spray`, `motes`), so the export renames them when it writes several placements into one
tile.

## The placeables

`placeables.2da` holds one sample row a kind. To use them, a team:

1. Appends the rows to its own `placeables.2da`, numbered after its last row. The game numbers rows by their order in the file,
   so the first column is only a label.
2. Puts `models/*.mdl` and `textures/*.tga` in a hak. The game reads ASCII models as they are; compiling them first (cleanmodels
   or the toolset) makes them load faster.
3. Places them as non-static placeables, so a script can switch them.

Each model has `default`, `on` and `off` animations, as the stock torches have. `off` sets every birth rate to 0 (and the light
shafts' alpha to 0), so `PlayAnimation(ANIMATION_PLACEABLE_DEACTIVATE)` on the placeable stops its particles, and
`ANIMATION_PLACEABLE_ACTIVATE` starts them again. A placeable keeps one look, day or night: a script that wants the other places
the other look's model, or switches the kind off out of its hours.

## Placeholder textures

The pack's own five textures are **placeholders for an artist**, written by `textures/placeholders.py`:

- `lspt_firefly`: a soft glow, four frames of brightness, so a firefly flickers as its frames run.
- `lspt_motes`: four frames of three or four soft specks, so one particle reads as several motes.
- `lspt_sandstrk`: a few faint, grainy fibres running up the picture (motion blur stretches a particle along its v), thin at the
  middle as at the edges.
- `lspt_bird`: every kind of bird, flat near-black.
- `lspt_shaft`: the light shafts' quads, bright at the foot and fading upwards and to the edges, drawn additively
  (`lspt_shaft.txi`).

The design listed three new textures. The fourth, `lspt_shaft`, is there because a mesh is drawn additively only when its
texture's TXI says so, and a TXI for the stock shaft texture (`plc_lightshaft`) would change every stock model that draws it.
In the client, an alpha-blended shaft drew as a flat, even band; the additive one reads as light. Each texture has its shape in
its alpha, and in its colour for the additive ones, so the emitter's colours tint it. Replace a file with one of the same name,
size and frame layout.

## Licence

The pack is under **CC0-1.0** ([`LICENSE`](LICENSE)): use, change and ship it in any hak, with no conditions. The rest of the
repository stays `GPL-3.0-or-later`. The stock textures the models name are the game's, and aren't part of the pack.

## Not measured

**Frame time.** Every still came from the game client on the CPU renderer (llvmpipe), which can't tell what a GPU spends on
particles. The budgets above are particle counts, not milliseconds.
