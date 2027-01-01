- **World map, one module with everything in it:** the engine makes a copy of a module with the areas worked on in the Landscaper and the
  exits and routes that wait on the map (`POST /api/world/make`), and answers it with the haks it needs as a zip. When an area can't be
  exported, nothing that leads to or from it is changed. The module itself is never changed ([Design](../docs/DESIGN-world.md)).
