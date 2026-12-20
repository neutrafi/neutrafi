# Testing

This page defines the test levels in the repository, what each level may and
must not touch, and where each one runs. [CONTRIBUTING.md](../CONTRIBUTING.md)
links here. The workflow files under `.github/workflows/` are the source of
truth for CI.

## Levels

### Unit

- **Scope:** one function, type or module, in-process. Rust `#[cfg(test)]`
  modules; Vitest files in `rust/ui/src`; Jest files in `mobile/src`.
- **May touch:** memory, the test's own temporary values, pure functions.
- **Must not touch:** real audio devices, the network, the user's config or
  profile directories.
- **Runs:** `cargo test --workspace` (`rust.yml`, `test` on Linux and Windows);
  `npm test` in `rust/ui` (`rust.yml`, `frontend`); `npm test` in `mobile`
  (`mobile.yml`, `check`).
- **Pass/fail:** non-zero exit fails the job.

### Component

- **Scope:** a React component rendered in jsdom with Testing Library, using the
  mock backend. Runs with the unit suite (`rust/ui/src/**/*.test.tsx`).
- **May touch:** jsdom, the mock backend in `rust/ui/src/lib/mock/`.
- **Must not touch:** a real browser, a running dev server, real devices.
- **Runs:** `npm test` in `rust/ui` (`rust.yml`, `frontend`).
- **Pass/fail:** as for unit.

### Integration

- **Scope:** several crates or processes working together through their public
  interfaces, for example `rust/crates/nf-remote-server/tests/integration.rs`
  (a real WebSocket server on loopback), `nf-room/tests/chain.rs` and
  `nf-correction/tests/room_verification.rs`.
- **May touch:** loopback sockets, temporary directories, in-memory fixtures.
- **Must not touch:** public networks, audio devices, the user's profile
  directories.
- **Runs:** `cargo test --workspace` (`rust.yml`, `test`).
- **Pass/fail:** as for unit. Timing-sensitive tests must allow for a loaded
  machine; a test that fails only under load is a bug in the test.

### Contract

- **Scope:** the wire protocol. Every example in `docs/protocol/examples/` must
  validate against `docs/protocol/schema.json`. Checked by
  `rust/crates/nf-remote-proto/tests/fixtures.rs` and
  `mobile/src/protocol/__tests__/fixtures.test.ts`.
- **May touch:** files under `docs/protocol/`.
- **Must not touch:** a running server or phone.
- **Runs:** `cargo test --workspace` (`rust.yml`, `test`); `npm test` in
  `mobile` (`mobile.yml`, `check`).
- **Pass/fail:** an example that does not validate fails the job.

### Property

- **Scope:** randomized inputs checked against invariants, using `proptest`:
  `nf-remote-proto/tests/proptest_parsers.rs`, `nf-remote-server/tests/proptest_pin.rs`,
  and the `proptest!` blocks in `nf-plugin`.
- **May touch:** generated values only.
- **Must not touch:** anything outside the test's process.
- **Runs:** `cargo test --workspace` (`rust.yml`, `test`).
- **Pass/fail:** a shrunk counterexample fails the test. Record a failing seed
  as a regression test; do not just raise the case count.

### Realtime safety

- **Scope:** audio and plug-in code that must not allocate or free on the
  audio thread. Each crate with such code has a test-only counting allocator
  (`test_alloc.rs` in `nf-eq`, `nf-correction`, `nf-live`, `nf-plugin`,
  `nf-audio-macos` and `apps/desktop`) and an `assert_no_alloc` helper.
- **Lock-free triple buffer (`nf-correction`):** Miri runs the triple-buffer
  tests for undefined behaviour, and a `loom` model check explores its
  interleavings. Both run in the `miri` job of `rust.yml`.
- **May touch:** the counting allocator and in-memory audio buffers.
- **Must not touch:** real audio devices or drivers.
- **Runs:** `cargo test --workspace` (`rust.yml`, `test`); the `miri` job of
  `rust.yml` (Miri and loom).
