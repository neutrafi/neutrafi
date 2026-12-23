# Contributing

Thanks for helping with Neutrafi. This guide covers where to ask, how to send a change, and the rules every change follows. By taking part you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).

## Where to go

- **Questions and ideas:** [Discussions](https://github.com/neutrafi/neutrafi/discussions). See [SUPPORT.md](SUPPORT.md).
- **Bugs, audio or device problems, feature requests:** open an issue with one of the forms.
- **Security vulnerabilities:** never in public. Follow [SECURITY.md](SECURITY.md).

Look for issues labelled `good first issue` or `help wanted` if you want a place to start. For anything larger than a small fix, open or comment on an issue first so the approach is agreed before you write code.

## Build and test

Build and test as described in BUILDING.md. Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and the checks for the UI (`rust/ui`) and the phone app (`mobile/`) before submitting changes. Read REALTIME_AUDIO.md before editing any audio callback or DSP.

`rust/scripts/test-all.sh` runs the Rust and UI checks in one go. For the phone app run `npm run typecheck`, `npm run lint`, `npm run format:check` and `npm test` in `mobile/`. Dependency licenses and advisories are checked with `cargo deny check` in `rust/`.

The test levels, what each may touch, and which CI job runs it are in [docs/TESTING.md](docs/TESTING.md).

## Pull requests

- Keep one topic per pull request. Unrelated clean-ups go in their own pull request.
- Title it in [Conventional Commits](https://www.conventionalcommits.org/) form, for example `fix(calibrate): keep the saved mic selected` or `feat(ui): add a saved-microphone library`. Common types are `feat`, `fix`, `docs`, `refactor`, `test`, `ci` and `chore`. Commit messages follow the same form; run `git config commit.template .gitmessage` once per clone to get the template.
- Fill in the pull request template: what changed, why, and how you tested it. Link the issue with `Closes #123`.
- Add a line under `Unreleased` in [CHANGELOG.md](CHANGELOG.md) for any user-facing change.
- Open a draft pull request while the work is in progress.

Describe the observed behavior, proposed change, and relevant tests. Hardware reports must specify the OS, architecture, driver version, sample rate, buffer frames, output, and failure and recovery behavior. Do not claim compatibility from enumeration alone.

## Rules

Keep every source file at 700 lines or fewer, tests included: split a long file into modules by topic. `python3 -I rust/scripts/check-file-size.py` checks this in CI.

Never copy proprietary code, images, logos or marketing assets. Use primary API documentation for platform behavior. Never commit captured audio, personal settings, secrets or signing material. Existing user edits belong to their author; preserve unrelated changes.

AI-assisted contributions are welcome under the [AI policy](AI_POLICY.md): you are responsible for every line you submit, and must understand it.

## Licensing

Neutrafi has no contributor license agreement and needs no sign-off. Your contribution is licensed under the same license as the files it changes:

- AGPL-3.0-only for most of the repository ([LICENSE](LICENSE)).
- MIT OR Apache-2.0 for `rust/crates/nf-remote-proto`, `mobile/`, and the schema, examples and reference code in `docs/protocol`.
- CC-BY-4.0 for the text of the protocol specification.

You keep the copyright in your work. Only submit code you wrote or have the right to submit under these licenses.
