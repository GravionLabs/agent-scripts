# AGENTS.md

Generated text (docs, issues, commits, code) is written in US English.

## Checks

Before a commit, run the tests of what you changed and format and lint of the changed files. The checks of the pull request run all of it:

```sh
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

## Rules

- [`docs/spec.md`](docs/spec.md) is the reference for behavior changes: a change of behavior updates the spec in the same PR.
- **Tests stay read-only.** A test never writes outside its own temporary directory, never changes the user's config, and never touches the repository it runs in. A process that a test starts is isolated with `isolate` of `tests/it/common.rs`.
- **No real agent in tests.** A test never starts `claude`, `copilot` or any other harness, and never needs a login or the network. A test of the runner uses a fake harness (a small program or script the test builds) in place of the real CLI.
- No `#[allow]` without a comment saying why.
- Raise the toolchain of `rust-toolchain.toml` together with `rust-version` in `Cargo.toml`.
- Actions are pinned to a commit SHA with the version as a comment (`@<sha> # v4.4.0`), never a branch or a tag. The exception: workflows and actions of GravionLabs/ci follow the major tag `@v1`, never `@main`.
- Commits and pull request titles follow Conventional Commits.

## Read before

- Before releasing, finishing a failed release or changing `.github/workflows/release.yml`, read `docs/agents-md-refs/release.md`.
