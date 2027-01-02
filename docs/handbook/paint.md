# Paint and the mix brush

Paint the ground with one texture, or with a mix of several in patches, so a meadow isn't one flat green.

<!-- video 02-paint -->

## Paint with one texture

1. Pick **Paint** (`5`). The panel lists the texture library by category.
2. Keep **One texture** on and click a texture. Its tile then shows that texture.
3. Drag over the ground. **Strength** sets how much each stroke covers.
4. **Softness** sets how far the texture fades out towards the brush's rim. At 0 the brush paints hard, one texture a point, as
   before. Above it, each point under the fade keeps the new texture and the old one by weight, and the edge lies where the fade
   is half way: between the points, where the brush put it, not on their 0.625 m grid.

Click a category's heading to fold it away, or use **Collapse all** and **Expand all**. A folded category still shows the
texture you paint with.

The top of the panel stays in view as the textures scroll: **Brush** or **Fill a shape**, **One texture** or **Mix**, and two ways
to find a texture.

- **Search…**: type part of its name, its category or its pack (`dry gra`, `rock`). Only the matches show, from every category,
  folded or not. Escape empties the box.
- **All kinds**: pick a category to see it alone, or **In this area** for the textures the area already has. The search then looks
  in those only.

![The Paint tool with the texture library](../assets/handbook/paint.webp)

## Turn or mirror a texture

Some textures run one way: the roots across a rooty road, the planks of a floor, the layers of a rock face. **Turn** and
**Mirror**, above the textures, lay the texture another way round.

- **Turn** lays it 0°, 90°, 180° or 270° round, clockwise as seen from above. 0° is the texture as it comes.
- **Mirror** lays it mirrored, left for right, before it is turned. Mirrored and turned 180° is the texture upside down.

The swatches show each texture as it will be laid. The setting holds for the brush, Fill a shape and the roads, stream beds
and cliff faces Draw paints. With **Mix**, every texture in the mix is laid the same way, so the mix keeps one direction
across its patches. Picking a texture up from the ground (`I`) picks its turn too.

Only quarter turns are offered: a texture repeats every few metres, and turned to any other angle its repeats would meet in
seams.

Each turn or mirror of a texture is a texture of its own in the area. It counts towards the area's limit of 255 textures,
and the editor says so when a stroke would go past it. In the game, each is its own turned copy of the picture in the shared
texture hak, made the first time an area paints with it and shared by every area that paints the same turn. An area saved
before turns existed opens and exports as it was.

## Pick a texture up from the ground

Press `I` (or click **Pick from the ground**, or Alt-click) and click the ground. On ground you painted it picks that texture.
On an imported area it picks the tileset's own texture under the click and adds it to the library, under **Tileset**, the first
time. It then paints like any other texture and goes into your texture hak at export.

## Replace a texture

To swap one texture for another everywhere it is, choose what to paint (one texture or a mix), click **Replace…**, then click
ground with the texture to swap. All of it becomes what Paint paints, over the area and the scenery band past its edge, in
one step: Ctrl+Z takes it back.

- To replace it in one part only, switch to **Fill a shape** first, outline the part, then click the ground: only the ground
  inside the outline changes.
- **Soft edge** (metres, 2 to start) fades the new paint over the ground beside it, and in from an outline's border, so it
  meets the other textures as a soft brush would. At 0 the edges stay as they were.
- Ground that was only partly that texture, at a soft brush's edge, keeps its other part, so soft edges stay soft.
- A mix replaces with all its patches; its **Cover** isn't used, since the uncovered part would still be the old texture.
- On an imported area its tiles' ground is one texture to the editor, so picking it replaces all of that ground.

## Walls and steep ground

The ground's texture is drawn from above on level ground and from the side on walls and cliffs, so it keeps its size on every
slope. Where a wall meets the floor, the floor is drawn from above right up to the wall and the wall from the side right down
to the floor, so the two meet at a clean edge, in the editor and in the game.

