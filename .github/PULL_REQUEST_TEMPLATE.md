## What does this PR do?

<!-- Quick 1–2 sentence summary of the bug fixed or feature added -->

## Related Issue

<!-- Link any issue (e.g. Fixes #123), or write N/A -->

## Checklist

- [ ] Focused on **one** bug or feature (no unrelated refactors or shortcut remaps)
- [ ] Preserves screen-share invisibility (`WDA_EXCLUDEFROMCAPTURE`), non-focus mode, and local-first zero-telemetry behavior
- [ ] Ran `npm run check`, `npm test`, and `npm run build` cleanly
- [ ] Ran `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --locked` cleanly
- [ ] Added or updated tests covering the change
