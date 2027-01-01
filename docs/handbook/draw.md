# Draw roads

**Draw** lays a road along a curve you can change later: its points and their handles stay with the area, so you can move the
road, widen it, give it another texture or delete it, and the ground under it comes back. The same curves make
[streams](terrain.md#streams), [lakes](#lakes), [coasts](#coasts), [cliffs](#cliffs), [forest edges](#forest-edges) and
[waterfalls](#waterfalls); **Megalith** places a [stone circle](#stone-circles), **Bridge** lays a [bridge](#bridges)
from one bank to the other, and **Wall** builds a [stone wall, a fence or a hedge](#walls).

<!-- video 03-draw -->

## Draw a road

1. Pick **Draw** (`G`). The panel is Paint's: choose the road's texture or mix there, and at the top its **Width** in metres,
   its **Soft edge**, whether to **Level the ground under it** and, levelled, whether to
   **[Ford the streams it crosses](#fords)**. See [The panel](#the-panel) for the other kinds' fields.
2. Click the ground where the road starts, then at each point along it. The curve runs smoothly through the points.
3. To bend it more, drag as you click: the point gets two handles, and the curve leaves it along them. Drag a point or a handle
   later to move it; the other handle of the point follows, so the curve stays smooth through it.
4. Press Enter (or **Apply**). The road is painted, as one step: Ctrl+Z takes it back.

- **Click on the road** to put a point in it there; drag as you click to move the new point at once.
- **Backspace** takes out the point you last pressed (it is ringed), or the last point when you haven't pressed one. **Escape**
  (or **Cancel**) drops the road without painting.
- The lines on the ground show where the road's middle and edges will be. The paint itself comes when you apply it.
- A road has 2 to 64 points and is 1 to 30 m wide.

## The panel

The ten kinds stay at the top of the panel, as tiles, and **Apply**, **Cancel** and, for a curve you opened, the bin that deletes
it stay at its foot. Between them scroll a line on what to do (its **?** opens this page), the kind's fields and, for a kind that
paints, Paint's textures. A slider beside a number sets it too, once you let it go. Click
the lit tile to go back up to its fields. Every kind lists its fields in the same order,
each with its unit: **Width** first, then the kind's own, then **Side**, then **Soft edge**; its ticks come after them.

| Kind | Fields | Ticks |
|---|---|---|
| Road | Width, Soft edge | Level the ground under it, Ford the streams it crosses |
| Stream | Width, Depth, Water depth, Soft edge | Water, Paint its bed |
| Lake | Depth, Bank, Profile, Floor, Water level, Soft edge | Water, Paint its bed |
| Coast | Width, Depth, Shelf, Sea, Water level, Soft edge | Water, Paint its bed |
| Cliff | Width, Height, Falloff, Rough, Side | Closed outline, Paint its face |
| Forest edge | Width, Spacing, Density, Side | Closed outline |
| Waterfall | Drop | Sound |
| Megalith | Find a placeable, Stone type, Stone count | |
| Bridge | Width, Deck, Style | Rails |

A field that waits on a tick is greyed out until you tick it (a stream's **Water depth**, and a lake's or coast's **Water
level**, on **Water**, its **Soft edge** on **Paint its bed**, a road's **Ford** on **Level the ground under it**), and a
closed outline greys out **Width** and **Side**. Paint's textures show below the fields only when the kind paints: a road, a
stream, lake or coast with **Paint its bed**, a cliff with **Paint its face**. Click a point inside an open road or stream and
**Section from this point** shows under the fields (see [Sections](#sections)).

## Soft edge and level ground

- **Soft edge** fades the road into the ground beside it over that many metres inside its edge, as Paint's Softness does, in
  the game too; with a mix, its patches blend into each other. 0 is a hard edge, which the export smooths as it smooths any
  hard paint; at most it is half the road's width.
- **Level the ground under it** makes the road flat from side to side and lets it rise and fall smoothly along its length,
  following the ground's average. Beyond its edge the ground eases back into the slope over a few metres (half the road's width,
  2 to 8 m). It is off by default, since it changes heights.

## Past the area's edge

A road that runs off the area goes on into the scenery band round it (the ground the game shows past the edge), painted and
levelled the same way. Moving or deleting it gives the band back what was there. A stream whose water reaches the edge goes on into the band
the same way, straight on the way its line ends, its water too ([Streams](terrain.md#streams)). A canvas has no band: there a
stream's water may not reach the canvas's edge.

## Change or delete a road

In Draw, the area's roads show as faint lines. Click one to open it: its points and handles show again.

- Drag its points and handles, put points in or take them out, add points at its end, or change **Width**, **Soft edge** or
  **Level the ground under it**, then press Enter. The ground it leaves gets back what was under it, and the road is laid where
  it now runs.
- **Keep its texture or mix** is ticked while a road is open. Untick it to paint it with the texture or mix chosen in the panel.
- **Delete road** (or the Delete key) takes it away and puts back the ground under it, paint and heights.
- **Escape** leaves an open road as it was.

The [Select](scatter.md#select-several) tool's **Lines** shows every curve and body of water at once, to open or delete one.

## Sections

Part of a road or a stream can have its own width, so a road widens into a square or narrows through a gate, and a stream
opens into a pool. A stream's part can have its own depth and banks too.

![A road widening into a square and back, and a stream opening into a deep pool with gentle banks](../assets/handbook/draw-sections.webp)

1. While a road or a stream is open (being drawn, or clicked to change it), click one of its points inside the curve (not
   its first or last). It is ringed.
2. Tick **Section from this point**. From this point to the next point that starts a section (or the curve's end), the curve
   takes the section's values: **Width**, and for a stream **Depth** and, with Water, **Banks**. They start at the curve's
   own; change them as you like.
3. To end the section, click the point where it should stop and tick **Section from this point** there too, leaving its values
   as the curve's own. Press Enter to apply.

- **Ease** is how many metres the change from the part before takes, centred on the point: the edge curves out (or in)
  smoothly over that length. 0 is a step, a square corner; empty, the change takes as many metres as the width changes,
  2 m at least. An ease longer than the section reaches into the parts beside it.
- **Banks** is how steep a wet stream's banks rise from the water to the ground: metres up for each metre out, 0.25 to 4. 1,
  the stream's own, is 45 degrees; 0.5 is a gentle beach that reaches twice as far.
- A section's width is 1 to 30 m for a road, 1.25 to 30 m for a stream; its depth 0.25 to 10 m. The stream's water stays at
  its one level (a deeper section is deeper water) unless the section has its own **Water** level: then the stream steps
  there, and falls where it steps down a drop of 1 m or more (see [Waterfalls](#waterfalls)).
- A section's **Water** level is a step at its point, never eased. Down a cliff the section cuts a groove its depth deep into
  the face rather than a canyon down to its water, and the first ground past the step stands 2 cm over the water above it, a
  lip that holds it. Put the point at the top of the drop. A step where the ground is lower than the water above it is
  refused: the water would run over it.
- A point that starts a section has a circle round it. Untick **Section from this point** to give that part the values of the
  part before again. Points you put in or take out carry their section with them; a section left on the curve's first or last
  point (when you take the points past it out) starts nothing.
- **Width** at the top of the panel is the curve's own: changing it changes every part without a section of its own, and a
  section keeps its width. A road's **Soft edge** is the same all along, and at most half the part's width.
- Roads and streams drawn before sections have none and stay exactly as they were. The AI tools' `draw_road` and
  `draw_stream` take a `section` (`width`, `ease`, and for a stream `depth`, `bank` and `level`) on any anchor inside the curve.
- Cliffs and forest edges have no sections: Draw doesn't offer them, and `draw_cliff` and `draw_forest_edge` refuse one.

## Paint or shape over a road

A road knows the ground it changed. Work you do over it afterwards is yours: moving or deleting the road leaves it, even when you
painted with the road's own texture. That is paint from any tool (the brush, a mix, soft paint, **Fill a shape**, a dug floor,
a room, a cave entrance), and heights from any tool that moves the ground (raise, lower, smooth, flatten, dig, a ramp, a
heightmap). A chasm opened over a road doesn't change its paint or heights: fill the chasm in and the road is there again.

Where one road crosses another, the one drawn or changed last lies on top. Deleting it shows the road under it again; deleting
both brings the ground back. Delete or move the road underneath and the top one's **Soft edge** blends over what is under it
now.

## Paint a stream's bed

A **Stream** paints nothing unless you tick **Paint its bed**: then Paint's panel shows below, and its texture or mix covers
the bed from bank to bank, dry or under the stream's water. **Soft edge** fades the paint into the ground over that many
metres at the banks (0, the default, is a hard edge; at most half the width). The stream owns that paint as a road owns its
own: moving, reshaping or deleting the stream puts back the ground's paint where the bed was, and paint any tool lays over the
bed afterwards is yours and stays. A road drawn across a painted stream lies on top of it. Open a painted stream and **Keep its
texture** keeps its paint; untick it for the one chosen in the panel, or untick **Paint its bed** to take the paint away. See
[Streams](terrain.md#streams) for the bed itself.

## Roads across streams

Roads and streams stack their heights as they stack paint: each is laid over the ground beneath it, in the order you drew
them, and changing or deleting one lays the ones over it again over the ground as it now is.

- A stream with water cuts through a road with **Level the ground under it** that crosses it, whichever you drew first: the
  road levels as it would without the stream on either side, and the stream's bed, paint and water run on through it at
  the stream's one level. Tick **Ford the streams it crosses** to cross at wading depth instead (see [Fords](#fords)). Where
  the water would run out along the road past the stream's banks, the road isn't drawn and Draw says so: lower the stream's
  water, or cross where the ground is higher.
- A road drawn across a dry stream (one with no water) lies on top of it, its paint over the bed's paint and, levelled, its
  ground over the bed. It keeps the level it would have without the stream, so it crosses flat: a causeway filling the bed
  under it. Within the stream's bed and banks its sides drop straight to the bed at 45 degrees, so a road 5 m above the bed
  stands on faces about 5 m long, the bed running right up to their foot on both sides. Outside the stream the road eases
  into the slope beside it as anywhere else. The faces are the road's built embankment: they take the road's texture or mix,
  and its soft edge fades into them rather than into the bed.
- A stream you move or reshape keeps its place in the stack: a dry one under the roads drawn over it, so the road levels
  again over the new bed; one with water over the levelled roads it crosses, cutting them where it now runs. A dry stream
  drawn after a road lies on top of it and cuts through it; move the road (a road you change comes on top) to lay it over the
  stream again.
- Deleting the road shows the stream's bed, paint and water beneath it. Deleting the stream lets the road level over the
  ground again, as if the stream had never been there.
- Heights you change by hand over either stay yours, as everywhere else in Draw.

## Fords

A levelled road is cut through by the streams with water it crosses, so it can't be walked across there. Tick **Ford the
streams it crosses** (with **Level the ground under it**) and the road dips through every stream it crosses instead, at
wading depth, and the stream's water runs on over it.

- **How deep.** Over a stream with water the road lies 0.3 m under the water, or on the bed where the bed is shallower: wading
  depth, which the export walks, as it walks any water up to 0.5 m deep (deeper water is closed unless the export's **Deep
  water** says otherwise). Over a dry stream it lies on the bed, following the bed's fall along the stream, so the bed runs
  on over it without a lip on its low side.
- **Ramps.** From the stream the road rises 1 m for every 4 m along it (about 14 degrees) until it meets the level it would
  have anyway, so a ford reads as a dip in the road. Beside the dip the ground eases into the slope as beside any levelled
  road, in the bed too, so the bed meets the road without a wall. Off the stream's bed the ramp and its sides never lie below
  the water, and stand a little clear of it (up to 0.1 m, never higher than the ground was); the bed is left as it was where
  its water is shallower than the road would be. So the water keeps the stream's own outline across the road, at its width,
  and its edge runs on across the road where the stream's own was, without a step at the road's sides.
- **Pools.** Where the road crosses a section deeper than wading (a pool), the road fills the bed under it up to wading depth,
  its sides dropping to the pool's floor at 45 degrees and painted as the road, as a causeway's are, and the pool beside it
  keeps its depth.
- **Paint.** The road's texture or mix goes on through the water, over the bed's paint; the bed's paint shows either side.
- **Either order.** A stream drawn across a ford goes under it in the stack, so the result is the same whichever you draw
  first. Moving or reshaping the stream lays the dip again where it now crosses; a stream moved off the road leaves the road
  level there again. Untick **Ford the streams it crosses** and the road crosses as a causeway again.
- The AI tools take it as `draw_road`'s `ford` (with `level`).

## Lakes

**Lake** cuts a lake's bed inside a closed outline. Click points round its shore (3 at least); the outline runs smoothly
through them and back to the first. Enter cuts it.

- **Depth** (0.25 to 10 m) is how deep it is at its deepest. The bed falls from the shore by its **Profile**:
  - **Smooth bell** (the default): a gentle shore, deepest only at the middle, however broad the lake.
  - **Steep bank**: the shore drops to full depth within about a fifth of **Bank**; the rest is a flat floor.
  - **Bell, flat floor**: the smooth bell, but no deeper than **Floor** (0.25 to 10 m): a flat floor in the middle.
  - **Bowl**, **Shelf** and **Flat**: fixed curves over **Bank** metres from the shore. Shelf has a shallow ledge, then a
    drop; Flat drops within a fifth of Bank.
- **Bank** (0.1 to 100 m) is how far in from the shore the bed falls: shorter is steeper. A narrow lake fits the bell and the
  steep bank to its real inside, so it still reaches full depth along its middle.
- The panel shows the lake's cross-section through its deepest, in metres, as you draw. Blue dots on the ground show where it
  will cut and how deep, pale where shallow, dark where deepest. Nothing is cut until Enter.
- Dry, the bed follows the ground. With **Water**, it is cut below the **Level** and holds water to it, and its banks slope up
  to the ground above the water, as a stream's do. The level starts at the lowest ground round the shore.
- It follows a stream's rules: the ground only goes down; it isn't cut when its water would spill or reach the area's edge
  (a lake has no band to run on into), when it would stand higher than a lake, sea or pond it meets, or when its bed would
  cross a chasm;
  water it meets at its own level joins it ([Where water meets](#where-water-meets)); ground you changed by hand since stays yours; a
  levelled road drawn over it lies on it as over a stream ([Roads across streams](#roads-across-streams)), or fords it.
- **Paint its bed** paints the inside with Paint's texture or mix, fading in from the shore over **Soft edge** metres (up to
  10 m).
- A lake may be as large as the area holds, with room round it for its banks.
- Click its shore in Draw to open it: move its points, change its fields, or delete it.

## Coasts

**Coast** cuts a sea bed beside a shore line: click points along the shore, Enter cuts it.

- **Sea** is the side the sea is on, left or right as you walk the line from its first point. The line is the shoreline:
  the land side stays as it is.
- Out to sea, a shallow **Shelf** (at least 0.625 m, and 0.625 m less than the width) falls to a fifth of **Depth**, then the
  bed falls on to the full **Depth** (0.25 to 10 m) at **Width** (1.25 to 100 m) from the shore. **Width** is where the floor
  reaches full depth, not where the sea stops: past it the sea holds that depth on out to the area's edge, as a sea does,
  rather than ending in a wall. It stops sooner only where it meets other water or a chasm, and at the line's ends. A coast
  saved before its sea ran on keeps the bed it was cut with until you change it with Draw.
- Past each end of the line the sea bed eases back up to the land over the shelf's width, all the way out, a rounded end with
  no step, in the area and in the band alike. Turning **Sea** the other way cuts the other side.
- A coast may not cross or touch itself. It may be as long as the area holds: a coast from one side of a 32 by 32 area to the
  other is one line, and on a canvas its sea runs on to the canvas's edge.
- The cross-section (shore on the left, sea to the right) and the blue dots show it before Enter, as a lake's do. While
  you drag a point of a lake or coast that takes long to work out, the dots are a rough look that keeps up with the
  pointer; the exact ones follow when you let go.
- Dry, or with **Water**, as a lake.
- It runs on past the area's edge into the scenery band round it, as roads and cliffs do, so no wall shows at the edge: the
  band's sea bed follows the same profile out to the coast's width, then carries straight on as deep as it got, and stops
  where the sea inside the edge stops. Past an end
  that reaches the edge, the shore opens out the further the sea goes from the area, curving away from the line, so the band
  holds open sea rather than a channel the coast's length. Its water may
  reach the edge, unlike a stream's or a lake's (that is what a sea is), and runs on over the band past it. It still may not
  spill: landward past its shore, into other water or into a chasm, in the area or in the band. Changed with its water in, it
  needs no draining first.
- It follows a stream's and a lake's rules in everything else: roads, paint, hand changes, undo. Undo works for it while
  sharing live too, however large it is: one too large to send as a change is undone by sending what it was, which each
  builder's editor cuts again, so a change someone else made to it since stays (a coast another builder has changed since is
  not taken away), and a coast put back keeps its place among the curves and its layer.

## Where water meets

Streams, lakes, coasts and the Water tool's ponds join where their water meets, whichever you draw first.

- **At one level** they are one water: a stream runs into a lake, a side stream into a main one, two streams cross, all with
  no seam.
- **A stream higher than the water it meets steps down to it.** The end of the stream in and beside the lower water becomes
  its mouth, at that water's level, and the bed rises in a low sill (2 cm over the stream's water) right above it, so the
  stream keeps its own water up to the lip and falls over it. A drop under 1 m is rapids (Ambience Fill puts its rapids
  there); from 1 m it is a [waterfall](#waterfalls), with spray at its foot. Two streams crossing at different levels: the
  higher steps down into the lower on both sides.
- **A stream lower than the water it reaches is backed up by it**, an estuary: the lake's, the sea's or the pond's water (or
  the main stream's, for a side stream ending in it) fills the stream's bed as far as the bed lies under it. A dry bed
  reaching a lake fills too. A lake or a coast is never backed up, nor steps down: one that would meet a lower lake,
  sea or pond isn't cut.
- **A pond** the Water tool floods in a hollow that touches a stream's or a lake's water takes that water's level.
- **Taking one away gives back only what it cut.** Delete the lake and a stream that ran into it keeps its own water above
  its sill and ends in a dry bed; delete the stream and the lake keeps its own shore. Undo puts both back exactly.
- On a canvas, a stream crossing from one piece into the next lines up on both sides when the canvas is cut into areas and
  published, mouths and sills included.

## Cliffs

**Cliff** raises the ground beside a curve, drawn as a road is: click its points, drag to bend them, Enter raises it.

- **Side**: the ground to the left or the right of the line as you walk it from its first point, raised by **Height** within
  **Width** of the line (1 to 100 m). The line is the top of the cliff's face. The face runs down and out from it across a
  quarter of its height (at least about a metre): a 7 m cliff's face is 1.75 m across, about 76 degrees. A face from one ground
  sample to the next, as it was, came out in stair steps and notches along its top in the game. Its lowest sample's width
  rises faster than the rest, so the face stands up from the ground: rising evenly, a cliff drawn along the grid had a gentler
  shelf a metre up its whole length, which the game drew as a pale line along its foot.
- **Falloff**: behind its top the raised ground eases back down over this many metres. Left
  empty, it is three times the height: a slope you can walk (about 27 degrees at its steepest), so a line cliff reads as one
  face with ground running back from its top. That slope reaches as far as it needs, past the width if the width is shorter.
  A short falloff makes the back a second steep slope, a raised slab; 0 makes it sheer, a second face. **Both** raises both
  sides, half the width each: a ridge, easing down on each side. A ridge whose sides are steep (a falloff under one and a half
  times its height) has them as faces: each rises from its foot as a cliff's face does and rounds over into a rounded crest,
  so it isn't a knife edge, and its foot stays where the width puts it. Its crest is rounded rather than flat: a flat strip a
  metre or two wide along its top was walkable ground the game's paths found winding. Low at its ends, its sides stay even:
  rounded there too, their lower part was steeper, and the game's paths had to go further round them.
- **Ends**: a line cliff comes down to the ground over twice its height at each end (at most half its length), whatever its
  falloff, so its top falls no steeper than about 37 degrees. A ridge comes down over one and a half times its height, so a
  short one keeps a level crest between its ends rather than rising to a peak. Its face, or a ridge's sides, lie back as it
  gets lower, and its roughness fades, so the low end is a grass slope (a ridge's a rounded nose): the cliff dies into the
  slope. **Paint its face** thins out over an end, from about half its height down to about a quarter, the foot of the face
  first, blended into the ground's paint, so the rock ends in a taper; under that it is grass, whatever its falloff and
  however its line lies across the ground's grid. Cut off at one height, the rock ended in a straight edge square across the
  face with the slope going on below it in grass; left to the steepness alone, it ran down to a third of its height on some
  cliffs, which read in the game as rock running to the ground.
- **Height** is 0.25 to 50 m; below zero it lowers the side instead, a step down.
- **Rough** (0 to 1, 1 unless you change it) makes the top edge wander and dip, so the face isn't one smooth wall: it is
  steeper in some places than others. The cliff's foot keeps to the line, so the ground beside it stays easy to walk. The same
  cliff comes out the same every time; 0 gives a smooth, even wall.
- **By the area's edge**: a line cliff that would leave a strip of ground less than 5 m wide between itself and the area's edge
  runs on to the edge instead, as the game's paths can't use a strip that narrow: its top runs to the edge where a steep back
  would, and where its face looks onto the edge, the ground below it is raised too, so the face lies past the edge. A walkable
  back is left as drawn. A closed outline keeps the shape you drew, near the edge too: running a plateau on to the edge
  changed its outline into a neck and a step at its corner.
- **Closed outline**: the points go round an outline instead, and its inside is raised, a plateau. Left empty or 0, its face
  runs out from the outline as a line cliff's does; with a longer **Falloff**, the ground rises from the outline over that
  many metres inward. Side and width don't apply. A closed outline has 3 points at least, and the curve runs smoothly round
  them, so four clicks make a rounded square.
- **Paint its face** paints the cliff's face (the ground it made steeper than 45 degrees) with Paint's texture or mix, every
  corner of it, so no grass runs down into it.
  The slope behind its top isn't painted, steep or not; a sheer back or a plateau's slope is a face and is, and so are a
  ridge's sides wherever they are steep (any falloff under one and a half times its height), its ends as a line cliff's. The
  cliff owns that paint as a road owns its own.
- A cliff that runs off the area goes on into the scenery band, raised the same way.
- Click a cliff's line in Draw to open it: move its points, change its side, height, falloff or roughness, or delete it. The ground it
  leaves comes back, except where you changed a height since with any tool: that stays yours.
- A cliff stacks its heights as roads and streams do (see [Roads across streams](#roads-across-streams)): drawn over a
  levelled road or another cliff, it raises them with the ground; a road levelled or a stream cut over a cliff lies on it. A
  cliff you change keeps its place in the stack, as a stream does: the roads and streams drawn over it are laid again over
  the ground as it now is.

## Forest edges

**Forest edge** plants trees (any placeables) along a curve, drawn as a road is. The trees are the ones you picked in
**Scatter**: its mix of models and their shares, its **Smallest** and **Largest** sizes, **Blocks walking**, and **Not on steep
ground or water**. Pick them there first, then come back to Draw.

- **Side** and **Width**, as a cliff's: the trees stand in that strip beside the line, or on both sides. With **Closed
  outline** they fill the inside of the outline.
- **Spacing** (0.625 to 20 m) lays a grid of cells over the area, fixed to the area's metres. Each cell holds one tree at most,
  set off the cell's middle a little and turned at random. **Density** (0 to 1) is how many of the cells hold one. A new forest
  edge picks its own random pattern; drawn again over the same ground, it puts the same tree in the same cell.
- No tree stands in water, in a chasm, or within half a cell of another object.
- A forest edge owns the trees it planted. Open it (click its line) and press Enter to plant it again where it now runs: its
  trees are taken away and planted anew. **Keep its trees** keeps its own models; untick it for Scatter's mix as it is now.
  **Delete forest edge** takes its trees away.
- A tree you moved, turned, resized or changed since (with Place, or any other tool) is yours: it stays where you put it when
  the forest edge is changed or deleted, and new trees keep clear of it.
- A forest edge plants at most 4,096 trees: space them further or lower the density for a larger one.

## Waterfalls

Water falls by itself wherever it spills over a drop into water at least 1 m lower: a pond over a cliff into a pool, a stream
stepping down (a [section](#sections) with its own **Water** level, or a stream running into lower water: [Where water
meets](#where-water-meets)), a cascade of pools down ledges. The editor shows each fall
as a sheet; the export makes it a moving curtain of white water tinted by the area's water colour (see
[Atmosphere](atmosphere.md)), foaming at its lip and its foot, seen from in front and behind, with spray at its foot and the
game's waterfall sound.

**Waterfall** pours one where nothing else would: over a dry cliff, from a spring, down a wall into a gorge.

1. Click points along the lip, the top edge of the drop: the line's length is the fall's width. Enter pours it.
2. It falls to the lower side of the line, down to level ground, or as far as **Drop** (empty: to the ground). It needs a drop
   of 1 m or more; along a stretch of the line where the ground doesn't fall away, nothing falls.
3. **Sound** puts the game's waterfall sound along its foot, one every 5 m or so, at most four: the small one, or the large one
   for a fall 4 m wide or 8 m high. The higher the fall, the further it is heard, to 40 m. Untick it for none.

- Click its line to open it: move its points, change its drop or sound, or **Delete waterfall**. Ctrl+Z takes it back.
- A waterfall changes no ground or paint: it is only its line.
- The sound of every fall, found or drawn, can be turned off for the area: Export's **Waterfall sounds**. A waterfall
  sound you place yourself (Things) stands for any of the fall's own within 3 m of it; other sounds, birds or wind, don't.
- On a canvas, a waterfall goes with the piece its lip is in; one whose lip crosses a cut is refused when the canvas is cut.

## Stone circles

**Megalith** places a ring of standing stones, or of any placeable. It came from ajh-finux's fork.

1. Type a word under **Find a placeable** (it starts as "stone") and press **Search**; pick one in **Stone type**.
2. Set **Stone count**: 3 to 64.
3. Click the circle's centre, then a point on its rim: the first stone stands there, the rest evenly round the ring, each
   turned along it. A preview shows the ring and the stones; drag the centre or the rim to change it.
4. Press Enter (or **Apply**).

- The stones are placeables, as Things places them, and one [group](scatter.md#groups) called "Stone circle": a click on
  one selects them all in Select, to move or turn the circle as one. Ctrl+Z takes the stones and their group back together.
- Placeables are ticked in the **Show** menu as the stones go down, so they stay in view outside the Things tool.
- The circle must stay inside the area, every stone on ground (not over a chasm), and the stones at least 0.5 m apart.
- It isn't a curve: once placed, change the stones with Select or Things, not by opening the circle again.

## Bridges

**Bridge** lays a bridge across a stream, a gully or a chasm: a deck you walk over while others walk under it.

1. Set the bridge's **Width** (2 to 10 m; under 4 m creatures can't pass each other on it, and large ones may not fit),
   **Deck** height (leave it empty for level with the higher bank), **Style** and **Rails** (and a stone arch's **Arches**).
2. Drag from one bank to the other, from the middle of one end to the middle of the other. The bridge is laid as you let go,
   as one step: Ctrl+Z takes it back. The 3D view shows it as the export will build it.

- **Wood planks**: a plank deck on two beams, standing on pairs of posts wherever the ground is more than about 0.6 m under it
  (never in a chasm), with rails along both sides. **Stone arch**: a cobbled deck on a masonry arch over the low ground, its
  feet in the banks, with low parapets. **Arches** (1 to 8) sets it on that many arches side by side, for a long bridge over a
  river: a pier between each two, standing in the ground with a pointed cutwater on each side, and each arch beside a pier
  springing from the pier's top, with room to walk under it. A pier over a chasm has nothing to stand on: it is left out and
  the arches beside it are one. **Rope**: wood slats on two ropes hung from a pair of posts at each bank's edge, with
  rope handrails. Over the banks it lies on the straight line between its ends; between their edges (the last places the
  ground is within half a metre of that line) it sags about a twelfth of the span in the middle (2 m over 24 m), less where the
  ground or water under it is within half a metre of that, or where its ends would be steeper than a ramp, so it stays
  walkable. Its ends are always at the banks: **Deck** is greyed out. All three use the game's own textures, so they need
  nothing installed.
- **Textures** below the fields changes the colour of a style you like: each part of it (a plank bridge's **Deck** and **Wood**,
  an arch's **Paving** and **Stone**, a rope bridge's **Slats**, **Rope** and **Posts**) shows its texture's swatch and name.
  Click one to pick another from thumbnails of the game's and the haks' textures, those the part is likely made of first
  (planks and woods for slats, ropes for rope); type in its search box for others. **×** puts the style's own back. The export
  builds the bridge in those textures, so a hak's needs that hak in the module. A kit's pieces keep their own.
- The deck's texture is laid along the bridge, round its bends, with its boards across it whichever way the bridge runs: the
  Landscaper reads which way a texture's boards run in its picture. **Turn** beside the deck's texture lays it the other way,
  for a texture it reads wrong or a deck you want with its boards along it.
- **Footsteps** is the deck's walkmesh surface, which sets the sound of feet on it: the style's (wood for planks and rope,
  stone for an arch, a kit's own, unless the server sets others with `LANDSCAPER_BRIDGE_SURFACES`; see
  [Configuration](../CONFIGURATION.md)) or any of the game's walkable surfaces (`surfacemat.2da`, with a hak's rows).
- **Age and growth** makes it old, as it does [a building](scatter.md#age-and-growth). **Wear** stains it and breaks it: boards gone or
  snapped and rails off or hanging on a plank bridge, slats and ties gone on a rope one, stones off an arch's parapets. **Moss**
  grows most beside the trodden middle of the deck, **Ivy** climbs in from the banks. **Reshuffle** breaks and grows it another
  way. Creatures cross it as before, however worn. A kit's pieces take the stains, moss and ivy.
- The deck ramps up or down from each bank to its height, so creatures walk on and off it; a deck higher than the bank needs
  room for its ramp. (A rope bridge hangs instead.)
- **Bends**: on an open bridge, Shift+click its deck to add a bend point there, and drag it to bend the bridge round a rock or
  along a gorge; it bends in a smooth curve through each one, its posts, arch, piers, ropes or a kit's pieces following it.
  Shift+click a bend point to take it away. Up to 16; a bend tighter than the bridge is wide is refused (its middle stays at
  least half its width and a metre from the inside of each bend). Moving or turning the bridge takes its bends with it;
  moving an end leaves them where they are.
- Click a bridge to open it: drag either end, or the deck to move it whole; change its fields and they apply at once. **Delete
  bridge** (or Delete) takes it away, **Escape** closes it. Every change is one Ctrl+Z, and is shared in a live session.
- An open bridge has a placed model's keys and handles ([Place](scatter.md#place)): `G` or the arrows move it, `R` or the ring
  turns it round its middle, `Q` and `E` turn it 15 degrees, `S` or the corner box sets its width, and `H` or the upward arrow
  its deck height. Type a number for an exact value: degrees, or metres for the width and the deck. A rope bridge has no deck
  height, and a kit sets its own width. While you move or turn it, the outline shows where it will be built; the bridge is
  built there when you let go.
- Laying or moving a bridge takes away what is in its way: small plants, stones and other objects under 1.5 m tall on its
  deck's way (and half a metre beside it) where the deck is less than 2.5 m over them, and larger ones whose foot is under the
  deck and that reach into it. A tree beside it, or a rock well under a high deck, stays, as does what you set on the deck.
  Ctrl+Z puts them back with the bridge.
- A bridge is at least 2 m long (along its bends), and an area has at most 64.
- A server can add bridge kits to **Style**, after the three styles: see [Bridge kits](#bridge-kits).

What the game makes of it:

- Over water or a chasm, or where the ground is less than 0.5 m under it, the deck is part of the tile's own walkmesh.
- Over ground creatures can walk, more than 0.5 m below, its tiles are stacked for the NWNX WalkLayers plugin: a creature on
  the deck walks the deck and one under it walks the ground, and the bank up to a tile past the deck's end goes with both.
  The export says so, and where there is less than 2.5 m of room under the deck. See
  [Bridges in the game](export.md#bridges-in-the-game).
- **Check paths** walks every bridge from bank to bank on its deck; one it can't cross is a warning, with the reason. A deck
  sloping from bank to bank is walked only up to the walkmesh's 50 degrees: steeper, the warning says so. A bridge
  that runs right along the edge between two tiles is not crossed on stacked tiles: move it off the edge.
- The posts (a rope bridge's beside the banks' edges), the arch's low ends, and its piers and their cutwaters block walking
  under them; the rest of the ground under the deck stays open.
- With the game's grass on, none grows where the deck is too low over the ground for its blades (or half a metre beside it),
  so it doesn't come up through the deck.

### Bridge kits

A kit builds bridges of three placeable models: a start piece laid at the first bank, an end piece at the other, and as many
middle pieces between as fit, the middles stretched a little so the whole is exactly as long as the bridge. With **Deck** empty
(no `deck` in the area file), its deck runs straight from one bank's height to the other's; each piece is sheared to follow it,
so its posts and piers stay upright and their feet keep to the slope. With a **Deck** height, it is level there, with no ramps.
It is as wide as its narrowest piece's walkable width: **Width** and **Rails** are greyed out, the pieces being what they are.

Kits are a server's: list them in `bridge_kits.json` in the data folder (`~/.local/share/landscaper`), or in the file
`LANDSCAPER_BRIDGE_KITS` names. None come with the Landscaper. Each entry:

```json
[{
  "id": "oak", "name": "Oak trestle", "axis": "y", "surface": 5,
  "start": { "model": "my_brg_s", "deck": 0.4, "width": 4 },
  "middle": { "model": "my_brg_m", "deck": 0.4, "width": 4 },
  "end": { "model": "my_brg_e", "deck": 0.4, "width": 4 }
}]
```

- `model`: the piece's model (a resref, from the game or a hak), built running along its y axis from start to end, or its x
  axis with `"axis": "x"`, centred across.
- `deck`: the height of the piece's walking surface over its model's origin; `width`: how wide it is walked, 2 to 10 m.
- `surface`: the deck's walkmesh surface (a `surfacemat.2da` row), wood (5) when not given.
- The pieces are baked into the tiles like other baked objects, shadows included, and their own walkmeshes are not used: the
  deck is walked as any bridge's is. An area that names a kit this server hasn't got builds that bridge as wood planks.

## Walls

**Wall** builds a dry-stone field wall, stone by stone, along a line you click, or a [fence or hedge](#fences-and-hedges).

1. Set the wall's **Style** and its **Height** (0.6 to 1.8 m; some fences and hedges can be higher).
2. Click the ground where the wall starts, then at each point along it. The wall curves smoothly through the points.
3. Press Enter (or **Apply**) to build it, or click the first point to close it in a ring, for a fold or a garden. The 3D view
   shows the stones the export will build. Ctrl+Z takes it back.

- **Coursed** is squared stones in rows under a coping of stones on edge, **Broad** or **Pointed**. **Rough** is weathered rubble
  with loose stones along an uneven top, as in the Yorkshire Dales.
- Click a wall to open it. Drag it to move it, or drag one of its points. Shift+click the wall to add a point, Shift+click a
  point to take it away. Its fields apply as you change them, and **Reshuffle** lays the same wall with different stones.
- **Delete wall** (or Delete) takes it away, **Escape** closes it. Every change is one Ctrl+Z, and is shared in a live session.
- A wall follows the ground, and follows it again when you shape the ground under it. It moves nothing out of its way: clear
  plants and stones from its line yourself.
- A wall that turns too tightly for its stones is refused, with the reason. Move its points further apart, or make the point a
  [corner](#corners-and-junctions).
- Creatures can't walk through a wall: give it a [gate](#gates-in-a-wall) where a path crosses, and in a fold.
- The ground inside a closed ring without a gate can't be walked on at all, as nothing can reach it: a creature placed there
  appears outside.
- Players download the stones with the area: about 8 MB for each 100 m of coursed wall, and a little over half that for a
  rough one.

### Fences and hedges

Pick one as the wall's **Style**. Everything else here is the same for them: curves, corners, rings, gates, and creatures can't
cross them.

- **Post and rail** is split rails between posts: two rails on a low fence, four on a high one. **Picket** is pointed pales, their
  posts on the right of the line as you draw it. **Wattle** is rods woven between stakes.
- **Zigzag rail** is split rails stacked across each other's ends, left and right of the line by turns, with no posts: a frontier farm's.
  **Buck and rail** is poles on pairs of crossed legs, for ground too rocky or frozen to dig, most of its poles on the left of the
  line as you draw it. Both are about 1 m across and block as wide a strip.
- **Dead hedge** is cut branches, twigs and a few withered leaves piled between two rows of stakes. It is made of wood, so it takes a
  fence's looks.
- **Clipped hedge** can be up to 2.5 m high, over anyone's head, for a maze or a garden nobody sees into.
- **Wrought iron** is thin bars with spear heads between knobbed posts, for a graveyard, a manor or a town garden. It can be up to 2.5 m
  high. All its gates hang on stone pillars.
- **Palisade** is round logs sharpened to a point, set side by side and tied to two rails on the right of the line as you draw it,
  for a fort, a camp or a village's stockade. It can be up to 3 m high, and starts at 2.6 m. Its gates' posts stand as tall as its
  logs; its own gate is **Stockade** ([Gates in a wall](#gates-in-a-wall)).
- **On a low wall** (iron only) stands the fence on two courses of dressed stone under a flat coping, 45 cm high. **Height** is the two
  together, 1 m at least. The stone ages with the iron: **Wear %** darkens it, chips it, shifts its slabs, brings moss and lichen
  and stains it with rust. The gates' pillars age too.
- They stand on the ground as it runs: posts stand closer where it rises, dips or the line bends.
- **Wear %** makes a fence lean, takes rails and pales off it and breaks others; a wattle fence loses its top rows, a zigzag its
  top rails, a palisade some of its logs, and a dead hedge sinks. It lets a clipped hedge grow ragged. Iron
  rusts, first near the ground and where its bars meet the rails, and some of its bars bend or go missing. **Moss %** grows on
  timber too, but not on a clipped hedge, and under an iron fence only on its low wall.
- One drawn into a stone wall ends at the wall's face, and a fence at a hedge's. Fences that meet are left whole; the low
  walls under two iron ones are joined.
- For players, post and rail is about a tenth of the download of a coursed wall as long, as are zigzag and buck, picket and wrought iron a
  seventh, a palisade a fifteenth and a clipped hedge a fifth. Wattle, with its hundreds of rods, is about a third, and a dead hedge a
  little under half.

### Stone, wood and leaves

Under **Stone**, **Wood**, **Iron** or **Leaves**, choose what the open wall, or the next one you draw, is made of. The style's own is the first
picture.

- The ready-made looks are the game's own textures: dark stone, slate, limestone, sandstone, red stone and lichened stone; dark,
  silver, red-brown, birch and whitewashed timber, or timber with its bark on; black or white
  painted, brown, weathered or verdigris iron; and olive, grey-green, light green, ivy, brown and autumn
  leaves.
- Rust shows through paint in patches as **Wear %** goes up. The low wall under iron keeps its own stone.
- **Other…** finds any texture of the game's or your haks' by part of its name. For a hedge it shows only those with see-through gaps
  between their leaves.
- **Bright %** makes the wall darker (down to 40) or lighter (up to 160) when the texture is right and only its shade is wrong. Moss and
  weeds keep their own colour. Its brightness changes only textures that have no material of their own (an `.mtr` file), as nearly
  all of the game's do.
- Another look moves no stone. Changing a stone wall to a fence or a hedge goes back to that style's own.
- The gates themselves keep the game's look. Their posts are of the wall's stone or the fence's wood.
- An area that names a hak's texture you don't have still opens and exports: that wall is made of its style's own, and the export
  says so.

### Corners and junctions

- **Corners at its points** makes the wall turn at once at every point instead of in a curve, as a square garden or a house plot
  does. Tick it before you draw, or with a wall open.
- For one corner, click that point of the open wall, then **Corner**. While you draw, **Corner** is about the point you laid last.
- A coursed wall's corners are bonded with cornerstones, long and short by turns, under one coping stone. A rough wall's are
  rounded a little.
- A corner can turn by up to 120 degrees, and needs about a metre of wall before the next one, the wall's end or a gate; a
  sharper corner needs more.
- **To join a wall to another**, end it on that wall: click beside or on the other wall as you draw, or drag an end there. Within
  0.9 m the end goes onto it, and the wall is cut off at the other's face. Put on the end of the other wall, it sits flush
  with that end and makes a corner of two walls.
- Two walls that cross are joined where they do: the one drawn later is cut off on each side of the other. They can differ in
  style and height; what is higher runs on over the lower one.
- Move or bend a wall and the ends joined to it go with it, in the same step.

### Wear, moss, soil, weeds and ivy

- **Wear %** breaks a wall down as the years do: its top slumps here and there, coping stones go missing, and fallen stones lie in
  the slumps and at its foot. At 30 it is an old wall someone still looks after, at 100 half of its height is gone in places.
- It stays whole at its ends, corners and gates and where walls join, and creatures can't cross even the most worn one. For
  a way through, add a **Gap**.
- **Moss %** grows moss on it in patches, most on top of the stones and near the ground. It costs players no
  more than one small shader in `ls_textures.hak`. An export rebuilds that file; NWSync or your hak download needs the new one.
- **Soil %** lays dark, damp soil on the ground along its foot, uneven at its edge, and splashes some up its lowest stones or posts.
  Any style can have it. 100 m of stone wall is about 0.3 MB more for players to download with it, a fence a tenth of that.
- **Weeds %** grows the ground cover's grass, weeds and a few wild flowers at its foot, on both sides, in patches: about 30 suits a field
  someone keeps, 100 one nobody does. They don't block walking, and leave gateways clear. 100 m is about 0.4 MB more to download at 30,
  1.2 MB at 100.
- **Ivy %** grows ivy up it from the foot, on both faces: a few clumps at 30, over the top in places at 60, nearly all of it covered at 100.
  Any wall or fence can have it, but not a hedge. It is the game's own ivy, and it doesn't block anything the wall doesn't.
- **Reshuffle** moves the slumps, the moss, the soil, the ivy and the weeds as well as the stones.

### Gates in a wall

1. Click a wall to open it, then a kind under **Gates**: **Field** (a pair of barred farm gates, 3.7 m wide), **Garden** (a
   boarded gate with an arched top, 2 m), **Iron** (a pair of iron gates taller than the wall, 2 m), **Stockade** (a pair of leaves of
   sharpened logs, 2.4 m high and 3.7 m wide, for a palisade) or **Gap** (a way through 2 m wide with nothing in it).
2. Click the wall where it goes: its opening lights in yellow under the pointer, or red where it doesn't fit.
   The wall ends on either side of it, with a post at each side of a gate: stone in a wall, timber in a fence or a hedge, where
   only **Iron** hangs on stone.

- Click a gate of the open wall to choose it. Drag it along the wall, pick another kind to change it, **Other way** opens it to
  the other side, and **Delete gate** (or Delete) closes the wall again.
- A gate needs 1.2 m of wall on each side and a fairly straight stretch.
- A gate follows the slope it stands on, up to 20 degrees, between upright posts. On steeper ground one end stands off it:
  [flatten](terrain.md) the ground under it first. An area exported before this takes it on its next export.
- **Stockade** is a door the Landscaper makes, in the shared texture hak. The module's `doortypes.2da` needs a row for it,
  once: `Model` `ls_palgate_01`, `TemplateResRef` `nw_door_ttr_07`, `StringRefGame` 5349, `BlockSight` 0, `VisibleModel` 1,
  `SoundAppType` 0. Until it has one, an export with a stockade gate stops and says so. In a palisade over 2.8 m high a beam
  crosses over the gate, with sharpened logs on it up to the palisade's top.
- The other gates are the game's own, so players download nothing more for them. In the module each is a door, tagged
  `<area>_w<wall>g<gate>`: lock it, give it a key or a script in the toolset, and it keeps them when you export again. Creatures
  open one that isn't locked by themselves; a player clicks it.
- **Check paths** walks through every gate from all round it. The game joins its 10 m tiles only at a few points along their
  edges, so a gate can stand where its pathfinding misses it: the check then names it, with a red marker. Slide it a metre or two
  along the wall and check again.

## Layers

**Layers**, at the foot of the Draw panel, sorts the curves (roads, streams, lakes, coasts, cliffs, forest edges, waterfalls)
and the [underlay](terrain.md#start-from-a-picture)'s pictures into named layers: a survey traced from a map, the roads of one
plan, the coast of another.

- **New layer** makes one on top; the curve open in Draw goes in it. **Draw into** picks the layer new curves go in (yours
  only: someone sharing the area live picks their own).
- Click a curve to open it, then **+** on a layer's row to put it there, or **Out of layer** to take it out. A curve is in one
  layer at most; one in none is always shown and free.
- The eye hides a layer: its lines and pictures aren't drawn, and its curves can't be clicked open. What they did to the
  ground stays, and the export makes them as any other: hiding sorts your work, it deletes nothing.
- The lock keeps a layer as it is: its curves are drawn but can't be opened, changed or moved to another layer, and it can't
  be renamed, moved or removed until it is unlocked.
- **↑** and **↓** order the layers; **✎** renames one; **×** removes the layer, its curves and pictures staying, in no layer.
- Every change is one Ctrl+Z, and is shared in a live session. Hidden and locked layers are saved with the area.

### Layer files

**⤓** saves a layer to a layer file (`.ls-layer.json`): its name, whether it was hidden or locked, its curves as drawn, and its
pictures. A hidden layer exports whole. **Import layer…** reads one into the open area as a new layer, in one Ctrl+Z: each
curve is drawn here again, with a number of this area's, so it cuts and paints this area's ground. A curve that lies outside
the area, or paints with a texture this Landscaper hasn't got, is left out and the editor says which; so is a picture past the
area or over its 16. A file from a newer editor is refused, naming its version.

## On a canvas

Draw works on a canvas as on an area, every kind. A canvas keeps its layers; its pictures are its own (an area's stay with
the area). The pieces cut from it carry no curves, so no layers. An area made into a canvas keeps its roads and streams, the
roads' parts in its scenery band now the canvas's own ground. They stay with the canvas; its pieces are cut with the paint and
heights they left.

## Notes

- Trees, rocks and other objects standing on the ground move up or down with it when a road, stream or cliff changes it under
  them, as you draw, change or delete the curve; Ctrl+Z puts them back. An object above the ground (on a bridge, hung on a
  wall) keeps its height above it, and a forest edge's trees stay its own.
- **Stream** cuts a bed: see [Streams](terrain.md#streams).
- In a cave or an interior, streams and lakes are cut only into dug floor: the rock stays, so the water stops at the walls.
  Caves have no coasts: a coast runs on into open land round the area.
- **Waterfall** draws a fall's lip: see [Waterfalls](#waterfalls).
- The AI tools have `draw_road` (with `fade`, `level`, `ford` and sections) and `remove_road`, `draw_stream` (with sections),
  `draw_lake`, `draw_coast` and `remove_stream` (for all three), `draw_cliff` and `remove_cliff`, `draw_forest_edge` and
  `remove_forest_edge`, `draw_waterfall` and `remove_waterfall` (see [An AI in the session](mcp.md)).
- Cliffs and forest edges are ported from ajh-finux's regional terrain sections, re-expressed for one area. Lakes and coasts
  are from his water depth profiles.
- Layers and layer files are ported from ajh-finux's authoring layers and layer interchange.

The curves are kept in the area's file (`curves`), and in a canvas's header; an area or a canvas that has none saves exactly as
before. A levelled road or a cliff keeps the heights it changed with it: about 11 bytes in the file for each ground point
(0.625 m apart) it changed. A forest edge keeps its trees' places, and the trees themselves are the area's objects, exported as
any placed scenery is.
