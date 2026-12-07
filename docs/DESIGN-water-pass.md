# Design: the water pass

Status: proposal, written 2026-12-05; the maintainer's choices made 2026-12-06 (see Decisions). Nothing here is built yet except what
"What there is today" lists.

Water in a Landscaper area is still: flat sheets at one level, nothing moving, nothing living at the edge. The maintainer asked
for water to get more care altogether, with four ideas of his own: **rain on water**, **water seeping, slowly or along tiny
canals**, **an old ruin with a hole where water rushes through**, and **cracked walls that drip**. This note gathers those and
more into one pass, built in three steps, each made of pieces that can ship alone.

## What there is today

- **Water** fills a hollow to a level; **Draw > Stream** cuts a bed with optional water at one level; **Draw > Lake** and
  **Draw > Coast** cut beds with depth profiles (web #268, engine #268, merged); water joins water and streams run on
  past the area's edge (web #275, merged). Water is a grid of levels, drawn as flat quads with the game's water shader
  (`ttr01_water01`, TXI `proceduretype arturo`).
- **Atmosphere > Water** picks how it looks: Clear, Murky, Stagnant green or Dark pool, each a stock water texture with a tint.
- **Ambience** bakes particles into the tiles, among them water mist, waterfall spray and rapids spray
  ([DESIGN-ambience.md](DESIGN-ambience.md)). Day-only and night-only kinds switch with the tile's own animations.
- **Falling water** (engine #270, merged): a sheet of water over a drop, its texture moved by a small shader, since the
  game's models have no animated UVs. Found automatically where water meets lower water, plus Draw > Waterfall; the stock
  waterfall sound placed at the foot; coloured by the area's water tint
  ([its design](https://github.com/plenarius/nwn-landscaper/pull/270), on its branch).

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

## Step 1: living shores

Every lake, coast, pool and stream gets these at once, made from the shoreline the export already knows.

- **Foam and lapping** along the waterline: a thin strip of foam whose texture moves in and out; on a coast, slow waves.
- **Wet ground** along the edge: a band of wet paint, wider on a coast (where a tide would reach) and on a river's flood
  margin.
- **Shore plants** scattered by rule: reeds, cattails and lily pads, stones in the shallows. A Scatter mix, on by default for
  new areas, that the builder can change or turn off.
- **Colour by depth:** light and clear in the shallows so the bed shows, darker in deep water, from the bed's depth under each
  spot (vertex colour or a second texture on the water mesh).
- **Sound by kind:** babbling along streams, lapping at shores, the sea on a coast; spaced by length.

## Step 2: moving water

Built after the shores, reusing falling water's shader and its way of meshing.

### Flowing streams: water that runs downhill

The lead item, and the one the rest of the step builds on. Today a stream with water is cut level through the slope at one
**Level**: on a hillside it runs out of its low end or becomes a flat canal, so a brook that falls slowly over a long way
can't be made. The engine already keeps a water level for every sample (`heightmap.rs`, `water_level`), so nothing in the
format makes water flat; only the tools that fill it are (Water floods a hollow to one level, Stream takes one Level).

- **Flowing**, a third choice for a stream beside Dry and Water: its surface lies a set depth over its bed all along its
  line, falling as the bed falls. A brook that drops 6 m over 80 m has water that drops 6 m with it, with no level to pick
  and nothing to spill.
- **Runs and pools.** Real brooks fall in short steeper runs with calm pools between them. A **Stepped** slider gathers the
  bed's fall into small drops with nearly level pools between, through the same [sections](handbook/draw.md#sections) a
  stream has now: at 0 a smooth chute, higher a chain of pools.
- **It moves.** The flow shader slides the surface's texture downhill, faster where the run is steeper, almost still in the
  pools.
- **White water** where it drops: a foam band across each steeper run and the Ambience rapids spray placed there by rule. A
  step taller than about 1 m becomes a small fall through falling water's automatic rule.
- **Sound** along its length: a soft babble, louder at the drops.
- **In the game:** the bed stays the walkmesh, as for streams now, so a shallow brook is waded; the surface is drawn only.
  The path check sees what it sees for a stream today. The stream's other rules (it only cuts down, its banks stay walkable)
  are unchanged; only the water's top follows the bed.
- **Risk, filmed first:** the game's water texture is made for flat water and may smear on a tilted surface. Gentle slopes
  should look fine; on steep runs the foam band and the moving texture may have to stand in for the stock water.

### The rest of moving water

- **Rivers** are the same, wider: a stream's surface moves down its drawn line, with white water where the bed narrows or
  steps down. Still pools on the way stay still.
- **Spouts** (the maintainer's ruin). An arc of rushing water from an opening into a pool or onto the ground: a hole in a
  ruined wall, a gargoyle's mouth, a drain, a broken aqueduct. Placed by hand with a new Draw kind;
  spray and sound at its foot.
- **Seeps and rills** (the maintainer's seeping water). Draw > Stream narrower than today, down to a hand's width, as a rill
  with no bed to speak of; a thin moving film of water down a rock face (the shader on a mesh lying on the face); a stream that
  soaks away, its water thinning to wet ground at its end.
- **Dripping walls** (the maintainer's cracked walls). A wet streak painted down a wall or cliff, drip particles along it, a
  small puddle at its foot and a drip sound. The same set gives a cave its dripping roof and wet floor.

## Step 3: weather and kinds of water

- **Rain on water** (the maintainer's idea): ripple rings over water surfaces while it rains. Particles baked into the
  water's tiles, switched by a small module script (added to the export only when the builder ticks it) that follows
  the area's weather (`GetWeather`) and the tiles' animations (`SetTileAnimationLoops`), as Ambience switches its
  scripted kinds. Puddles in low spots, and a wet sheen on stone and roads,
  shown the same way.
- **Mist on the water at dawn**: the existing water mist, placed on the water by rule, thicker at dawn and night.
- **Kinds of water** beside today's looks: hot springs (steam, a warm tint, bubbles), swamp (scum, gas bubbles), glowing
  water for caves, and underground rivers that run off into the dark. Ice has its own section below.
- **Built water**: fountains, wells, a mill with a turning wheel on a stream, sluice gates, stepping stones, and a bridge
  offered where a road crosses a stream.

### Ice

Ice is water that stopped, so it reuses every part above with the movement taken out. Unlike water and lava it can be walked
on, which is the one thing it changes in the game. It ships as its own piece, before the rest of step 3.

- **Frozen**, a choice for any lake, pool or stream beside its water look: an ice sheet at the water's level, pale and
  cracked, frosted white where snow drifts on it and clear and dark over deep water. Its walkmesh is the ice's, so players
  cross a frozen lake where they would otherwise go round it.
- **Partly frozen:** shelf ice along the shores with open, moving water down the middle of a stream or the centre of a lake;
  the shelves are walkable, the open water isn't. Thin ice over a moving stream shows the flow darkly under it.
- **Frozen falls:** falling water's own sheet, still: an ice texture in place of the moving one, thick columns and icicles
  where the water would have streamed, a frozen pool at its foot that can be walked on. **Half frozen:** an icy frame of
  columns round a thin core still running, the most striking of the three and the one to film first. Draw > Waterfall gets
  the same choice, and a fall found automatically follows the water it falls from.
- **Around it:** icicles along overhangs, cliff lips and roofs by rule; frost and snow painted on the banks; breath-mist
  and drifting snow from the Ambience pack; creaks and the odd crack as sound objects.
- **Seasons:** a builder who wants one place in summer and winter exports it twice (each export is its own area). Switching
  one area between running and frozen in play, through the tiles' animations, is worth a test but not promised.

### Lava and volcanoes

The maintainer's note: "we need to think of lava too, volcanoes would be sweet". Lava is another liquid on the same parts,
so it comes after moving water, which builds most of what it needs.

- **Lava** as a kind beside water for any lake, pool, stream or fall: a glowing, slow-moving surface (the flow shader, far
  slower, lit by itself so it shows at night), a dark crust that thickens toward cool edges and breaks over hot channels,
  and orange light cast on the ground and walls around it.
- **Lava flows** are flowing streams (step 2) of lava: the surface follows the bed downhill, gathered into slow tongues and
  pooling lobes, with falls of lava where it steps down.
- **Around it:** heat shimmer, embers, smoke and steam where lava meets water, scorched and ash ground painted by rule along
  its edges, and a low rumble and hiss as sound objects.
- **In the game:** lava is drawn only, like water. Whether it hurts is the builder's choice for each area: a **Lava hurts**
  setting adds a small module script to the export (as rain rings do) that damages a character standing in it; left off,
  lava is only seen, and the builder keeps it out of reach with banks or leaves it to their own scripts.
- **Volcanoes:** a cone and crater shaped with the terrain brushes or a new Draw shape, a lava lake in the crater, flows down
  its flanks, a smoke plume from the top seen from far off, and ash fields and cooled black rock around its foot.

## How each is checked

The same as falling water: every piece is filmed in the game client with nwn-director, at eye level and from a distance,
against a stock reference where one exists (stock waterfall tiles, the rural tiles' streams, stock fountains), and its hak and
particle cost shown in the export's report as guidance, never as a cap. Movement is judged on a machine with a GPU, since the
software client's 5 frames a second blurs it.

## Decisions

Made by the maintainer on 2026-12-06:

1. **Shores first.** Step 1 is living shores, since every area with water gains from them at once; moving water is step 2,
   weather and kinds of water step 3.
2. **Spouts are placed by hand only**, as a Draw kind; placeables are not searched for openings.
3. **Shore plants are on by default** for new areas (a builder can turn them off); game grass stays off by default.
4. **Rain rings and puddles' module script** goes into an export only when the builder ticks it.
5. **Ice ships sooner**, as its own piece, rather than waiting for step 3: it needs no moving texture.
