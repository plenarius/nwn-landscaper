# Falling water

How the Landscaper should make waterfalls and cascades, what the game itself does, and a prototype on the `falling-water`
branch, filmed in the game client.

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
single thin strand (a trickle down a rock face) where its soft sides look right.

## The prototype (branch `falling-water`)

- **Found, not drawn.** A fall is wherever water at one level reaches, across dry ground, water at least 1 m lower
  (`generator/falls.rs`, `column`): from each wet sample on its water's edge, the export walks outward; past a bank higher
  than the water there is no fall. So a pond that spills over a cliff into a lower pool gets a fall with no new tool, and a
  stepped cascade of pools gets one per step (guess: only the single drop was filmed).
- **The curtain.** One column a sample along the lip, 24 rows: level over the lip, then thrown out at 1.1 m/s and falling,
  never closer than 12 cm to the rock, down to the lower water and 30 cm into it (and 30 cm back over the upper water, so
  neither join shows). Neighbouring columns share their edges. A side with no neighbour gets a 45 cm fringe whose texture
  fades out (`ls_fallf`). The mesh is part of the tile model (`<tile>_fall`, `<tile>_falf`), render only: the walkmesh is
  unchanged (the cliff under it is already not walkable).
- **The flow.** `ls_fl_vs` is the Landscaper's `ls_lm_vs` with one change: v += time × `lsFlow` (1.5 repeats a second), the
  clock taken a minute at a time so a float keeps its precision all day. The texture's v runs with the square root of the
  distance fallen, so the streaks run about 3 m/s near the lip and 8 m/s near the foot. The fragment shader is the ground's
  `ls_lm_fs`, so fog, keyholing and lights work as on the ground. `selfillumcolor 0.35` lifts it: a vertical face gets only
  the area's ambient light, and the water read as dark as the rock.
- **Spray.** Each fall's foot gets the Ambience `waterfall` kind, one every 2.5 m of lip, through the same plan as placed
  ambience.
- **Checked in the game client** (software rendering): both looks filmed with nwn-director, eye level and from a distance;
  the direction of flow checked with a one-bar debug texture (`LS_FALL_DEBUG_BAR`), since at the software client's 5 frames a
  second the streaks alias and seem to run either way.

Not in the prototype: a sound object at the foot, the editor drawing the fall, cascades over dry steps (water with no
pool between), water behind a fall (the curtain is one-sided), tests, and nwn-bake's previews (it may draw the material
without its texture: not checked).

## Open choices

1. Look: the scrolling shader (B) as the one falls use (recommended), or the stock flipbook kept as a "thin strand" option.
2. Making falls: automatic where water meets lower water (recommended), plus Draw > Stream able to step down at a cliff; or a
   Draw > Waterfall line drawn on the lip.
3. Sound: place the stock waterfall sound (`al_na_waterfall1`/`2` by width) at each fall's foot automatically (recommended).
4. Colour: follow the area's water tint from Atmosphere (recommended), or one waterfall colour for every area.
5. Speed: one speed for every fall, or faster for taller drops (the prototype: one `lsFlow`, faster lower down within a fall).
