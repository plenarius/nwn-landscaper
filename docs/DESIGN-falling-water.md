# Falling water

How the Landscaper makes waterfalls and cascades, what the game itself does, the options weighed, and what was built
(`generator/falls.rs`, the editor's `falls.js` and `waterfalls.js`), checked in the game client.

## What there is today

- **Spray, yes; water, no.** The Ambience tool's particle pack already has a `waterfall` kind (`lsp_fallspray`, splash and
  mist at the foot of a drop) and a `rapids` kind. Nothing draws the falling water itself: a stream or a pond stops at its
  level, and a cliff under it stays bare rock.
- Water is a grid of levels, one per sample (`heightmap.rs`, `flood`), drawn as flat quads with the game's water shader
  (`ttr01_water01`, TXI `proceduretype arturo`).

## How the game does it

Read from the base game's own files (decompiled with cleanmodels).

- **Tiles.** 14 stock tiles carry a waterfall: `tcm02_*` (6), `trm02_*` (3), `trs02_*` (3), `tno01_*` (2), e.g. `trs02_v02_03`.
  Each has one `trimesh waterfall` of 10 vertices and 9 faces: a 1 m wide strip curved over the lip, then straight down
  7.6 m, its `tverts` running v 1 to 0 over the whole drop. `bitmap trs02_wtfall01`, `transparencyhint 1`, `shadow 0`.
- **The movement is a flipbook.** `trs02_wtfall01.tga` is 128 x 1024, eight 128 x 128 frames down the sheet, each the same
  streaks shifted a little further; its TXI says `proceduretype cycle`, `numx 1`, `numy 8`, `fps 12`, `blending default`,
  `decal 1`. The frame's sides are transparent, so it draws one soft-edged strand. The same texture exists per tileset
  (`tcm02_`, `trm02_`, `tno01_wtfall01`).
- **Spray.** Two `emitter` nodes per tile, `em_wt_fall` (at the lip) and `em_wt_fall01` (at the foot): `update Fountain`,
  `render Normal`, `blend Lighten`, `texture fxpa_splash`, `birthrate` 25 and 50, `lifeExp` 1.1 and 0.2, `velocity` 1.5 and 3,
  `spread` 0.52 and 3.14. In the `trs02` tiles the tile animations (`animloop01`, `tiledefault`) key `birthratekey` to switch
  them, so a script's `SetTileAnimationLoop` can turn the fall's spray off.
- **Sound** is not in the tile: builders place a sound object. Stock blueprints: `waterfallsmal` (`al_na_waterfall1`),
  `waterfalllarge` (`al_na_waterfall2`), `waterfallover` / `waterfalloveredg` (`al_na_wtrflvoid1`/`2`, a fall into a void),
  looping, 8 to 10 m.
