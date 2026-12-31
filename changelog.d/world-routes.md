- **World map, ship and portal routes:** the engine works out a new route by a captain or portal, one there already or a new one: ground to
  stand and arrive on, the line in the conversation, the price, and the way back (`POST /api/world/route`). It waits in the world file;
  the module is never changed ([Design](../docs/DESIGN-world.md)).
- **A copy of a module with the map's changes in it:** `landscaper world <module> --copy <file>` writes one, with the exits and routes
  that wait in the world file ([README](../README.md#world)).
