# nitori_clock_tokio

The `nitori_clock` monotonic clock of a tokio runtime, `TokioClock`. It is
experimental and uses the workspace nightly toolchain for its associated
timer future. A deadline too large for Tokio to round up stays pending.

It reads tokio's time as standard library instants and sleeps on tokio's
timer, so it follows the runtime it is used in, including a runtime whose
time is paused. Its timer granularity is one millisecond.
