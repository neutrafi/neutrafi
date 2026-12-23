# Agent guide

Instructions for coding agents working in this repository. CONTRIBUTING.md is the source of truth for humans and agents alike; this file adds what an agent needs on top of it.

## Orientation

- ARCHITECTURE.md: crate map, signal path, and the desktop, plugin and phone designs.
- rust/ui/DESIGN.md: interface system, components and UI conventions.
- site/content/docs/guide/glossary.mdx: product terms. Use these names in code, UI text and commit messages.
- docs/protocol/: local remote protocol and plugin IPC specifications.
- REALTIME_AUDIO.md: read before editing any audio callback, IOProc, plugin `process()` or DSP code.

## Repository boundaries

- `rust/crates/nf-remote-proto` and `mobile/` are MIT OR Apache-2.0. Everything else is AGPL-3.0-only. Keep AGPL code out of the permissive parts.
- The working tree may hold the maintainer's uncommitted edits. Leave unrelated changes as they are and out of your commits.
- Never commit captured audio, personal settings, secrets or signing material.

## Checks

Run the checks for every area you changed. The work is done when all of them pass.

- Rust, in `rust/`: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- Desktop UI, in `rust/ui`: `npm run typecheck`, `npm run lint`, `npm run format:check`, `npm test`. Add `npm run test:e2e` when a user flow changes.
- Phone app, in `mobile/`: `npm run typecheck`, `npm run lint`, `npm run format:check`, `npm test`.
- Website, in `site/`: `npm run typecheck`, `npm run build`.
- Dependencies, in `rust/`: `cargo deny check`.
- License boundary, at repository root: `python3 -I rust/scripts/check-license-boundary.py`.
- File size, at repository root: `python3 -I rust/scripts/check-file-size.py`. No source file may exceed 700 lines, tests included; split a long file into modules by topic.
- Version, at repository root: `python3 -I rust/scripts/check-version.py`. Every part has the version in `rust/Cargo.toml`.

Run `npm run build` in `rust/ui` before workspace clippy or build: the desktop crate embeds `rust/ui/dist`. `rust/scripts/test-all.sh` runs the Rust and UI checks in one go.

Claim device compatibility, latency or audio quality only from a measurement on named hardware, as DEVICE_COMPATIBILITY.md describes. Otherwise say the change is not verified on hardware.

## Website and docs

- `site/` is the Next.js and Fumadocs website.
- Show every UI flow a guide page explains with a clip of the real UI: add `rust/ui/clips/<name>.clip.ts`, zoom in with `zoomTo` on each control the reader must find, run `npm run clips` in `rust/ui`, and embed `<Clip name="<name>" caption="…" />`. Re-record a clip in the same change that alters its flow.
- Show a concept that has no UI flow with a motion graphic, such as `<SignalFlow active="…" />`.
- Write each guide task as `<Steps>`, and wrap on-screen labels in `<Ui>`, copied verbatim from `rust/ui/src`.

## Commits

- Write the subject as `type(scope): subject`, Conventional Commits style. `.gitmessage` lists the types and scopes. At most 72 characters, imperative mood, lower case, no full stop.
- Make each commit one logical change. Put refactors, formatting and dependency bumps in their own commits.
- Use the body, wrapped at 72 columns, to explain why when the subject cannot.
- Keep history linear: rebase onto `main` instead of merging `main` into a branch.
- Commit under the human's git identity. The person who commits is responsible for all of the code, so commit messages, pull requests and release notes carry no `Co-Authored-By` trailers and no "Generated with" or other tool attribution lines.

## Pull requests

- Title the pull request in the same form as a commit subject.
- Fill every section of `.github/pull_request_template.md`. Tick only the checklist items you did.
- Record AI use in the template's "AI assistance" section, per AI_POLICY.md, and nowhere else in the body.
- Add a line under `Unreleased` in CHANGELOG.md for every user-facing change, in the same pull request.
