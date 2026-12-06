- **Layers and several underlay pictures go with the area.** The editor's design layers (Draw > Layers: named, hidden or
  locked sets of curves and pictures) are kept in saves, canvases and the export's header, checked as they are taken in; a
  hidden layer's curves are exported as any. An area keeps up to 16 underlay pictures (`/api/underlay?picture=<id>`, `&list=1`
  for the ids; none given: the one picture an area had before), carried in area files (`underlays/<id>`), removed with the
  area, and set aside with it on delete. An area with one picture keeps its one file. Handbook: Draw > Layers, Start from a
  picture. From ajh-finux's fork.
