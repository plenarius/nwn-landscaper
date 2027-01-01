# Scatter and Place

Scenery from the game's models: trees, rocks, bushes, ruins. What you put down is baked into the tiles, so it casts baked shadows
and costs the game no objects. Scatter can also strew [creatures](#creatures), which are objects of their own.

To see the ground under a forest while you sculpt or paint, untick **Show > Scenery (Place and Scatter)**: the view hides it,
but Place, Scatter and Things still show it, and the area and its export keep it.

<!-- video 04-scatter -->

## Scatter

**Scatter** (`9`) paints models over the ground.

1. Click models in the panel to add them to the mix; click one again to take it out.
2. Set **Density**, and the **Smallest** and **Largest** size. Density is the closest spacing: no two stand nearer than the
   distance it shows (12 per 100 m² is 2.9 m apart, 0.1 is 32 m), so a brush held down fills every gap that wide. For a few
   large trees or ferns on a large brush, go below 1. **Lean up to** leans each its own way, by up to so many degrees: old
   gravestones, posts, wind-bent trees.
3. With two models or more, the list under the sliders gives each a **share**: how often it is picked against the others. 5 for
   willows and 20 for birches makes one willow in five; the percentage beside each says what it comes to. A share of 0 leaves
   the model out without taking it from the mix, and × takes it out.
4. Drag over the ground to scatter. Shift-drag erases.

- **Blocks walking:** creatures walk round what you scatter.
  What blocks is the model's own walkmesh, laid at its foot. A model sunk into the ground (a tree on a slope stands at the low
  side) blocks only within its outline where it comes out of the ground, as its walkmesh, wide enough for roots flaring at its
  base, would block buried roots no one can see. One wholly under the ground blocks nothing.
- **Not on steep ground or water:** keeps trees off cliffs and out of lakes.

A brush preset saved in Scatter (**Save…** under the brush sliders) keeps the whole panel: the models and their shares,
Density, Smallest, Largest, Lean up to and the two tick boxes. Loading it puts them back and shows its models at the top of the
results, picked, whatever the search box says. A Scatter preset saved before keeps only its size and strength.

![Trees scattered round a lake](../assets/handbook/scatter.webp)

### Creatures

**Creatures**, at the top of the Scatter panel, scatters animals instead of scenery: deer in a meadow, crows on a field, rats in
a cellar. Each is a placed creature, as [Things](things.md) places one, not part of the tiles.

1. Search the panel's list (the same as **Things > Creature**: the game's and your haks' creatures and their looks) and click
   creatures to add them to the mix. With two or more, each has a share, as models do.
2. Set **Density**: from 0.05 to 1 creature per 100 m², 0.2 at first (one every 22 m or so).
3. Drag over the ground. Each creature faces its own way. Shift-drag erases creatures only, within the brush: scenery, other
   things and creatures elsewhere stay.

- They stand only on walkable dry ground: never on steep ground, rock, in a chasm or in water, nor against a rock or tree that
  blocks walking. They stay inside the area, not on the band past its edge.
- A stroke places at most 20. Every creature runs its own AI in the game, so a few go a long way: a herd, not a crowd.
- Each stroke, and each erase, is one undo. In a live session the others see them at once.
- To change one, select it with the Things tool: its tag, name, scripts and look are its own.

## Place

<!-- video 05-place -->

**Place** (`8`) puts one model down where you click; drag to turn it. Shift-click one to remove it. **Size**, **Random turn** and
**Blocks walking** apply to the next one, and so does the mode:

- **Bake into terrain:** scenery, part of the tiles, with baked shadows.
- **Placeable:** a real placeable from the model, to use, open or script in the toolset. One at another size than 1 is never
  static: the game draws a static placeable at its model's size whatever its size, so an export takes **Static** off one you
  ticked it on in the toolset.