- **No animated UVs in EE's models.** KotOR's `animateuv`, `uvdirectionx`/`y`, `uvjitter` are not words the EE client's
  MDL parser reads (nwn-mdl-spec `tables/keywords.yaml`, taken from the client's parser). A texture moves only by its TXI
  procedure (`cycle`, `arturo`, ...) or by a shader. The vertex shader's texture matrix (`m_texture`) is a `mat2`: it can
  scale and turn, not slide.
- **What a shader gets.** Every stock shader can read `worldtimerTimeOfDay` (milliseconds, `inc_uniforms`); the water shader
  makes its `fTick` from it. The Landscaper already ships its own shaders in `ls_textures.hak`, made by patching the game's
  `vslit` / `fslit` (`shared.rs`).

## Options

| | Look | Hak cost | Frame cost | Work |
|---|---|---|---|---|
| **A. Stock flipbook** (`trs02_wtfall01`, its `cycle` TXI) | one soft 1 m strand; side by side they make a comb of strands, not a sheet (filmed) | none: base game textures | 8 frames of a 128 px texture | done in the prototype (`LS_FALL_LOOK=stock`) |
| **B. Scrolling shader** (prototype default) | one sheet of any width, its texture repeating with no seam, soft fringes at its sides, streaks that speed up as they fall | about 170 KB once in the shared hak (two textures, one shader, two materials); about 46 triangles per 0.6 m of lip | one blended mesh, same shader cost as the ground | done in the prototype |
| **C. Our own flipbook** (a generated `cycle` texture, frames shifted) | as B but its v can't wrap inside a frame, so one frame stretches over the whole drop: coarse on tall falls | about 1 MB once (eight frames) | as A | small; a fallback if a shader is unwanted |
| D. `animmesh` with `animtverts` | as C | per tile: every vertex's UV for every sample | animation per tile; tiles' animations already carry the ambience keys | large; no gain over B |

Placeables (a waterfall model placed as an object) were set aside: they need `placeables.2da` rows, and baked tiles already
carry the spray the same way the Ambience tool does.

**Recommendation: B.** It is the only one that makes a wide fall look like one sheet of water, it costs nothing per area
beyond its triangles, and it uses the same shader route the Landscaper already ships. Keep A's stock texture in mind for a
single thin strand (a tri## Decisions

1. **Look:** the scrolling sheet (B) for every fall. The stock strand (A) stays as a switch (`LS_FALL_LOOK=stock`) for a
   thin trickle.
2. **Making falls:** all three ways. Found wherever water spills over a drop into lower water; Draw > Stream stepping down
   (a section with its own water level); and Draw > Waterfall, a lip drawn by hand.
3. **Sound:** the stock `waterfallsmal` or `waterfalllarge` along each fall's foot, by width and drop; a builder's own waterfall
   sound beside one stands for it, and the export setting `fall_sounds` turns them off.
4. **Colour:** the area's water tint from Atmosphere.
5. **Speed:** one speed for every fall, faster lower down within a fall (the square-root texture coordinate).

## How it works

- **Found falls.** From each wet sample on its water's edge, the export walks outward (`march`): level over its shelf; past a
  bank over 10 cm higher than the water, no fall (a lower rim spills over). The bank is read wherever the walk crosses a
  line of samples too, so a sill a sample wide holds its pond every time. At the brink (dry ground 30 cm under the water)
  the water is thrown off at 1.1 m/s and falls (not where the ground still rises: the bed of a deep pool, half a sample short of
  its lip, was taken for the brink, and the sheet fell from inside the pool, hiding its water); where it meets rock or a
  ledge it runs on 12 cm off the highest rock across its width as the game's mesh draws it (85 cm each way, so the sheet's
  sides stand off a side wall too), and is thrown on again from the next edge as fast as it ran down the rock, so the line
  bends with no kink. It ends in water at least 1 m lower (a stream's step of less is no fall), where it reaches the water's
  surface, not where it first passes over the water's edge. A dry ledge longer than 4 m, or water at the same level, ends
  the search: no fall. So a cascade of pools, or one drop with ledges and no pools between, falls step by step.
- **Drawn falls** (`falls` in the area header, the editor's Draw > Waterfall): the lip, resampled a sample apart, falls to the
  side whose ground is lower, from the water's level there or 4 cm over the ground, down to level ground (1 m within a
  quarter metre of level) or its `height`. A cave's hood is rock to it (`entrance::hood_top`): it runs over the hood, never
  lands on it, and falls from its lip before the mouth, not down inside the cave (issue #436).
- **Stepped streams** (the editor's `streams.js`): a stream section's own water level is a step at its point. Down a fall's
  face it cuts a groove its depth deep, not a canyon to its water; the first ground past the step stands 2 cm over the water
  above, so each level's water stays its own; the found falls do the rest.
- **The curtain.** 40 rows a column, a column a sample along the lip, neighbours joined into one sheet. A found fall's column
  falls straight off its water's edge, the way the low ground and lower water within six samples lie (so a narrow stream's step
  falls on down the stream, not fanned out round its lip's curve as a horseshoe), not along the grid: a diagonal or curving edge
  (a stream's step at a bend) found falls along both grid axes at every sample of its staircase, and drew a pane a sample wide
  each way, crossed at odd angles, as glass or ice. Where a sample falls one way only, the edge is straight there and it falls
  along the grid: turned by the rock round it (lower to one side), the columns of a narrow fall crossed lower down and twisted it.
  One column a sample, its neighbours the nearest of the 8 samples round it falling about the same way; the found falls along the
  grid still decide where water falls, its feet and its sounds. 30 cm back over the upper water (rising out of it from 8 cm under,
  so its back edge never shows as a line) and 30 cm on into the lower water or along the ground a drawn fall lands on, so neither
  join shows. Between leaving the brink and landing it bulges out from the rock by up to 22 cm, by smooth noise across and down,
  so it is never one flat plane. Two-sided, with its normals each way, so it is seen from behind, its normals smooth down the
  column, so the light turns with the water over a ledge; where it runs flat (over the brink, along a ledge, onto the ground) its
  normals lean no more than 30 degrees off the sheet's, so a flat run is lit like the fall and not as a bright strip in the sun. A
  side with no neighbour wavers slowly in and out down the fall, out past its column, and is drawn in at the lip, so the outline
  is never a rectangle and its top corners are round; drawn in a little over its last metre, so its foot's corners don't flare out
  over the ground. The waver is gentle (about 75 cm at most, over 4 to 5 m down): stronger, near at hand the sides read as wavy
  ribbons. No foam mat lies at its foot: one on the water read as gravel from afar (dark, as if the bed showed through it); the
  splash and mist do that work. A side with no neighbour gets a fringe, 65 cm wide at the lip to about 1 m at the foot as the
  water spreads (more read as a flared hem), with no streaks out at its edge (they ran along its waver as stacked lines), that
  fades out raggedly in broad soft tongues (thin strands read as wires from afar) (`ls_fallf`). Render only: the walkmesh is
  unchanged.
- **A found fall's sides** keep within its water. Drawn out by the same measure everywhere (about 1.5 m with the fringe), a narrow
  fall bowed out over the rock beside its channel, and a lake's spill stood past its lip as a glassy sheet on the grass. Each side
  now runs smoothly from the edge of the water at its lip to the edge of the water at its foot (15 cm out at most a metre it
  drops), the fringe fading out over at least the last 30 cm. At a lip's corner, where the fall goes on another way, a side
  still overlaps it. A side's last one to three columns that land over 1 m further on than the ones beside them are left out:
  they ran down the bank past the channel's edge. So is one falling slantwise from a lip's end along the shore, across the
  whole fall. Up to the lip the sheet lies 3 cm under the upper water, so the shore is its front edge. A tile's sheet is
  written from the top down, not column by column: over the lip, each column's foot showed through the next as pale teeth.
- **The flow.** `ls_fl_vs` is the Landscaper's vertex shader with v += time × `lsFlow` (1.5 repeats a second), the clock taken a
  minute at a time so a float keeps its precision all day; v runs with the square root of the distance fallen, so the streaks run
  about 3 m/s at the lip and 8 m/s at the foot. `ls_flf_fs` foams each edge the water leaves and each place it lands, on a ledge
  or the water below, from the second texture coordinates (metres from the nearest edge, and to the nearest landing). The foam is
  two layers of noise moving with the texture, one against the other, so it churns; there is more of it nearer a landing. Over the
  upper water, behind the lip, the second coordinate's first is -20 and less, so no cascade ledge is taken for it and nothing of
  the sheet shows there; from the water's edge it lies 3 cm thick on the dry lip and counts from there (from the brink, the lip
  showed as a strip of bare ground between the water and its fall); it comes in over the brink by a ragged line, glassy and
  thin, thickening into streaks a varying way down, so its top is no straight edge and no pale bar; where it curls over the
  brink it is a little brighter, catching the light, so the curl shows. The distance from the lip runs on from ledge to
  ledge (each ledge's launch 3 m on), so no line shows across the sheet at a ledge; a bump in the last 1.5 m of rock is no
  ledge (its foam showed as a band across). At its foot it fades out to nothing, raggedly over its last 25 to 75 cm, its run
  on along the water or the ground it lands on (30 cm on the water, 60 cm on the ground): any edge left there showed as a
  pale strip on the ground, and fading out before it, the rock behind showed as a dark band. The texture (`ls_fallw`) is
  near-white streaks, dense, over thin grey-cyan water the rock shows through (alpha about 0.4 between the streaks: thinner,
  it read as grey glass), repeating both ways; its noise lattice shifted per column so no row lines up across, and heavier
  and lighter bands of water across the sheet (about 60 cm wide), so the streaks aren't even. The material's diffuse is the
  area's water tint, lightened, with a little self-illumination so a face the sun doesn't reach isn't as dark as the rock.
  Seen edge on (from beside the fall) the sheet is thinner than face on, and thinner from 10 to 30 m away, so it never reads
  as an opaque cloth or a pale box.
- **Spray and sound.** Each fall's foot gets the Ambience `waterfall` spray, one in each 2.5 m square of lip, at a foot a hash
  picks (the first foot in each read as an evenly spaced row of puffs), through the same plan as placed ambience: a ring of
  splashes thrown every way (`fxpa_splash` billboards, as the stock tiles' `em_wt_fall01`; the motion-blurred spray it had first
  drew streaks) and a mist rising from it (`fxpa_mist` billboards facing the camera: drawn `Billboard_to_World_Z` they lay flat,
  and seen from beside the foot each was a thin streak sideways). Where a drawn fall lands on dry ground the spray is at 70%
  size: full size, its splashes on grass read as grey shrubs. The spray stands at the feet of the columns the curtain draws
  (along the grid, a fall at a bend had its mist beside it); the found columns' feet, grouped into falls, get the stock sounds:
  one every 5 m along the foot, at most four a fall, and 4 m apart between falls, since a cascade over rough ledges is many
  small falls side by side. The large sound is for a fall 4 m wide or dropping 8 m; each is heard 10 m and as much further as
  the fall drops, to 40 m. The client fades a sound evenly from 1 m to its `MaxDistance` and never reads `MinDistance`, so the
  reach is also the loudness on the way; it plays 8 looping sounds at a time, the first come (`prioritygroups.2da`), so more
  would silence others. A waterfall sound already in the area within 3 m of one stands for it (one the editor placed, an
  imported area's own, or one the toolset placed, at a re-export; told by its tag, blueprint or wave files), and a drawn fall
  turned silent keeps a fall it joins silent. The sounds carry their own tag (`ls_fall_sound`), so a re-export over an installed
  module takes the last export's out and puts this one's in.
- **The shared hak** holds the shaders, materials and textures once; its stamp hashes every resource it makes, so a switch
  that changes one (`LS_FALL_DEBUG_BAR`) builds it again.
- **The editor** shows each fall as a sheet whitening to its foot, with the same streaks scrolled down at the same speed as
  the game's (`falls.js`, the same march ported), after every change to the water and every waterfall drawn.

## Checked

In the game client (software rendering, nwn-director): a pond spilling through two notches into a pool, a cascade over two
ledges into a pool, and a drawn fall onto dry ground, eye level and from a distance, beside the stock tile `trs02_v02_03` in the
same light. The direction of flow was checked with a one-bar debug texture (`LS_FALL_DEBUG_BAR`), since at the software client's
5 frames a second the streaks alias and seem to run either way. The sounds were read back from the area's GIT, and heard: the
client's sound written to a file (OpenAL's `wave` output) beside a drawn fall, against the same area exported with
`"fall_sounds": false`, which was silent. The editor was driven in a browser (`tests/browser/draw-waterfalls.js` in the editor's
repository).
