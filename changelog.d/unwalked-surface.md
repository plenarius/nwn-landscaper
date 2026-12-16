- **Check paths and the export's route check follow the module's `surfacemat.2da`.** Ground written with a surface row the game
  doesn't walk (walked deep water left on row 17 where the module's table has `Walk 0`) now blocks the simulated routes as it
  blocks creatures in the game. The check gives one warning for each connected stretch of it, with how many routes it stops,
  and for deep water names the module's walkable water rows, the likeliest first (`rows`, `suggest`); each route it stops
  carries `cause: "unwalked_surface"` and its `stretch` ([Walkable deep water](../docs/handbook/export.md#walkable-deep-water)).