- **Walkable top** (baked only): creatures walk on the model's top instead of round it. See [Walkable tops](#walkable-tops).
- **Level the ground under it:** lays the ground flat under it, so a building's door meets the ground. See
  [Level the ground under it](#level-the-ground-under-it).

### Buildings

The **building** button lists 66 whole buildings: cottages, farms, barns, inns, town houses, towers, temples, mills, halfling
homes, market stalls, tents and a camp. (**Buildings**, in the list beside the search, shows only those.) They are cut from the
tiles of the game you have, so there is nothing to download, and no module needs a hak for them.

- They are always baked into the terrain: the game has no placeable of them. What moves on the tile stands still (a windmill's
  sails), and its lights, smoke and sounds stay behind: add them with [Things](things.md).
- A door is part of the picture. For one that opens or leads inside, put a door or an area transition from Things in front of it.
- Creatures walk round a building, with **Blocks walking** on, along its walls.
- A building stands on the lowest ground under it, so on a slope its door can be buried or in the air. Tick
  [Level the ground under it](#level-the-ground-under-it) to make the ground meet it, or raise it with `H`.
- One is left out when a hak of yours replaces a tile it is cut from with another.

The halfling hovels (**Halfling Hovel in a Hill** and **in a Ridge**) are dug into a grass hill 5 m high, cut with it from the
Rural tiles: a hill 20 m across, or 20 by 30 m for a ridge. Tick **Walkable top** before placing one to walk over the hill as a
slope ([Walkable tops](#walkable-tops)); without it the whole hill blocks walking.

The list has fence pieces from the Rural tiles too: **Fence, Rails** (straight, corner and gateway) and **Fence, Logs** (straight
and corner). Each piece ends in a post and runs along its own east–west line, so pieces set end to end, post on post, make one
fence: a rail piece is 2.47 m from post to post, a log piece 7.08 m, the rail gateway 9.2 m. Turn a piece with `R` or `Q` and
`E`. For a fence of any length that follows a line, draw one with [Wall](draw.md#walls) instead.

### Level the ground under it

**Level the ground under it**, in Place, lays the ground flat under the next model you put down, or the one selected, and
stands the model on it. Use it for a building on a slope, so its door is flush with the ground. It works on anything from Place
or Scatter with a base: a building, a well, a statue. Select a scattered one with Place to tick it. Off at first.

- **Height:** a building with a door at ground level is levelled at the height of the ground at that door, so you walk
  straight in. Anything else, or a building whose doors are all upstairs, is levelled at the average height of the ground
  under it, so as much is dug out as filled in.
- **The edge:** past its walls the ground banks back to the slope, no steeper than about 1 in 2 where it can (steeper only on
  ground that is steeper itself), rounded where it meets the slope. It reaches at most 16 m out. No cliff.
- **How level:** at 100% the ground under it is flat; at 50% it goes half way there from the slope. The ground in front
  of the door is always laid at the door's height, so the door stays flush.
- **Moved, turned, sized, raised or removed:** the ground where it stood comes back, and it levels the ground where it is now.
  Untick it and the ground comes back too. A change you made yourself to that ground since (a road, a brush) stays.
- Undo and redo take it back and make it again. The area keeps it when saved, and the others in a live session see it.
- Other models on the ground it changes go up or down with it.
- Things (placeables and doors placed with [Things](things.md)) can't level the ground: put a model from Place under them, or
  use **Flatten** (`4`).

### Age and growth

Anything baked can be old: a building, a headstone, a statue, a well. Under **Age and growth** in Place, set the next one you put down
or the one selected. In [Select](#select-several) the same controls age everything baked in the selection at once, each its own way, so
a scattered graveyard doesn't look copied.

| Control | Does |
| --- | --- |
| **Wear** | Stains it, takes the plaster off walls to the brick and makes a roof sag. A headstone or a statue leans and sinks a little |
| **Moss** | Grows moss in patches, most on the roof, near the ground and on the north side |
| **Ivy** | Climbs it from the ground, round windows and doors |
| **Ruined** | Its walls broken off, with fallen stones and beams about it |
| **Abandoned** | Holes in its roof with the rafters showing, its windows boarded up |
| **Burnt out** | Most of its roof gone, soot over its windows |
| **Reshuffle** | Ages it another way: other stains, other ivy, other holes |

- All at 0 and **Standing** is the model as it was made.
- A placeable can't age: the game draws it from its own model. Nor can an imported area's own pieces.
- A ruin blocks walking as the whole building does: no one can go inside.
- A big building in ruins has several times the triangles it was made with. A few in view are nothing to the game; a town of them is.

### Change one that is placed

Click a placed model to select it, then:

| Key | Does |
| --- | --- |
| `G` | move (then `X` or `Y` locks an axis) |
| `R` | turn |
| `S` | size |
| `H` | height: raise it above the ground, or sink it into it |
| `Q`, `E` | turn 15 degrees |
| `Delete` | remove |
| `Esc` | deselect, or cancel a move |

After `G`, `R`, `S` or `H`, move the mouse and click, or type a number for an exact value. Ctrl snaps. You can also drag the
handles on the model: the arrows move it, the ring turns it, the corner box sizes it, the upward arrow raises or sinks it. The
**Height** field in the Selected box does the same in metres: 0 stands the model on the ground, below 0 sinks it (a tree set
too deep comes up with a positive one). It keeps its height when it is moved or the ground under it changes. To move or delete
several at once, use [Select](#select-several).

**Tip** and **Lean** in the Selected box tilt it about its foot, in degrees: Tip forwards or, below 0, backwards, Lean to one side or
the other. A leaning one sinks far enough to keep its base in the ground; at 90 it lies down, half in the ground: raise it with
**Height**. Both work baked and as a placeable:

- Baked, it blocks walking where it leans or lies.
- A placeable keeps blocking where it stood upright, as the game tilts only its picture, and it can't be static.
- A tilt given in the toolset comes back into the area (see [Back from the toolset](area-files.md#back-from-the-toolset)).

## Select several

**Select** (`V`) takes many at once: trees and rocks from Place and Scatter, things, and an imported area's own objects. Then
move, turn or delete them together.

1. Choose **Box**, **Circle** or **Lasso** at the top of the panel. Box drags corner to corner; Circle drags out from its
   middle; Lasso follows the pointer.
2. Drag round what you want. A click takes the one under it.
3. **Selection** says what a drag does to what is already selected: **Replace**, **Add** or **Subtract**. Shift adds and Alt
   subtracts, whatever it says.
4. **Takes** is **What it touches** or **What is wholly inside** the shape.

The selection is outlined in yellow. It takes only what shows: things show outside the Things tool when ticked in the **Show**
menu, and scenery shows in Select even when **Show > Scenery** is unticked.

| Key or button | Does |
| --- | --- |
| **East**, **North**, **Turn** | how far to move it, in metres, and how far to turn it, in degrees. A dashed cyan outline shows where it goes |
| `Enter` or **Apply** | moves and turns it, as one change |
| **Nudge** and the arrows | add a step east, west, north or south to the move |
| `Q`, `E` | turn it 15 degrees at once (a ground paste a quarter turn, below) |
| `Delete` | delete it |
| `Shift+F` or **Focus** | bring the camera round it |
| **Same model** | add every shown one with a model in the selection: the same tree, or for things the same blueprint |
| **Same type** | add every shown one of a type in the selection: scenery, placeable, or a kind of thing such as waypoint |
| `Esc` | clear the move, then the selection |

- **Drag to: Move the selection** lets you drag on the ground to set the move instead of typing it.
- **Axis** keeps a move east–west or north–south. **Snap the first one to a grid** puts the first selected one on a grid of
  **Grid** metres; the others keep their places round it.
- A selection turns round the middle of where its members stand. Each also turns by the same angle.
- Moved models stand on the ground where they go, as Place stands them. A placeable, a thing or an imported object stays inside
  the area; scenery may go onto the band past its edge. A move that would take one further stops there.
- Right-click the selection, or an entry in **In the area**, for its menu. With one thing selected it has **Properties**, which
  opens it in Things.
- **Ctrl+Z** takes back a whole move, turn or delete in one step. In a live session it goes to everyone, as any change does.
  If someone deletes one of yours while you move them, the others still move.
- At most 1024 at a time.
- The × at the top of the panel hides it while the tool stays on. **Select options** shows it again.

### Groups

A group keeps a selection under a name, such as a building with its doors and the waypoints players arrive at, so it selects,
moves and turns as one.

1. Click the building first: a group turns round its first member. Then add the rest with Shift and a drag, or Shift-clicks.
2. Type a name under **Groups** (or leave **Group 1**) and click **Group**.

| Button or click | Does |
| --- | --- |
| a click on any member | selects the whole group, also from a drag or **Same model** |
| **Group** list | selects a group by its name |
| **Rename** | gives the selected group the name typed above |
| **Ungroup** | lets the group go; its members stay where they are |
| right-click a member that isn't selected | its menu for it alone: **Delete** takes only it out, **Select group** takes them all |

- A member is in one group at most: ungroup it before grouping it again.
- Deleting a member takes it out of its group too. A group left with one member ends. **Ctrl+Z** puts back both.
- Nothing joins a group by itself: not a door with the building's tag, and not a waypoint beside it.
- Move, turn, rename and ungroup are each one change: one **Ctrl+Z**, and shared in a live session as any change is.
- Groups are kept in the area's saves, in an [area file](area-files.md), and in a [canvas](canvases.md) made from the area,
  whose pieces keep the members they hold. An imported area's own objects stay out of a canvas's groups. The game gets nothing
  of them.
- A selection that holds part of a group can't be moved: click a member to take the whole group, or ungroup it.

**Lines** picks a [Draw](draw.md) curve or a body of water instead. Click one: it turns yellow. **Open in Draw** opens the
curve as a click on it in Draw does; **Open in Water** goes to the Water tool. **Delete** (or the Delete key) deletes the
curve, or drains the water. A stream's water goes with its stream.

### Copy the ground

**Picks: Ground heights** makes Box, Circle and Lasso pick a patch of the ground instead of objects, to copy its heights (a
hill, a hollow, a ridge) and put them down somewhere else, in this area or another.

1. Choose **Ground heights** under **Picks**, then **Box**, **Circle** or **Lasso**, and drag round the ground you want. Its
   outline lies on the ground in yellow; the panel says how big it is.
2. Click **Copy**. The copy stays until you copy again, also when you open another area.
3. Click **Paste**. A cyan mesh follows the pointer, at the heights the paste would give there.
4. Click to put it down. Paste stays on, to put down more; `Esc` or **Stop pasting** ends it.

| Choice or key | Does |
| --- | --- |
| `Q`, `E` or **Turn** | turn it a quarter turn left or right |
| **Mirror east to west** | put it down mirrored |
| **Heights: Keep the shape** | add its rise to the ground where it goes: a hill copied off a slope goes down as a hill on the new spot, at that spot's level |
| **Heights: Exactly** | give the ground the same heights it was copied with |
| **Soft edge** | how many metres in from its edge it fades into the ground round it (0 to 10), so it leaves no step |

- Only heights: the paint, water and objects stay where they are. Trees, rocks and placeables on the pasted ground stand on
  it, as with the height brushes.
- Each paste is one change: one **Ctrl+Z**, and shared in a live session as any change is.
- The ground is copied as its points 0.625 m apart, and quarter turns keep them on those points, so nothing is smoothed away.

## Walkable tops

A real placeable in NWN can only stand in the way: nothing walks on it. Tick **Walkable top** before placing a model (or
with it selected) and its top goes into the ground the game walks on: stairs, ramps, bridges, platforms and flat rocks become
places to stand. Pick what it sounds like underfoot from the list under it (stone, wood, dirt and so on).

- **One surface a point.** Where the top covers the ground, the top is walked, never the ground under it: you can't walk
  under a bridge you made walkable. A bridge over water or a chasm carries you across.
- **It must join the ground to be reached.** Stairs and ramps climb from the ground. A top that rises more than a step from the
  ground beside it (a rock with a 1 m lip, a block) is ground of its own that nothing reaches.
- **Make walkways wide.** A railing or an edge takes about half a metre of the top, and the game's pathfinding needs room:
  keep bridges, stairs and ramps at least 4 m across (a narrow rope bridge of 2 m takes one creature at a time). The route
  check (**Check paths**) says when one is too narrow or too winding.
- Only the model's art counts, not its walkmesh, so a top that looks walkable is walked as it looks.

## Your module's haks

Place and Scatter offer the game's own models until the Landscaper knows your module's haks. Tell it once, and they offer the
haks' placeables too; an export bakes and draws them, and lists the haks in the module it builds.

1. Choose **Area > Module haks…**.
2. Click **Use a module's haks…** and pick your module: the list fills with its haks, in its order. Or type their names, one a
   line, the highest first, as the toolset's hak list has them.
3. Click **Save**. The editor reloads with the haks' placeables; nothing restarts.

The haks must be in your user folder's `hak` (or the game's `data/hk`): the dialog names those it can't find. The list is kept in
`settings.json` in [the data folder](first-start.md#where-your-work-is). On a team server the team's module gives the haks, so the
item isn't there; if `LANDSCAPER_HAKS` or `--haks` is set, it wins, and the dialog says so.

## Past the edge

Scatter and Place work on [the band round the area](terrain.md#the-band-round-the-area) too: drag or click past the edge. What
stands there is scenery the game draws beyond the area, its own model within 25 m of the edge and a card (two crossed pictures)
farther out. It casts its shade and never blocks walking. On the band, *Not on steep ground or water* reads the band's slopes and
water, and Shift-drag erases there as inside.

- **Carry the scenery outward** (in the Scatter panel) fills the band with scenery like what stands within 25 m of the area's
  edge: the same models, in about the same density and mix, sized a little apart and turned at random, on dry ground no steeper
  than walkable, thinning a little towards the band's outer rim. A forest's edge goes on as forest and a clearing stays bare.
  Press it again and it tops the band up rather than doubling it. One undo takes it all back.
- **Place** keeps baked scenery within the band's outer edge. A **Placeable** stays inside the area: the game has no objects
  past its edge, so the editor says so and keeps it at the edge.
- Opening an area never adds anything to its band: only these tools do.

!!! tip "Scenery or a placeable"
    Place puts down scenery from a model. For a placeable with settings (a chest that holds items, a lever with a script), use
    [Things](things.md), which places one from its blueprint.

## In the toolset

Baked trees fade their crowns, as the stock forest tiles' trees do: on a model taller than 4 m, what stands more than 4 m above its
base fades, cut flat, and the trunk stays. In the game the crowns fade out about the player. In the toolset, turn on Fade Geometry
to hide them and work on the ground underneath, between the trunks. Bushes, boulders and rocks stay solid.
