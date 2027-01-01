# Atmosphere and skies

An area's look is its light, its fog and its sky, all set in the **Sky & fog** panel: a look sets the light and fog and picks
the sky that suits them.

<!-- video 08-sky -->

## Pick a look

**Area > Sky & fog** (`L`), **Looks**: each sets the sun, the moon, the fog and the time of day at once, and picks its sky.

| Look | For | Sky | Without its sky pack |
| --- | --- | --- | --- |
| Clear day | open ground in daylight, day and night cycling | Clear sky, north | the game's Grass Clear |
| Golden haze | a low sun, warm light | Golden haze | Low sun, starry night |
| Dawn | early light through haze | Dawn haze | Early morning, starry night |
| Dusk | evening light | Dusk | Evening, starry night |
| Overcast | grey, even light | Overcast | Grass Storm |
| Swamp | green fog, close in | Swamp | Grass Storm |
| Thick mist | thick white fog | Thick mist | Winter Clear |
| Cave, Torchlit cave | under ground, without and with warm light | none | |
| Indoors | interiors | none | |
| Dark night | a night with little moon | Clear sky, north | Starry night, else Desert Clear |

Change any colour after picking one; [Light](light.md) says what each setting does. **View distance** sets how far the fog
lets the camera see.

**Water**, in the same panel, sets how the area's water looks in the game: **Clear** (the rural tiles' water, as areas had
before), **Murky** (brown-green, the bed barely showing), **Stagnant green** or **Dark pool**, each dark water in its own colour
under a sheen of fine ripples. Swamp picks Murky and the other looks Clear; an area keeps its water when it is reopened,
so an older one stays Clear until you change it.

The panel lies over the tools' panels. Picking a tool closes it, and `L` opens it again; the view keeps the light it set.

![The Sky & fog panel: the Dawn look, its Dawn haze sky in the Sky row and behind the valley](../assets/handbook/atmosphere.webp)

## Pick a sky

Each look picks its sky. Clear day and Dark night have [Layonara skies](../LAYONARA-SKIES.md), which the Landscaper fetches by
itself the first time it starts; the other looks have the [Preset skies](../PRESET-SKIES.md) one made for them when that pack is
installed, else the one in the table's last column. The panel names the pack that would give a look its own.
With no pack installed you still have every look's light and fog, and the game's own skies to pick from. **Sky**, in the same
panel, shows a strip of the sky by day or by night and lists the installed Landscaper skies and the game's skies (the
module's own rows of `skyboxes.2da`), to pick another. With **Show in the view** ticked, the 3D view draws the sky behind the
terrain, as the game draws it around its camera; tilt the view towards the horizon to see it. Under ground there is no sky and
no Sky row. The sample landscapes in *New area* take their look's sky.

An area that is always day shows only its sky's day, and one that is always night only its night; the dawn and dusk pictures
show in an area with day and night cycling. **Evening**, **Early morning** and **Low sun** show a low sun by day too, so an
evening can last all day. They are the Landscaper's own, made from the game's skies, and need no pack; the ones named *starry
night* have Layonara skies' stars after dark.

The sky is chosen here only: **Area settings** has no sky of its own.

## More skies

- **Sky packs** add skies: new rows of `skyboxes.2da` with their models and textures, installed as texture packs are. The export
  puts them in their own hak, `ls_skies.hak`. Setting one up is a job for whoever runs the Landscaper:
  [Sky packs](../SKY-PACKS.md). [Layonara skies](../LAYONARA-SKIES.md), a clear sky for the north and one for the
  south, comes by itself. [Preset skies](../PRESET-SKIES.md) has a sky for each outdoor look but Clear day,
  most of them from Savant1974's Real Skies; install it with `landscaper skies get preset-skies`. The browser page has it.
- **Real Skies** replaces the game's five stock skies with photographed panoramas. It is a hak for the module, made by a script
  from your own download: [Real Skies for modules](../REAL-SKIES.md).

## Grass

**Grass** in the **Sky & fog** panel turns on the game's own animated grass for the area, with its **density** and **height**
(5 and 0.9 m to start; the game's rural tileset has 5 and 1.2). It grows on ground painted with a Grass texture only, so a track
of earth or gravel through a meadow stays bare. Off by default. Players see it when their game's grass setting is on.

## Ground where textures meet

How the ground where textures meet is drawn (baked or blended) and **Smaller download** moved to the
[Export settings](export.md#export-settings) dialog, which **Export to NWN** opens: they change what the export builds, not how
the area looks. An area set before keeps its choice.

## Weather

Rain, snow and wind, like the toolset's Area Properties, are in **Area > Area settings**, with the area's name, tag, scripts,
music and ambient sound.

## Music and ambient sound

**Play** beside each music and ambient sound choice in **Area > Area settings** plays that choice as the game plays it, on a
loop, until you press **Stop**, pick another or close the dialog. A placed sound has **Play** in its properties in Things,
which plays until you press **Stop** or select something else. One plays at a time. The editor plays no sound of its own as
you work. **Sound previews** in the **Show** menu turns Play off or on, with its volume beside it; this browser remembers both.
