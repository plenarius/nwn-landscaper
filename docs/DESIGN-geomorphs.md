# Design: geomorphs

Status: steps 1 and 2 under way (2026-12-12). The engine has the sets' storage and routes, the socket reader, turns and
mirrors, the starter set and the generator (`src/geomorph.rs`, `src/geomorph/`, [the handbook](handbook/geomorphs.md)); the
editor's Save as geomorph, Stamp and Generate are in nwn-landscaper-web. Written 2026-11-30 for the maintainer's review before
any code; the maintainer's answers to the questions are under [Decisions](#decisions).

A builder keeps a library of small, finished pieces of terrain (a cave junction, a dead end with a pool, a hall with a ramp
down) whose sides meet at standard places. The Landscaper puts them together into a new area, by chance from a seed or by rules,
and the builder edits the result like any other area. Caves and dungeons come first; open ground later.

Words used here:

- **Geomorph:** one reusable square of terrain, a whole number of tiles a side, with its sides described so it can join others.
  The name comes from the paper dungeon tiles of tabletop games, whose corridors always meet the edge at the same points.
  This document never calls it a *piece*: that word already means a rectangle of a canvas that becomes an area
  ([cut into pieces](DESIGN-canvas-cut.md)).
- **Set:** a library of geomorphs made to join each other: the same size, the same kind (cave or interior), the same rock and
  ceiling height.
- **Socket:** one standard connection point on a side: the middle of one tile edge, open or closed, and if open, at which floor
  level and how wide.
- **Slot:** one cell of a generated layout, filled with one geomorph, turned and perhaps mirrored.
- **Seam:** the line where two geomorphs meet, and the strip each side of it where their ground is made to agree.

## The short version

- **A geomorph is a stamp of the area's own grids**, not a set of NWN tiles: heights, paint, soft paint, chasm, lights, water,
  objects, things, entrances, cut from a rectangle of whole tiles. The export builds tiles from the joined ground as it does from
  a hand-made area, so the joins need no special tiles.
- **Sockets sit at the middle of tile edges**, where the game's pathfinding crosses between tiles. The first sets use 4 by 4 tile
  geomorphs (40 m) with one socket per tile edge: four sockets a side.
- **Joining** checks the sockets, then makes the shared sample row identical and blends half a tile each side. Turns by 90°
  and mirrors are exact on the square sample grid.
- **The generator** lays out a graph of slots first (which neighbours connect, the entrance, the exit, loops and dead ends), then
  fills each slot with a geomorph whose sockets fit, from a seed. Every result runs the existing path check before it is shown.
- **Cost:** a generated area costs the same hak size and export time as a hand-made area of the same size and content. Sharing
  tiles between areas built from the same set is possible later and is a question below.
- **First step:** *Save as geomorph* and *Stamp*: copy a rectangle of whole tiles into a library and stamp it into any area,
  turned or mirrored. It is useful alone, as the editor has no way to copy terrain from one area to another today.

## What the code has to build on

