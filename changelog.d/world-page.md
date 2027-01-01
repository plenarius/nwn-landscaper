- **The world map's engine half:** the editor's server keeps a module's world file (`PUT /api/world`, refused when somebody else changed
  it since), draws every area from above for the map (`GET /api/world/pictures`), and imports an area from any of your modules by name.
  ([Design](../docs/DESIGN-world.md)).
