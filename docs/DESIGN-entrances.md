# Entrances

How the Entrance tool grows from one cave mouth into many kinds of way in, from a crawl hole to a carved dwarven gate. What
there is today, the plan for every kind, and what batch 1 built (`generator/entrance.rs`, the editor's `entrance.js` and
`entrancetool.js`).

## What there is today

- **One kind.** A click with Entrance (`7`) carves a natural cave mouth into the slope, as wide as the brush (2.5 to 8 m), 4 m
  deep. The editor carves the heights (a flat floor, an apron and a walkable ramp before it, a rocky outcrop round it raised to
  4.5 m over the floor) and keeps the entrance in the area file: `{id, x, y, dir, width, depth, floor, rock, link, door}`.
- **The engine adds what a heightfield can't have:** a rock hood (a rough arch about 2.9 m high, its top drawn on as the hill), a
  black backdrop at the back, the inside darkened in the shadow map, and an invisible door at the back (doortypes.2da row 57,
  `RuralCave*TR`, from `nw_door_ttr_12`), tagged `<area>_ent<id>` and marked with the `ls_entrance` variable so a re-export
  finds its own door.
- **Round trip and cut.** `roundtrip.rs` keeps a door the toolset moved (`door: {x, y, z, bearing}`) or deleted
  (`door: false`). `cut.rs` passes each entrance's whole JSON object into the piece its mouth is in, so new fields survive a cut
  with no change there.

## One tool, many kinds

One Entrance tool, with a **kind** picker and shared options under it, not a tool per kind. A kind is a preset: it sets the
options below to its own defaults, and picks the shape of the hood, the frame round the opening and the dressing. The builder
can change any option after picking a kind (a carved gate with a portcullis, a mine adit with no rails).

Each entrance in the area file gains these fields. All are optional; a missing one is the kind's default, so an old area's
entrance (no `kind`) loads as `kind: "cave"` at its saved width, 2.9 m high, open, level: exactly as before (the hood's numbers
are unchanged, and a test checks the engine and the editor still agree on them).

| Field | Values | Default |
|---|---|---|
| `kind` | see the kinds below | `cave` |
| `height` | the opening's height over its floor, m | the kind's (cave: 2.9) |
| `closure` | `open`, `wood`, `iron`, `stone`, `double`, `portcullis`, `bars`, `rubble`, `vines`, `water`, `secret` | the kind's |
| `approach` | `level`, `steps`, `down`, `bridge`, `ledge` | `level` |
| `dressing` | a list: `braziers`, `torches`, `statues`, `pillars`, `runes`, `banners`, `skulls`, `cobwebs`, `moss`, `icicles`, `glow`, `dark` | the kind's |
| `inside` | `alcove` (as today) or `tunnel` (bends out of sight) | `alcove` |
| `sound` | `none`, `wind`, `drips`, `echo` | the kind's |

`width` and `depth` stay as they are. Width is the brush's size when the kind has no size of its own.

### What the engine makes, in three layers

1. **Carve (the editor).** The heights: the floor, the approach, and the rock or mound round it. The editor does it on the
   click, so the builder sees and can paint over it, and the area file keeps the carved heights; the engine never re-carves.
2. **Generated mesh (the engine, mirrored in the editor).** What a heightfield can't hold: overhangs, flat-cut faces, lintels,
   timber frames, walls. Built per tile as today (`tile.rs`), in the hood's rock texture or the kind's own, shadowed with the
   tile. `entrance.rs` and `entrance.js` build the same triangles; a test pins the numbers.
3. **Stock models and the door (the engine).** Dressing is baked stock placeable models (pillars, statues, rubble, ivy,
   webs): they are added to the area's baked objects after the builder's own (as bridges are, `objects::add_bridges`), so
   they cast shadows, block walking where solid, and need no GIT entries to keep in step. Lights that must flicker
   (braziers, torches) are the exception: they are placeables in the GIT, marked `ls_entrance` like the door, so a re-export
   replaces them. The door is the one door the entrance has always had; the closure picks its look.

### Closure: the door's look

The door stays one GIT door per entrance, tagged and marked as today, so linking, `roundtrip.rs` and re-exports work the same.
The closure only sets its appearance and where it stands:

