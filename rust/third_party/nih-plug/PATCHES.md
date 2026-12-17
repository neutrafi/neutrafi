# Vendored nih-plug and local patches

Neutrafi Monitor Correction vendors the parts of
[nih-plug](https://github.com/robbert-vdh/nih-plug) it builds, so two CLAP
state-loading fixes can ship with the plugin. Upstream is ISC-licensed; the
upstream [`LICENSE`](LICENSE) is included unchanged.

## Provenance

| Item | Value |
|---|---|
| Upstream repository | `https://github.com/robbert-vdh/nih-plug.git` |
| Pinned revision | `de421011f41a6d10fc8c7a6084e4f4dee0143683` |
| Crates vendored | `nih_plug` (this directory) and path dependency `nih_plug_derive/` |
| Not vendored | `nih_plug_egui`, `nih_plug_iced`, `nih_plug_vizia`, `nih_plug_xtask`, `cargo_nih_plug`, `xtask`, `plugins/`, examples, CI and lockfile |
| Vendored size | ~1.1 MiB (73 files) |
| Local changes | `src/wrapper/clap/wrapper.rs` (two fixes below), `src/wrapper/util.rs` (logger below) and `Cargo.toml` (drop the upstream `[workspace]` and `[profile.*]` sections so this crate can be a workspace member) |

`rust/xtask` still consumes `nih_plug_xtask` from the pinned git revision; that
crate contains no state-loading code. The local replacement is wired in
`rust/Cargo.toml`:

```toml
[patch."https://github.com/robbert-vdh/nih-plug.git"]
nih_plug = { path = "third_party/nih-plug" }
```

## Fix 1 — validate the CLAP state length before allocating

`Wrapper::ext_state_load` reads an 8-byte little-endian length prefix and then
called `Vec::with_capacity(length as usize)`. A random or corrupt stream can
contain any 64-bit value; on the CLAP validator's `state-invalid-random` test
this requested roughly 1 EiB and aborted the process (`SIGABRT`).

The fix rejects lengths above `MAX_STATE_BYTES` (64 MiB) before allocating, and
then reads the payload in 64 KiB chunks. CLAP streams cannot report how much
data they contain, so chunked reading also keeps a corrupt but in-range prefix
from allocating the full buffer before any bytes have actually arrived.

## Fix 2 — request a host parameter rescan after a successful state load

`Wrapper::set_state_inner` posts `Task::ParameterValuesChanged`, but the CLAP
host caches parameter values and must be told to rescan them after
`clap_plugin_state.load` replaces those values. The GUI path
(`set_state_object_from_gui`) already posts `Task::RescanParamValues`; the CLAP
state extension did not. The validator's `state-reproducibility-*` tests failed
with cached values that changed "without a rescan request".

The fix posts `Task::RescanParamValues` after a successful `set_state_inner`.

## Fix 3 — log with env_logger instead of NIH-log

Upstream logs through `nih_log` 0.3.1, which depends on `atty`. `atty` is
unmaintained and has an unaligned-read advisory with no patched release
(RUSTSEC-2021-0145). `setup_logger()` now builds an `env_logger` logger with
the same level and module filters. Output goes to STDERR, or is appended to the
file `NIH_LOG` names. The `windbg` target of NIH-log is gone, and module paths
are always shown.

## Exact diff

```diff
--- a/src/wrapper/clap/wrapper.rs
+++ b/src/wrapper/clap/wrapper.rs
@@ -99,6 +99,16 @@
 /// How many output parameter changes we can store in our output parameter change queue. Storing
 /// more than this many parameters at a time will cause changes to get lost.
 const OUTPUT_EVENT_QUEUE_CAPACITY: usize = 2048;
+
+/// Maximum size of a serialized plugin state loaded through CLAP. The state is a JSON document
+/// containing the parameter values and any persistent fields, so 64 MiB is far beyond anything
+/// legitimate while keeping a corrupt length prefix from requesting an unbounded allocation.
+const MAX_STATE_BYTES: u64 = 64 * 1024 * 1024;
+
+/// Size of the chunks used when reading a serialized state from a CLAP stream. CLAP streams cannot
+/// report how much data they contain, so reading in bounded chunks means a corrupt length prefix
+/// cannot make us allocate the full amount before any data has actually arrived.
+const STATE_READ_CHUNK_BYTES: usize = 64 * 1024;
 
 pub struct Wrapper<P: ClapPlugin> {
     /// A reference to this object, upgraded to an `Arc<Self>` for the GUI context.
@@ -3153,20 +3163,46 @@
         }
         let length = u64::from_le_bytes(length_bytes);
 
-        let mut read_buffer: Vec<u8> = Vec::with_capacity(length as usize);
-        if !read_stream(&*stream, read_buffer.spare_capacity_mut()) {
+        // Never trust the length prefix. A random or corrupt stream can contain any 64-bit value,
+        // and `Vec::with_capacity()` would abort the process when that value does not fit in the
+        // address space (the CLAP validator's `state-invalid-random` test does exactly this).
+        if length > MAX_STATE_BYTES {
             nih_debug_assert_failure!(
-                "Error or end of stream while reading the state buffer from the stream."
+                "State buffer length {} exceeds the {} byte limit.",
+                length,
+                MAX_STATE_BYTES
             );
             return false;
         }
-        read_buffer.set_len(length as usize);
+        let length = length as usize;
+
+        // Read in bounded chunks. CLAP streams cannot report their size, so this also keeps a
+        // corrupt-but-in-range length from allocating the whole buffer before any bytes arrive.
+        let mut read_buffer: Vec<u8> = Vec::with_capacity(length.min(STATE_READ_CHUNK_BYTES));
+        while read_buffer.len() < length {
+            let chunk_length = (length - read_buffer.len()).min(STATE_READ_CHUNK_BYTES);
+            let chunk_start = read_buffer.len();
+            read_buffer.resize(chunk_start + chunk_length, 0);
+            if !read_stream(&*stream, &mut read_buffer[chunk_start..]) {
+                nih_debug_assert_failure!(
+                    "Error or end of stream while reading the state buffer from the stream."
+                );
+                return false;
+            }
+        }
 
         match state::deserialize_json(&read_buffer) {
             Some(mut state) => {
                 let success = wrapper.set_state_inner(&mut state);
                 if success {
                     nih_trace!("Loaded state ({} bytes)", read_buffer.len());
+
+                    // `set_state_inner()` only posts `ParameterValuesChanged`. Hosts cache the
+                    // parameter values, and after a state load they have to be told to rescan
+                    // those values. The GUI state-loading path already posts this task, so the
+                    // CLAP state extension needs to do it explicitly.
+                    let task_posted = wrapper.schedule_gui(Task::RescanParamValues);
+                    nih_debug_assert!(task_posted, "The task queue is full, dropping task...");
                 }
 
                 success
```

## Updating

1. Fetch the new upstream revision and copy `src/`, `nih_plug_derive/`,
   `Cargo.toml` and `LICENSE` into this directory.
2. Remove `[workspace]` and the `[profile.*]` sections from `Cargo.toml`.
3. Re-apply the edits above (or rebase the upstream PR).
4. Run `cargo test -p nf-plugin`, both validator suites, and update this file.
