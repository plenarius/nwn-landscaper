# Caves and interiors

A cave or an interior starts as solid rock. You cut rooms and passages out of it, and what is left is the wall. Start one with
**New area**, *Cave* or *Interior*, or with the *Descending cave* starter landscape to change.

![The sample descending cave: halls stepping down, joined by ramps](../assets/handbook/cave.webp)

<!-- video 14-cave -->

## Dig passages

**Dig** (`0`) cuts passages and chambers with a round brush, 3 m radius at least.

!!! warning "Passages for the pathfinding"
    Make passages about 6 m wide at least, and run them along the middle of a tile (5 m from its edges). The game's
    pathfinding crosses from one tile to the next only through the middle of an edge; a passage that is narrower or off centre
    is closed to it.

## Cut rooms

**Room** (`r`) cuts a rectangle at the floor height where you start dragging. Rooms snap to 1.25 m and are 5 m a side at least;
rooms that overlap join.

In an interior the walls stand upright on the room's edge, in the game and in the editor. To fit a door in a wall, pick
the door in **Things** and point at the wall: the place lights in yellow, and a click hangs the door there, flush in the wall's
line from the floor to its top. Any other thing pushed into a wall stands on the floor at its foot.

A wall takes the paint of the rock above it from the floor to the top, and the floor keeps its own paint up to the wall. A drop
between two floors takes the upper floor's paint the same way.

## Ramps and stairs

<!-- video 12-ramp -->

**Ramp** (`p`): drag from one level to another. The brush size sets the width (6 m at least). It rises to where you let go, or by
the **Rise** you type (negative goes down). Tick **Stairs** and set a **Step height** for steps.
Up a cliff outdoors, it is painted like the ground at its foot and top; paint it again for stone steps.

Dig or cut the room first and lay the ramp inside it, a little wider than the passage. A ramp narrower than the passage leaves a
ledge along each wall. **Keep it walkable** eases a slope that is too steep.

## A whole descent

**Descent** (`d`): drag a box over whole tiles. It fills with halls side by side, each a floor lower than the last, joined by a
ramp at alternating ends. Each floor takes two tiles across the box; the halls run along its longer side, four tiles at least.
Set **Floors**, **Drop per floor** (5 m gives a 14 degree ramp over 20 m), the **Ceiling** and the side to start from. One Undo
takes it all back.

## Roof height

A cave or an interior starts with its roof 6 m over the floor you dig down to. **Roof height** in **New area** makes it higher or
lower from the start, and **Area > Roof height** changes it at any time, from 3 to 20 m. The rock goes up or down with the roof;
the floors you dug, their paint and what stands on them stay, and what you dig next still goes down to the same floor. A roof
can't be lowered onto a floor: it leaves 2 m over the highest.

A tall roof hides nothing from above. The walls and the ceiling go all the way up, but the black over the rock stays 6 m over the
floor, so the game's usual camera sees as much of a hall 14 m high as of one 6 m high.

For more depth instead, dig further down: **Lower** a floor, lay a **Ramp** with a negative **Rise**, or cut a **Descent**.

## Ceiling height

**Area > Ceiling height** keeps the same headroom over the floor everywhere, up to the roof. Without it the area has one flat
roof, so a passage that descends gets taller walls the lower it goes. It never lifts the ceiling over the roof: for more room over
the first floor, raise **Roof height**.

## The ceiling

In the game a cave with a roof gets a rock ceiling at the roof over its open floor and water. It hangs in domes and hollows
about 20 m across and up to 2 m deep, with smaller swells and a few hanging dips, and it blends three rocks: the walls' rock
and the two library rocks of its kind nearest it in colour (those in the area's palette first), each at its own size and
varied, fading into one another over a few metres, so no repeat shows overhead. It meets the walls' tops, follows **Ceiling
height**, and keeps 2.5 m clear over the floor and water, easing off towards a wall or a rise. No face leans more than 25
degrees: the usual camera, above the roof, sees through it to the cave as before, and a camera lowered inside the cave sees
rock overhead instead of black. It costs 50 faces a tile at most and has no walkmesh, so it changes no route. It runs on over
the band past an open edge, there in its first rock alone. The editor's 3D view draws its shape too, in its first rock: lower
the camera into the cave to see it.

The Export dialog's **Cave ceiling** row (the area file's `export` settings) changes it:

| Setting | |
|---|---|
| `"ceiling": false` | no ceiling |
| `"ceiling_relief": 1.5` | how deep its domes and hollows go, 0 to 4 m (default 2); 0 lays it flat under the roof |
| `"ceiling_textures": ["rockCave", "rockSlate"]` | the library textures it blends, up to three, first the most; fewer than three, the first again at another size. Empty: chosen as above |

## Limits

- **One floor height per spot.** Floors can't sit on top of each other. For stacked chambers, make one area per level and link
  them with transitions.
- **Long walks.** The game's pathfinder gives up on a click-to-move route after about 260 to 330 m. Walking by hand works; keep
  each hop under about 250 m.
- **Entrance doors** are tagged `<area>_ent<n>`. The number stays with the entrance, so taking another out renames nothing. When
  you take an entrance out, the next export removes its door; doors you placed in the toolset stay.
