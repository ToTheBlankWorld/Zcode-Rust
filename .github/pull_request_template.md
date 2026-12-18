## Summary

<!-- What changes and why. Link related issues. -->

## Verification

<!-- Commands run and their results. For UI changes, attach screenshots
from the installed build and note the version tested. -->

## Checklist

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings` passes
- [ ] `cargo test --workspace --all-features` passes (81 tests)
- [ ] Frontend type-checks and builds (`tsc --noEmit`, `npm --prefix frontend run build`)
- [ ] No secrets, tokens, or credential-bearing screenshots included
- [ ] Docs updated where behavior or limitations changed
