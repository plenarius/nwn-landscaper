# Dry Stone wall maintainer review: native engine

Source review drop, not a runnable integration or release candidate. The
snapshots show the native masonry builder and shape definitions. The selected
diffs show export and walkmesh wiring, mesh-budget splitting, attached gates,
masonry collision and gate approach seams. They are against their original
working bases and are not expected to apply unchanged to this branch.

The editor companion is on the same-named branch of ajh-finux/nwn-landscaper-web.
Port both sides onto agreed upstream heads and verify gate paths, masonry
collision, resource limits, long-wall bake and native round trips before an
integration PR. No Dev or production deployment is part of this source handoff.
