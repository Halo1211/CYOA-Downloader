## Summary

Briefly describe what this pull request changes and why.

## Type of change

- [ ] Bug fix (non-breaking change that fixes an issue)
- [ ] New feature (non-breaking change that adds functionality)
- [ ] Documentation only
- [ ] Refactor / maintenance

## Compatibility

- [ ] No change to the default download path or output layout
- [ ] No CLI flag renames or removals
- [ ] No internal mode-key changes (`website_zip` / `website_folder`)
- [ ] Documentation updated where user-facing behavior changed

## Testing

Confirm the gate suite passes locally:

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo check --all-targets`
- [ ] `cargo clippy --all-targets -- -D warnings`
- [ ] `cargo test --workspace` (state the passing count)
- [ ] Relevant parity checks from [CONTRIBUTING.md](../CONTRIBUTING.md)

## Notes for the maintainer

Anything reviewers should pay special attention to, plus what was and was not live-tested.
