- **An export with dense trees past the area's edge no longer stops at "a mesh holds at most 32,767" faces.** Copies of one tree
  model share their corners, so the trees drawn round the area's edge (and the far trees drawn as cards) could gather more faces
  into one piece than the game allows while staying under its vertex limit. They are now split into pieces the game can hold.
