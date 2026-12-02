# Draw roads

**Draw** lays a road along a curve you can change later: its points and their handles stay with the area, so you can move the
road, widen it, give it another texture or delete it, and the ground under it comes back.

## Draw a road

1. Pick **Draw** (`G`). The panel is Paint's: choose the road's texture or mix there, and its **Width** in metres at the top.
2. Click the ground where the road starts, then at each point along it. The curve runs smoothly through the points.
3. To bend it more, drag as you click: the point gets two handles, and the curve leaves it along them. Drag a point or a handle
   later to move it; the other handle of the point follows, so the curve stays smooth through it.
4. Press Enter (or **Apply**). The road is painted, as one step: Ctrl+Z takes it back.

- **Backspace** takes the last point back; **Escape** (or **Cancel**) drops the road without painting.
- The lines on the ground show where the road's middle and edges will be. The paint itself comes when you apply it.
- A road has 2 to 64 points and is 1 to 30 m wide. Its edge is hard; the export smooths it as it smooths any hard paint.

## Change or delete a road

In Draw, the area's roads show as faint lines. Click one to open it: its points and handles show again.

- Drag its points and handles, add points at its end, or change **Width**, then press Enter. The ground it leaves gets back
  what was under it, and the road is painted where it now runs.
- **Keep its texture** is ticked while a road is open. Untick it to paint it with the texture or mix chosen in the panel.
- **Delete road** (or the Delete key) takes it away and puts back the ground under it.
- **Escape** leaves an open road as it was.

## Paint over a road

A road knows the ground it painted. Paint you lay over it afterwards, with the brush or **Fill a shape**, is yours: moving or
deleting the road leaves it, even when you painted with the road's own texture. Paint another tool lays there (a dug floor, a
room) stays too, unless it is the road's own texture.

Where one road crosses another, the one drawn or changed last lies on top. Deleting it shows the road under it again; deleting
both brings the ground back.

## Paint a stream's bed

A **Stream** paints nothing unless you tick **Paint its bed**: then Paint's panel shows below, and its texture or mix covers
the bed from bank to bank, dry or under the stream's water. **Soft edge** fades the paint into the ground over that many
metres at the banks (0, the default, is a hard edge; at most half the width). The stream owns that paint as a road owns its
own: moving, reshaping or deleting the stream puts back the ground's paint where the bed was, and paint you lay over the bed
afterwards (the brush, **Fill a shape**) is yours and stays. A road drawn across a painted stream lies on top of it. Open a
painted stream and **Keep its texture** keeps its paint; untick it for the one chosen in the panel, or untick **Paint its bed**
to take the paint away. See [Streams](terrain.md#streams) for the bed itself.

## Limits

- Draw works on an area, not on a canvas: open one of the canvas's pieces. An area made into a canvas keeps its roads'
  paint, but not the roads.
- A road stops at the area's edge; the scenery band past it isn't painted.
- A road paints the ground only: it doesn't level it. **Stream** cuts a bed instead: see [Streams](terrain.md#streams). Lakes
  and other kinds of line come in later versions.
- The AI tools have `draw_road` and `remove_road` (see [An AI in the session](mcp.md)).

The curves are kept in the area's file (`curves`); an area that has none saves exactly as before.
