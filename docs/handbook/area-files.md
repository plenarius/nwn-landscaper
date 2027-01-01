# Area files

An area file carries one area from the Landscaper on your computer to the Forge, or back. Build the rough ground where it suits
you, then move it to the team's Forge to build on together and try on dev.

## Move an area to the Forge

1. In the Landscaper on your computer, open the area and choose **File**, **Save area file**. The app asks where to save
   `<name>.lsarea`, starting in your Downloads folder, and the line under the view then says where it went; **Show folder**
   opens that folder. In a browser it downloads as `<name>.lsarea` where the browser keeps downloads.
2. On the Forge, choose **File**, **Open area file…** and pick it. The area opens, as yours.
3. A box lists anything that didn't come along. Read it: it says what to do about each.

**Open area file…** takes the other direction the same way, and also the plain area file the browser's **Download area**
saves.

## What comes with it

- **The area:** its ground, paint, water, things, lights, sky and settings, its [groups](scatter.md#groups), and its underlay
  picture.
- **The textures it paints with,** except the starter set's, which each Landscaper makes from its own copy of the game. A
  starter texture the Forge's library lacks is made there from the game when the area opens, and the box says so. The others
  the Forge lacks are added to the team's library, in the group **Brought in**; an admin can take one out again in **Get more
  textures**, if no area paints with it. A texture with a name the Forge already uses for another picture comes in under a new
  name, and your area is painted with it.
- **Your own blueprints, conversations and scripts** the area uses, where the Forge has none of that name. Yours that are there
  already stay as they are. On the Forge only an admin writes scripts.

## What doesn't

- **An area you imported from the module** (its ground, objects and a copy to rework): the file only names it. The Forge imports
  that area again for you if you are assigned it, as for any import. Without the assignment the open stops and says so.
- **An import from a file you uploaded** can't come along. Upload that file on the Forge and import the area again.
- **Textures the file lacks** (the one that was missing already where it was made) are named in the box, and so is a
  starter texture where the Forge has no game files to make it from.

## A name that is taken

If you already have an area of that name, the box offers a free name. Pick it, or choose **Replace mine…**, which keeps a
last copy of yours to bring back. An existing area of the module is a name you can take
only when you are assigned that area, such as your own once it is published (else 403).

## Limits

A file is at most 128 MB. A workspace holds 100 areas and 5 GB, as for any save.

## Back from the toolset

Every export leaves an area file of the area beside it in the module: in the `.mod` it is the resource `<resref>.dat`, and in a
package or a module kept in folders it is `<resref>.lsarea`, next to `<resref>.are.json`. So you can set up encounters, doors and
scripts in the toolset, then come back to reshape the ground:

1. Choose **File**, **Import…**, and pick the area as you would any other: from the module, or from your own `.mod` saved from
   the toolset.
2. If the area was exported from the Landscaper, it opens as you left it (ground, paint, curves, bridges, layers, scatter,
   ambience), not as baked tiles. Your workspace's copy opens if you still have it; otherwise the one in the module does.
3. What you changed in the toolset since that export comes in: the area's name, tag, scripts, flags, light, fog, weather,
   music, load screen and variables, and the things you placed in the Landscaper that you moved, raised, resized, tilted, changed
   or deleted there. A thing you changed beyond moving, raising, sizing or tilting it (its scripts, inventory, tag) becomes the
   toolset's: it leaves the Landscaper's Things and the next export keeps it as it is. A placeable in object mode or a cave
   entrance's door that you moved or turned in the toolset stays where you put it there, and what you set on it there (its
   tag, scripts, lock, trap, inventory, transition) stays at every export; a door you deleted there stays deleted, and the
   note lets you bring it back. What you placed in the toolset stays in the module, and the next export keeps it. The Things
   tool draws it where it stands, so you don't build over it, and a click on it only names it: you move and edit it in the
   toolset.
4. **Back from the toolset** lists what came in. Where you also changed the same thing in the Landscaper since the export, the
   toolset's version is used, and the box lists each with **Keep mine**, which puts yours back.

An area from a module with no such file (or with one an old Landscaper left without what the export put in the module) is
imported as before. A piece of a canvas goes [back into its canvas](canvases.md#a-piece-back-from-the-toolset).
