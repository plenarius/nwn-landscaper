- **Turned and mirrored textures.** A palette entry can name a library texture turned a quarter, half or three quarters
  clockwise, mirrored or both (`rootyRoad~90`, `rootyRoad~m`, `rootyRoad~270m`), as the editor's Paint > Turn and Mirror
  lay them. The export reads the texture's picture turned, everywhere the ground is drawn and baked, and the shared hak
  holds one turned copy of each (`ls1rootyroad` to `ls7rootyroad`), shared by every area painting that turn; the turns
  areas have asked for are listed in `ls_textures.turns` in the data folder. Area files carry, check and rename a turned
  texture as its texture. Areas saved before keep their textures as they were. Handbook: Paint and the mix brush.
