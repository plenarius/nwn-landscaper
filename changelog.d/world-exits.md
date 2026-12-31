- **World map, where exits lead:** the engine works out both sides of a join: where one arrives on ground that can be walked on, a new
  waypoint when the tag there isn't unique, and the way back (`POST /api/world/lead`). The change waits in the world file, and a copy in
  the Landscaper gets it when it is opened from the map. The module is never changed ([Design](../docs/DESIGN-world.md)).
- **Transitions:** a trigger's destination name can be set, as a door's can.
