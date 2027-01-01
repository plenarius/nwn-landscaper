# History

The Landscaper keeps every edit made to an area, with who made it and when. You can take back any one of them later, however
long ago it was, and keep what was done since.

Open it with **Area**, **History…** or `Y`. The newest step is at the top.

## Find a step

Click a step. The view goes to where it was made and outlines it, and the list says what taking it back would leave. Later
steps that changed some of the same are marked in the list.

On an area shared live, each step has the name of who made it, and an AI's steps say `(AI)`.

## Take a step back

- **Take it back** undoes that step alone. What later steps changed stays as they left it, as with undo in a
  [live session](share-live.md#while-shared). It works on anyone's step, not only on yours.
- **Put it back**, under a step that was taken back, brings it back the same way.
- **Go back to here** takes back every step after that one, as one step.

Each of these is a step itself, so Ctrl+Z takes it back.

## Undo after you reopen an area

Ctrl+Z goes on past where you opened the area, and past the 40 steps the editor holds in memory, through the whole history.
While you share live it takes back your own steps only.

## Save room

The top of the list says how much room the history takes. It counts towards a workspace's size on a team server.

**Fold what's before…**, under a step, drops what the steps before it changed. They stay in the list, but can't be taken back any
more, and undo stops there. This can't be undone. Someone there by invite can't fold the owner's history.

## What it doesn't keep

- **Canvases** have no history, only areas.
- **A tile swap** of an import is listed, but goes back only by swapping the tile again (**Area**, **Swap tiles…**).
- **A step larger than 30 MB** is listed as folded.
- **Edits from before this version** of the Landscaper aren't there: an area's history starts at its first edit after the update.
- **Importing an area again**, or a new area that replaces one, starts a new history. The old one is set aside with the old area.
- **An area file** carries the area as it is, without its history. An export doesn't include it either.
- While you share live, a step that would send more than 2 MB can't be taken back. Stop sharing first.
