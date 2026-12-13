# An area from a 3D model

AI tools such as Meshy make a *diorama* of a landscape from a picture or a few words: a square block of land with hills,
cliffs, roads, a river, trees and a few buildings, cut off at the sides like a model on a table. The Landscaper turns one of
those GLB files into an area for you to finish by hand: the shape of the land, its paint, its roads, water and woods, and the
model itself as pictures to build by.

## Make one

1. Choose **File**, **New area from a 3D model** and pick the `.glb` file.
2. Set its size and look:
   - **Tiles across:** the area's side, 3 to 32 tiles (16 by default, 160 m across), as for a new area. The model is scaled
     to fit.
   - **Heights ×:** heights times this, 0.25 to 4. At 1 the area keeps the model's own proportions: a model's 40 m hills at
     16 tiles are 80 m at 32.
   - **Smoothing:** off, light (the default) or medium. Meshy's ground has lumps under a metre, which make slopes too steep
     to walk; light smoothing takes most of them off.
3. Choose **Read the model**. The dialog shows the model from above, its heights in grey, and its **colour groups**: up to
   10, the colours its ground falls into plus the ground under its trees and under its roofs, each with the share of the area
   it covers. Each group has a **role** (below) and a **texture** from the library: change either.
4. Tick the features to draw: **Roads**, **Lakes and rivers**, **Tree patches**, **Building pins**, **Boulders**.
5. Give the area a name and choose **Create**. The area opens. The editor then draws the roads, lakes and streams with its
   own [Draw](draw.md) tools, so each is a real road or lake you can select, move, undo and redraw; the status line says how
   many of each were drawn, and why any were not.

## Colour groups and roles

The model's own picture is not used as paint: it is blurry at the area's scale, with its light baked in. Instead its colours
are sorted into groups, and each group is painted with one library texture. The texture suggested is the one nearest the
group's colour (its lightness counts for little, since the model's shadows are in it), passing over patchy textures whose
average hides two colours (snow through brown heather); a group that is mostly steeper than 40° gets a rock texture.

A model's light is baked into its colours, so one meadow comes out as a sunlit and a shaded group. Groups of one surface in
different light, the same hue a little lighter or darker, are joined into one with one texture: grass with grass or earth,
rock with rock, road with road, steep or not alike. Where two groups meet, their textures blend over a few metres instead of
meeting along a line.

Each group's **role** says what its ground is: grass, earth, rock, road, water, white water, tree, roof or other. The roles
decide what becomes a road, a lake, a river or a tree patch, so set them right before you choose **Create**. The import guesses them
from the colours, the slopes and where each group lies: blue or green-blue ground lying level or down a channel is water, a
little white down a channel white water, grey ground that isn't steep a road, and a darker patch on the flat a pond when it is
one sheet and a track when it is spread out. Check the road and water ones above all: a muddy pond and a dirt road look alike.

## What comes in

- **Heights:** what a camera straight above sees of the model, its highest surface at each point. An overhang becomes its top;
  a tunnel disappears. The model's sides and base are left out, and a hole takes the height of the ground beside it. Where
  the square reaches past the model (an island's corners), the ground is flat at the model's lowest height, rising into its
  edge over 15 m, and painted with its lowest earth group.
- **Trees and roofs are taken off the ground:** anything over a metre above the ground round it, in a tree's or a roof's
  colour, leaves the ground under it. So do wider buildings: grey or brown-grey blocks up to about 40 m across, standing over
  3.5 m and flat inside their walls. A pitched roof wider than 8 m, or a building in other colours, stays in the ground.
- **Paint:** each group's texture, blended into the next over a few metres in the paint's blend layer (see [Paint](paint.md)).
- **Boulders:** grey lumps standing in the grass, 1 to 200 m², rounded and wider than tall, are taken off the ground and
  placed as rocks from the library: the loose rocks and boulders wider than tall, each boulder the rock nearest its shape and
  colour, scaled to its width and sunk a fifth of its height. Untick **Boulders** to leave them out; the ground under them is
  still taken off.
- **References:** the model from above, laid over the area as a map, and two looks at it from low down, to match by eye. See
  them in the **Underlay** panel.
- **Roads, lakes, rivers:** drawn by the editor's Draw tools. Water in the Landscaper is level, so a river running downhill is
  a stream bed with level pools stepping down it.
- **Trees:** patches planted as closed forest edges, with the trees you pick in the dialog.
- **Buildings:** waypoints with a map note giving each one's size and height. Nothing is placed: choose the placeables
  yourself.
- **The band past the edge:** grown from the ground near the edge, as **Refill the band** grows it, so the model's cut-off
  sides don't run out past the edge as long stripes.

## On the command line

```sh
landscaper import glb MODEL.glb NAME [DIR] --tiles 16 --exaggerate 1 --smooth light
```

It writes, in `DIR` (the exports folder when not given):

- `NAME.json`: the area file, with the heights, the suggested textures and the grown band. Open it with **File**,
  **Open area file…**.
- `NAME.features.json`: the roads, lakes, rivers, tree patches, buildings and boulders the model shows, in metres from the area's
  south-west corner. The command line can't draw them: drawing needs the editor.
- `NAME.top.png`, `NAME.look1.png`, `NAME.look2.png`: the reference pictures.

It prints what it found: the triangles, the relief, the share of ground under trees or roofs, and each colour group with its
role and texture. The name is the area's: lower case letters, digits and `_`, at most 9.

## Limits

- One `.glb` file, up to 512 MB and 20 million triangles, with its pictures inside it (PNG or JPEG). A glTF that points at other
  files is refused.
- The model's base must be its lowest part: the import finds the footprint from the lowest 2% of its height, and cuts 1% off
  each side for a diorama's rim.
- The area is square. A model longer one way fills the square along its longer side; the strips left at the other sides
  are flat ground, as an island's corners are.
- Tried on Meshy's dioramas. Other tools may bake their colours or scale differently: check the groups' roles.
