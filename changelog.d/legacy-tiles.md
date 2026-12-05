- **The engine says which of an imported area's objects are its original tiles' own** (`GET /api/legacy-tiles?name=`), for
  the editor's **Area > Clear the original tiles…** ([Clear the original tiles](../docs/handbook/export.md#clear-the-original-tiles)):
  an import now writes the order it numbered them in (`legacy-tiles.json`); an older import's order is read from its object
  files. From ajh-finux's fork.
