## Summary

<!-- What does this change, and why? Link the issue it resolves, e.g. "Closes #123". -->

## Testing

<!--
How did you test it? Name the platforms. For audio changes, name the hardware,
sample rate, buffer frames and output. Add screenshots or recordings for UI changes.
How can a reviewer check it?
-->

## Checklist

- [ ] The title follows Conventional Commits, e.g. `fix(ui): ...`
- [ ] `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass in `rust/`
- [ ] UI (`rust/ui`) and phone app (`mobile/`) checks pass, if I changed them
- [ ] I read REALTIME_AUDIO.md, if this touches an audio callback or DSP
- [ ] Tests cover the new or changed behavior
- [ ] CHANGELOG.md has a line under `Unreleased`, if this is user-facing
- [ ] No captured audio, personal settings, secrets or signing material

## AI assistance

<!-- "None", or the tool and how much of the change it produced. See AI_POLICY.md. -->
