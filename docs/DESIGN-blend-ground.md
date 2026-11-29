# Prototype: the ground blended in the shader

Status: prototype on the branch `proto/blend-ground`, not for merge. Written 2026-11-28. Behind the switch `LS_BLEND_GROUND=1`;
without it the export is master's.

A tile painted with more than one texture gets its own 512 px picture (171 KB in the hak), and so does each halo square of the edge
scenery's first ring. This prototype draws those tiles in the game's shader instead, from the shared library textures and a small
**score map** per tile, and measures what that saves and how it looks.

## How it works

- **Score map** (`painter.rs`, `score_maps`): 64 by 64 texels over the tile (16 cm each), corner to corner, so neighbouring tiles share
  their border texels and agree there. One RGBA TGA holds four paints; a tile of five to eight paints gets a second map. A channel is
  the paint's smoothed weight there (soft.rs's `mix`) plus, on a broken edge, its noise (soft.rs's `fbm`): both change over half a
  metre or more, so 16 cm texels and the GPU's bilinear filter carry them. An absent paint reads the range's floor.
- **Shader** (`shared.rs`, `ls_bl_fs`, `ls_bl8_fs`; `ls_blf_fs`, `ls_blf8_fs` with the edge scenery's fade): each paint's library
  texture is drawn as `ls_tp_fs` draws one (three sides by the slope, the varied repeat), then weighed as soft.rs's `colour` weighs
  them: the score, plus on a broken edge the paint's own light and dark against its partner's mean, eased by tau. That last term is
  per pixel at the texture's full detail, as the bake has it. A paint scoring 0.6 under the best isn't read.
- **Material**: texture0 to 3 (and 4 to 6, 10) the paints, texture7 the shadow map as before, texture8 and 9 the score maps, the
  paints' repeat and mean luminance as parameters. The mesh is box mapped in its middle's paint, so viewers without the shader
  (Moonglow, nwn-bake) show that texture.
- **Edge scenery** (`overhang.rs`): every halo square gets score maps and its shade as a 32 px map in texture7 (the halo had it baked
  into its picture), drawn by `ls_blf_fs`.
- Imports and decals still bake, as do tiles mixing more than eight paints (none in the showcase).

## Measured (xora, the showcase areas as the editor exports them)

| | lsplains master | lsplains prototype | lscanyon master | lscanyon prototype |
|---|---|---|---|---|
| Area hak | 72.35 MB | 36.25 MB (−50%) | 59.44 MB | 35.42 MB (−40%) |
| Ground pictures | 144 baked, 25.17 MB | 156 score maps, 2.56 MB | 74 baked, 12.93 MB | 74 score maps, 1.21 MB |
| Edge scenery pictures | 15.74 MB | 1.72 MB | 13.99 MB | 1.10 MB |
| Bake thread time | 846 s | 0.4 s | 516 s | 0.1 s |
| Export, wall (4 threads, busy machine) | 354 s | 52 s | 252 s | |

The shared hak grows by 32 KB (four shaders). What is left of the prototype's lsplains hak: models 21.5 MB, walkmeshes 6.2 MB, shadow
maps 3.1 MB, score and shade maps 4.0 MB, minimaps 0.8 MB.

Paints per tile after smoothing (`tile_materials`): lsplains 112 tiles with one, 103 with two, 7 with three, 22 with four, 12 with
five; lscanyon 118, 24, 30, 20 (four at most).

## How it looks

Game client stills on xora (Mesa software rendering: no anti-aliasing or dynamic shadows), the same spots and camera each way.

![The trail at the play camera](blend-ground-plains_play_a.webp)

![The trail close up](blend-ground-plains_close_a_crop.webp)

![A corner of four mixed tiles, from above](blend-ground-plains_down_a.webp)

![Two grasses meeting, close up, at the area's west edge](blend-ground-plains_edge_near.webp)

![Gravel into sand, from above](blend-ground-canyon_down_a.webp)

![The canyon's edge scenery](blend-ground-canyon_edge.webp)

- At the play camera and from high up the two are hard to tell apart.
- Close up the prototype is sharper: it reads the library texture with its own mipmaps; the bake's 2 cm pixels, DXT1 and the
  mean of 2 by 2 points blur it.
- Where two grasses meet, the broken edge's light-and-dark term shows as bright flecks at full detail; the bake softened them. It
  reads a little yellower there.
- The canyon's gravel is darker and more contrasty close up.
- The varied repeat's cells show as ghosted stones in the gravel close up, as they already do on tiles in one texture; the bake's
  blur hid them on mixed tiles.
- No seam at tile borders or corners.

## What remains

- **Frame rate**: not measured (xora renders in software). A pixel reads up to 9 taps a paint (three sides, three hex cells), up to
  4 paints: 36 taps where four paints show, against 1 for a baked tile. Each paint's three sides could drop to one on gentle
  ground, and paints far under the best are skipped already.
- **Texture units**: a material uses 6 (four paints) or 10 (eight) of the 11 a material has (0 to 10). GLES 2 guarantees 8 in a
  fragment shader; older mobile GPUs may refuse the eight-paint shader. Fallback: bake those tiles.
- **Shader on older or mobile GPUs**: not tried. It indexes its arrays by loop index only (GLSL ES 1.00).
- **Per point versus per tile edge style**: the bake picks soft, broken or crisp per point (the softest of the textures there); the
  prototype per tile (the softest of the tile's textures). They differ only on tiles mixing a soft texture with others.
- **The editor's view** (nwn-landscaper-web) and nwn-bake would need the same blend to keep agreeing with the game.
- **Halo fallback**: the halo mesh's own bitmap names its material, with no picture behind it, so viewers without the shader show
  nothing past the edge.
- **Score map size**: 64 px; `LS_BLEND_MAP` changes it. Not compressed (16 KB a tile).
