# Design: the water pass

Status: proposal, written 2026-12-05 for the maintainer's review before any code. Nothing here is built yet except what
"What there is today" lists.

Water in a Landscaper area is still: flat sheets at one level, nothing moving, nothing living at the edge. The maintainer asked
for water to get more care altogether, with four ideas of his own: **rain on water**, **water seeping, slowly or along tiny
canals**, **an old ruin with a hole where water rushes through**, and **cracked walls that drip**. This note gathers those and
more into one pass, built in three steps, each made of pieces that can ship alone.

## What there is today

- **Water** fills a hollow to a level; **Draw > Stream** cuts a bed with optional water at one level; **Draw > Lake** and
  **Draw > Coast** cut beds with depth profiles (web #268, engine #268, in review). Water is a grid of levels, drawn as flat
  quads with the game's water shader (`ttr01_water01`, TXI `proceduretype arturo`).
- **Atmosphere > Water** picks how it looks: Clear, Murky, Stagnant green or Dark pool, each a stock water texture with a tint.
- **Ambience** bakes particles into the tiles, among them water mist, waterfall spray and rapids spray
  ([DESIGN-ambience.md](DESIGN-ambience.md)). Day-only and night-only kinds switch with the tile's own animations.
- **Falling water** (engine #270, being built): a sheet of water over a drop, its texture moved by a small shader, since the
  game's models have no animated UVs. Found automatically where water meets lower water, plus Draw > Waterfall; the stock
  waterfall sound placed at the foot; coloured by the area's water tint ([its design](https://github.com/plenarius/nwn-landscaper/pull/270), on its branch).

## The building blocks

Most ideas below are made of five parts. Building these well once is most of the work.

1. **The flow shader** from falling water: a texture slid along a direction over time (`worldtimerTimeOfDay`), on any mesh
   the export makes. Falls slide it down; a river slides it along its line.
2. **Generated meshes in the tiles**, render only, the walkmesh unchanged: a fall's curtain, a river's surface, a spout's
   arc, a film of water on rock, a foam strip along a shore.
3. **Wet paint**: darker, glossier versions of ground textures, painted by rule (a band along a shore, a streak under a drip),
   through soft paint, so they blend like any paint.
4. **Particles** from the Ambience pack, with new kinds: drips, ripple rings, bubbles, steam.
5. **Sound objects** placed by the export: the stock looping water sounds, chosen by size and kind, which builders can move or
   take out.

## Step 1: moving water

Built straight after falling water, since it reuses its shader and its way of meshing.

- **Flowing streams and rivers.** A stream's surface moves down its drawn line, faster where the bed falls more, with white
  water where the bed narrows or steps down (the rapids spray placed there by rule). Still pools on the way stay still.
- **Spouts** (the maintainer's ruin). An arc of rushing water from an opening into a pool or onto the ground: a hole in a
  ruined wall, a gargoyle's mouth, a drain, a broken aqueduct. Placed with a new Draw kind, or on a placeable's opening;
  spray and sound at its foot.
- **Seeps and rills** (the maintainer's seeping water). Draw > Stream narrower than today, down to a hand's width, as a rill
  with no bed to speak of; a thin moving film of water down a rock face (the shader on a mesh lying on the face); a stream that
  soaks away, its water thinning to wet ground at its end.
- **Dripping walls** (the maintainer's cracked walls). A wet streak painted down a wall or cliff, drip particles along it, a
  small puddle at its foot and a drip sound. The same set gives a cave its dripping roof and wet floor.

## Step 2: living shores

Every lake, coast, pool and stream gets these at once, made from the shoreline the export already knows.

- **Foam and lapping** along the waterline: a thin strip of foam whose texture moves in and out; on a coast, slow waves.
- **Wet ground** along the edge: a band of wet paint, wider on a coast (where a tide would reach) and on a river's flood
  margin.
- **Shore plants** scattered by rule: reeds, cattails and lily pads, stones in the shallows. A Scatter mix the builder can
  change or turn off.
- **Colour by depth:** light and clear in the shallows so the bed shows, darker in deep water, from the bed's depth under each
  spot (vertex colour or a second texture on the water mesh).
- **Sound by kind:** babbling along streams, lapping at shores, the sea on a coast; spaced by length.

## Step 3: weather and kinds of water

- **Rain on water** (the maintainer's idea): ripple rings over water surfaces while it rains. Particles baked into the
  water's tiles, switched by a small module script that follows the area's weather (`GetWeather`) and the tiles' animations
  (`SetTileAnimationLoops`), as Ambience switches its scripted kinds. Puddles in low spots, and a wet sheen on stone and roads,
  shown the same way.
- **Mist on the water at dawn**: the existing water mist, placed on the water by rule, thicker at dawn and night.
- **Kinds of water** beside today's looks: hot springs (steam, a warm tint, bubbles), swamp (scum, gas bubbles), frozen (an
  ice sheet that is walkable, icicles, a frozen fall), glowing water for caves, and underground rivers that run off into the
  dark.
- **Built water**: fountains, wells, a mill with a turning wheel on a stream, sluice gates, stepping stones, and a bridge
  offered where a road crosses a stream.

## How each is checked

The same as falling water: every piece is filmed in the game client with nwn-director, at eye level and from a distance,
against a stock reference where one exists (stock waterfall tiles, the rural tiles' streams, stock fountains), and its hak and
particle cost shown in the export's report as guidance, never as a cap. Movement is judged on a machine with a GPU, since the
software client's 5 frames a second blurs it.

## Open choices

1. Order: step 1 (moving water), then 2 (shores), then 3 (weather and kinds), as above, or shores first since every area
   gains from them at once.
2. Spouts: a Draw kind placed by hand only, or also on placeables that have an opening (needs the placeable's model to mark
   where).
3. Shore plants on by default for new areas, or off until a builder turns them on (game grass is off by default).
4. Rain rings and puddles: the module script they need goes into every export that has them, or only when the builder ticks it.
5. Ice: walkable ice changes the walkmesh over water; ship it with step 3 or leave it for later.