The editor is [nwn-landscaper-web](https://github.com/plenarius/nwn-landscaper-web) at `main` afffc03, the engine this
repository at `master` 1c4bb73. Paths starting `js/` are the editor's.

- **One grid for everything.** An area is 16 samples a tile plus one, 0.625 m apart, the same on both axes, with per-sample
  heights, paint (an index into a palette of at most 255 textures, `js/area.js:192`), an optional chasm mask and a soft paint
  layer. A canvas keeps the same grids in 16 by 16 tile blocks with a checked file format (`src/canvas.rs`, the `LSCB` block).
  A geomorph's ground fits that block format unchanged.
- **Caves are dug out of rock.** A cave is ground at `roof` height that the **Dig** brush (3 m radius at least, `DIG_MIN`,
  `js/tools.js:74`), **Room** and **Descent** cut down to a floor; **Raise** or Undo puts rock back. There is no separate Undig.
  The handbook's rule matters here: passages cross between tiles only through the middle of a tile edge and need to be about 6 m
  wide ([caves](handbook/caves.md#dig-passages)). That rule fixes where sockets go.
- **Prefabs.** The *Descending cave* starter (`DESCENT_STARTERS`, `js/newarea.js:27`) lays a switchback with `descentPlan`
  (`js/tools.js:505`); the four open-ground starters (`TERRAIN_STARTERS`, `js/starters.js:382`) shape and paint a whole area from
  noise. Both are code, run once on a new area. A geomorph is the stored form of the same idea: a finished patch to start from.
- **Canvases and pieces.** A canvas (up to 128 by 128 tiles) is cut into pieces of 3 to 32 tiles that never overlap
  (`js/pieces.js`, checked again by `check_pieces`, `src/canvas.rs:410`). Neighbouring blocks and pieces share their edge sample
  row, and a save that leaves the two copies of that row different is refused. `src/cut.rs` turns pieces into areas with
  crossings, and a route check across the canvas (`src/cut.rs:666`). A generator that lays geomorphs over a canvas gets
  multi-area dungeons from this for free.
- **Import.** `src/import.rs` turns an existing NWN area into heights (from the tile walkmeshes) and a top-down picture of each
  tile, plus its objects; `src/keep.rs` keeps untouched tiles as the original tileset's models in the export. Imported ground is a
  picture, not paint, so a geomorph taken from an import keeps its heights and objects and is painted again.
- **Seams between tiles** are already solved inside one area: the export cuts every tile from one continuous height grid
  (`src/generator.rs`), and `seams::reconcile` (`src/seams.rs:104`) makes each tile's walkmesh agree with its neighbour's along
  the shared edge. Tile levels come in 5 m steps (`TRANSITION`, `src/generator/terrain.rs:221`).
- **The underlay** (`js/underlay.js`) lays a picture under the ground to trace: a battlemat or a printed geomorph map can be
  traced by hand today. It is also the natural place to draw the slot grid and the sockets while generating.

## A geomorph

### Size

Square, a whole number of tiles a side, the same within a set. **4 by 4 tiles** is the first size: 40 m holds a chamber and its
walls, and an area of 32 by 32 tiles, the game's limit, takes 8 by 8 slots. 2 by 2 is too small for a chamber with 6 m passages
and walls; 8 by 8 leaves only 4 by 4 slots in an area, too few to vary. Larger geomorphs that cover 2 by 1 or 2 by 2 slots
(a great hall) come after the first sets.

### Sides

Each side has one socket per tile edge, so a 4-tile side has four. A socket is:

- **closed** (rock to the edge), or
- **open**, with its floor level in 5 m steps relative to the geomorph's base, and a width class: *passage* (6 to 8 m) or
  *wide* (the whole tile edge, for halls that run on).

Water across a socket is a third state later; the first sets keep water away from edges. A geomorph also records its kind
(cave or interior), the set's roof and headroom, and its palette by texture name, so stamping maps paint to the target area's
palette.

The engine reads the sockets from the ground when a geomorph is saved: along each edge it looks at the samples of the middle 8 m
of each tile edge, open where they are floor and not void (`Area.void`), and takes the floor's level. The builder sees the result
on the edge and can correct it. Reading it, rather than asking for it, keeps it true when the builder edits a geomorph later.

### What it carries

Everything the area holds inside its rectangle: heights, paint, soft paint, chasm, the two lights per tile, water, placed and
scattered objects, things (creatures, waypoints, triggers, sounds), ambience and cave entrances. Tags are given fresh on each
stamp (a cave entrance takes the area's next `_ent<n>`), so two copies of a geomorph never share a door tag.

### Authoring

- **From an area:** *Save as geomorph* on a selected rectangle of whole tiles. The main way: builders already make caves with
  Dig, Room and Descent.
- **From a prefab:** the descent starter and a short list of new code-made ones (a junction, a bend, a dead end) give a starter
  set with no hand work. A starter set ships as files, like the showcase.
- **From an import:** an imported area's rectangle, heights and objects kept, repainted. Useful to rebuild an old hand-tiled
  dungeon's rooms as a set.

Files: `geomorphs/<set>/set.json` (size, kind, roof, and each geomorph's name, sockets and lists) and one block file per
geomorph in the canvas's block format.

## Joining

- **Matching.** Two sides join when each socket pair is closed to closed, or open to open at the same level and width. Seen from
  outside, the neighbour's side reads in the other direction, so side A's sockets read west to east match side B's read east to
  west.
- **Turns and mirrors.** On a square grid with equal spacing a turn by 90°, 180° or 270° and a mirror move samples to samples;
  nothing is resampled. Sockets turn with the geomorph. Objects and things turn their position and bearing; cave entrances their
  direction; the per-tile lights move with their tiles. A set can mark a geomorph *no mirror* (a carved face that would read
  backwards).
- **Seams.** The shared sample row is set to the mean of the two sides' rows, then the half tile (8 samples) each side eases
  towards it, so a small mismatch in authored noise becomes a gentle slope, never a step. Paint across the seam uses the soft
  paint layer for the same half tile, so two different floors blend rather than meet in a straight line. Rock (void) stays
  rock: blending never lowers a wall into a passage or raises a passage into a wall, because the closed-to-closed and
  open-to-open rule means void meets void and floor meets floor at each socket.
- **Walkability.** Sockets centred on tile edges, at least 6 m wide, are what the export's tile planning and `seams::reconcile`
  already handle. After a layout is joined, the generator runs the area's *Check paths* (the engine's `check`, 8.9 s for 32 by 32
  tiles on 4 cores in [S4](DESIGN-canvas-cut.md#s4-export-time-and-memory)) and refuses a layout whose entrance cannot reach its
  exit. Over a canvas, the existing canvas route check does the same across areas.

## The generator

Two stages, both from one seed, so the same seed and settings always give the same area.

1. **The plan:** a grid of slots and which neighbours connect. A random spanning tree from the entrance slot makes every slot
   reachable; extra connections then add loops, by a *loops* setting (none, a few, many). Slots with one connection are dead
   ends; a *dead ends* setting prunes or keeps them. The entrance and exit are slots on chosen sides (or anywhere), at least a
   set distance apart. Area edges are closed, except at the entrance and exit when they lead off the area.
2. **The fill:** each slot takes a geomorph, in some turn and mirror, whose open sockets face exactly the plan's connections. With
   several sockets a side, two geomorphs that both "connect east" must also agree on which sockets, so the fill runs as a
   constraint search over the slots: pick the slot with the fewest fitting choices, choose one by weight, and back up on a dead
   end. This is the core of Wave Function Collapse (a method that fills a grid cell by cell from rules of which cells may sit
   together) without its texture-learning part.

Plan first and fill second keeps the layout controllable: the builder's settings act on the plan, which is a small graph, and
the fill only has to match edges. Pure Wave Function Collapse over the sockets alone gives no say over loops, dead ends or the
route from entrance to exit. Spelunky's room templates over a planned path are the closest prior art.

Floor levels come with the plan: each connection can rise or fall one level (5 m), within a range the builder sets, so a dungeon
can descend as it goes. A set without a geomorph that fits a needed connection fails with that connection named, never a
half-filled area.

### In the editor

1. **New area, Generate:** pick a set, the size in slots, the entrance and exit, loops and dead ends, and a seed (filled at
   random, editable).
2. **Generate** shows the result over the slot grid. Each slot shows its geomorph's name.
3. **Reroll** one slot (another geomorph that fits its neighbours) or the whole layout (a new seed). Lock a slot to keep it
   through a reroll.
4. **Done:** the area is an ordinary area from then on. Every tool works on it. The layout (seed, settings, each slot's
   geomorph, turn and mirror) is kept with the area, so a slot can still be rerolled later; a slot the builder has edited since
   is marked, and rerolling it asks first, as it throws that work away.

On a canvas the same dialog fills a rectangle of the canvas, and the builder cuts it into areas as today: a dungeon larger than
32 by 32 tiles, with its crossings made by the export.

## Cost

A generated area is ground, paint and objects like a hand-made one, and the export cannot tell them apart. So it costs the same:
about 0.3 MB of hak per cave tile (the 12 by 10 tile cave descent in the [showcase](showcase.md) is 37.5 MB) and 131 to 144 s to
export 32 by 32 tiles on 4 cores, most of it the texture bake ([S4](DESIGN-canvas-cut.md#s4-export-time-and-memory)). Objects
change it as much as they do by hand: the showcase forest's 4,896 baked objects make it 301 MB.

What a set could save later: a geomorph's inner tiles (those away from every seam) are the same in every copy. They could be
built once into a shared hak for the set and named by each area's tileset, as `src/keep.rs` already names an imported area's
original models; only seam tiles would be built per area. A 4 by 4 geomorph has 4 inner tiles out of 16, so this saves about a
quarter of each area's hak and bake, more with larger geomorphs. Turns cost nothing (the area's tile list has a rotation);
mirrors would need their own copy. Baked shadows and the cave's shade near seams depend on neighbours, which is why only inner
tiles qualify.

The generator itself is cheap: the plan and fill take milliseconds on 64 slots; stamping 64 geomorphs is a grid copy; the path
check is the 8.9 s above.

## First step

**Save as geomorph, and Stamp.** In any area, select a rectangle of whole tiles and save it to a set; in any other area of the
same kind, stamp it at a tile corner, turned or mirrored, with its paint mapped to the area's palette and its objects, things and
entrances copied with fresh tags. The sockets are read and shown on the edges, and a stamp next to existing ground runs the seam
blend.

Why this first: it is the core every later step needs (the file format, turning, the seam blend, the socket reader), and it is
useful alone. The editor has no copy and paste of terrain between areas today, so a builder who has dug a good chamber digs it
again by hand.

What it takes: the set files in the engine (the block format exists), *Save as geomorph* and *Stamp* in the editor, turning and
mirroring of every list an area holds, and tests on synthetic ground (a stamp turned four times comes back the same; a seam
between two flat floors at the same level changes nothing). Roughly 3 to 5 days of agent time, not measured.

**Second step:** a starter set of five cave geomorphs (a dead end, a bend, a straight, a T and a crossing, all 4 by 4 with one
passage socket per side at the middle tile edge), and *Generate* for a 3 by 3 layout with the plan and fill above. A further 3
to 5 days. Then: more sockets a side, levels, loops and dead ends settings, canvases, and open ground.

## Open ground, later

Open ground has no rock walls, so every socket is open and what must match is the whole edge's height profile, not a few
openings. The same seam blend works, but over a wider strip (a whole tile), and sockets become classes of edge (*low meadow*,
*hillside rising north*) rather than openings. The band of scenery past the area's edge (`js/carry.js`) then comes from the
joined result as it does today. This is a set-design problem more than a code one, so it waits until caves have shown how
builders use sets.

## Questions for the maintainer

1. **Geomorph size: fixed 4 by 4 tiles per set, or any size per set?** Recommendation: any square size per set, 4 by 4 for the
   starter set. The code is the same; only the starter set needs choosing.
2. **Sockets: read from the ground, or declared by the builder?** Recommendation: read, with a manual override per socket. A
   declared socket goes stale the first time the builder digs near an edge.
3. **Where sets live: per user, per workspace, or shared on a team server?** Recommendation: in the workspace beside areas and
   canvases (`geomorphs/`), so a team server shares them as it shares areas, and a set can ship as a folder like the showcase.
4. **Keep the layout after Done, for later rerolls?** Recommendation: yes, a few hundred bytes in the area's save, with edited
   slots marked. Dropping it makes every mistake a full regenerate.
5. **Shared tiles for a set's inner tiles (the Cost section)?** Recommendation: not in the first steps. It saves about a quarter
   of the hak for 4 by 4 geomorphs but couples an area to a set's hak; measure it once real sets exist.
6. **Interiors as well as caves from the start?** Recommendation: yes. They are dug the same way (`Area.enclosed`), and rooms
   with straight walls are where tabletop geomorphs come from.
7. **A starter set in the release, or only the tools?** Recommendation: a set of five, made with the tools themselves as the
   second step's test, so a builder can generate before authoring anything.

## Decisions

The maintainer's answers (2026-12-12): any square size per set, 4 by 4 for the starter set; sockets read from the ground with
a manual override per socket; sets in the workspace (`geomorphs/`), shared on a team server as areas are; the layout kept in
the area after Done; no shared inner tiles yet; interiors as well as caves; a starter set of five cave geomorphs.

What building it changed:

- **Reading direction.** Sockets are stored in one direction per side whatever the turn (north and south from the west, east
  and west from the south), so two neighbours compare index by index. It is the rule under *Joining* written without the
  reversal.
- **The starter set's passages** can't sit at "the middle tile edge" of a 4-tile side, which has none. They sit at the second
  tile edge counted clockwise, which every turn keeps; mirrored copies have them at the third, where an unmirrored neighbour's
  arrive, and the generator alternates the two like a chess board. A set with passages at the same place on every side needs an
  odd number of tiles a side.
- **Pruning dead ends** links each dead end to one more neighbour rather than emptying its slot, so a set needs no solid
  geomorph.
- **The starter set is made in code** (`src/geomorph/starter.rs`) and written into a workspace the first time it has no
  `geomorphs/` folder, rather than drawn with the editor's tools. Its first shapes ran passages to a chamber at the middle,
  which is a tile corner: a straight's passage crossed it, and `landscaper check` lost routes on 8 of 12 generated 3 by 3
  layouts (149 to 351 of 400). Every passage now runs along lines through tile centres; all 12 layouts work, 400 of 400.
- **Ten starters, not five:** with one geomorph a shape, a slot with four neighbours fixed often had one fit, so rolling it
  again changed nothing. A second of each shape gives most slots a choice.
- **Rerolling** keeps the plan with a second seed for the fill alone (`fill_seed`), and locked slots decide the plan's links
  beside them, so a new seed with some slots locked keeps them.

## What this design could not check

Nothing here was built or run. The seam blend's half tile, the socket width classes and the 4 by 4 size are reasoned from the
handbook's pathfinding rule and the export's tile planning, not tried in the game. The cost of the shared-tile idea is
arithmetic from the showcase's sizes, not measured.