The starter set's cliff rock, swamp rock and canyon rock repeat up a tall face as one rock: the moss, grass or sand along the
foot of the game's pictures is left out, so a 20 m cliff has no stripe every 4 m. For moss at a cliff's foot, paint the ground
there.

## Paint a mix

The mix brush paints a blend of textures in patches: grass with dry patches and dirt, sand with pebbles.

1. Switch the panel to **Mix**, or Shift-click a texture to start one.
2. Click textures to put them in the mix or take them out. Shift-pick from the ground adds the texture under the cursor.
3. Each texture in the mix has a slider: its share of the mix. Set **Patch size**: how large each texture's patches are.
4. Drag over the ground. The strength slider becomes **Cover**: how much of the ground under the brush the mix paints.

- **Soft edge** fades the mix in by weight towards the brush's rim, so a stroke has no hard edge, and blends neighbouring
  patches into each other over about a third of the patch size. Without it, patches meet at a sharp line.
- **Reshuffle** lays the patches out anew for the next strokes.
- **Clear** takes every texture out of the mix.
- A mix has one turn, the panel's **Turn** and **Mirror**. A Shift-pick that starts a mix takes the turn of the ground it picks.

### Pick a mix up from the ground

To paint more of a mixed ground as it is, press Shift+I (or click **Pick the mix**) and click it. Every texture under the
brush goes into the mix, its slider set by how much of that ground it covers, and Mix comes on; the status line names each
with its share. Set the brush size first: the larger the brush, the more of the ground it measures.

- A texture covering less than 5% of the ground under the brush is left out, and the mix keeps the 8 largest.
- The sliders run from 1 to 10, so the shares are rounded: 73% and 27% come back as 71% and 29%.
- Patch size, soft edge and the shuffle stay as the panel has them: the ground doesn't keep them.
- The mix takes the turn of its largest texture, as laid there.
- On an imported area its tiles' ground is left out: pick those textures one at a time with **Pick from the ground**.
- Where only one texture is under the brush, it picks that one, as **Pick from the ground** does.

![The Paint tool painting a mix](../assets/handbook/mix.webp)

## Fill a shape

