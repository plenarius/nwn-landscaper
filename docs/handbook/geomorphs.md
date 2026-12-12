# Geomorphs

A **geomorph** is a square of finished cave or interior ground, a whole number of tiles a side, kept in a library so it can be
used again. Its sides meet the next geomorph's at standard places, so the Landscaper can put several together into a new area:
by hand, one stamp at a time, or by chance from a seed. The result is an ordinary area that every tool edits.
[The design](../DESIGN-geomorphs.md) has the whole plan.

Words used here:

- **Set:** a library of geomorphs made to join each other: the same size, the same kind (cave or interior) and the same roof.
- **Socket:** the middle of one tile edge on a geomorph's side: open where the floor reaches the edge, closed where rock does.
- **Slot:** one square of a generated layout, filled with one geomorph, turned and perhaps mirrored.
- **Seam:** the line where two geomorphs meet.

## Where sets live

Each set is a folder in your workspace, `geomorphs/<set>/`, beside your areas and canvases: `set.json` lists its geomorphs, and
each geomorph's ground is one file (`<id>.lscb`) in the same format as a canvas's blocks. On a team server your sets are in your
own workspace, count towards its space like your areas, and the activity log records each save and delete.

## The starter set

The first time a workspace has no `geomorphs/` folder, the Landscaper gives it the starter set **caves**: ten cave geomorphs, 4
by 4 tiles (40 m), two of each shape so a slot rolled again usually has another that fits:

- **Dead end** and **Dead end, long:** one passage, ending in a room.
- **Bend** and **Bend, the long way:** two, on neighbouring sides.
- **Straight** and **Straight with a room:** two, on opposite sides.
- **T** and **T round a pillar:** three.
- **Crossing** and **Crossing round a pillar:** four.

Their passages are 6.5 m wide and run only along the lines through tile centres, turning at a tile's centre, so they cross
tile edges at their middles and never pass a tile corner, where the game's tile pathfinding can't go
([Dig passages](caves.md#dig-passages)). Each passage meets its side at the second tile edge counted clockwise, so every turn of
a geomorph keeps that place. A mirrored geomorph has its passages at the third tile edge clockwise instead, which is where its
unmirrored neighbour's arrive: a generated layout of the starter set alternates mirrored and unmirrored slots like a chess
board's colours. You don't have to do anything for this; the generator finds it.

## Sockets

The Landscaper reads a geomorph's sockets from its ground every time it is saved. Along each side, at each tile edge, it looks
at the middle 7.5 m of the 10 m edge (where the game's pathfinding crosses between tiles):

- **Open** when at least 2.5 m of it is floor: not rock (in a cave or an interior, ground within 0.3 m of the roof is rock)
  and not chasm. An open socket is **passage** wide, or **wide** when floor runs across the whole tile edge.
- **Level:** the floor's height there in 5 m steps from the geomorph's base, the lowest open socket's floor.
- **Closed** otherwise.

Dig passages to the middle of a tile edge and at least 6 m wide, as for any cave
([Dig passages](caves.md#dig-passages)): those are the ones the game walks through, and the ones a socket reads as open. A
socket read wrongly can be corrected by hand: the correction is kept with the geomorph and wins over the reading, while the
reading itself keeps following the ground as you edit it.

Two geomorphs join when, socket for socket along the side they share, both are closed, or both are open with the same width at
the same level.

## Generate a layout

The generator fills a grid of slots from a set and a **seed**: the same seed and settings always give the same layout. It
works in two steps:

1. **The plan** links neighbouring slots: a random tree grown from the entrance, so every slot can be reached, then the extra
   links the **loops** setting asks for (*none*, *few*: one for every 10 slots, *many*: one for every 4). **Dead ends**
   *keep* leaves slots with one link; *prune* gives each of them but the entrance and the exit one more link. With a range of
   **levels**, each slot's floor may rise or fall 5 m from the slot it was reached from.
2. **The fill** gives each slot a geomorph, turned by 0, 90, 180 or 270 degrees and perhaps mirrored (unless the geomorph is
   marked *no mirror*), whose sides open exactly where the plan links them and whose sockets fit its neighbours'. It takes the
   slot with the fewest choices first, picks among them by each geomorph's **weight**, and backs up when it runs out.

**Locked** slots keep their geomorph, turn and mirror through a new seed, and decide the links beside them. To roll one slot
again, lock every other slot and give a **fill seed**: the plan comes from the layout's seed as before, and only the fill
changes.

The **entrance** and the **exit** are slots on the layout's edge, each opening off it (they lead out of the area); every other
outer side is closed. Left unset, the entrance is somewhere on the edge and the exit is the edge slot farthest from it along
the plan.

A set that can't make a link the plan needs is refused with that link named, such as *no geomorph of set caves opens exactly
sides n, e, s (slot (1, 2))*, never with a half-filled area. Add a geomorph that fits, or allow the turns and mirrors of the
ones you have.

### From the command line

```sh
landscaper geomorph generate caves --slots 3x3 --seed 7 --entrance w:1 --exit e:1 --loops few > layout.json
landscaper geomorph stamp layout.json --name mycave > mycave.json
landscaper check mycave.json
```

- `generate SET`: prints the layout as JSON. `--slots WxH`, `--seed N`, `--loops none|few|many`,
  `--dead-ends keep|prune`, `--entrance SIDE:N` and `--exit SIDE:N` (a side `n`, `e`, `s` or `w`, and the slot along it, from
  the west or the south, from 0), `--levels MIN:MAX` in 5 m steps. It exits with status 3 and the unmet link when the set can't
  make the layout.
- `stamp LAYOUT --name NAME`: an area file as the editor saves it, with every slot's ground turned, mirrored and lifted to its
  level, the seams blended, its paint on one palette and its tile lights, objects and things moved with it. Waypoints
  `WP_<name>_in` and `WP_<name>_out` mark the entrance and the exit. The layout is kept in the area file, so a slot can be
  rolled again later.
- `starter DIR`: writes the starter set into a folder.

Both take `--workspace DIR` for a workspace other than the data folder.

## Seams

Where two slots meet, the shared row of samples is set to the mean of the two sides, and half a tile on each side eases towards
it, so a small difference in height becomes a gentle slope rather than a step. Rock stays rock: the blend never lowers a wall
into a passage or raises a passage into a wall. The export then builds tiles from the joined ground as it does for any area, so
a generated area costs the same hak size and export time as a hand-made one of the same size: the 12 by 12 tile layout from
the starter set above exported in 9 s on 48 cores, a 12.5 MB hak. Twelve 3 by 3 layouts of the starter set (seeds 1 to 12,
a few loops) all check with every route working and no warnings.
