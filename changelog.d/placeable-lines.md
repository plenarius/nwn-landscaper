<!-- markdownlint-disable-file MD041 -->
- **The path check's straight walks stop at placeables, as the game's do.** It tested a straight line against the tiles'
  walkmesh only, while the game also tests each placeable's own walkmesh; a small one, such as a torch, leaves the tiles' ground
  walkable. A route that stops short now stops where the game stops it: in the sample descending cave, two routes that passed a
  torch stopped 3.4 and 4.3 m further on in the check than a robot walking them in the game. The search for a way round within a
  tile doesn't count placeables yet ([export](../docs/handbook/export.md)).
