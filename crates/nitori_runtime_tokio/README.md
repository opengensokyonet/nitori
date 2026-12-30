# nitori_runtime_tokio

Use `TokioRuntime::from_handle` to run asynchronous tasks and blocking work on an existing Tokio runtime. Keep the runtime running while tasks are outstanding and enable its time driver to use timers.
