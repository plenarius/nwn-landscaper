# Design: a canvas's piece back from the toolset

Status: steps 1 to 3 are built (`src/canvas_back.rs`); step 4 is not. "As built", at the end, says where the code differs.

An area of its own goes to the toolset and comes back ([round trips](DESIGN-round-trip.md)). A *piece* of a canvas
([cut into pieces](DESIGN-canvas-cut.md)) goes, and can't come back. This note is how it could.

## Recommendation

Build steps 1 to 3 below: bring back **what stands in a piece and its settings, record by record, into the canvas**. Never bring
back ground. Leave step 4 (cuts moved since) until a builder needs it, and until then refuse that case with a plain message.

- It reuses the merge areas have, so a builder meets the same rules: the toolset's change wins, **Keep mine** puts the editor's
  back.
- The toolset can't change a generated piece's ground, so nothing is lost by leaving the ground out. The file a piece carries stays
  small: 3 to 10 KB for most areas measured, against 300 to 750 KB with the ground.
- Opening the piece as an area of its own instead would be less work, but it makes two copies of one landscape that never meet again.

## What happened before

- The export cuts the canvas and exports each piece as an area on a tileset of the piece's name, into the module `<canvas>.mod`.
- The companion (the editable area beside the area's files) is made from the workspace's working copy of that name,
  `areas/<name>.json`. A piece has none, so its export leaves no companion.
- **One exception, which is a fault:** the first piece of a canvas made from an area has that area's name, and the area stays in
  the workspace. The piece's export then leaves the *area's* companion, and an import merges the toolset's changes into the area, not
  the canvas. Step 1 ends that.
- Toolset changes to a piece aren't lost at the next export on the same machine: the export updates the installed module, and keeps
  what the toolset placed. But the editor doesn't show them, and it puts its own things back where the canvas has them.

## What a piece's companion holds

A file `<resref>.lsarea` (in a module, the resource `<resref>` of type `dat`), as an area's, with `piece.json` in place of
`area.json`:

| Part | What | Why |
|---|---|---|
| `canvas` | the canvas's name and `created` | a canvas deleted and another made under its name isn't the same one |
| `piece` | its id, its name and its rectangle in tiles at the export | the id outlives a rename; the rectangle turns the area's metres into the canvas's |
| `base` | the things, object-mode placeables, entrances, settings, atmosphere and originals the export wrote, with canvas ids | what a change is measured against, and what tells a clash |
| `exported.json` | the summary of the area as the export left it | the same as an area's |

It holds no ground, no paint and no baked objects: the toolset changes none of them. It names no builder.

**Size.** Measured on the eight showcase areas (12 by 10 to 16 by 16 tiles), compressed: the records are 3 to 10 KB in six of them,
and 101 and 120 KB in the two forests, whose 4,800 trees are nearly all baked and would be left out. The whole areas are 88 to
756 KB. A canvas has at most 16 full pieces of 32 by 32 tiles, each four times the ground of a 16 by 16 area, so carrying the ground
would add up to 3 MB a piece (scaled up from these, not measured). Carrying the whole canvas in every piece would repeat all of that
16 times.

## Finding the canvas and the records

1. Read the companion in the module; without one, the workspace's kept copy, `exports/<piece>.source.lsarea`, when the area's tiles
   are those of that export.
2. Find the canvas of that name and `created` in the builder's own workspace. None there: say that this is a piece of a canvas that
   isn't in this workspace. The message must not say whose it is.
3. Find the piece by its id, whatever it is called now. Gone from the canvas: things and objects still merge, since their ids are the
   canvas's; settings don't, and the note says so.
4. Match each record by the mark the export put on it: `ls_thing`, `ls_object`, `ls_entrance`, `ls_orig`. The first three are ids of
   the canvas, never given twice, so a record is found even when a cut has moved it to another piece.
5. Add the rectangle's south-west corner **at the export** (10 m a tile) to every place the toolset gave, not the corner it has now.

## Which changes come back

| In the toolset | On the canvas |
|---|---|
| A thing, a placeable or an entrance's door moved, turned, raised, sized or tilted | The record takes it |
| One of them deleted | The record goes (an entrance stays, without its door) |
| A thing changed otherwise: tag, scripts, inventory | It becomes the toolset's, as for an area: it leaves the canvas and stays in the piece's module |
| Name, tag, scripts, weather, music, light and fog | The **piece's** own settings, never the canvas's, which every other piece shares |
| Something new placed | Stays in the module; the editor draws it in the open piece and only names it |
| An imported area's own object, in the piece made from that area | That piece's `originals` |

These don't come back, and the note after the import lists them:

- **A crossing's trigger or waypoint.** Every export makes them again from the cuts. A script the builder wants there belongs on a
  trigger of their own.
- **The tiles.** An area with other tiles than its export's was rebuilt in the toolset. The import refuses it, and says so.
- **A change to a thing deleted on the canvas since.** The deletion stands.

## When the canvas changed too

The merge compares three states: the companion's `base`, the module now, and the canvas now.

- Only one side changed a record: that change stands.
- Both did: the toolset's is used, and the note keeps the canvas's with **Keep mine**.
- **Ground shaped since** is no clash. A thing's height is kept over the ground (its `raise`), so it follows.
- **The canvas is open in a tab.** The merge writes the header only, never a block of ground, and names the version it started from,
  as every save does. That tab's next save is then refused and it has to load the canvas again. The import asks for the canvas to be
  closed first, as it does for an area in a live session.
- **A cut moved since.** The canvas's records are safe (rule 5 above). What the toolset *placed* is not: it has no place on the
  canvas, only metres in the old area. Until step 4, an import refuses a piece whose corner moved or whose size shrank since that
  export, and says to export the canvas before working on it in the toolset.

## Two people

- **One canvas, one toolset builder.** The canvas's owner imports the module the other person saved. The companion travels in it, so
  this is the plain case.
- **Two people in the toolset on different pieces.** Each piece merges alone; the order doesn't matter.
- **Two people on the same piece.** The records of both merge, the second as a clash where they overlap. But the module's area is
  kept whole until the next export, one copy a piece, so the second import would drop what the first person *placed*. The import
  refuses a second copy of a piece until the canvas has been exported.
- **Someone else's canvas.** Nothing merges, and nothing says whose it is. A canvas has no live sessions, so two people never merge
  into one at the same moment.

## Steps

Sizes are against the round trip that exists: *small* is one module and its tests, *medium* several modules or both repositories,
*large* a change to how pieces are kept.

1. **The companion (small).** `piece.json` beside each piece at export, and the kept copy in the workspace. A piece named like an area
   stops taking the area's companion. Nothing reads it yet, but modules exported from then on can come back later.
2. **The merge (medium, engine).** Find canvas and piece, shift the places, run the merge areas have on the piece's records, write the
   canvas's header under its lock, keep the module's area for that piece's next export. The export reads which things are the
   toolset's from the canvas, where today it reads the area's working copy. A piece with toolset changes counts as changed for
   Publish. Refuse a moved cut, other tiles and a second copy.
3. **The editor (medium, web).** After an import, open the canvas at the piece with the **Back from the toolset** note; one note a
   piece, since several may come back before the next export. Draw what the toolset placed.
4. **Cuts moved since (large).** Give the toolset's own objects a place on the canvas, so an export can shift them with the piece's
   corner, or move them into the piece that holds them now. The export needs this today as well: objects placed in the toolset keep
   their old metres when a piece's corner moves.

Steps 1 and 2 are worth having alone only if step 3 follows soon: without the note, a builder can't see what an import changed.

## Not checked

- Whether the toolsets keep the `dat` resource when they save an area as an `.erf`. Without it only the workspace's kept copy finds
  the piece.
- The sizes above are of areas, not of pieces cut from a real canvas.

## As built

- `piece.json` also holds the crossings' tags, to name one that was changed, and a hash of each object placed in the toolset before
  the export. With those, an older copy imported later keeps what someone else placed since, and doesn't bring back what they took
  out.
- The module's area waits in the canvas's folder, `toolset/<piece id>/`, for the piece's next export, so a rename doesn't lose it.
- The notes are the header's `roundTrips`, one a piece. Each keeps every record it changed as it was, so the whole import can be
  undone. The engine does the undoing (`POST /api/round-trip` with `piece`), and the editor opens the canvas again.
- Settings are written to the piece value by value, so what the toolset left alone still follows the canvas.
- A piece that is gone from the canvas is refused if the canvas was resized since, or if none of its records is where the export had
  it: nothing says where the piece lay.
- A module exported before this holds no such companion. Its pieces are refused, with a message to export the canvas again.
