- Each `hak/` folder's shared texture hak (`ls_textures.hak`) keeps its own stamp beside it (`ls_textures.stamp`), so on a team
  server every builder's copy is rebuilt when the library or the shaders change. The one stamp in the data folder made a
  builder's old copy count as current once any other builder's was rebuilt, and their export shipped old shaders and textures.
  The first export after updating builds each copy once.
