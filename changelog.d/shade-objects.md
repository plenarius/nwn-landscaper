<!-- markdownlint-disable-file MD041 -->
- **Baked trees, rocks, ferns and bushes are shaded as the ground under them.** A tree in a cliff's shadow or under another
  tree's crown no longer stands in full sun on dark ground: each of its corners takes the shade the ground's shadow map is made
  from, measured where the corner stands (a crown reaching out of the shadow stays lit). As on the ground, only the sun or moon
  is shaded, so torches and tile lights still light it, and an object in full sun is drawn as before
  ([Light](../docs/handbook/light.md)). The forest showcase's hak grows from 300.6 to 316.0 MB (5%), the canyon's from 49.6 to
  50.3 MB. `LS_UNSHADED_OBJECTS=1` draws them the old way, to compare ([Debugging switches](../docs/DEBUGGING.md)).
