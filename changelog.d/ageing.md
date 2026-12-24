- A baked object can be old: `age` on an area's object (`wear`, `moss`, `ivy`: 0 to 1; `state`: `ruined`, `abandoned` or `burnt`;
  `seed`) gives it stains, fallen plaster, a sagging roof, moss, ivy, broken walls, a roof open to its rafters, boarded windows or soot,
  from the game's own textures. The engine makes the aged model for the export and the editor alike (`/api/model/<name>?age=`). Its
  shaders are in `ls_textures.hak`: publish it with the area.
