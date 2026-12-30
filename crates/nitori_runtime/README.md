# nitori_runtime

Use `Spawn` for asynchronous tasks and `SpawnBlocking` for blocking work. The `Runtime` trait pairs task spawning with a monotonic clock. Disable default features for a `core`-only build, or keep `std` to track groups of tasks with `TaskTracker`.
