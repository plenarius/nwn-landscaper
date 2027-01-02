# Terrain

Shape the ground with the sculpting tools, shape the band of ground round the area, then add water, chasms and cave mouths.

![A valley with a lake; the orange marks are the live path check](../assets/handbook/terrain.webp)

<!-- video 01-new-area-terrain -->

## Shape the ground

Pick a tool, set **Brush size** (0.5 to 50 m; `[` `]` or Alt+wheel) and **Strength**, and left-drag over the ground.

- **Raise** (`1`) builds the ground up; **Lower** (`2`) digs it down.
- **Smooth** (`3`) softens bumps and edges.
- **Flatten** (`4`) levels the ground to the height where you first click: drag from a spot at the height you want.

Trees, rocks and placeables standing on the ground move up or down with it as you brush, so none end up buried or floating; so
do they under a ramp, a room, a descent, a cave mouth or an imported heightmap. One above the ground (on a bridge, hung on a
wall) keeps its height above it. A wide one, such as a rock formation an import keeps, follows the ground under its whole
foot: raised unevenly under it, it rises by as little as the ground under it did, so none of it hangs and the side where the
ground rose more sinks into it; lowered under one side, it goes down no further than the ground under its middle did, so it
isn't buried, and that side stands over the lowered ground. Ctrl+Z puts them back with the ground.

