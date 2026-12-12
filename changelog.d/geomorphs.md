<!-- markdownlint-disable-file MD041 -->
- **Geomorphs, the engine's side.** A workspace keeps sets of geomorphs in `geomorphs/<set>/` (a `set.json` and one ground file
  each, in a canvas block's format), shared on a team server as areas are. Saving one reads its sockets from its ground; the
  generator lays out a grid of slots from a set and a seed (a plan of links, loops and dead ends, then a fill that turns and
  mirrors geomorphs until every socket fits), and names the link a set can't make. New routes `/api/geomorphs`,
  `/api/geomorph-set`, `/api/geomorph`, `/api/geomorph-save` and `/api/geomorph-generate`; new commands
  `landscaper geomorph generate`, `stamp` and `starter`. Every workspace gets the starter set *caves* (ten cave geomorphs) on
  its first start; locked slots and a fill seed roll slots again. See [Geomorphs](../docs/handbook/geomorphs.md).
