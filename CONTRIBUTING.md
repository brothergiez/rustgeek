# Contributing to RustGeek

Thank you for your interest in RustGeek! This guide explains how to propose changes.

## Getting started

1. Install Rust through [rustup](https://rustup.rs). The repository pins the stable
   toolchain in `rust-toolchain.toml`; the minimum supported version is 1.100.0.
2. Fork and clone the repository.
3. Make sure everything builds and passes:

   ```bash
   cargo test --workspace
   ```

## Workflow

1. Open an issue first for non-trivial changes so the design can be discussed.
2. Create a topic branch from `main`.
3. Keep pull requests small and focused on a single concern.
4. Add or update tests, documentation and examples alongside the code.
5. Make sure the checks below pass locally before pushing.

## Required checks

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

CI runs the same checks on Linux, macOS and Windows, plus an MSRV build and a
`cargo audit` security scan.

## Definition of done

A change is complete when:

- the implementation is finished and has unit tests,
- integration tests exist where applicable,
- every public item is documented (`missing_docs` is enforced),
- error cases are defined and mapped to consistent HTTP responses,
- there are no compiler or clippy warnings,
- examples and documentation are updated.

## Architecture rules

- Crates form a directed acyclic graph; circular dependencies are not allowed.
- `rustgeek-core` and `rustgeek-error` must never depend on optional modules
  (database, authentication, cache...).
- New capabilities belong in the crate that owns the concern, and are re-exported
  through the `rustgeek` facade.
- `unsafe` code is forbidden across the workspace.
- Server errors must never expose internal details to clients.

## Commit messages

RustGeek follows [Conventional Commits](https://www.conventionalcommits.org):

```text
<type>(<scope>): <summary>

<body explaining what and why>
```

Common types are `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`, `ci`,
`style` and `chore`. Use the crate name without the `rustgeek-` prefix as the scope,
for example `feat(router): support optional segments`.

## Reporting security issues

Please do not open public issues for security vulnerabilities. Contact the maintainer
privately at giezbungadeza@gmail.com instead.

## License

By contributing, you agree that your contributions are licensed under the
[MIT License](LICENSE).