To paint a whole part of the area at once (a meadow, a rock face, a road's verge), outline it instead of brushing it.

1. In **Paint**, switch the panel from **Brush** to **Fill a shape**.
2. Click the ground to lay the outline's corners. The outline follows the ground as you draw it.
3. Click the first corner (it has a small ring) or press Enter. The inside is painted, and the outline goes.

- **Shift-drag** lays a rectangle and fills it when you let go.
- **Backspace** takes the last corner back; **Escape** drops the outline without painting.
- With **One texture**, **Softness** fades the paint in from the outline, over that share of the brush's size: at 50% and a
  brush of 6 m the edge fades in over its outermost 3 m. At 0 the edge is hard.
- With **Mix**, the shape is painted in the mix's patches, its **Cover** of them, faded in at the edge when **Soft edge** is on.
- An outline that crosses the area's edge paints the scenery band past it too.
- A fill is one step: Ctrl+Z takes it back. There is no limit on its size; a large one says so while it paints.

![A shape filled with grey rock](../assets/handbook/shape.webp)

## Ground cover

**Ground cover**, above the textures, grows small things out of the ground where you paint: a few blades of grass here, a flower
there. They are part of the ground in the game, not placeables, so they cost no objects and nobody can click them or bump into
them.

1. Pick **Pebbles**, **Grass**, **Weeds**, **Flowers**, **Dandelions** or **Mixed** (mostly grass, with some of each of the
   others, but no dandelions).
2. Set **Amount**: a few here and there at a third, thick at full. They grow in loose patches, never evenly.
3. Paint with the brush or fill a shape. The texture goes down too; tick **Cover only** to keep the ground as it is.

To take cover off, pick **None** and paint over it. With **Cover only** ticked, None takes the plants and leaves the texture.

The plants are too small to see from where you build, so while you paint cover, or take it off with **Cover only**, the ground is
tinted where it grows: a colour for each kind, stronger where there is more, with a key to the colours at the foot of the view.
**Ground cover, by colour** in the **Show** menu (`K`) shows it with any tool, or turns it off while you paint. The browser remembers
both. It is in the view only.

- Nothing grows on steep ground, under water, in a chasm, under walls or solid objects, or on a road, stream or other curve drawn
  over it. Move the road and the cover is there again. Cover painted onto a road after it was drawn does grow on it.
- Cover at the area's edge goes on thinning out over the scenery past it.
- A tile covered thickly adds up to about 380 KB of model. Paint it where players walk, not over the whole of a large area.
- A texture can carry its own ground cover: choosing it sets the row to that kind and amount, and you can still change them.
  Choosing a texture without its own gives back what the row had, unless you changed it in between. In the library's
  `catalog.json`, such an entry has `"cover": { "kind": "dandelions", "amount": 12 }` (a kind above in lower case, an amount
  from 1 to 31). Two entries may share a picture: give the second its own `id` and `name` and the same `file`, `render` and
  `swatch`. It is still a texture of its own, in the area's list and in the hak.

![Mixed ground cover painted on grass](../assets/handbook/ground-cover.webp)

## Edges in the game

Where two textures meet, the export doesn't draw the paint's grid (a point every 0.625 m). Hard paint is smoothed over about
1.5 m and the edge drawn along that. Natural ground gets a ragged edge, gravel poking into snow; laid surfaces such as cobbles,
flagstones, floors and planks get a sharp one. A texture whose `edge` in `catalog.json` is `soft` blends into its neighbour.
Where two styles meet, the softer wins: soft, then ragged, then sharp.

Soft paint fades as wide as it was painted, whatever the textures' edge: a brush's **Softness**, a mix's **Soft edge**, and a
road's or a stream bed's **Soft edge** on the [Draw](draw.md) tool. Natural ground keeps a little of its raggedness inside the
fade. With **Blended** ground (the export's default) a steep bank inside a fade, such as a stream's, fades too; with **Baked**
ground steep faces still take one texture each.

- Each point holds two textures at most. Painting a third over one keeps the two that weigh most there; the third goes. That
  only happens where three textures meet, and moves the meeting point by centimetres.
- A line of hard paint one point wide, or a patch of up to about two points by two, is smoothed away. Paint narrow lines with
  some Softness, or at least two points wide.
- The sample landscapes write their edges by weight too: the snowy pass's snow ends where the slope passes about 60 degrees.
- Steep ground's paint stops at its foot: the ground in front of a cliff or bank is smoothed with its own paint, so the cliff's
  rock doesn't spread onto the grass before it. Where a soft brush faded the ground there (a cliff's ends), the fade runs on to
  the foot as the brush left it beside the foot. Where the ground in front is steeper than about 40 degrees, the cliff's paint
  still runs onto it, so the face's foot doesn't end in a ragged edge. Along a foot whose paint stops, the game's faces are cut
  where the ground turns steep, so the rock ends in a line along the foot, also where it runs at a slant.
- The editor draws the same edges, so what you paint is what the game shows.

## How large a texture is drawn

Every texture repeats every 4 m of ground. The starter set's close-ups of small things repeat their picture inside those 4 m, so
the stones come out a believable size from the game's camera and at eye level: pebbles and cobbles twice each way, and so are
brick and plank floors, fieldstone walls and rippled sand. Drawn once across 4 m, a pebble was a foot wide.

The cliff rock, swamp rock and canyon rock repeat every 8 m instead: their fine layers, repeated every 4 m up a 20 m wall,
blurred into streaks like fur from the game's camera. A texture's `metres` in the library's `catalog.json` sets how much ground
one repeat covers (4 when it doesn't say).

Natural ground and rock don't show their repeat as a grid: each repeat is drawn in small cells, each shifted its own way and
blended into its neighbours, with a slow change of brightness over tens of metres, in the game and in the editor. Laid surfaces
(cobbles, planks, flagstones, brick) keep their regular pattern. A texture's `vary` in `catalog.json` turns it on (`true`) or off
(`false`); without it, a texture with a broken edge is varied and one with a crisp edge is not.

A library made before this gets the new pictures the next time the Landscaper starts, unless you changed one; it is then
yours and left alone. For a texture of your own, make its picture cover 4 m of ground.

## Relief: normal maps

A texture can bring a normal map: a second picture that says which way each bit of its surface faces, so the stones of a
cobbled street or the slabs of a floor catch the light on one side and fall into shade on the other. Texture packs may bring
them (see [Texture packs](texture-packs.md)); for a picture of your own, see [Your own textures](#your-own-textures).

The starter set has them for Pebbles, Cobblestones, Flagstones, Stone floor, Fieldstone and Fieldstone wall. The game has none, so
they were made once from the game's own pictures and ship with the Landscaper. A library made before this gets them the next time
the Landscaper starts, unless you changed that texture; it is then yours and stays flat.

- In the game, ground painted with such a texture is lit with its relief, by the sun and the moon and by tile lights and
  torches. The relief doesn't make the ground darker or lighter overall, only bumpy.
- A tile of one texture always takes it. Where textures meet, **Blended** ground (the export's default) takes the normal maps of
  up to four textures a tile; a tile mixing five or six takes those of the two that cover most of it, seven of one, eight none,
  as the game binds at most eleven pictures to a tile. The others draw flat on that tile. **Baked** ground draws its mixed tiles
  flat.
- The game draws relief only where it lights the ground pixel by pixel: at its lowest lighting setting, which lights by corner,
  the ground draws flat, as before.
- A turned or mirrored texture's relief turns with it.
- **Show > Ground relief (normal maps):** lights stones and cobbles with their textures' normal maps, as the game does. Untick
  on a slow machine; the view only.

## Your own textures

**Add your own…** puts textures of yours in the library, to paint with like any other.

1. Say where they come from:
    - **From your haks:** the textures of the haks set in **Area > Module haks…**. Search by part of a name, or pick one hak, and
      click each texture you want.
    - **From picture files:** drop them on the window or choose them. PNG, TGA, DDS, JPG and WebP work. A picture should repeat
      without a seam; one larger than 512 px a side is made smaller.
2. Under **To add**, change a name if you like.
3. Give them a **Category** in the panel (**My textures** when you leave it empty), the **Footsteps** heard on them, and how many
   metres of ground the picture covers before it repeats. Tick **Regular pattern** for tiles, bricks, planks and the like. Other
   textures have their repeat broken up so it doesn't show as a grid, which would spoil a pattern.
4. Click **Add**. The first one is then ready to paint with.

- A normal map called as its picture with `_n` after it (`rock.png` and `rock_n.png`, or both in a hak) goes in with it. Green
  points up the picture, as OpenGL has it.
- Pick pictures of a surface. The gaps of a cut-out one, such as tufts of grass, are filled in on the ground.
- Adding a hak's texture again takes the place of the one you added before: do that after changing the hak, or to put its
  category, footsteps, size or pattern right.
- **Added to the library**, at the bottom, lists those the library has of its own. **Remove** takes one out, unless an area still
  paints with it.
- Exports put them in `ls_textures.hak`, so your module needs no other hak for them. Use art you may put in a hak.
- On a team server the library is the whole team's, so only admins add or remove.

`landscaper textures` does the same from the command line for many at once: see
[On your machine or a server](../SELF-HOSTING.md#textures).

## More textures

**Get more textures** lists the texture packs on offer. See [Texture packs](texture-packs.md).

## Missing textures

An area painted on another library can name textures this one hasn't got. The editor draws them as a magenta checker and says
which, and how much of the ground each covers; Export refuses until they are gone. Click **Add or swap them…**:

- **Add from the game** makes starter textures from your game's files. On a team server only an admin sees it.
- **Swap** paints that texture's ground with one the library has. It suggests one made from the same game texture, else one of the
  same category. Undo takes a swap back.
