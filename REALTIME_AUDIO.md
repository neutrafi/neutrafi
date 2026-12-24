# Realtime audio contract

This applies to every audio callback in the repository: the macOS IOProc in `nf-audio-macos`, the PipeWire process callbacks in `nf-audio-linux`, the Windows effect's `APOProcess` in `nf-windows-effect`, the plugin `process()` in `nf-plugin`, and the live chain in `nf-live` that the three system-wide callbacks drive.

The callback may read and write sample buffers, run precomputed filters, ramp gains, read atomics and update atomic counters. It must not allocate or free, create vectors or strings, log, print, access preferences or files, use the network, take locks, block on channels, sleep, or call UI code.

Two known exceptions in `nf-audio-macos`. Each guarded callback sets a thread-local flag so the desktop panic hook knows it runs on an audio thread; on macOS, dyld allocates a thread's thread-local storage on first access, so the first callback on each new Core Audio thread allocates once. A panic inside a callback allocates too: the panic payload, the captured backtrace and the spawn of the `crash-report` thread that symbolizes, logs and writes the crash file. The engine then faults to pass-through.

`process()` in `nf-plugin` waits for its profile worker in one case: the host has announced an offline render and the target changed. No device waits for that block. While the plugin plays in real time it never waits.

`nf-audio-linux` follows the same rules. Its two PipeWire process callbacks run on PipeWire's data thread and use no allocation, lock or log in the render path. The macOS thread-local exception above is not known to apply there, and the crate does not measure it. A panic in the processor is caught and sets the faulted state, which passes input through at the software volume. Its tests check the render path for allocation; they do not show that PipeWire meets a deadline on real hardware.

`APOProcess` in `nf-windows-effect` (`src/com/apo.rs`) follows the same rules. A block with silent input in a dry chain is copied or flagged silent without running the chain. The process switch crossfade is `nf-live`'s; the effect adds none. A panic inside the callback is caught and the block is output silent. The panic itself allocates, as the macOS caveat above describes, so the code avoids panics. Settings are read, the chain is built and the lock file is probed in `LockForProcess` and the worker thread, never in the callback.

Control state reaches the callback as immutable, fixed-size payloads. The control thread builds a complete filter bank and publishes it through a lock-free single-producer, single-consumer triple buffer (`nf-correction`). The callback performs only a fixed-size copy and adopts new coefficients without resetting filter state, crossfading where a change would click. It never retries or waits for an unstable snapshot; it keeps the previous one. Filter design, response graphs and file I/O run on the control or worker thread.

Coefficients are rebuilt per sample rate, outside the callback. A format or device change rebuilds the session at silence. Automatic headroom is derived from the summed cascade response, so a designed boost cannot push full-scale input above 0 dBFS, and the limiter at the end of the desktop chain bounds what is left. No stage ahead of the limiter clips.

All new DSP needs offline impulse, frequency-response, invalid-number and transition tests. Convert timing counters outside the callback. Passing unit tests does not prove that a given hardware driver meets its deadline.
