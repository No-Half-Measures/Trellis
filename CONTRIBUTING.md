# Contributing to Trellis

Thanks for helping. Trellis is a Git client only. AI features, cloud
services and issue trackers are out of scope (see
[docs/DESIGN.md](docs/DESIGN.md#non-goals)).

## Setup

Requirements: Rust (stable), Node.js 20+, Git for Windows 2.40+, and the
WebView2 runtime.

```sh
npm install
npm run tauri dev
```

## Before opening a pull request

Run the same checks as CI:

```sh
npm run format:check && npm run lint && npm run build
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`src/bindings.ts` is generated from the Rust commands. After changing a
command or a type it uses, regenerate it with
`cargo test -p trellis export_bindings` and commit the result. Do not edit
it by hand.

## Guidelines

- Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) first. Git logic goes
  in `crates/git-core` with tests against real fixture repos; Tauri
  commands stay thin.
- Reads use `gix`. Anything that changes a repository runs the `git` CLI.
  Pass user input after `--end-of-options` or `--`, never through a shell.
- Keep changes focused. Add tests for changed behavior and don't weaken
  existing ones.
- Never commit credentials, tokens or `.env` files.
- Commit messages follow
  [Conventional Commits](https://www.conventionalcommits.org/):
  `<type>(<scope>): <subject>`, with the subject at most 50 characters,
  imperative, and without a trailing period.

## License

By contributing you agree that your contributions are licensed under
GPL-3.0-or-later.
