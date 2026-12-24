# Layonara skies

Layonara skies is the [sky pack](SKY-PACKS.md) every Landscaper has: the Layonara team's own clear sky, for the north and for
the south, with photographed clouds by day, a glowing dawn and dusk, and a night whose stars are drawn sharp on any screen. The
**Clear day** and **Dark night** looks pick it.

## How it gets there

The server fetches it by itself, once: when `landscaper serve` (or the desktop app) starts and its sky library doesn't have the
pack, it downloads it in the background from the list of packs, 12 MB, and installs it as `landscaper skies get layonara-skies`
would. The Sky & fog panel says so while it runs. It isn't part of the program, which stays the size it was.

- **Offline**, or behind a proxy that blocks GitHub, nothing else changes: the looks pick the game's skies, as they did before
  the pack, and the server tries again the next time it starts (and at most every ten minutes while the editor is used).
- **Removed** (`landscaper skies remove-pack layonara-skies`), it stays removed; `skies get layonara-skies` brings it back.
- **`LANDSCAPER_DEFAULT_SKIES=off`** never fetches it by itself, for a team that has skies of its own.
- **An area keeps the sky it has.** The pack is for new areas and for a look picked from then on.
- **The browser page** ([try](handbook/try.md)) carries it beside its other packs.

## The skies

| Sky | Id | Look | Dawn | Day | Dusk | Night |
|---|---|---|---|---|---|---|
| Clear sky, north | `layonara-north` | Clear day, Dark night | clear | clear | clear | northern stars |
| Clear sky, south | `layonara-south` | | clear | clear | clear | southern stars |
| Evening, starry night | `layonara-evening` | Dusk | the game's low sun | low sun | low sun | northern stars |
| Early morning, starry night | `layonara-early` | Dawn | low sun | low sun | low sun | northern stars |
| Low sun, starry night | `layonara-low-sun` | Golden haze | low sun | low sun | low sun | northern stars |

The last three are the Landscaper's own evening, morning and low sun under a night of stars, for a look whose own sky, from
[Preset skies](PRESET-SKIES.md), isn't installed. Overcast, Swamp and Thick mist have no clear night, so they get none of these.

**The day sky has no sun disc**, only its glow on the clouds and the horizon; dawn and dusk have a bright glow low in the east
and the west. The area's sunlight and shadows are as in any area.

## Making it

For maintainers: the pictures, domes and star catalogues are the Layonara hak's (`skyboxes/` in `layonara/nwn-haks`), under
names of the pack's own (`lcs_`), so a module that has the hak's files keeps them as they are. The pictures and the catalogues
go in byte for byte. The shaders are the pack's, in `packs/layonara-skies/`: they draw the stars, and need nothing from a
module's scripts.

```sh
cargo run --release --example layonara-skies -- ~/nwn-haks/skyboxes layonara-skies
landscaper skies pack layonara-skies/skies.json --out dist
landscaper skies get dist/layonara-skies-1.0.0.zip      # try it
```

A star catalogue (`lcs_nit?_st.tga`) holds a star a texel: its place in the texel's cell of the sky, its brightness and its
colour. The shader reads the texels themselves, so the file must stay as it is: not compressed or resized, and its `.txi`
turning mipmaps and filtering off. The editor's pictures of the sky draw the stars from the same catalogue
(`src/skies/picture.rs`): a change to how `lcs_f.shd` draws them belongs there too.

To publish: give the zip and its entry to the `texture-packs` release, as [texture packs](TEXTURE-PACKS.md) are. The entry goes
in the index's `shader_skies` (`skies pack --index` puts it there), which Landscapers too old for the pack don't read.

## Credits

- **Day:** Polyhaven, [kloppenheim_05_puresky](https://polyhaven.com/a/kloppenheim_05_puresky) and
  [kloppenheim_06_puresky](https://polyhaven.com/a/kloppenheim_06_puresky), photography Greg Zaal, processing Jarod Guest. CC0
  1.0.
- **Dawn and dusk:** Polyhaven, [belfast_sunset_puresky](https://polyhaven.com/a/belfast_sunset_puresky), photography Dimitrios
  Savva, processing Greg Zaal, sky edits Jarod Guest. CC0 1.0.
- **Night:** the Layonara team's star chart. The team graded the pictures and wrote the shaders. CC BY 4.0.
- **The dome:** Txpple's [NWN HDRI
  Skydomes](https://neverwintervault.org/project/nwnee/other/visual-effect/txpple-nwn-hdri-skydomes), free to change and share;
  its pictures aren't used.