Each tool remembers its own size and strength, so going from Raise to Smooth and back doesn't reset either. They are kept in your
browser (on the Forge, one set for each person). Under the sliders, **Save…** names the current size and strength as a preset for
that tool, the list brings one back, and **Delete** removes the chosen one. A Scatter preset keeps the Scatter panel too: see
[Scatter](scatter.md#scatter).

Keep **Walkable** (`W`, in the top bar) on while you work. Red ground is too steep for creatures; the export uses the same rule,
so what is red in the editor is closed to them in the game.

## The band round the area

Every outdoor area has a band of ground 50 m wide round it, past its edge. Nobody walks there and it isn't built into tiles: it is
what the game shows beyond the area's edge, so the hills, the valley or the shore carry on past it as you shape them.

![A 12 by 12 tile area (the grid) with its band sculpted: hills beyond its north and west edges, and a valley with a dirt path running out across its south edge](../assets/handbook/band.webp)

- **Raise, Lower, Smooth, Flatten, Paint and the [mix brush](paint.md#paint-a-mix)** work in it: drag past the edge and the
  brush shapes the band as it shapes the area, across the edge in one stroke. A mix's patches run on across the edge. Undo takes
  it back.
- **Scenery stands in it too:** [Scatter, Place and *Carry the scenery outward*](scatter.md#past-the-edge) put trees, rocks and
  bushes on the band, drawn past the edge in the game and never in the way. Placeables, things, entrances and particles stay
  inside the area: the game has none past its edge.
- **A new area's band carries its edge out**, eased: the strip by the edge is the edge, and further out the bumps along the edge
  spread into gentle slopes, so a hilly edge doesn't run out as long ridges. An area made before the band gets the same band when
  you open it, and so does one whose band is still as the first fill left it. A band you shaped is kept. Shape it from there.
- **The area's water runs on into the band** where the band's ground is lower than the water.
- **Not in the band yet:** chasms and Dig. A chasm along the edge stops at the edge: lower the band past it to keep the drop
  going.
- The status bar says *the band round the area* when the cursor is over it.
- **A cave's band carries its floor on past its open edges**: where a passage or a lake is dug out to the edge, its floor and
  water run on into the band, and the game draws them there with the ceiling over them, fading to black. Where the rock stands
  to the edge, the band is rock too. Until you shape it, the band follows the edge as you dig.

[Past the edge in the game](export.md#past-the-edge-in-the-game) says how the band comes out in the game.

## Start from a picture

- **Area > Import heightmap** replaces the ground with a greyscale image, its top to the north. Set the heights black and white
  stand for, then stretch the image over the area or keep its shape. A 16-bit PNG is read at full precision; for an 8-bit image,
  tick *Smooth out steps*. Paint, water and things stay where they are, and Undo puts the old ground back.
- **Area > Underlay** lays a see-through picture flat over the ground to trace over: a battlemat or a map. It lies level at
  the ground's height (in a cave, the dug floor's), so hills and rock walls don't bend it, and a cave shows it over rock not
  yet dug. **Scale by 2 points**: click two points of the picture a known distance apart and type the distance (`5 ft`
  works). `U` shows or hides it. It is never exported.
- **Add picture…** lays another over it, up to 16: a town plan over the map of the region. **Picture** picks the one the
  panel changes, **Up** and **Down** put it over or under the others, and each has its own place, size, turn, see-through and
  Show. **Layer** puts it in one of Draw's [layers](draw.md#layers), hidden or locked with that layer's curves. An area saved
  with one underlay opens with it, and saves it as before while it has only that one.
- **A look to match** marks a picture as one to build towards rather than trace: a photo of the place the area should feel
  like. It isn't laid on the ground. **What to take from it** says what matters in it ("hedged lanes, round doors in the
  hills"). An AI building the area is shown every picture, the maps with where they lie and the looks with their notes, and
  sets its own views beside the looks when it reviews its work.

## Water

<!-- video 09-water -->

**Water** (`6`): click in a hollow and drag up to fill it. Drag on water to change its level; Shift-click water to drain it.
Creatures don't walk into deep water, and the path check treats it as closed, unless the area's export makes it
[walkable](export.md#walkable-deep-water), on its bed, at swim depth or on a diving floor, for a module that scripts swimming.

Where water spills over a drop of 1 m or more into lower water, it falls: see [Waterfalls](draw.md#waterfalls).

### Streams

**Draw** (`G`) > **Stream** cuts a stream's bed along a curve, drawn as a road is: click its points, drag to bend it, Enter cuts
it. The bed is deepest along its line (**Depth**, 0.25 to 10 m) and shallows to nothing at its banks (**Width**, 1.25 to
30 m apart). The ground only ever goes down.

- Dry (the default), the bed follows the ground: each spot is cut its depth below where the ground was. On a hillside the
  bed's uphill bank is cut a little shallower where the hill's slope and the bank's together would pass 50 degrees, the
  steepest ground creatures walk, so the bed leaves no walkable ground unwalkable. (Cut its full depth, it left thin lines
  along the bank that Walkable showed red and the game's paths went round.) A bed you ask to be steeper than that on flat
  ground, narrow and deep, is cut as you ask. A dry stream saved before 0.11.0 keeps the bed it was cut with until you change
  it.
- With **Water**, the bed holds water **Water depth** deep (up to its **Depth**; empty, full). Down a slope the stream steps
  down by itself (**Step down slopes**, on for a new stream): it splits into sections, each with one water level close under
  its own ground, and the water falls from one to the next, 1.1 m or more at a step. The panel says how many steps there are,
  and they are ringed on the line before you press Enter. Ground that falls less than that takes no step. Water never climbs:
  it flows whichever way cuts less ground, so drawn uphill the stream steps down towards its start, and where the ground rises
  again past its lowest, the water runs on level through the rise.
- Tick **Flows from its first point** (under **Step down slopes**) to make the water start where you began drawing. It only runs
  down from there, and wherever the ground rises again it runs on level, cut through the rise as a canal however deep that is;
  past 6 m deep, the status line says how deep. It's off for a new stream, and a saved stream keeps it.
- The steps are [sections](draw.md#sections) as you make them by hand. Click the stream to open it, then click a step's point to
  move it or change its **Water** level. A saved stream keeps its steps, or its one level, until you tick **Step down slopes**
  while it is open, which works the steps out anew from the ground. Setting a section's level by hand unticks it.
- With **Step down slopes** off, the whole stream stands at one level, worked out from the lowest dry ground along the line, as
  water higher than its low end would run out there: a level cut through the slope. Above the water its banks slope up to the
  ground at 45 degrees, past its width where the cut is deep, rather than standing as walls. The panel says how far the ground
  rises along the line and how wide the trench gets there.
- **Paint its bed** paints the bed, dry or wet, with Paint's texture or mix, its edge as soft as you like: see
  [Paint a stream's bed](draw.md#paint-a-streams-bed).
- A stream whose water reaches the area's edge runs on past it into the scenery band, straight on the way its line ends, bed
  and water, so the water doesn't stop at a wall at the edge. Moving, changing or deleting it gives the band its ground back,
  but where you changed the band's ground by hand since.
- Where a stream meets other water, a lake, a coast's sea, a pond or another stream, they join: see
  [Where water meets](draw.md#where-water-meets).
- A stream isn't cut, and nothing changes, when its water would spill out of the bed (sideways past its banks, in the area or
  in the band), or its bed would cross a chasm. A road may cross one.
- Click a stream in Draw to open it: move it, change its width, depth or water, or delete it. The ground it leaves comes back,
  except where you changed the height since (with a brush, a room or any other tool); a new bed over such ground isn't cut. A
  levelled road drawn over the bed lies on it, and stays on it when you move the stream, filling the new bed (see
  [Roads across streams](draw.md#roads-across-streams)).
- Part of a stream can be wider, deeper or gentler at the banks, a pool on the way: see [Sections](draw.md#sections). A section
  with its own **Water** level steps the stream down, and it falls there: see [Waterfalls](draw.md#waterfalls).
- Its water is the stream's: the Water tool leaves it alone. The AI tools have `draw_stream` and `remove_stream`.

### Lakes and coasts

**Draw** > **Lake** cuts a lake's bed inside an outline you click round, its depth falling from the shore by a profile you
pick. **Draw** > **Coast** cuts a sea bed on one side of a shore line: a shallow shelf, then deeper. Both are dry or hold
water, and follow a stream's rules, except that a coast's sea runs on past the area's edge into the scenery band, its water
too. Streams join them where they meet. See [Lakes](draw.md#lakes) and [Coasts](draw.md#coasts).

## Chasms

<!-- video 13-chasm -->

**Chasm** (`c`) opens a bottomless drop under the brush: the ground falls 20 m under the rim into the dark (dark in fog too), and
nobody walks into it or across it. Shift-drag fills it in again, the ground as it was.

- *Along the whole edge* opens one the width of the brush all round the area, so a plateau or an island seems to stand over
  nothing.
- To cross a chasm, leave a strip of ground at least 6 m wide over the middle of a tile's edge: the game's pathfinding crosses
  from tile to tile only there.
- In a cave or an interior it opens only in dug floor: the rock stays, so a chasm stops at the walls, and the ceiling over it
  stays where it was.

## Cave mouths

<!-- video 11-entrance -->

**Entrance** (`7`): pick a **Kind** in the panel, then click a slope or a cave wall to carve that entrance there: its mouth
lights in yellow under the pointer, or red where none fits. Shift-click one to remove it. A cave clicked on a wall, or less
than 6 m before it, is cut a little way into the wall, where the rock stands over its roof, its floor the ground at the foot (at a
pool, 0.2 m over the water). In a cliff the face swells forward round the mouth, and the hood over it is the cliff itself,
painted and lit as the rock and grass around it. The game needs the
cave itself inside one 10 m tile: the editor slides it along the wall up to 1 m for that, then makes it shallower (down to 2 m
deep; the note says so), and where neither is enough it places nothing and marks in green the nearest spots along the wall
where it fits. The cave's hood runs on into the slope behind and beside it, so its top meets the hill however steep the wall. A
waterfall drawn over a cave runs over its hood and lands in front of the mouth. Each entrance has a door. Pick where it leads
(an entrance door in the same module), or link it in the toolset. See [Caves and interiors](caves.md) for the door's tag.

The kinds:

- **Cave mouth**: a rough rock arch. **Crawl**, **Person**, **Wagon** and **Maw** set its width, height and depth to a crawl
  hole (1.4 by 1.2 m), a person's height (2.5 by 2.9 m), a wagon's width (5 by 4 m) or a cavern maw (15 by 9 m).
  On a steep slope, a ramp standing over the slope's foot slopes down at its sides to the ground beside it.
- **Choked cave**: a cave mouth with rubble heaped either side of it, or vines hanging over it; a gap is left to walk through.
- **Great carved gate**: a flat face of dressed stone 4 m past each side of a square opening, a ledge along its top, pillars
  either side carrying a lintel, statues, the great double door in the opening, and steps up to it from the ground before
  it (3 to 10 steps, as the slope gives), the ground beside them falling with them and sloping off to the ground past them.
- **Mine adit**: a square cut with timber sets at its mouth and halfway in, rails running into the dark, and a spoil heap and
  fallen timber beside it.
- **Barrow**: a long grassy mound over two upright slabs and a capstone, a stone door, standing stones before it.
- **Stairwell down**: a stair cut into the ground between stone walls that stand a hand over the grass under a coping, a
  wooden door at the bottom under a stone roof, the coping running on round it and a stone head over the door. A new one is
  1.6 m wide and 1.8 m high (eight steps), set in a corner of its tile so the rest of the tile walks clear beside it and past
  its end.
  Click flat ground; it runs away from the camera.
- **Sinkhole**: a ragged round pit, its wall shaded rock going down into the dark, its floor a slope of fallen ground from
  a cut through the far rim down to a cave mouth at the bottom (the ground's own paint down its middle, so the way down
  shows). The pit is as wide as 1.4 times the mouth's width: a new one's mouth is 2.5 m wide, its pit about 3.5 m across and
  3 m deep, set in a corner of its tile so the rest of the tile walks clear beside it and past it. A rope down its wall is
  **Dressing**'s **Rope**.
  Click where the pit's middle goes.
- **Sea cave**: a cave mouth with its floor 0.2 m over the water below it, so the water runs in.
- **Behind a waterfall**: a cave mouth with water pouring over the hill above it and hiding it, wider than the mouth (the
  game's own animated waterfall, foam and its sound at the foot); walk through the water to go in. Cut behind a stream's fall,
  the mouth has no water of its own: the stream falls in front of it, whole, and can still be changed.

The fields under the kind set the next entrance, or change the open one:

- **Width**, **Height**, **Depth** (metres): the opening, and how far in it goes.
- **Closure**: open and dark (an invisible door at the back), a wooden, iron or stone door, the great double door, a
  portcullis or bars (each in the opening), rubble, hanging vines, or a waterfall. Locks, keys and traps are the door's own:
  set them in the toolset; the next export keeps them.
- **Approach**: level, steps up, a stair down, or a slope down a pit.
- **Dressing**: pillars, statues, rune stones, skulls, cobwebs, moss, rails, a spoil heap, standing stones, a rope. They are
  the game's own placeable models, baked into the tiles.
- **Textures**: each built part of it (a gate's **Face**, **Pillars**, **Lintel** and **Steps**, a mine's **Timbers** and
  **Rails**, a barrow's **Slabs**, a stair's **Walls**) shows its texture; click one to pick another, as a bridge's
  ([Bridges](draw.md#bridges)). **×** puts the kind's own back. A gate's face is dressed stone unless you pick another.
- **Rock** (a cave mouth, choked cave, sinkhole, sea cave or a cave behind a waterfall): the texture of its rock arch, its cut
  walls and the rock round it. A new one takes the rock that suits the hill behind it: the hill's own rock, mossy rock by
  grass, canyon rock by earth or sand, winter rock in snow. Click it to pick another from the texture library. With no
  entrance open, **×** goes back to the hill's. The arch is a model, not ground, so the brush can't paint it: change its rock
  here.
- **Footsteps**: the floor's walkmesh surface. A built kind's floor is stone, a mine's dirt; a cave's takes its paint's.

Click an entrance to open it: its fields then change it at once, carving it again as it now is (the ground it was carved
from is kept with it, so a narrower one leaves no trace of the wider). Carving it again paints its floor and cut walls anew,
over any paint you put on them since, so paint them after its last change. Each change is one Ctrl+Z, and is shared in a live
session. Escape closes it.

Check paths walks to every entrance's door from outside it. A wider or deeper sinkhole or stairwell than a new one leaves
less of its tile clear, and Check paths may then say its tile is too winding for the game's search.

Ground dug or raised at an entrance after it was carved no longer matches its floor. Creatures then walk on the dug ground, not
on the floor over it, and Check paths and the export say where the two are furthest apart and by how much. Raise or lower the
ground back to the floor, or take the entrance out and carve it again.
