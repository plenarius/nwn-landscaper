- **Exports build in a folder of their own.** `landscaper export` built every export of an area in the same folder
  (`exports/<name>_nwn`), so two exports of one area at once built over each other. Each export now builds in its own
  folder (`exports/.work/<name>-<process>-<n>`) and removes it when done; `--work-dir DIR` builds in DIR and keeps it, for
  looking at what was built (report.json, `LS_DUMP` files).
