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

## One tool, many kinds, built like bridges

One Entrance tool, with a **kind** picker and shared options under it, not a tool per kind. It works the way the Bridge tool
does (handbook [Bridges](handbook/draw.md#bridges)), so every later kind is a set of parts and defaults, not a tool of its own:

- **Built from parts.** A kind is generated geometry made of named parts, each with its own texture: a carved gate's
  **Face**, **Pillars**, **Lintel** and **Steps**; a mine's **Timbers** and **Rails**; a barrow's **Slabs**; a stairwell's
  **Walls** and **Steps**. The **Textures** rows are the bridge's: a swatch per part, a picker of thumbnails of the game's
  and the haks' textures, those the part is likely made of first, a search, and **×** back to the kind's own. The kind sets
  the defaults; the export builds each part in its texture. The hood is not a part: it is the hill's rock, as today
  (`rock`, the slope's own).
- **Free dimensions.** Width, height and depth are typed, within ranges (width 1 to 16 m, height 1 to 10 m, depth 2 to 10
  m). A cave's sizes (crawl, person, wagon, maw) are quick presets over them.
- **Opening an entrance edits it**, like an open bridge: a click on one with the Entrance tool opens it in the panel; its
  fields apply at once, each change is one Ctrl+Z, and changes are shared in a live session (they are edit commands, as a
  bridge's are). A change of size, kind or approach carves again: the ground the entrance was carved from is kept with it
  (`was`, the samples its carving changed), put back, and carved anew, so a narrower mouth leaves no trace of the wider one.
- **Footsteps** (`surface`): the floor's walkmesh surface (`surfacemat.2da` row), by kind (stone for built kinds, dirt for a
  mine; a cave's floor keeps its paint's), and any of the game's walkable surfaces instead.
- **Check paths** walks to every entrance's door from outside it (the door's route, as today), and warns with the reason
  when it can't.

Still to come, in the same model (batch 2): a placed model's keys and handles on an open entrance (`G` or the arrows move
it, `R` or the ring turns it, `Q` and `E` 15 degrees, `S` its width, `H` its height, typed numbers exact); bend points on an
approach (Shift+click a ramp, steps or ledge path to bend it, as bridge bends); clearing small objects from its way (and
Ctrl+Z bringing them back); and **entrance kits**.

### Entrance kits

A server's own doorways and gates, listed in `entrance_kits.json` beside `bridge_kits.json` (or the file
`LANDSCAPER_ENTRANCE_KITS` names), each a frame model and a door:

```json
[{
  "id": "dwarfgate", "name": "Dwarven gate", "kind": "gate",
  "frame": { "model": "my_dwgate", "width": 5, "height": 6 },
  "door": { "doortype": 44 }
}]
```

- `kind`: the built-in kind it stands in for: its carve and approach, and what an area naming a kit this server hasn't got
  builds instead.
