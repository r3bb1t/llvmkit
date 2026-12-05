# Lift instructions in a resumable session

Lift a small guest instruction stream into LLVM IR one step at a time. The owned session stores branded IDs between steps.

From this directory, run:

```sh
cargo +1.96.0 run --locked
```

The session moves to a worker thread partway through lifting. The final IR contains the guest loop and the PHIs for its loop-carried registers.

[Example source](src/main.rs)
