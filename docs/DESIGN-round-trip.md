# Round trips between the Landscaper and the toolset

A builder exports an area, sets up encounters, doors and scripts in the toolset, then comes back to reshape the terrain. Before
this, opening that area from the module ran the tile import, which gives back the baked tiles: the editable area (heights, soft
paint, curves, bridges, layers, scatter, ambience) was lost unless the workspace still had it. This note is how the editable area
travels with the module, and how the toolset's work comes back into it.

## The companion file

Every export writes the editable area beside the area's own files: an **area file** (the same zip as `<name>.lsarea`, see
TEAM-SERVER.md "Area files": the area as the editor saves it, the textures it paints with, its underlays, the builder's own
blueprints and scripts) with one more part, `exported.json`, a summary of the area as that export left it (below).

| Where | Name |
|---|---|
| A module file (`.mod`, any ERF) | resource `<resref>` of type `dat` (2068): an ERF entry needs one of the game's types |
| A module's source in folders (the configured areas folder), and a package | `<resref>.lsarea`, beside `<resref>.are.json` |
| The workspace | `exports/<name>.source.lsarea`, the last export's |

It is a plain area file, so **Open area file** opens it too. The workspace's copy means the same summary is there when the module
comes back without its companion (a toolset or a build that drops the resource).

## Opening from a module

An import of an area (from an uploaded module, the module checkout, or the review service) first looks for the area's source:

1. its companion in the module (the resource, or the `.lsarea` beside the area's file; from the review service, the area
   download's `source`);
2. else a workspace area the export came from: the area's tileset is the export's own (`<name>`, the generated tileset) and its
   tiles are the ones that export laid (a hash in the workspace's copy), or its hidden mark (`ls_ref` or `ref:<id>`) names this
   builder's area. The workspace's copy outlives the area: one deleted here comes back as its last export left it.

With one, the editable area opens (the workspace's, or the companion's under the name the builder gave) and the toolset's changes
are merged in. With neither, the tile import runs as before.

## What changed since the export

`exported.json` holds what the merge compares against, each part as the editor or the export reads it:

- `settings`: the area's settings as `settings::read` gives them (name, tag, scripts, PvP, rest, weather, music, ambient sound,
  load screen, checks, sky, comments, variables), less the hidden mark;
- `atmosphere`: light and fog as `atmosphere::read` gives them;
- `things`: each of the editor's things in the GIT (by its `ls_thing` id): where it stands (its height too) and faces, its size
  and a placeable's tilt (its visual transform), and hashes of the rest of its GIT entry (the mark taken out): `plain` without the
  visual transform, `rest` with it (all a summary before sizes kept, still compared when an export's summary has no `plain`);
- `objects`: the editor's object-mode placeables (their mark `ls_object`, else their tag `<prefix>_p<id>`) and `doors`: its
  entrances' doors (their mark `ls_entrance`, by entrance id), each where it stands and faces, and a door's transition;
- `originals`: an import's original objects (by their `ls_orig` mark), each where it stands, with its size and a placeable's tilt;
- `others`: how many objects the toolset had placed;
- `tiles`: a hash of the tile list, by which the workspace knows its export again.

The same summary of the module's current ARE and GIT is "theirs"; the companion's `area.json` is the editor's side at the export,
and the workspace's working copy (or the companion's, when the workspace has none) is "ours".

- A setting or a light and fog value that differs between the summaries changed in the toolset: the working copy takes it.
- A thing the toolset moved or turned: the working copy's thing takes its place and facing. One it resized or tilted takes
  its size and tilt.
- A thing the toolset raised or lowered by more than 1 cm: the working copy's `raise` changes by as much. One it moved sideways it
  also put on the ground there, so its raise is read against the ground of the last export (the workspace's `exports/<name>.json`),
  and a height within what the walkmesh and our samples differ by there (2 cm, more on a slope, 25 cm more on an imported tile)
  is no raise. Without that export at hand, or in one from before heights were kept, the raise stays as it was. An object-mode
  placeable's `lift` follows the same rules.
- An import's original object the toolset raised or lowered where it stood: the editor's edit of it takes the `raise`, over the
  object's own height, whether or not the editor had raised it. The export marks a raised one with how far (`ls_raise`), so the
  next export knows its own height again.
- An import's original object the editor sized or tilted, sized or tilted in the toolset: the editor's edit of it takes the
  toolset's size and tilt (a clash when the editor changed them too since the export). One the editor never sized is left to
  the export, which keeps the toolset's.
- A thing the toolset changed otherwise (its tag, scripts, inventory): it is handed to the toolset. It leaves the editor's things
  and the next export keeps it as a toolset object (its mark is taken off), so nothing the toolset did is made again over.
- A thing the toolset deleted leaves the working copy.
- An object-mode placeable the toolset moved, turned or tilted: the working copy's object takes its place, facing and tilt, so the next export
  places it there. One the toolset deleted leaves the working copy.
- An entrance door the toolset moved or turned: the entrance keeps the toolset's place and facing for its door (`door` on the
  entrance), which the export uses instead of the place it works out from the entrance. The editor can't move an entrance, only
  take it out and carve another, which has a new id and no such door.
- An entrance door the toolset linked elsewhere: the entrance takes that link.
- An entrance door the toolset deleted: the entrance stays, marked `door: false`, and the export makes no door for it. The note
  always lists it with Keep mine (`both: false` when the editor hadn't touched the entrance), which brings the door back.
- Objects the toolset placed belong to the module, as before: the export's update keeps them. The editor draws them where they
  stand, from the kept copy or else the installed module (`GET /api/toolset-objects`), and only names them when clicked: they
  are edited in the toolset.

**What the export owns.** Of an object-mode placeable the export writes only its place, facing, tilt, appearance and scale; of an
entrance door only its place and facing, and its transition when the editor sets another. Everything else (tag, name, scripts,
lock and key, trap, plot, inventory, variables, a transition to a waypoint) stays as the toolset left it, at every later export.
Each carries its mark, so the export finds it again under a tag the toolset gave it rather than making a second one.

**Clashes.** Where the working copy also changed the same value or thing since the export, the toolset's still wins, and the clash
goes in the area's `roundTrip` note with the editor's value, which the editor shows on opening; each can be undone there
(`POST /api/round-trip?name=<area>&undo=<n>`), which puts the editor's value back.

## The next export

The module the builder brought back may not be the one in the workspace's `modules/` (another machine, a team's repository). So
the merge keeps the module's ARE and GIT as it found them (`exports/<name>.toolset/`); the next export puts them into the
installed module's area first (making the module from the new one when there is none), takes the marks off handed-over things,
and then updates it as any re-export does: new tiles, objects following the ground, the editor's own things made again, the
toolset's kept. After a successful export the kept copy goes.

## Not covered

- An object-mode placeable from an export before its mark, renamed in the toolset, reads as deleted there: it leaves the editor
  and stays in the module as the toolset's.
- The door of an entrance taken out in the editor goes at the next export only while it has the tag the engine gave it; one the
  toolset renamed stays, as a builder's door.
- An import's original objects (`originals`) keep the rules they had, but for their size, tilt and raise (above).
- **Keep mine** on a thing handed to the toolset works until the next export; after it, the toolset's copy stays in the module
  beside the editor's.
- Whether the toolset itself keeps the `dat` resource when it saves a module, and writes the editor's things back field for field,
  is not checked here: without the resource the workspace's copy still finds the area, and a thing the toolset rewrote is handed
  to the toolset rather than lost.
- A companion that names imports the workspace hasn't got opens as any area file does: those imports are made again where the
  module still has the area, and said missing otherwise.