- **Pass/fail:** any allocation inside `assert_no_alloc`, any Miri error, or any
  loom failure fails the job. Read [REALTIME_AUDIO.md](../REALTIME_AUDIO.md)
  before you change a callback.

### E2E, mocked

- **Scope:** the desktop UI in Chromium through Playwright, served by Vite on
  `127.0.0.1:4173`, with the mock backend. Tests live in `rust/ui/e2e/`.
- **May touch:** the browser, the Vite dev server, the mock backend.
- **Must not touch:** real audio devices, the user's profile directories.
- **Runs:** `npm run test:e2e -- --grep-invert @quarantine` (`rust.yml`,
  `frontend`). Tests tagged `@quarantine` run in the nightly workflow
  (`nightly.yml`, `e2e-quarantine`) instead; see
  [rust/ui/e2e/QUARANTINE.md](../rust/ui/e2e/QUARANTINE.md).
- **Pass/fail:** a test that fails after its retries fails the job. A test that
  passes only on retry is counted in the job summary and must be fixed or
  quarantined.

### E2E, real app (planned)

Not on `main` yet. It will launch the built desktop app and drive it end to
end. Until it lands, the mocked level is the only browser-level check.

### Plug-in validation

- **Scope:** host-compliance checks on the CLAP bundle built by the xtask
  bundler, using a pinned `clap-validator` release with its SHA-256 checked.
  Other formats (VST3 via pluginval, AU via auval) are checked by hand on
  macOS, as [nf-plugin/README.md](../rust/crates/nf-plugin/README.md) describes.
- **May touch:** the built `.clap` bundle in `rust/target/bundled/`.
- **Must not touch:** the user's plug-in folders or a DAW.
- **Runs:** `clap-validator.yml`, on changes to `nf-plugin`, `plugin-wrapper`,
  `xtask`, `bundler.toml` or `Cargo.lock`. The VST3 and AU checks are manual.
- **Pass/fail:** a validator failure fails the job.

### Hardware (manual, never in CI)

- **Scope:** tests marked `#[ignore]` that need real hardware. They are gated by
  `NF_HW_TEST=1` and run by hand on the named machine. Examples are
  `nf-audio-macos/src/measurement/hardware_tests.rs`, which needs a microphone, a
  loopback device or two different devices, and the headless editor
  screenshot in `nf-plugin/src/editor.rs`, which writes a PNG for review.
- **May touch:** the audio devices and microphone of the machine it runs on,
  with the operating system's permission prompts accepted by a person.
- **Must not touch:** anything in CI. No CI job may set `NF_HW_TEST`.
- **Runs:** by hand, with `cargo test -p <crate> <name> -- --ignored`
  (see the `nf-audio-macos` README). Record the result as
  [DEVICE_COMPATIBILITY.md](../DEVICE_COMPATIBILITY.md) describes.
- **Pass/fail:** a person reads the result. Do not claim device compatibility
  or audio quality from a CI run.

### Coverage

- **Scope:** line coverage per area: Rust workspace (`cargo llvm-cov`), desktop
  UI (Vitest with the v8 provider), phone app (Jest). Coverage is a
  measurement, not a test.
- **May touch:** the same inputs as the unit suites.
- **Must not touch:** anything the unit suites do not.
- **Runs:** `coverage.yml`. Reports are uploaded as artifacts.
- **Pass/fail:** an area below its floor in
  [coverage-floors.json](../coverage-floors.json) fails the job. The floors
  rise only. The goal is 80% per area.

## Other checks

These are not test levels, but a change must pass them too. `quality.yml`
runs knip, the license boundary, cargo-machete, and the docs link and spelling
checks. `workflow-lint.yml` runs actionlint and zizmor on the workflows.
`rust.yml` runs `cargo deny`, Clippy and rustfmt. `mobile.yml` builds the
Android and iOS apps.

## Nightly

`nightly.yml` runs once a day and by hand. It runs the full Rust workspace and
the desktop UI unit tests on macOS, and the quarantined browser tests on Linux.
