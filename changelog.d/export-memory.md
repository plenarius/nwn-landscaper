<!-- markdownlint-disable-file MD041 -->
- **An export takes a third less memory, and a team server gives it back.** The minimaps drawn from above read each tile's
  baked ground at 256 texels rather than 1024 (they draw a tile in 64 pixels; the hak is the same byte for byte), and the
  engine uses the mimalloc allocator. A 20 by 20 area's export on 12 threads peaked at 4.8 GB and 5.4 GB on the next exports;
  now 3.2 GB each time, and the idle server keeps 0.9 GB after three exports rather than 3.1 GB. A path check asked again with
  the same area within two minutes answers from the last one at once. Team servers outside the container image should set
  `MIMALLOC_PURGE_DELAY=0` ([configuration](../docs/CONFIGURATION.md#running-it-for-a-team)).
