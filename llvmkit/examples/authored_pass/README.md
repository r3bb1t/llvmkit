# Author a function pass

Request alias analysis and dominators in a function handler, then use MemorySSA to remove a redundant load.

From this directory, run:

```sh
cargo +1.96.0 run --locked
```

The output reports memory accesses and alias results before printing the transformed function. Look for the repeated load to disappear while the load from the adjacent array element stays.

[Example source](src/main.rs)
