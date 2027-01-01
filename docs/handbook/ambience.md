# Ambience

**Ambience** (`a`) places particles: water mist, waterfall and rapids spray, fireflies, dust motes and pollen, falling leaves,
light shafts, snow gusts, blowing sand, embers and ground fog. The export bakes them into the tiles, so they cost the game no
objects and need no `placeables.2da` rows. Every [waterfall](draw.md#waterfalls) gets waterfall spray at its foot by itself,
one every 2.5 m of its width: you don't place that.

![The Ambience tool after Fill, each kind with how many it placed: mist on the lake, falling leaves among the trees](../assets/handbook/ambience.webp)

<!-- video 07-ambience -->

## Fill the area

1. Pick **Ambience** (`a`).
2. Tick the kinds you want.
3. Click **Fill**. It puts the ticked kinds where the area calls for them, in place of the ones they had:
   - mist on water, more where the water is wide;
   - spray where water drops;
   - leaves under trees: one near the trunk of a small tree, and over a big crown one for each 4 by 4 m of it, so the
     leaves fall all round the tree, each starting in its tree's crown, 1.5 m over its lowest leaves;
   - fireflies on grass within 10 m of water;
   - motes and light shafts in gaps in the trees and at cave mouths;
   - sand on dune crests, snow on ridges, ground fog in hollows.

The status line says how many of each kind Fill placed; Undo takes them back. **Clear** takes the ticked kinds' placements away.

## Brush more or fewer

Click a kind to choose it for the brush, then drag to add it. Shift-drag clears it. **Density** sets how close the brush puts
them. **Wind blows towards** turns the kinds that blow (snow, sand) and leans the light shafts.

Leaves go only under a tree's crown: brushed over open ground, they don't land, and the status line says so. Moving or deleting
a tree leaves its leaves where they were: Fill the leaves again, or Shift-drag them away.

## Birds

Four kinds of birds, all placed with the brush (Fill never places them; one of a kind is usually enough):

- **Murmuration**: hundreds of starlings wheeling over open ground, best at dusk.
- **Geese in a V**: a skein crossing the sky once a loop, and **Crows**: a loose band crossing lower. Both fly the way
  **Wind blows towards** points when you place them, from out of sight to out of sight.
- **Soaring hawk**: one bird circling, banked into its turn.

The game's camera can't look above level, so place them 50 to 80 m from where players stand, across a valley or a lake;
nearer, they fly out of the picture, and much farther, fog hides them. They cost no particles, and a player who switches tile
animations off doesn't see them.

## Particles alive

The panel counts the particles the placements keep alive by day and at night. Past 1,500 it says the area may be heavy on slower
machines: a guide, not a limit. Fill, the brush and the export never stop on the count; how busy an area is, is your call.

## Day and night

Some kinds show only at night (fireflies) or only by day. The view sketches the particles as moving points in each kind's
colour. Night-only kinds show when **Sky & fog** shows the area by night (`L`, **Night**; picking a tool closes the panel, and
`A` brings the Ambience panel back with the view still by night); while the Ambience panel is open, kinds out of their hours
show as grey dots.

Falling leaves drift on the area's own wind (**Area > Area settings**, **Wind**), further in a strong one, as the game's wind carries
them. The panel's **Wind blows towards** doesn't turn them: the game's area wind blows towards the north-east.

Water mist and ground fog show in the view as the game draws them, in drifting sheets, and keep no particles alive. For the other
kinds the view only sketches where the particles go. The game draws the particle pack's own emitters, so look at the result in the
game before you call an area done.

Water mist and ground fog have a light of their own, which the area's light doesn't dim. A script can dim them for one player,
in a cutscene say: `SetShaderUniformVec(oPC, SHADER_UNIFORM_13, 0.7, 0.0, 0.0, 0.0)` takes 70% of their light away, and all
zeros give it back.

!!! note "The particle pack"
    The kinds come from the particle pack built into the engine. A team can ship its own pack instead
    (`LANDSCAPER_PARTICLES`, see [Configuration](../CONFIGURATION.md)).
