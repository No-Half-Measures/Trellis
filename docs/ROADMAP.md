# Trellis — Roadmap

Sized for one developer. Estimates assume part-time work (~15 h/week) and
are rough. Each phase ends with a usable build and a tagged pre-release.

## Phase 0 — Foundations (1–2 weeks)

- [x] Tauri 2 + React + TS scaffold, Cargo workspace, `crates/git-core`
- [x] `git` discovery and version check, safe CLI runner
- [x] `open_repo` command end to end (gix) with fixture-repo tests
- [x] tauri-specta generated bindings
- [x] ESLint + Prettier, `cargo fmt`/clippy config
- [x] GitHub Actions CI (windows-latest)
- [x] CONTRIBUTING.md, issue templates

**Exit:** CI green; opening a repo shows its branch and HEAD commit.

## Phase 1 — Read-only viewer (4–6 weeks)

- [x] Repo tabs, open/clone/init, recent repos, `trellis <path>` on launch
- [x] Left panel: local/remote branches (folder tree), tags, stashes, filter
- [x] `crates/graph` lane layout + paging + canvas renderer
- [x] Commit details panel, changed files, split/unified diff (CodeMirror 6),
      image diff
- [x] File history (follows renames) and blame
- [x] Commit search (`message:` `author:` `file:` `change:` `commit:`
      `before:` `after:` `@me`) and remote/tag/stash filters; hide/solo refs
- [x] Benchmark harness (`graph_bench` example); git.git measured
- [ ] Measure linux.git against the first-paint and scroll targets
- [ ] Deferred from the design table: change-size bar, configurable
      columns, compact mode, dim merges, file tree view of changes

**Exit:** browsing linux.git is smooth.

## Phase 2 — Working tree & commit (3–4 weeks)

- [x] Working-tree diffs as hunks from Rust, needed for partial staging
- [x] Watcher + status (porcelain v2), WIP row in graph
- [x] Stage/unstage file, hunk, line; discard; add to .gitignore
- [x] Commit editor (summary/body guides, amend, sign-off); hooks output
      shown
- [x] Stash: create (all, or one file), apply, pop, drop
- [x] Single writer (per-session lock) and error toasts
- [ ] Intraline (word) highlighting and syntax colors in the staging view
- [ ] Commit diffs still computed by CodeMirror; move to Rust hunks too

**Exit:** a full day of local-only work without the CLI.

## Phase 3 — Branches & remotes (3–4 weeks)

- [x] Branch create/checkout/rename/delete, upstream, detached HEAD
- [x] Tags (lightweight/annotated, push/delete)
- [x] Remotes management; fetch (auto-fetch), pull (ff/merge/rebase), push
      (force-with-lease) with streamed progress and cancel
- [x] Askpass helper + named-pipe prompt UI
- [x] Merge, cherry-pick, revert, reset; operation-state banner
- [x] Drag and drop on graph and sidebar
- [ ] Configurable auto-fetch interval (fixed at 10 minutes for now)

**Exit:** daily-driver for typical GitHub-flow work.

## Phase 4 — Rebase & conflicts (3–4 weeks)

- [x] Interactive rebase editor (all actions, reorder, `--rebase-merges`)
- [x] Sequence/editor helper (`trellis.exe --trellis-edit`)
- [x] Conflict list, 3-way merge editor, external merge tool option

**Exit:** resolve a multi-commit rebase with conflicts entirely in-app.

## Phase 5 — Undo, profiles, productivity (2–3 weeks)

- [x] Operation log, undo/redo, pinned snapshot refs
- [x] Profiles (identity, signing key) and per-repo default
- [x] Command palette, rebindable shortcuts
- [x] Embedded terminal (`crates/pty` + xterm.js)

## Phase 6 — Submodules, worktrees, LFS (2–3 weeks)

- [x] Submodule panel and actions, open in tab
- [x] Worktree panel and actions
- [x] LFS detection, track/untrack, locks, pointer-aware diff

## Phase 7 — GitHub & GitLab (3–4 weeks)

- [x] `crates/hosting`, device-flow auth, Credential Manager storage
- [x] PR/MR list, checkout, create
- [x] CI status on graph
- [x] Self-managed GitLab / GHES via PAT

## Phase 8 — v1.0 release (2 weeks)

- [x] Settings UI, themes
- [x] Accessibility pass (keyboard nav, contrast, screen reader labels)
- [x] NSIS installer, `tauri-plugin-updater` with signed releases
- [x] User docs site, screenshots, changelog
- Code signing: needs a certificate, see [RELEASING.md](RELEASING.md#code-signing)
- [x] Publish a release candidate and verify the installer
- Publish 1.0.0 after testing the upgrade from the candidate

**Total:** roughly 6–8 months part-time.

## After 1.0

macOS/Linux builds, bisect UI, reflog browser, sparse checkout, partial
clone, Gitflow-style helpers, plugin API.
