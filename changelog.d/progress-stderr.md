- Every command's progress and log lines go to standard error, and its standard output is only its output (a listing, a
  report, `serve`'s port line), so a script can read it as it comes. The desktop app's own log lines go the same way.
- The [debugging switches](../docs/DEBUGGING.md) say that `LS_SIM_CLICKS` is the path of a file holding the clicks, not the
  clicks themselves.
