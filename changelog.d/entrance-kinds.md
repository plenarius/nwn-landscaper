- Entrances come in kinds (docs/DESIGN-entrances.md): a cave mouth of any size (crawl hole to a 15 m maw), a choked cave, a
  great carved gate, a mine adit, a barrow, a stairwell down and a sinkhole, a sea cave and a cave behind a waterfall. Each is
  built of named parts (a gate's face, pillars, lintel and steps, a mine's timbers and rails), each in its own texture, with
  stock placeables round it (statues, rubble, vines, standing stones), a visible door in the opening where it has one (wood,
  iron, stone, the great double door, a portcullis or bars), and its floor's footsteps. An entrance saved before is the cave
  it was.
- Check paths walks to every entrance's door from outside it and warns where the game can't, saying where it stops. The
  walkmesh now walks a mouth's whole floor: a narrow cave's floor and apron were too narrow for the walkmesh's samples and
  its rock-painted floor was a surface the game doesn't walk, so a creature stopped at the lip.
- A sinkhole is 6 m across, its floor one slope from the far rim down to its mouth; a stair down's treads are 0.45 m; an
  entrance's stock pieces stand on the ground where they are, not at its floor's height; water closing a mouth is one curtain,
  not two streams with a gap.
- An entrance's door faces out of the cave: a creature coming through it lands in the room (or before a visible door), not
  2 m behind the back wall, on the hill over the cave, as before.
