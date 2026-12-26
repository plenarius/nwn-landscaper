- **Palisade:** a wall's `style` can be `palisade`: round logs sharpened to a point, side by side, tied to two rails behind. It can
  be up to 3 m high (2.6 m when no `height` is given), and takes the same corners, gates, joins, wear, moss, soil, weeds, ivy and
  textures as the other fences. Its gates' posts stand as tall as its logs. About 120 triangles a metre.
- **Stockade gate:** a gate's `kind` can be `stockade`, a pair of leaves of sharpened logs 2.4 m high and 3.7 m wide, which the
  Landscaper makes and puts in the shared hak (`ls_palgate_01`, with its walkmesh). The module's `doortypes.2da` needs a row whose
  `Model` is `ls_palgate_01`; an export stops and says so until it has one. Over one in a palisade higher than 2.8 m a beam carries
  sharpened logs up to the palisade's top. `ls_textures.hak` changes: publish it with the area.
