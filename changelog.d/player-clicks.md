<!-- markdownlint-disable-file MD041 -->
- **The path check walks routes as a player's click, not an NPC's.** The game gives a player's click a finer search but less
  time to find its way (5 calls of 12 ms against 100 of 1 ms) than a creature it moves itself, and a player character is
  smaller and taller than the dog the simulator was matched against. In a sample forest of 615 tree placeables, a robot
  clicking as a player in the game stopped differently from the check on 11 of 366 routes, and 52 of the check's 83 lists of
  shorter clicks failed; with the player's click, 3 and 23 of 61. On the two failing clicks traced, the check now stops
  0.01 and 0.39 m from where the game did ([export](../docs/handbook/export.md)).
