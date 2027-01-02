# Things

**Things** (`t`) places what the game treats as objects: creatures, waypoints, triggers and transitions, sounds, encounters,
stores, items, doors and placeables. Each comes from a blueprint: the module's, the game's, or one of your own.

![The Things tool: the kinds, and the creature blueprints to place](../assets/handbook/things.webp)

<!-- video 06-things -->

## Place one

1. Pick **Things**, then the kind (Creature, Waypoint, Door and the rest), and find a blueprint in the list by name or resref.
2. Click the ground to place it. For a trigger or an encounter, click its corners and press Enter (**Finish the outline**).
3. Open **Properties** to set its tag, name, scripts and local variables.

A thing keeps only what you change. Each box you leave empty shows the blueprint's own value in grey (a creature's scripts, for
one), and the export writes that value. Type in a box to give the thing its own; **Use the blueprint's** beside it takes yours
out again.

A door goes where a door fits. With one picked, the free doorways of an imported area's buildings show in yellow, and the one under
the pointer lights: click, and the door hangs in it at its height, facing the right way. A room's wall lights the same way in an
interior. Drag a door beside a doorway or a wall and it goes in; anywhere else it stands where you click.

Doors and placeables stand as their models, and creatures as theirs, dressed as the game shows them (the rest, and a creature
whose model can't be loaded, are markers). A selected creature's picture is at the top of its properties. An
imported object standing on a dock, a bridge or an upper floor is drawn there.

The flames, smoke and glows of doors and placeables are drawn too, moving while they are within 60 m of the camera, and the star
the game draws at a lamp, which fades out at 30 m. The light a lamp throws on the ground shows in the game only.

A torch that shows no flame here has none in the game either. To light one, set **Starts** to **On** in its properties. That also
turns **Static** off, because the game doesn't animate a static placeable. **Off** puts out most flames that can be lit; a few
models burn whatever their state, and a lamp's star and light (the Free Torch's, for one) stay on in every state.

Click a marker to select it from any tool; right-click it for its menu. A selected thing takes `Q` and `E` (turn), `Delete` and
`Esc`. The **Show** menu says which markers show outside the Things tool. In an imported building, **Show > Cut away roofs and
upper floors** hides what is above a height, so you can see inside.

Every thing's properties have **Raise**: how many metres above its usual height it stands, or below it when negative, from -100
to 100. Its usual height is the ground, the top of what is walkable there (a dock, a bridge), or the sill of an imported tile's
doorway. Give a door the height of the opening it belongs in, such as the upper floor of a house or a doorstep on a high
foundation. The raise goes with the thing: move it, or reshape the ground under it, and it stands as far above the ground there.
The game keeps doors, placeables and waypoints at their raise, over the ground or under it. It stands every creature on the walkable
ground when the area loads, whatever its raise. A height changed in the toolset comes back as the raise (see
[Back from the toolset](area-files.md#back-from-the-toolset)).

A creature's, door's or placeable's properties have **Size**: 0.5 draws it half as big, 2 twice, from 0.1 to 5. Size changes only
its look. In the game a small creature still takes the room of its own size, bumps into others and finds its way as at its own
size, and a sized door or placeable blocks as at size 1. A sized placeable can't be static.

A placeable's properties have **Tip forwards** and **Lean sideways**: they tilt it about its foot, in degrees, as in
[Place](scatter.md#place). A size or tilt given in the toolset comes back into the area (see
[Back from the toolset](area-files.md#back-from-the-toolset)).

An imported area's own objects show greyed. Click one to move it, turn it, take it out or change its properties, its **Size**
and **Raise** (over the height it has in the area) too, and a placeable's **Tip forwards** and **Lean sideways**. The export writes
only what you changed: a size, tilt or raise you take off again goes back to the one the area had, and one you never changed stays
as the toolset left it. Where you reshaped the ground since the import, they go up or down with it: each stands as high over the
ground as it stood over the ground it was imported on, moved or not. If you sized an object
here and then resize it in the toolset too, the toolset's size comes in, and **Keep mine** puts yours back.

A creature's list also finds **looks**: the game's and the haks' creature looks, a world's birds and beasts among them, even
those no blueprint uses. A look places a stock raven wearing that look and named after it; change its name, scripts and look
(**Appearance_Type**) in **Properties**, or make it [your own blueprint](#your-own-blueprints-conversations-and-scripts) to place
many alike.

To move, turn or delete several things at once, use [Select](scatter.md#select-several).

### Seats

Every bench, chair and other seat that shows has an arrow: the way someone sitting on it faces in the game. It turns with the
seat as you turn it, and the pointer over it says the direction, as the seat's properties do. **Show > Seats: the way a sitter
faces** hides the arrows.

- **Blue:** the sitter faces the arrow's way. The game turns them from the seat's centre towards the nearer of the use points in its
  model's walkmesh, so a seat can face another way than it looks.
- **Broken and orange:** every sitter faces east, whichever way the seat is turned, because its model has no use point the game
  reads. A seat raised so far that its use point is more than 60 degrees below it does the same.

A seat is a placeable whose **On used** script sits its user down (it calls `ActionSit`). One with no script, or with a script the
editor can't read, counts when the game's placeables list names it a chair, bench, stool, throne, couch or the like. A
placeable with **Static** on has no arrow, nor has scenery baked into the terrain: nobody can sit on either. Many of the game's own
chair blueprints are static and have no script: turn **Static** off, **Can be used** on, and give **On used** a script such as the
game's `x2_plc_used_sit`.

## What you can set

- tag, name, scripts and local variables, on every kind;
- what a creature carries and wears, a container's contents, a store's stock, the creatures an encounter spawns;
- the state a placeable starts in: a torch on or off, a chest open or closed;
- locks, keys and traps, hit points and sound timing;
- a trigger's or encounter's outline: drag, add and remove corners after drawing it;
- where a door or transition **Leads to**, including a waypoint of another area.

When a door or transition leads to a door or waypoint in another of your areas (the same tag, exactly), its panel has **Go to
linked area**, which saves this area and opens that one. A cave entrance's door has it too, in the Entrance panel. When several
of your areas have that tag, each gets a button. If the area was deleted and another made under its name since, it isn't opened.

## Your own blueprints, conversations and scripts

- **Blueprints:** make a creature, item, placeable, door or store as a copy of an existing one, with its own name and resref, and
  change it. Items get properties, with the value worked out as the game does it.
- **Conversations:** a tree of NPC lines and player replies, with conditions, actions and links. Open one from a creature's
  Conversation setting.
- **Scripts:** an editor that compiles with the game's own compiler as you type and underlines the error. On a team server only
  admins write scripts. **View script** opens the module's or the game's script read only, with a button to make your own copy.

They are published with the areas that use them.
