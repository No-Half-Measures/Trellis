# Trellis — Roadmap

Sized for one developer. Estimates assume part-time work (~15 h/week) and
are rough. Each phase ends with a usable build and a tagged pre-release.

## Phase 0 — Foundations (1–2 weeks)

- [x] Tauri 2 + React + TS scaffold, Cargo workspace, `crates/git-core`
- [x] `git` discovery and version check, safe CLI runner
- [x] `open_repo` command end to end (gix) with fixture-repo tests
- [ ] tauri-specta generated bindings
- [ ] ESLint + Prettier, `cargo fmt`/clippy config
- [ ] GitHub Actions CI (windows-latest)
- [ ] CONTRIBUTING.md, issue templates

**Exit:** CI green; opening a repo shows its branch and HEAD commit.

## Phase 1 — Read-only viewer (4–6 weeks)

- Repo tabs, open/clone/init dialogs, recent repos
- Left panel: local/remote branches, tags, stashes (read-only)
- `crates/graph` lane layout + paging + canvas renderer
- Commit details panel, file tree, unified/split diff (CodeMirror 6)
- File history and blame
- Commit search and filters; hide/solo branches
- Benchmark harness on linux.git; hit first-paint and scroll targets

**Exit:** browsing linux.git is smooth.

## Phase 2 — Working tree & commit (3–4 weeks)

- Watcher + status (porcelain v2), WIP row in graph
- Stage/unstage file, hunk, line; discard; add to .gitignore
- Commit editor (summary/body guides, amend, sign-off); hooks output shown
- Stash: create (incl. untracked/partial), apply, pop, drop
- Op queue (single writer) and progress/error toasts

**Exit:** a full day of local-only work without the CLI.

## Phase 3 — Branches & remotes (3–4 weeks)

- Branch create/checkout/rename/delete, upstream, detached HEAD
- Tags (lightweight/annotated, push/delete)
- Remotes management; fetch (auto-fetch), pull (ff/merge/rebase), push
  (force-with-lease) with streamed progress and cancel
- Askpass helper + named-pipe prompt UI
- Merge, cherry-pick, revert, reset; operation-state banner
- Drag and drop on graph and sidebar

**Exit:** daily-driver for typical GitHub-flow work.

## Phase 4 — Rebase & conflicts (3–4 weeks)

- Interactive rebase editor (all actions, reorder, `--rebase-merges`)
- Sequence/editor helper binary
- Conflict list, 3-way merge editor, external merge tool option

**Exit:** resolve a multi-commit rebase with conflicts entirely in-app.

## Phase 5 — Undo, profiles, productivity (2–3 weeks)

- Operation log, undo/redo, pinned snapshot refs
- Profiles (identity, signing key) and per-repo default
- Command palette (cmdk), rebindable shortcuts
- Embedded terminal (`crates/pty` + xterm.js)

## Phase 6 — Submodules, worktrees, LFS (2–3 weeks)

- Submodule panel and actions, open in tab
- Worktree panel and actions
- LFS detection, track/untrack, locks, pointer-aware diff

## Phase 7 — GitHub & GitLab (3–4 weeks)

- `crates/hosting`, device-flow auth, Credential Manager storage
- PR/MR list, checkout, create; CI status on graph
- Self-managed GitLab / GHES via PAT

## Phase 8 — v1.0 release (2 weeks)

- Settings UI, themes, accessibility pass (keyboard nav, contrast, screen
  reader labels)
- NSIS installer, code signing, `tauri-plugin-updater` with signed releases
- User docs site, screenshots, changelog

**Total:** roughly 6–8 months part-time.

## After 1.0

macOS/Linux builds, bisect UI, reflog browser, sparse checkout, partial
clone, Gitflow-style helpers, plugin API.
