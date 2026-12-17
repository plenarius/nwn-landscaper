- **An area comes back from the toolset editable.** Every export leaves the editable area beside the area in the module (and
  in a package), and opening that area from a module opens it, with what the toolset changed since merged in: settings, light
  and fog, the editor's things moved, changed or deleted, its object-mode placeables and entrance doors where the toolset moved
  them, a door deleted there kept deleted, and the toolset's own objects kept. Where both sides changed the same thing, the
  toolset's wins and the area's note lists it, to undo ([Round trips with the toolset](../docs/DESIGN-round-trip.md)).
- **What the toolset set on the editor's placeables and entrance doors stays.** A re-export writes only their place, facing
  and look; their tag, scripts, lock, trap, inventory, variables and transition stay as the toolset left them, and one the
  toolset gave another tag is found again by a hidden mark rather than made twice.
- **The review service can send an area's editable area with it.** An optional `source` in its area download (the `.lsarea`
  a publish sends, in base64) opens that area from the module with the toolset's changes merged in, even where the
  workspace has no copy; without it the area imports as before.