| Closure | Door | Stands |
|---|---|---|
| `open` | doortypes 57 `RuralCave*TR` (invisible) | at the back, as today |
| `wood` | generic door, genericdoors 0 `Wood_strong` (`T_DOOR01`) | in the opening |
| `iron` | genericdoors 5 `Metal` (`T_Door06`) | in the opening |
| `stone` | genericdoors 7 `Stone` (`T_Door08`) | in the opening |
| `double` | doortypes 44 `CastleDoor1*CN` (`TCN_UDoor_07`), the city tileset's great double gate | in the opening |
| `portcullis` | genericdoors 2 `Porticullis` (`T_Door03`; sight passes through) | in the opening |
| `bars` | genericdoors 3 `Porticullis2` (`T_Door04`) | in the opening |
| `rubble`, `vines` | invisible door at the back; rubble (`PLC_L02`, `plc_rbl_006`) or ivy (`PLC_X0_IVY`) baked across the mouth, a gap left to walk through | back |
| `water` | invisible door at the back; a waterfall in front of the mouth (Draw > Waterfall's own fall record) | back |
| `secret` | `stone` door, its `Hidden`... see below | in the opening |

Locks, keys and traps are the door's own fields (`Locked`, `KeyName`, `TrapFlag`...), set in the toolset after the export:
`roundtrip.rs` already keeps an engine door's fields that the toolset changed, by its mark. A *secret* door is a door whose
`OnOpen` and a `ls_secret` trigger search script reveal it; the game has no hidden-door flag, so it needs a stock-free script
pair and waits for batch 2.

A visible door stands in the opening (u = 0.2), across it; it must fit the opening: generic doors are about 2 m wide and
3 m high, `TCN_UDoor_07` about 5 m. A kind with a visible door sizes its opening to the door's model by default.

### Approach

- `level`: as today, an apron and a ramp blended into the ground before the mouth.
- `steps`: the floor raised over the ground in front, and a flight of steps down to it: terraces carved every 0.625 m sample
  (0.3 m risers), and for built kinds stone step meshes over them, so the stair reads as one from eye height.
- `down`: the floor below the ground, a ramp down into the dark at 1 in 2, cut walls either side.
- `bridge`: a chasm cut before the mouth and a bridge across it (the Bridge tool's record, made with the entrance). Batch 2.
- `ledge`: a ledge path cut into the cliff, climbing to the mouth. Batch 2.

The ramp and steps stay walkable: no slope over the walkmesh's limit, and the mouth plus 3 m before it stay in one tile
(`fitInTile`), the rule the route simulator found.

### The other side

`link` already names the door the entrance leads to. Batch 2 adds **Make the other side**: a new cave or interior area (or a
cave area already open) gets the matching entrance, its kind's inner face (a cave's back wall, a gate's inner doors), and the
two doors are linked both ways.

## The kinds

For each: what the engine makes (carve, mesh, models), the stock content it uses, how the transition works, and how it saves,
round-trips, cuts and exports. Every kind saves as the fields above, so round trip, cut and export are the same for all of
them: the area file keeps the fields; `cut.rs` copies the entrance's object whole into the piece its mouth is in (dressing
and mesh are rebuilt in that piece from it); the export builds mesh and dressing from the fields and writes the one door.
Only what differs is said.

### Natural

| Kind | Carve | Mesh | Models | Transition |
|---|---|---|---|---|
| **Cave mouth** (`cave`), sizes crawl 1.4 x 1.2 m, person 2.5 x 2.9, wagon 5 x 4, maw 15 x 9 | today's notch, outcrop raised to the opening's height + 1.6 m | today's arch, scaled to width and height | none; `moss`, `cobwebs` if asked | invisible door at the back; a crawl hole's door is the same door (the game has no crouch) |
| **Rock shelter** (`shelter`) | shallow (2 m), wide floor | an overhang only, no back, no backdrop | none | none: no door, it is a place, not a way in |
| **Fissure** (`fissure`) | a tall, narrow slot (1 to 1.5 m wide) | two leaning walls meeting overhead, light falling in | none | invisible door at the back |
| **Sinkhole** (`sinkhole`) | a round pit, a ledge spiralling down its wall to a floor 4 to 6 m down | none (open to the sky); the dark at the bottom is a backdrop in a side niche | rope (`PX2_D03`) or ladder (`PLC_X0_LAD`) at the rim | invisible door in the niche at the bottom |
| **Sea cave** (`seacave`) | the floor at the water's level, the apron under it, so the sea runs in | today's arch | moss | invisible door at the back, its floor dry |
| **Behind a waterfall** (`waterfall`) | today's notch | today's arch | the area's own falls (falls.rs): a fall record in front of the mouth, from the hood's top to the apron, with its spray and sound | invisible door at the back, the fall drawn in front of it |
| **Root hollow** (`roots`) | a low notch under a tree | an arch | a stock tree baked on top, roots over the lip | invisible door |
| **Burrow or lair** (`lair`) | a low, round mouth, a spoil fan before it | a round arch | bones and skulls (`PLC_K05`, `PLC_X0_SKD`) | invisible door |
| **Ice cave** (`ice`) | as a cave | the arch in the area's ice texture | icicles | invisible door |
| **Lava tube** (`lavatube`) | as a cave, round | a round tube arch, a glow inside | glow | invisible door |
| **Choked** (`choked`) | as a cave | the arch | rubble or ivy across the mouth, a gap to pass | invisible door at the back |

### Built

| Kind | Carve | Mesh | Models | Transition |
|---|---|---|---|---|
| **Great carved gate** (`gate`) | the cliff cut flat in a band 2 m beyond the opening, the floor raised over the ground before it, steps up | a flat-cut facade with a square-headed opening and a projecting lintel; steps | pillars (`PLC_K06`) flanking; `braziers`, `statues`, `runes` | the great double door (`TCN_UDoor_07`) in the opening |
| **Barrow or tomb** (`barrow`) | a long grassed mound in front of nothing; the notch into its end | a trilithon of stone slabs: two uprights and a capstone | standing stones (`PLC_X0_RS1`), skulls | stone door, or open |
| **Mine adit** (`adit`) | a square notch, a spoil heap to one side | a timber frame: two posts, a cap beam, lagging over the roof | rails into the dark; `FallenTimber` | invisible, or the mine door (doortypes 28 `TDM_UDoor_01`) |
| **Rock-cut temple front** (`temple`) | as the gate | a facade with a pediment and four engaged columns | statues | double door |
| **Walled stairwell down** (`stairwell`) | a rectangular pit, a stair down along it | low walls round the pit, a lintel at the bottom | none | door at the bottom of the stair |
| **Trapdoor or cellar door** (`trapdoor`) | flat ground | a frame | `TrapDoorStone1` (`PLC_X0_TDS`) | a trigger on the hatch (a door can't lie flat) |
| **Sewer outfall** (`outfall`) | the floor at a stream's level | a round brick arch | grate (`PLC_X0_GRS`) | bars |
| **Gatehouse** (`gatehouse`) | flat ground | two towers and a wall | none | portcullis |
| **Ruined arch** (`ruin`) | flat ground | a broken arch | ruined pillars (`PLC_X0_RP1`, `PLC_X0_RPB`), rubble | trigger: an arch alone has nowhere to hide a door |
| **Magic portal** (`portal`) | flat ground | none | standing stones (`PLC_X0_SCR` stone circle) or a glowing arch | trigger, with a glow |
| **Well shaft** (`well`) | none | none | the well (`PLC_N04`) | a trigger at the well's lip, or the well's own use script |
| **Secret door** (`secret`) | as a cave or gate | the opening hidden by a flush stone face | none | the stone door, found by a search script |

A **trigger** transition is a GIT trigger (`TriggerList`, type 1 transition) over the floor with `LinkedTo`, made and marked
like the door. It is for kinds with no wall to stand a door in (trapdoor, ruin, portal, well). Batch 1 has none.

## Batch 1: what was built

The framework (all the fields above, in the engine and the editor, with the kind picker and its options in the Entrance
panel), and these kinds:

1. **Cave**, in four sizes, and **choked** (rubble or vines).
2. **Great carved gate.**
3. **Mine adit**, **barrow**, **walled stairwell down**.
4. **Sinkhole**, **sea cave**, **behind a waterfall**.

What each looks like in the game, and the checks it passed, is in the PR.