- `frame`: a placeable model baked into the tile at the mouth, facing out, its opening `width` by `height`, which the
  entrance takes (Width and Height greyed out, as a bridge kit's Width).
- `door`: the door's look, a `doortypes.2da` row or a `genericdoors.2da` one (`generic`).

Its area-file form is `kind: "kit:<id>"`, as a bridge's `style`.

### Fields in the area file

Each entrance gains these fields. All are optional; a missing one is the kind's default, so an old area's entrance (no
`kind`) loads as `kind: "cave"` at its saved width, 2.9 m high, open, level: exactly as before (the hood's numbers are
unchanged, and a test checks the engine and the editor still agree on them).

| Field | Values | Default |
|---|---|---|
| `kind` | see the kinds below | `cave` |
| `height` | the opening's height over its floor, m | the kind's (cave: 2.9) |
| `closure` | `open`, `wood`, `iron`, `stone`, `double`, `portcullis`, `bars`, `rubble`, `vines`, `water` (`secret` in batch 2) | the kind's |
| `approach` | `level`, `steps`, `down`, `spiral` (`bridge`, `ledge` in batch 2) | the kind's |
| `rise` | how far the floor is over the ground before it (steps) or under it (a stair down, a sinkhole), m | 0 |
| `dressing` | a list: `pillars`, `statues`, `runes`, `skulls`, `cobwebs`, `moss`, `rails`, `spoil`, `stones`, `rope` | the kind's |
| `textures` | `{ part: texture }`, each a game or hak texture's name | the kind's |
| `surface` | the floor's footsteps, a `surfacemat.2da` row | the kind's |
| `was` | the ground its carving changed, to carve it again (the editor's; the engine ignores it) | |
| `inside`, `sound` | `alcove` or `tunnel`; `wind`, `drips`, `echo` (batch 2) | |

`width` and `depth` stay as they are.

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
| **Sinkhole** (`sinkhole`) | a round pit 6 m across, its floor a slope of fallen ground from the far rim down to the mouth 4 m down (a ledge spiralling round the wall, or a ramp with the floor beside it, is a path the game's in-tile search gives up on), the pit and the mouth in one tile | none (open to the sky); the dark at the bottom is a backdrop in a side niche | rope (`PX2_D03`) or ladder (`PLC_X0_LAD`) at the rim | invisible door in the niche at the bottom |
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

## What the game's walk asks of an entrance

Check paths walks every entrance from outside it to its door (`entrance_not_reached` when it can't, with where it stops).
Building the kinds against it taught these, each now in the engine or the editor's carve:

- **The floor is levelled in the walkmesh.** The ground's samples are 1 m apart and the walkmesh's 0.625 m, so the cut walls
  of a narrow mouth ate a metre of its floor, and the walk planner's opening (which drops strips under two samples wide)
  removed the rest: a 2.5 m cave stopped at its lip. The planner now takes a mouth's floor and apron at the floor's height
  side to side (`entrance::floor_at`) and keeps their edges. The floor's paint is the rock, a surface the game doesn't walk,
  so a mouth's floor takes stone footsteps wherever its paint would not be walked.
- **A ramp has a walkable middle at least 2.4 m wide, and walkable sides.** A causeway with steep sides is an island the
  game's path nodes don't reach when it meets open ground only across a tile's edge; the planner prunes it.
- **No steep ring round a walkable top.** A barrow's dome had near-upright sides round a walkable crest: three times the
  in-tile search's limit. Its mound is now walkable all over, cut steep only at its front.
- **No winding path in one tile, and no pit in one tile and its mouth in the next.** A ledge spiralling round a sinkhole's
  wall cost the in-tile search five times its limit, and a ramp down a pit with the floor beside it wound round the ramp. A
  10 m pit and the mouth below it spanned two tiles, and the game closed the crossing. The sinkhole's pit is 1.4 times its
  mouth's width across (a new one's about 3.5 m; it was 6 m whatever the mouth), its
  floor one slope from a cut through the far rim down to the mouth (as steep as walking allows, 0.95 m a metre, so it
  starts past the rim when the pit is deep for its width) (so its wall drops upright all round, not only by
  the mouth), its room 1.5 m deep, the whole of it and the ground over its room in the middle of one tile: a pit 1 m longer
  pushed the room's rock 0.45 m over the tile's edge, and a route across the next tile failed. The slope down its middle is
  painted earth (`dirt`, walked; rock is not), its wall and a sample round its rim rock, so the wall is rock to the top, not
  blended into the grass. The shadow map is read from above, so an upright wall's whole height takes the few texels inside
  the rim: lit by the map alone, the sunlit wall was bright rock at eye height and its rim a pale line from above. Its wall
  and the rock round the rim are shaded in `entrance::darkness` instead, darker the deeper they go, and the slope down its
  middle darker with depth.
- **A sinkhole's roof is the ground, not a slab.** The roof over its mouth is at ground level, so it is drawn as the ground:
  by the tile's own ground material (the blend shader evens and varies its paints' brightness), its shadow map read at the
  open ground a metre behind it (under the roof the map is the mouth's dark), and the ground's own normals (they lean into the
  cut beside the pit, and flat ones lit it as a lighter slab with straight edges). Drawn in the rock instead, it was a pale rock
  plate; the ground round it painted rock closed a route behind it.
- **Dressing stands on the ground where it is.** Pieces beside a ramp floated at the floor's height.
- **A door faces out of the cave.** The game lands a creature coming through a door 2 m in front of it (its jump to a door,
  which the default transition script makes). Facing in, an entrance's door landed it behind the back wall, on the hill over
  the cave; a run walking a creature up a gate's steps, through its door and out of the adit it leads to showed it.
- **A stair down fits in a tile with its room.** Its walls leave it no other way out, so a stair across a tile's edge was
  pruned. Its treads are 0.45 m (0.6 for steps up), and the editor fits the flight and the room in one tile, the top tread
  over the edge where it must be (it is shallow enough to join the ground beside it).

- **A built face needs the ground level a sample behind it.** The ground's samples are 0.625 m apart, so a slope up to the
  rock behind a face leans 0.625 m out: cut at the face, it stood in front of a gate's face and hid it. The gate's level
  ground runs a sample behind its face, and the face's ledge covers the gap.
- **A walled-in stair must join the ground beside it in its own tile.** The game's path nodes give each tile a few regions,
  each joined to exits on the tile's edges; a region whose only way out crosses the tile's edge (a stair walled in on both
  sides, its head over the edge) gets no node, and nothing routes into it. Terraced treads happened to join the ground beside
  them over their top two samples (drops of 0.3 and 0.6 m, under the walkmesh's 0.75 m a sample); the ground lowered under
  the treads dropped more than that beside the second, and Check paths stopped at the stair's head, however wide the cut.
  (`LS_DEBUG_TILE=<tile>` on a check shows it: the stair's exit is a region of its own, then none.) The ground now runs
  under the treads as one even slope through their front edges, so no tread is covered, and beside the stair's top 1.5 m it
  slopes down with it, a riser and a half a sample out, inside the walls' footprint.
- **A ramp over a slope's foot slopes off at its sides.** A crawl hole on a 45-degree slope stands its ramp up to 2.2 m over
  the slope's foot, a causeway with cliffs for sides, and the outcrop's rock ran down beside it to within a metre of the
  tile's edge: the ramp met the rest of its tile only across that edge, and the planner pruned it (`LS_CHECK_MAP` showed the
  route stop at the ramp's foot). Its sides now slope 1:1 down to the ground for 2.5 m, and the outcrop stays 1.5 m (two
  walkmesh samples) off the tile's edges across the ramp's way where it would stand lower than the floor before the mouth.
- **A gate's steps slope off at their sides.** The ground beside a gate's steps fell with them, then stopped in a 1.7 m
  cliff to the ground past it. The ground before the face's end was a pocket of the next tile whose only ways in ran through
  other tiles, and the game's tile route (a depth-first search from the goal, 100 calls) ran out of tries for a route into it
  from the other side. It failed in some exports and not others because Check paths' random routes are drawn over the
  walkable ground, so any change to the ground draws different ones; the same file gives the same routes every time. The
  side now slopes 1:1 down to the ground past it.

- **A sinkhole or a stairwell leaves its tile a clear lane beside it and past its end.** Each filled about 80% of its tile
  along its way, a walled dead end down the middle of it, and a route across the tile went round it through strips 0.6 to
  2 m wide: the in-tile search cost up to 19 times its limit. A new one is smaller (a sinkhole's mouth 2.5 by 1.9 m, its pit
  about 3.5 m across and 3 m deep; a stairwell 1.6 by 1.8 m, eight steps) and sits in a corner of its tile: the start of
  its way down against one edge (a sinkhole's first half metre and a stair's top tread may lie over it), and off the middle
  across it. Check paths' map shows 3.5 m walkable beside each and 3 to 3.5 m past its end, and a walk straight along either
  lane is a direct line. A stairwell's room has no rock raised round it (its roof is the ground, as a sinkhole's is): that
  rim walled in the lane behind it.
- **A stairwell's roof is stone, under a head over its door.** Without that rim its roof read as a dark slab over the door
  at eye height, for two reasons. The roof's front was raised as a low cave's is (to 2.9 m less the opening's height over
  its opening, 3.6 m over the floor, 1.2 m over the ground), and the stock door's model, about 3 m tall, came up through the
  roof once a new stairwell's floor was only 2.4 m down. And the shadow map, read from above, darkened the roof with the
  room under it. Now the roof's front is the ground, as a sinkhole's lip is; the walls' copings go on round the roof with a
  stone roof between them; a stone head stands over the door as tall as the door's model when that is taller than the
  copings (a deeper stair has none); and the map is lit behind a shut, solid door (wood, iron, stone, double), whose room
  is out of sight. All of it within the walls' line, scenery only: the walkmesh is as it was.

Still open:

- **Smaller is not enough for the in-tile search.** On 40 placements of each on flat ground (random tiles, points and
  facings), every sinkhole and 36 stairwells still have a crossing over the limit: a stairwell's worst 2.3 times it (it was
  up to 18 times; 33 of 40 then), a sinkhole's 1.4 to 19 times (its mean 8 times, 9 before). Routes that failed fell from 19
  to 8. The costly crossings start or end at a tile exit beside the walkable dead end, the sinkhole's way down or the stair,
  and the search wanders down it; size and lane width change little, and a rounder rim (a third of its raggedness) only 7%.
  Making that dead end cheaper for the search (its way down starting away from the tile's exits, or a simpler walkmesh in
  it) is the next thing to try.
- **Why the dead end costs so much** (traced with `LS_SIM_CLICKS` and `LS_SIM_DEBUG` on the worst sinkhole crossing, 3.85
  million units). The search is IDA*: depth first under a bound 10 m over the straight distance, raised 5 m a round. It
  skips a triangle it has reached before with as much bound left, but it remembers that in a table of 128 slots of two,
  keyed by the level-2 triangle (16 to each walkmesh face). From a tile exit beside the way down, the step down it is the
  one nearest the goal, so the search goes in first, and inside the pit about 20 faces (320 level-2 triangles, more than the
  table holds) evict each other: it walks the same pit paths again and again (8,000 nodes expanded, 2,000 of them in five
  of the pit's faces, 144,000 line tests) until the walk's calls run out. Tried, on the same 40 placements:
  - the way down's start 1.5 m in from the tile's edge instead of on it: sinkholes flagged 37 of 40 (mean 1.1 million, worst
    3.6), stairwells 40 of 40 (worst 1 million); 2.9 m in: worse.
  - the walkmesh's faces in another order (by place, by rows, reversed): the cost moves (reversed, a stairwell's worst went
    to 3.8 million) but none clears.
  - only a straight strip down the pit walkable (1.4 or 2 m wide): the sinkhole's cost halves, but its door is no longer
    reached in many placements.
  What is left to try: a way down that fits the table, about 8 faces at most (straight walls on the walkmesh's own 2.5 m
  lines, so its faces stay large), or a pit whose way down points away from every exit of its tile.
- **A way down of four faces (2026-12-20, `LS_WAY_DOWN_FACES`, off by default).** Few faces can't come from the samples:
  RTIN splits every triangle whose samples disagree on walkability, its triangles must meet vertex to vertex, and the
  simplifier keeps every vertex between walkable and not, so a wall's foot keeps a vertex every 0.625 m whatever its line.
  `dead_end.rs` instead cuts the faces over the way down out of the tile's walkmesh and puts back one rectangle per plane (a
  sinkhole's slope and its floor to the door, a stair's ramp through its treads' front edges and its floor), a ring of faces
  joining it to the cut's outline (walkable where the walkmesh it replaces was and it lies on it), and shuts the walkable
  ground left in the hollow beside it (a round pit's sides). The ground the game draws is unchanged. What it showed, on
  the same 40 placements (each kind's placements are only 4 cases: `fitInTile` moves every one to the same spot for its
  facing):
  - The pit stops costing: on the sinkhole facing south, its worst crossing went from 786,000 to 203,000 (the limit is
    200,000), the trace from 1,185 nodes (110 to 114 on each of the pit's side strips) to 585, none in the pit.
  - What is left is **the strip where the way down's head crosses the tile's edge**. A sinkhole's first half metre lies
    over the edge, so along the edge its head is a shallow saddle 0.2 to 0.4 m deep, walked as the way round the pit's
    head; the tile's border keeps a vertex every 0.625 m, so it is thin faces, and the search walked them all (faces 9, 10
    and 41 of that tile, 68 to 75 nodes each). Over all 40, sinkholes flagged 39 (mean 1.1 million, was 1.6), worst
    still 3.5 million: those start at an exit on the edge the head crosses.
  - **A stair must keep its side slopes.** Shutting the hollow beside the way down shut the ground cut beside a stair's
    head too, which is what joins it to its own tile: stairwells flagged 40 of 40 (mean 0.86 million, was 0.32), and in
    several placements a door was no longer reached. (Not traced further; the hollow's shut should spare a stair.)
  - Kept from it: `LS_DEBUG_WAY_DOWN` says why a way down kept its sampled walkmesh (its planes off the ground, where; or
    its head's face not walkable), and `LS_DUMP_WALK=<tile>` on a check prints the walkmesh the check simulates.
- **Only a sinkhole's, and its head 2.5 m in (2026-12-20).** The pass now leaves a stair alone: its stairwells are back to
  without it (36 of 40, worst 466,000). The editor's `fitInTile` puts a new sinkhole's head 2.5 m in from its tile's edge
  where the tile has room (a default one has: its room's back face then ends 0.64 m short of the far edge). On the same 40
  placements (sinkholes; mean and worst crossing, flagged, doors not reached, failed routes):

  | | mean | worst | flagged | unreached | failed routes |
  |---|---|---|---|---|---|
  | head over the edge, pass off | 1.57 M | 3.85 M | 40 | 0 | 8 |
  | head over the edge, pass on | 1.11 M | 3.48 M | 39 | 25 (9 gaps closed) | 0 |
  | head 2.5 m in, pass off | 0.66 M | 3.34 M | 40 | 0 | 0 |
  | head 2.5 m in, pass on | 0.49 M | 1.35 M | 40 | 0 | 0 |

  Every sinkhole is still flagged, so the pass stays off. With the pass on, the head's distance moves the worst crossing
  without order (1 m: 1.03 M, 1.5 m: 0.74 M, 2 m: 2.30 M, 2.5 m: 1.35 M, 2.7 m: 3.83 M), each facing differently; 1.5 m is
  the best with it on but the worst with it off (mean 2.0 M, 4 failed routes), 2.5 m the only one better both ways. The
  room's back face put on the far edge instead (head 3.1 m in): 3.8 M, crossings between exits either side of it on that
  edge going all round the pit. Traced (head 2.5 m in, facing north, from a west exit by the head's corner to the east
  edge, 1.31 M): the ground between the head and the tile's edge is a fan of thin faces from the tile's corner to each
  vertex along the pit's front (its channel's walls, the way down's corners), each face's middle within a creature's
  width of the pit, so the search's line tests to them fail and it can't go round the head that way; it searches the west
  lane up beside the pit (thin faces fanned from one border vertex to the wall's foot every 0.625 m) through four rounds,
  bound 20 to 35 m, 3,730 nodes on 161 level-2 triangles. Next: the ground between the head and the edge, and beside the
  pit's walls, as faces whose middles stand clear of the pit (a strip of quads from the edge to the pit's front, not a fan
  from a corner), so the short way round is open to the search.
