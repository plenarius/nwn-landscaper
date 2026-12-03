# Draw roads

**Draw** lays a road along a curve you can change later: its points and their handles stay with the area, so you can move the
road, widen it, give it another texture or delete it, and the ground under it comes back.

## Draw a road

1. Pick **Draw** (`G`). The panel is Paint's: choose the road's texture or mix there, and at the top its **Width** in metres,
   its **Soft edge** and whether to **Level the ground under it**.
2. Click the ground where the road starts, then at each point along it. The curve runs smoothly through the points.
3. To bend it more, drag as you click: the point gets two handles, and the curve leaves it along them. Drag a point or a handle
   later to move it; the other handle of the point follows, so the curve stays smooth through it.
4. Press Enter (or **Apply**). The road is painted, as one step: Ctrl+Z takes it back.

- **Click on the road** to put a point in it there; drag as you click to move the new point at once.
- **Backspace** takes out the point you last pressed (it is ringed), or the last point when you haven't pressed one. **Escape**
  (or **Cancel**) drops the road without painting.
- The lines on the ground show where the road's middle and edges will be. The paint itself comes when you apply it.
- A road has 2 to 64 points and is 1 to 30 m wide.

## Soft edge and level ground

- **Soft edge** fades the road into the ground beside it over that many metres inside its edge, as Paint's Softness does, in
  the game too; with a mix, its patches blend into each other. 0 is a hard edge, which the export smooths as it smooths any
  hard paint; at most it is half the road's width.
- **Level the ground under it** makes the road flat from side to side and lets it rise and fall smoothly along its length,
  following the ground's average. Beyond its edge the ground eases back into the slope over a few metres (half the road's width,
  2 to 8 m). It is off by default, since it changes heights.

## Past the area's edge

A road that runs off the area goes on into the scenery band round it (the ground the game shows past the edge), painted and
levelled the same way. Moving or deleting it gives the band back what was there.

## Change or delete a road

In Draw, the area's roads show as faint lines. Click one to open it: its points and handles show again.

- Drag its points and handles, put points in or take them out, add points at its end, or change **Width**, **Soft edge** or
  **Level the ground under it**, then press Enter. The ground it leaves gets back what was under it, and the road is laid where
  it now runs.
- **Keep its texture** is ticked while a road is open. Untick it to paint it with the texture or mix chosen in the panel.
- **Delete road** (or the Delete key) takes it away and puts back the ground under it, paint and heights.
- **Escape** leaves an open road as it was.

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

- A road drawn across a stream lies on top of it, its paint over the bed's paint and, with **Level the ground under it**, its
  ground over the bed. It keeps the level it would have without the stream, so it crosses flat: a causeway filling the bed
  under it. Within the stream's bed and banks its sides drop straight to the bed at 45 degrees, as steep as a wet stream's
  banks, so a road 5 m above the bed stands on faces about 5 m long, and the bed and its water run right up to their foot on
  both sides; a stream that starts or ends a few metres past the road keeps its water there. Outside the stream the road
  eases into the slope beside it as anywhere else. The faces are the bed piled up: a painted bed's paint covers them,
  otherwise they keep the ground's. The water stops against them as at a bank, its edge where the ground meets it, and stands
  at the stream's one level either side. In the rare place where the road's level is below the water (low ground along the
  road pulls it down), the water runs over the road within the stream's banks: a ford. Where it would run out along the road
  past the banks, the road isn't drawn and Draw says so: lower the stream's water, or cross where the ground is higher.
- A stream you move or reshape keeps its place under the roads drawn over it, so you can move it under a road: the road
  levels again over the new bed, and the water stops at it or runs over it as above. A stream drawn after a road lies on top
  of it and cuts through it; move the road (a road you change comes on top) to lay it over the stream again.
- Deleting the road shows the stream's bed, paint and water beneath it. Deleting the stream lets the road level over the
  ground again, as if the stream had never been there.
- Heights you change by hand over either stay yours, as everywhere else in Draw.

## On a canvas

Draw works on a canvas as on an area, roads and streams both. An area made into a canvas keeps its roads and streams, the
roads' parts in its scenery band now the canvas's own ground. They stay with the canvas; its pieces are cut with the paint and
heights they left.

## Notes

- **Stream** cuts a bed: see [Streams](terrain.md#streams). Lakes and other kinds of line come in later versions.
- The AI tools have `draw_road` (with `fade` and `level`) and `remove_road`, `draw_stream` and `remove_stream` (see
  [An AI in the session](mcp.md)).

The curves are kept in the area's file (`curves`), and in a canvas's header; an area or a canvas that has none saves exactly as
before. A levelled road keeps the heights it changed with it: about 11 bytes in the file for each ground point (0.625 m apart) it
levelled.
