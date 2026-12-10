<!-- markdownlint-disable-file MD041 -->
- **A tree placeable whose texture's name has a `-` no longer stops the publish.** Trees as placeables shade each tree through
  an MTR named after its texture, and the review service refuses a tile file named with anything but letters, digits and `_`
  (`rexvpotted-plant.mtr`). Such a texture now stays unshaded, and the check before publishing names any tile file the
  service would refuse, before the upload.
