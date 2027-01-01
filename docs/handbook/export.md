# Export

**Export to NWN** builds the area into the game: its hak into your user folder's `hak/`, its module into `modules/`. Open the
module in the toolset or the game.

## Export an area

1. Click **Export to NWN** in the toolbar. The [Export settings](#export-settings) dialog opens; press **Export** (or `Enter`).
2. The export builds the tiles, the hak and the module, then checks paths: it sends the game's pathfinding along random routes
   over the area.
3. Read the result in the report, and on the map with **Markers** (`M`) on: they start hidden.
   - **Red markers:** a route is blocked: it stops short, and shorter clicks don't get there either. Open up the ground between
     the two ends.
   - **Orange markers:** a tile that costs the game's search within a tile too much. The report says why: what stands in the way
     there (two trees on open ground can be enough: move or take away one), or a winding passage (straighten or widen it).

## Export settings

**Export to NWN** opens the **Export settings** dialog each time. It holds every choice that changes what the export builds.
Under each is one line on the way you chose, for the open area: what it does and about how much hak it takes there. An option
that makes no difference in the open area is hidden: **Smaller download** and **Ground picture size** when nothing is baked
into a picture, **Imported tiles** unless the area is an import. The **?**
beside each option opens its section below. The area keeps your choices, so `Enter` exports again as last time; `Esc` closes
the dialog without exporting. For a canvas, the dialog's choices are its every piece's.

![The Export settings dialog on the grassland showcase](../assets/handbook/export-settings.webp)

- **Ground where textures meet**: **Blended** (the default) or **Baked** ([below](#ground-where-textures-meet)).
- **Smaller download**: **Off** (the default) or **On** ([below](#a-smaller-download)).
- **Scenery past the edge**: **Build it** (the default) or **None**; an import also offers **Keep the original border**
  ([below](#scenery-past-the-edge)).
- **Imported tiles**: **Keep untouched** (the default) or **Rebuild all** ([below](#imported-tiles)).
- **Ground picture size**: **512 px** (the default), **256 px** or **1024 px** ([below](#ground-picture-size)).
- **Trees as placeables**: **On** (the default) or **Off** ([below](#trees-as-placeables)).
- **Deep water**: **Closed** (the default), **Walkable (lake bed)**, **Swim depth** or **Diving** ([below](#walkable-deep-water)).
- **Sun shadows**: **On** (the default) or **Off** ([below](#sun-shadows)).

The sizes come from the open area: its tiles, the tiles that mix textures, the objects past the edge, and an import's kept
tiles as the last path check counted them. They are estimates, from the measurements in the sections below. Once the area has
been exported, the dialog also gives this export's whole hak, about (the last export's, with your changes since), and the last
export's hak size and how long it took, from its report. The report says what each setting was, and names any
[debugging switch](../DEBUGGING.md) that overrode it.

The light, the fog, the sky, the shadows' strength and the grass stay in [Sky & fog](atmosphere.md): they change how the area
looks, not what the export builds.

### Ground where textures meet

**Ground where textures meet** chooses how the game draws a tile painted with more than one texture. Its note says how many
tiles mix textures in the open area and what each way costs there.

- **Blended** (the default): the game mixes the library textures as it draws, from a small map a tile (12 KB for two or three
  textures, 16 KB for four, up to 32 KB for more). The grassland showcase's hak is 22 MB instead of 49 MB and its export five
  times faster, the edge scenery's pictures shrink the same way, and up close the ground is as sharp as a tile of one texture.
  It is slower to draw where textures meet: on a GTX 1050 or a laptop's Intel Iris Plus, about a tenth to a third fewer frames
  there. Players with an older or slower graphics card feel it first.
- **Baked**: the export draws each such tile into a picture of its own, 512 pixels for its 10 m. Each picture adds about
  171 KB to the area's hak, and drawing them is most of a big export's time. Up close the ground is soft: a pixel covers 2 cm.
  Choose it when frame rate matters more than the hak's size.

The dialog gives the ground's size both ways in the open area: the baked pictures, or the blended maps, of its tiles that mix
textures, and the ground past the edge too when its scenery is built. Measured again on the grassland showcase with the edge
scenery built, its hak went from 52.6 MB baked to 26.6 MB blended.

Either way looks alike from the play camera. Blended, the texture a tile shows least can look a little softer than the rest on
ground seen at a slant, a few tiles off. A tile with an imported area's ground or a decal (a piece of that ground under a
thing; they go once it is all painted over) stays baked, as does one of more than eight textures. The editor's 3D view draws mixed ground at full detail, as blended ground is, so it shows baked ground
sharper up close than the game will. The export's report says which way it drew the ground and how big the hak came out.

### A smaller download

**Smaller download** encodes the area's baked ground pictures, its tiles' and those past the edge, so they compress better. The
hak stays the same size, but players download less of it: on the grassland showcase a tenth less through NWSync (32.3 MB
instead of 35.8 MB), on the canyon 7 % less. The export takes a sixth more processor time, and the ground is a little softer up
close. Measured on the grassland and canyon showcases: players download about 7 to 10 % less, and the export takes about 13 to
16 % longer. Shadow maps are left as they are, as their pixels are stretched far enough for the change to show. It is off unless
you turn it on; the report says when it was on. With blended ground and no tile baked, there is nothing to encode, and the
dialog hides it.

### Scenery past the edge

**Scenery past the edge** chooses what the game draws in the 50 m past the area's edge.

- **Build it** (the default): the export builds [the band round the area](terrain.md#the-band-round-the-area) into the game
  ([Past the edge in the game](#past-the-edge-in-the-game)). The dialog gives its size and how many objects stand on the band.
  The band's ground is about 200 bytes of hak a square metre baked and 80 blended (the grassland showcase's 42,000 m² band, with
  nothing standing on it: 7.9 MB baked, 3.3 MB blended), and each tree within 25 m of the edge about 40 KB, as its own model
  (the forest showcase's 1,671 came to 67 MB). In the forest showcase the scenery past the edge is about a quarter of the hak.
- **None**: nothing past the edge but the fog colour. On a canvas it also leaves out the neighbouring pieces past each cut.

A cave or an interior builds its band too, so its floor, water and ceiling run on past its open edges instead of stopping in a
line; rock that stands to the edge stays black there.

An imported area offers three ways, its default the first:

- **Keep the original border**: past the tiles along its edge the game draws the original tileset's own border, its hills and
  trees, as in the original area, for a few KB of hak (1 KB for the rural tileset's edge table, about 12 KB for Layonara's
  summer forest); the tiles along the edge stay the original's ([An imported area's border](#an-imported-areas-border)).
- **Rebuild the edge scenery**: builds the band instead, so the tiles along the edge are built again to draw it. The untouched
  Lake Dantuc: 25.9 MB of hak, against 2.0 MB with its original border.
- **None**: nothing past the edge but the fog colour.

**Fade** sets how far past each side (west, east, south and north) the scenery fades into the fog colour, as two distances in
metres, `25-50` on a side left empty. The fade ends by 50 m, where the scenery ends. A wood standing past one side can keep its
ground dark farther out, with `43-50` there, without a pale band under its crowns. Past a corner the two sides' fades blend.

Once you shape the import's band, or place something on it, the original border can't be kept: the band is built either way,
and the tiles along the edge draw it. A tile along the edge you change gets the Landscaper's scenery past it either way.

### Imported tiles

**Imported tiles** shows for an imported area only ([An imported area's tiles](#an-imported-areas-tiles)).

- **Keep untouched** (the default): every tile you didn't change stays the original tileset's own, with nothing in the hak.
- **Rebuild all**: every tile is built again as the Landscaper's own, each untouched one about 370 KB more and a longer export.
  The untouched Lake Dantuc's 140 tiles: 2.3 MB of hak kept, about 53 MB rebuilt.

**Check paths** (or an export) counts the untouched tiles; until then the dialog takes every tile with imported ground as
untouched, as a fresh import's are. When no tile is untouched, both ways export the same, and the dialog hides the choice.

### Ground picture size

**Ground picture size** is each baked tile's ground picture: **512 px** for its 10 m (the default), **256 px** (a quarter of the
pictures' size in the hak, and softer up close) or **1024 px** (sharper up close, four times their size). On the grassland
showcase the export took about two thirds as long at 256 px and about twice as long at 1024 px. Blended ground has few baked
pictures (an import's rebuilt tiles, the ground past the edge when baked); when nothing is baked into a picture, the dialog
hides the choice.

### Trees as placeables

A baked tree is copied into every tile it stands over, each copy a few dozen KB of hak. **Trees as placeables** writes the area's trees into
its area file as placeables instead: the game draws each from its own model, so it costs about 2.4 KB of module and nothing in the hak but 4
KB of materials an area. A tree here is any object standing more than 4 m tall (the height at which a baked crown starts to fade); bushes,
ferns, weeds and rocks stay baked and merged into the tiles. Each tree stands where it did, at its bearing and size, still casts its shadow
onto the ground and onto the baked objects round it, and still blocks walking. With blended ground, the vale showcase's hak goes from 53.3
to 29.1 MB, the forest's from 267.6 to 188.4 MB, the grassland's from 27.5 to 22.6 MB; the snowy pass's 45 pines save 0.4 MB. Trees past the
edge stay baked or cards, as a placeable can't stand outside the area, and an object you set as a placeable in Place is written as before.

The game draws a placeable tree from its own model, so the export can't darken its vertices as it does a baked tree's. Each
tree's placeable carries its shade instead: the shade at its foot and at its top, worked out as for a baked tree (other crowns
over it, a cliff's shadow), set as a material parameter in the area file and read by a small material named after each tree
texture. It costs about 0.6 KB of module a tree and 4 KB of hak; no model is copied. On the vale showcase, a shaded tree comes out
within 3 levels of brightness (of 255) of the baked one, where unshaded it was 6 to 19 lighter. The game reads a placeable's
material only for one it sends from the server, so these trees are not static: they are sent to the whole area at once, and
unlike a baked crown they aren't cut away between the camera and the player. Each tree is a few draws of its own, where a baked
tile draws all its trees of one texture at once, so a dense forest draws slower: on a GTX 1050, the forest showcase drew about
16% slower than baked (80 to 67 frames a second), while the vale and the grassland drew as fast. It is on unless you turn it off.
A tree whose texture has a material of its own can't take the shade, and is written static as before, unless it isn't at size 1:
the game draws a static placeable at its model's size, under its shadow at the size you gave it, so a tree or a rock you sized
(a rock made bigger than 4 m tall is a tree here) is written not static and seen across the area, as a shaded one.
An area with nothing standing in it has no trees to write, and the dialog hides the choice.

### Sun shadows

The game lights every area from one direction that never moves, so the export paints each tile's shade map with shadows cast
away from that sun, and with the sky's shade: the soft dark in hollows, at the feet of cliffs and walls, and under things.
**Sun shadows: Off** leaves the sun's shadows out and keeps the sky's shade, as a cave's shade maps always have it. Use it for
a module whose own shaders draw shadows that follow a sun moving through the day: painted ones would point the wrong way most
of the day. The editor's view then shows the ground without them too. The dialog shows the choice only for an area with
shadows, above ground.

A module whose tree models draw their own moving shadow can name the fragment shaders they draw it with, in the setting
`LANDSCAPER_OWN_SHADOW_SHADERS` ([Configuration](../CONFIGURATION.md)). A baked object or tree whose model has a material with
one of those shaders then casts no sun shadow in the shade maps, even with **Sun shadows** on, so its two shadows never point
two ways. It keeps a light sky shade under it, half of what its crown would give, as the shade map stays the same all year
while a tree may lose its leaves. Buildings, walls and cliffs keep their sun shadows.

### Walkable deep water

**Deep water: Walkable (lake bed)**, **Swim depth** and **Diving** are for a module that scripts swimming or diving. Such a script tells deep
water from the shallows by the walkmesh surface under the creature (`GetSurfaceMaterial`), so the water deeper than 0.5 m keeps
the game's deep-water surface (row 17 of `surfacemat.2da`), but the Landscaper treats it as walked ground: the tile walkmeshes
keep it as ground creatures stand on, the path nodes and the path check route through it, and a canvas's crossings may cross
it. The water looks the same.

The game itself walks a surface only where `surfacemat.2da` says so, and its own table says deep water isn't walkable. The module
must change that: in its own `surfacemat.2da`, set row 17's `Walk` to `1`. The Landscaper never writes a `surfacemat.2da`, as one
in its hak would override the module's. If the module doesn't, creatures still won't enter the deep water, but the path nodes say
they can, so the game may plan a route across the water that a creature then can't follow. **Check paths** reads the module's
`surfacemat.2da` from its haks: when the row isn't walked there, it says so with one marker on each stretch of that water, how
much of it creatures can't enter and how many routes stop there, its routes stop at the water as they would in the game, and the
**Walkable** overlay shows that water red. It names the rows the module does walk that look like water, the likeliest first (a row
named for swimming before plain water), and **Use row** sets Export's surface row to the first one (Undo takes it back). Tiles an
import keeps as the original tileset's walk as that tileset made them.

**Surface row** (beside the choice, for all but Closed): the `surfacemat.2da` row walked deep water is written with,
17 (deep water) unless you set another, a whole number from 0 to 255. A team server may set its module's own row
(`LANDSCAPER_DEEP_WATER_SURFACE`, [Configuration](../CONFIGURATION.md)): the box then starts from that one, for an area whose
deep water was closed until now. Many modules use row 17 for chasms, pits or lava too, so
they can't make it walkable; give walked deep water a row of the module's own instead (`"deep_water_surface": 24` in the
area's `export`), and make that row walkable. Its swimming scripts then look for that row. Steep ground under the water, which
nothing walks, stays row 17.

Which to pick:

- **Walkable (lake bed)**: creatures walk the bottom of the water, however deep: for wading or walking under water, or a swim
  animation drawn at the feet.
- **Swim depth**: the walkmesh over deep water lies 0.9 m under the surface, or on the bed where that is higher. Swim
  animations hold the body about 0.6 to 0.7 m over the ground a creature stands on, so on the bed a swimmer is under the water;
  at swim depth its head and shoulders are out. Only the walkmesh is raised: the ground you see and the water stay as they are.
  It rises from the bed where the water gets deeper than 0.9 m, as a slope with no step, and a step between two water levels
  (a weir, a terraced river) becomes a slope, a wall where the levels are more than about 0.75 m apart. A bridge's deck stays
  over it, with less headroom under it than over the bed; a walkable object lower than the swim surface sinks under it.
  Only the walkmesh at swim depth, 0.8 m or more under the water, takes the deep-water surface row; the slope up to the shore,
  over deep water but shallower than that, keeps the wading surface (row 6), so a swim script never swims a creature that
  would stick out of the water. Creatures walk both.
- **Diving**: for a module that scripts diving, drawing a swimmer anywhere between the surface and the bed by lifting their body
  from the walkmesh. By the shore the walkmesh and its rows are as at Swim depth, so creatures walk in and out
  the same way. From where they swim, it becomes a
  smooth floor going down to the depth of the bed over the next 24 m, measured over the water from the nearest place a creature
  can walk in; cliffs and walls are no such place. The floor has one full depth for each body of water, that of all but the
  deepest twentieth of its bed, and at least 1.4 m under the surface. It doesn't follow the bed: it may lie over or under it,
  and shoals, rocks and cliffs under the water leave no holes in it. Rocks and land that come out of the water stay closed, and so
  does a solid object. All of it takes the surface row, however deep. A walkable object lower than swim depth is swum through.
  Water more than about 17 m deep gets a longer ramp, as creatures can't walk a steeper one. At a step between two water levels
  the floor is a slope; more than about 0.75 m apart, a wall, each side a body of water of its own. A swimmer steered by keyboard
  can cross from tile to tile wherever there is room, also where the game's path nodes have no way through (under a cliff whose
  top is on the same tile, in a narrow channel): there a click on the far side may find no way. Water with no shore to walk in
  from lies at full depth everywhere, and **Check paths** and the export's report say so.

  The export also tells the area's scripts what they need to know of the water, as variables in its GIT: `dive_area` (1),
  `dive_surface` (the water's height) and the drawn bed as a grid, `dive_cols` by `dive_rows` cells of `dive_cell` metres. Each
  row is a string, `dive_bed_0` the southernmost: four characters a cell, the bed's height in tenths of a metre, or `990` for land.
  Objects on the bed count as bed. Where water lies at several levels, they describe the level most of it is at. Each export writes
  them anew, and one without Diving takes them out. Variables of these names you set yourself stay until a Diving export.

**Short swimmers' row** (beside the surface row, empty unless you set one): a second `surfacemat.2da` row for the water
only short creatures swim, so a module's swimming can let tall ones wade there. It goes by the depth of the bed under the
water: under 0.6 m, the wading row (6); 0.6 to 1.2 m, the short swimmers' row; deeper, the surface row. A face goes by its
shallowest corner, so on a steep bed it takes the shallower row. The depths are the area's `"short_swim_depths": [0.6, 1.2]`
in its `export`; a team server may set the row and the depths for every area (`LANDSCAPER_DEEP_WATER_SHORT_SURFACE`,
`LANDSCAPER_SHORT_SWIM_DEPTHS`). The module must walk this row too, and **Check paths** says so where it doesn't, as for the
surface row. Empty, the export is the same as before it came.

At Swim depth and Diving, where the band reaches deeper than 0.9 m, the walkmesh follows the bed down to the band's deeper end, so a tall
creature wading there stands in water up to its chest or arms rather than its waist. Past it, the walkmesh rises back to swim
depth half as steeply as the bed falls, a slope with no step; that slope takes the short swimmers' row too, as only the
walkmesh at swim depth (0.8 to 1.0 m under the water) takes the surface row. A short creature swimming where the walkmesh
lies deeper than 0.9 m is under the water unless the module lifts it: the export writes the water's height into the area as
the float variable `ls_water_z` (in the area's GIT, with its other local variables, where the game reads them), so a script
can take the creature's height from it for the depth. It is written only where
the area has a short swimmers' row and all its water lies at one level; with water at several levels no one height fits, and
the variable is left out.

Either way, the module must make the surface row (17 unless you chose another) walkable in its own `surfacemat.2da`, as above.

Closed, the export is the same as before the setting came, and so is Walkable. An area with no water deeper than 0.5 m has
nothing to choose, and the dialog hides it.

## How long it takes

As the tiles start, the report box says how long the export should take and how many tiles a past export already made, for
example **About 3 min · 40 of 256 tiles already cached**. A bar follows it, with the step it is at and the time left:
**Building the tiles: 120 of 256 · about 1 min 20 s left**, then writing the hak, checking the routes and installing the
module.

- **What the estimate counts:** each tile's ground to bake and shadows to draw, unless an export kept them from before (an
  area exported again mostly has the same ground), the placed objects' triangles, and the threads the export works on.
- **This machine's speed:** each export measures how long those took here and keeps it for the next estimate
  (`export-speed.json` in the data folder). The first export on a machine goes by the Landscaper's own measurements, so its
  estimate can be a third out either way; the time left comes closer as the tiles finish.
- **Before it starts:** an export waits for a path check, an import or another export already under way, and says which:
  **Waiting for the path check of bay1 to finish (running 40 s)**. The first export after the texture library changed
  builds the shared textures first (**Building the shared textures**), a few seconds for most libraries.
- **Cancel export** stops it at the next tile. Nothing changes: the last export's module and hak stay as they were. The page
  in a browser has no **Cancel**, as its engine can't be reached until the export ends, and counts one thread.

A module already there takes only the new tiles. The module before is kept as `<module>.mod.bak`, and a failed export leaves the
module and the hak as they were. `report.json`, beside the module, holds the whole report, with every route checked in
`checked_routes`; a route too long for one click also lists the points its clicks aim at, in order (`waypoints`).

The path check walks each route as a player's click: a player character's size, and the time the game gives a player's request
to find its way, 5 calls of 12 ms. A creature the game moves for itself gets 100 calls of 1 ms and a coarser search, so a
monster can find a way, or fail to, where a player doesn't.

![Check paths on a wooded valley: every route gets there, and orange markers show the tiles too winding](../assets/handbook/export.webp)

## Routes too long for one click

The game's route search gives up when the way is about 20 tiles (200 m) longer than going straight there, so in a long descent
one click from one end to the other walks a few metres and stops. Two or three shorter clicks get there. The path check tries
those shorter clicks for each route that stops: when they get there, the route counts as working, too long for one click. It is
not blocked and has no marker; the report says how many there are and how many clicks they take.

![Check paths on the sample descending cave: all 400 routes work, 105 of them in 2 or 3 shorter clicks](../assets/handbook/long-routes.webp)

The path check tests a straight walk against each placeable's own walkmesh, as the game does, not only against the ground the
tiles leave walkable: a walk that stops short stops before a torch on its line, where the game's stops. Its search for a way
round within a tile doesn't count placeables yet.

## Check without exporting

- **Check paths** runs the path check with nothing exported.
- **The paths button** checks paths after each edit and says how it went: **Paths…** while it checks, **Paths OK** (green),
  every route gets there; **N spots** (orange), every route gets there but some tiles are too winding or a passage is closed;
  **N blocked** (red), routes that don't get there. Its tooltip counts the routes too long for one click. Click it to turn the
  check after each edit off (**Paths off**) or on.
- **Markers** (`M`) shows or hides the markers; the checks go on. They start hidden, and the browser remembers your choice.

## What stops an export

A thing or entrance more than 10 m outside the area, an object past the band, an object scaled outside 0.1 to 5, or an entrance
wider or deeper than the area stops the export, with a message naming it. Move it or take it out, and export again.

## Past the edge in the game

The game draws scenery for 50 m past an area's edge. An outdoor area's export builds that scenery from
[the band round the area](terrain.md#the-band-round-the-area): its ground, its paint and its water, as you shaped them, fading
into the area's fog colour from 25 m out ([Fade](#scenery-past-the-edge) sets each side's).
Trees standing past the edge are drawn there too: their own models within 25 m of
the edge, and farther out as cards, two crossed pictures of the tree ([Scatter and Place](scatter.md#past-the-edge) put them
there). They cast their shade and block nothing. Nothing past the edge is walked, and the path check sends no route there. The
report counts the objects on the band: scenery past the edge, not objects outside the area. In a cave the floor and water run on
past its open edges under the ceiling, and its rock up to the roof is left black.

## What goes into the game

- `<area>.hak`: the area's own tiles (an import's changed ones only), with the scenery, shadows and particles baked in, and
  the ground where textures meet as the area draws it ([baked or blended](#ground-where-textures-meet)); the
  report says which, and the hak's size.
- `ls_textures.hak`: the texture library's textures the area paints with, shared by every area.
- `ls_skies.hak`: the installed sky packs' skies, when there are any.
- the module, with the area, its doors, its things and the blueprints, conversations and scripts it uses.

### Bridges in the game

A [bridge](draw.md#bridges) over water, a chasm or ground less than 0.5 m under its deck is in its tiles' own walkmesh. Where
creatures can walk the ground well under the deck, the game can't hold both in one walkmesh: the export stacks those tiles
for the NWNX WalkLayers plugin. Each stacked tile is placed with both the ground and the deck (what clients draw and click on),
and the tileset holds two more tiles for it, never placed: one with the ground's walkmesh and one with the deck's. The hak's
`<area>.jui` tells the plugin which, and the height between them, so it gives each creature the walkmesh of the layer it
stands on. Without the plugin, creatures walk only the placed tile's walkmesh, the deck over the ground.

The export lists the stacked tiles and whether each bridge is crossed on its deck; **Check paths** says the same, and a
bridge not crossed is a warning. The bridge's model is baked into the tiles it crosses, casting shadows like a baked object.

### Shelters

The game's rain falls through placeables, so a shed or a tent would be wet inside. The export finds each roof with room to stand
beneath, whether its object is a placeable or baked, and hides a flat cover over it in the tile's model that stops the drops.
Nobody sees it, and walking, clicking and the walkmesh stay as they were.

- The cover reaches down a tent's sloping sides too, but not over a table or a guy rope beside it.
- Leaves and bare branches are no roof, nor is anything under 1.9 m high or without a clear square metre beneath. A building nobody
  can enter gets no cover.
- The cover hangs 4.6 to 5.5 m over the ground, above a low roof, as a lower one would turn a character back while the mouse button
  is held. Close to, a few drops end in the air over a low roof.
- A shelter on ground that rises more than 0.9 m under it gets no cover.
- An import's tile [kept as it was](#an-imported-areas-tiles) can't hold one: change its ground to have the export make the tile.
- Snow is kept out only where the weather's snow model stops at the ground (`bounce 1`). The game's own falls through every roof.

### An imported area's tiles

An imported area's export keeps every tile you left as it was as the original tileset's own tile (its model, walkmesh, path
node, minimap and lights, at its own rotation and height), so it looks and walks exactly as before and adds nothing to the hak.
Only the tiles you changed are built again, and the path check plans them to meet the kept ones. A tile counts as changed when
anything the export builds it from changed on it or within a sample of its edge: its ground's height, its paint, its water, a
chasm, its light colours, or a baked object or particle placement within 5 m of it. The export says how many tiles it kept, for
example **original tiles: 137 kept as the wsf10 tileset's own, 3 rebuilt**.

Every tile is built again when you change something that changes how all of them are drawn: the
[ground where textures meet](#ground-where-textures-meet), **Rebuild all** under **Imported tiles** in the
[Export settings](#imported-tiles), the water's look, the shadows' strength, or a cave's
settings. Light, fog and sky don't: the game draws them on the original tiles too. The rebuilt tiles have no baked shadows
unless the area sets their strength (which rebuilds every tile), as the original tiles have none: one with them stands out as
a darker square among them. The [band](terrain.md#the-band-round-the-area) round an import stays out of
its export while it is as the import left it, so nothing is built past the edge and the tiles along the edge stay the original's.
Sculpt or paint the band, or place something on it, and the export builds the scenery past the edge, which the tiles along the
edge draw, so those are built again (unless **Scenery past the edge** is **None**). An import made before this version keeps
nothing: import it again to keep its tiles.

A changed tile's rocks and rims along its cliffs keep their heights when you raise the ground round them, and block walking as
the original tile did wherever you haven't raised the ground. Where you have, they block only where they still show above it, and
blocked ground with nothing over it (a pit's floor) blocks nothing once you raise the ground over it. An import made before this
version works this out from the original area it keeps.

A rebuilt tile is drawn as the Landscaper's own, but walked on the original tile's walkmesh, with its path node, wherever you
left it as it was: creatures walk it as they did in the original area, through every gap the original lets them. Where you
changed it (raised or lowered the ground where creatures walk, placed something that blocks where they could walk, moved a rock
so its old place walks), the walkmesh there is your ground's, split only as finely as it takes to walk as your ground does
and keep every gap it leaves open, such as a gate in a fence. Painted paths and shores split its faces too, so each part sounds
as its ground. Ground at the tile's edge that your change cuts off from every way out (a fence across a corner) is closed, as
the game's path node can't reach it; ground at the edge no node reached in the original stays as it was. A tile changed so much that
the original's path node no longer serves it (a fence cutting one node's ground in two, a rock removed between two nodes'
ground), whose merged walkmesh would cost the game's path search past its limit, or with a walkable top or a bridge's deck on
it, is built as any other tile, as is every rebuilt tile of an import whose ground the Landscaper reads
differently since it was made (nearly every height changed).

Some original tiles are always built again: one with no model, one whose path node the game has no layout for (the rural
tileset's stream tiles, `T`), and the tiles of a group drawn by one model (a two by two tower), when any of them changes. The
module lists the original area's haks, which hold the kept tiles; the editor needs them too (its hak list, or the module's), or
the tiles they hold are built again and the export says so.

### An imported area's border

The game draws a ring of models 50 m deep round an area, picked from the tileset's edge table by the tiles along the edge. With
**Keep the original border**, an imported area's export names the original tiles' own keys for the tiles along its edge and adds
the original tileset's edge table (from the module's haks first, then the game) to its own, so the game draws the same hills,
trees and cliffs past the edge as it did round the original area, from the original tileset's own models: the hak gains only the
table, about 1 KB for the rural tileset and 12 KB for Layonara's summer forest.

A tile along the edge you change is built again; past it the export draws the Landscaper's scenery (the edge's ground carried
outward), or keeps the original border when the tile's outer side, its heights, paint and water along the edge, is as the
import found it. Shaping the band, or placing something on it, builds the band past the whole edge instead, as **Rebuild the edge
scenery** does. An import made before this version has no record of its border: the Landscaper's scenery goes past its edge;
import it again to keep the original's.

### Clear the original tiles

**Area > Clear the original tiles…** (an imported outdoor area only) paints the original tileset's ground picture over with a
grass texture you pick, takes out the objects the import cut from its tiles (trees, rocks, walls and their ground patches), or
both. **Preview** counts the ground points and lists each object that goes and each that stays, with why; **Apply** is one undo
step, and works in a live session. Your paint stays, and so do roads and streams: the ground they keep under them becomes the
grass too, so moving or removing one later shows grass, not the old picture. Heights, water, doors, things and your own objects
stay. An object stays when the import's record can't prove it one of the tiles' own: a copy, one made a placeable, or an
import with its record damaged. Interiors and underground areas keep their tiles. Every tile whose ground or objects changed is
built again on export, and past an edge tile that changed the export draws the Landscaper's scenery, not the original border.
**Show > Original ground only**, **Imported ground picture** and **Imported tile objects** show the picture over your paint,
plain green in its place, or the area without the tiles' objects, in the view only.

Each entrance's door is tagged `<area>_ent<id>`. On a re-export, the door of an entrance you took out is removed and listed in
the report; doors placed by hand stay.
