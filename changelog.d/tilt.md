- An object (`pitch`, `roll`: radians about its own X and Y) and a placeable of the Things tool can be tilted. Baked, its model,
  shadow and what it blocks tilt; a real placeable gets the game's visual transform, and is never static, as the game draws a static
  one upright. A tilt the toolset gives one of the editor's placeables comes back into the area.
- Generated layouts turn the objects and things of a turned or mirrored piece the right way: their bearings were read as degrees.
