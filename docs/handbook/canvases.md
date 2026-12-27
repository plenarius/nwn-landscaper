# Canvases

A **canvas** is a landscape larger than one area, up to 128 by 128 tiles. You sculpt and paint it as one, then cut it into
**pieces**: each piece becomes one area of at most 32 by 32 tiles, the game's limit, and players walk from piece to piece
through crossings the export makes along the cuts. [The design](../DESIGN-canvas-cut.md) has the whole plan.

## Make a canvas

1. **File → New canvas…**
2. Give it a name of 1 to 7 lower case letters, digits or `_`. Its pieces are named after it: `rivl01`, `rivl02`... A
   canvas's name can't be an area's: pick another when the engine says it is taken.
3. Set its size in tiles, up to 128 each way, and how its ground starts: gentle hills, rough hills or flat.

**File → Open canvas…** opens one again. To start from an area you already have, see
[Make a canvas from this area](#make-a-canvas-from-this-area) below.

## Make a canvas from this area

The open area, with its band and everything on it, becomes a canvas with room round it to grow. The area itself is left as
it is.

1. Open the area and choose **File → Make a canvas from this area…**.
2. Give the canvas a name. The editor offers the area's name cut to 7 characters (`lsplains` becomes `lsplain`); a name the
   area already has is refused, since the area stays.
3. Set **Room round it**: tiles added on each side, 8 unless you change it, 5 at least. The dialog shows the size it makes: a 16
   by 16 area with 8 tiles of room is a 32 by 32 canvas. A canvas is at most 128 tiles each way.
4. **Create** makes the canvas, saves it, and opens it.

![Make a canvas from lsplains: the name lsplain, 8 tiles of room on each side, a 32 by 32 tile canvas](../assets/handbook/canvas-from-area.webp)

What comes along:

- **The area is the first piece**, named as the area, where it was. Exporting that piece builds the same area: the same terrain
  and paint sample for sample, the same water, objects, things, entrances, ambience, lights, settings and atmosphere, and the
  same route check. Published, it replaces the area.
- **Its band** is the canvas's ground round the piece, as far as the band went (5 tiles). Past the band, its outer edge carries
  on outward; shape it as you like.
- **The soft paint's second texture and its weight**, where the area has them.
- **Its tags.** The canvas keeps the area's name as the start of every tag the engine gives, so the area's doors, objects and
  transitions keep their tags, and a link to one of them still works.
- **Settings and atmosphere** stay with the piece; the canvas keeps them, without the area's tag, for pieces cut later.
- **Its [groups](scatter.md#groups)**, but for the area's own imported objects. Each piece cut later keeps the members it holds;
  a group cut down to one member there is no group in that piece.

A cave or an interior can't become a canvas: only an open area grows past its edge. The underlay picture stays with the area.

## Resize a canvas

**File → Resize canvas…** adds tiles to any side of the open canvas, or takes them off with a minus. The small map shows the
canvas as it is (dashed), as it would be, and its pieces.

![Resize rszcv: 4 tiles added west, 8 east and 6 north, from 18 by 18 to 30 by 24 tiles](../assets/handbook/canvas-resize.webp)

- **What is on the canvas stays where it is** on the ground. New room carries on from the ground at the edge, water included;
  shape it as you like.
- **Taking a side in** cuts off the ground past it, with what stands there. The editor lists what goes and asks first. It never
  cuts into a piece: move its cut or take it out in Pieces mode first. A lake or a stream with water that the new edge cuts keeps
  its ground and water, but the Draw tool no longer changes it.
- **Changing the west or south side** moves the canvas's corner, from which the crossings between pieces are numbered. Their tags
  change, so publish the pieces again together, and check scripts that name a crossing.
- **Undo starts again** after a resize. The engine sets the canvas as it was aside with the deleted areas.

## Sculpt

The canvas opens in **Sculpt**. Every sculpting and painting tool works on it as on an area, with undo. It is drawn at full
detail round what the camera looks at and at a quarter of the detail beyond; **Full detail near** turns the full detail off for
broad shaping with large brushes. The ground keeps its full detail either way.

Saves send only the parts a change reached: the canvas is kept in blocks of 16 by 16 tiles, and one stroke across a block's
edge sends two blocks. A save that can't reach the engine waits in the browser and goes with the next open. Two tabs can't
overwrite each other: a save names the version of each block it started from, and is refused when another tab saved one of
them since.

## Cut it into pieces

Click **Pieces** in the top bar. The canvas shows from above, with the pieces on it and their list beside it.

- **Cut:** drag across the ground. Over a gap this makes a new piece. Across a piece it splits it: drag right across it, from
  one side past the other, and the larger part keeps the piece's name.
- **Move a cut:** drag a cut line. It snaps to tile lines, and the pieces on both sides follow. An outer edge moves alone,
  leaving a gap behind it. **Esc** puts the cut back.
- **Move one stretch of a cut:** hold **Alt** and drag a cut. Only the piece you drag from and the pieces directly across the
  cut from it move, not every piece along the line; the map tints them while Alt is held. A piece across that is wider than
  yours moves its whole edge. A gap may open beside the stretch, and a move that would make two pieces overlap is refused.
- **Join:** click a piece, then the one beside it. They must share a whole side.
- **Grid…:** fills the canvas with an even grid, in place of the pieces there. The new pieces keep the names of the old ones
  they cover most of.
- **Make a gap:** takes the selected piece out. Its ground stays on the canvas and still shows in its neighbours' edges, but
  it is never exported.
- **Rename:** the piece's name (its resref prefix, 1 to 9 characters) and its name in the game.

A piece is 3 to 32 tiles a side. A cut or a move that would break that is refused while you drag, and the panel says which
piece and why: "Riverford would be 36 tiles wide; the game takes 32 at most."

While you drag, the panel lists **what moves**: the cave entrances, bridges, walls, placeables, creatures and parts of lakes
or chasms that change piece. Their tags don't change: tags start with the canvas's name (or, for a canvas made from an area,
that area's), not the piece's, so a door or a script that names them keeps working. Something left in a gap is kept on the
canvas but not exported; a trigger or a bridge that a cut runs through is refused at export. A wall, fence or hedge may cross
a cut.

**Undo** and **Redo** in Pieces mode undo each cut change.

## Open a piece

Double-click a piece, or select it and click **Open this piece** (Enter). The piece is drawn at full detail with 8 tiles of its
neighbours round it, dimmed. The dimmed ground is editable: a brush near the cut shapes both pieces, as the canvas is one
landscape. It is also what the piece's edge scenery shows in the game.

The small map at the top right shows the canvas with the open piece lit and its full-detail window; click another piece there
to open it. The crossings along the piece's sides are drawn on the ground once the engine has found them. The status line
gives the place on the canvas and in the piece.

**← Back to the canvas** returns to Pieces mode.

## Check paths

**Check paths** checks the selected piece, and **Check paths (all pieces)** every piece and the canvas as a whole: whether
each piece can be walked into from the start piece through the crossings. A piece with no way in shows **no way in** in the
list.

## Export a canvas

Each piece exports as an area of one module named after the canvas, with 5 tiles of the canvas round it drawn past its edge,
its share of the water, what stands in it, and a transition each way wherever open ground meets open ground along a cut. A
trigger, a cave or a bridge across a cut is refused, saying which. A wall, fence or hedge across a cut is built in both
pieces, stone for stone the same, with each gate in the piece it stands in, and no transition runs through it. The route
check then walks the transitions between the pieces.

**Export to NWN** with a canvas open exports every piece. The box names the piece under way ("rivl02, piece 2 of 5"), its
step and the time left; **Cancel export** stops it and leaves the last export as it was. When it ends, the box lists each
piece's path warnings and whether every piece can be walked into from the start piece. **Check paths** in the top bar checks
every piece the same way, without building. On the command line, `landscaper canvas-export <canvas> [<piece>...]` builds
every piece or only those, and `--check` checks them.

## A piece back from the toolset

Export the canvas, work on a piece in the toolset, save the module, then choose **File → Import…** and pick the piece from your
`.mod`. The canvas opens at that piece, with the toolset's changes on it, and the rest of the canvas is as it was.

- **What comes back:** the things, object-mode placeables and cave entrance doors you moved, turned, raised, resized, tilted or
  deleted there, and the area's name, tag, scripts, weather, music, light and fog. Those settings become the piece's own; the other
  pieces keep the canvas's.
- **What stays in the module:** what you placed in the toolset, and a thing you gave another tag, script or inventory there. The
  Things tool draws them on the canvas, and the next export keeps them.
- **What never comes back:** the ground, and the transitions between the pieces, which every export makes again from the cuts.

**Back from the toolset** lists what came in for each piece, and what couldn't. Where you changed the same thing on the canvas
since the export, the toolset's version is used, and **Keep mine** puts yours back. **Put the canvas back as it was** undoes all
of that import on the canvas; a setting the canvas never had stays in the module as the toolset left it. In **Pieces**, **Back
from the toolset…** opens the list again. Resizing the canvas clears it.

The import refuses a piece, and says why, when it can't be sure of the result:

- Its tiles were changed in the toolset.
- A cut of the piece was moved so that its south-west corner is elsewhere or it is smaller, since the export you worked on.
- The piece came back once already and the canvas hasn't been exported since. Export the canvas, then import the second copy.
- It was exported by a Landscaper from before pieces could come back. Export the canvas again and work on that module.

Import before you export the canvas again: an export puts what you placed in the Landscaper back where the canvas has it.

## Publish a canvas

**Publish to the team…** sends the canvas for review as one request, so the pieces' crossings and edges match.

- **The ticks:** the pieces that changed since the last publish, with why: their own ground, what stands in them, their edge
  scenery showing a neighbour's change, their crossings, their settings, or a corner that moved. Tick more, or **Send every
  piece**.
- **Export again first:** a piece changed since its last export can't be ticked, as it would send ground you no longer have.
  **Export again** exports the canvas; open Publish again after it.
- **Check, then send:** the first click checks the ticked pieces with the review service and their paths across the canvas,
  and lists what it found: neighbours to send too, because their crossings with these aren't live yet; a moved corner (a
  script that names a spot by its numbers no longer points at the same place); a path that doesn't work. None of these stop
  the send; the reviewer sees them. The second click sends. Changing the ticks asks for a new check.
- **No longer on the canvas:** a published piece that was removed or renamed is listed; the reviewer decides whether its
  area goes.
- **Download a package** gives the ticked pieces' module and haks as a zip to add to the module by hand. It doesn't count
  as a publish, so the same pieces stay ticked.
- **Try on dev** puts the ticked pieces on the team's dev server together once the check passed, so their crossings lead to
  each other.
