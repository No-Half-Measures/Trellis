# Trellis — Architecture

## Overview

```
┌──────────────────────── WebView2 (React + TS) ───────────────────────┐
│ UI components ─ stores (Zustand) ─ query cache (TanStack Query)       │
│ Canvas graph · CodeMirror 6 diff/merge · xterm.js terminal · cmdk     │
└───────────────▲──────────────────────────────┬────────────────────────┘
                │ events / channels            │ typed commands (tauri-specta)
┌───────────────┴──────────────────────────────▼────────────────────────┐
│ src-tauri (app shell): command handlers, window/tabs, settings,       │
│ secrets (Windows Credential Manager), updater                         │
├────────────────────────────────────────────────────────────────────────┤
│ crates/git-core            │ crates/graph   │ crates/hosting │ crates/pty│
│  RepoSession per open repo │  lane layout   │  GitHub/GitLab │  terminal │
│  ├─ reader  (gix)          │                │  REST/GraphQL  │           │
│  ├─ runner  (git CLI)      │                │                │           │
│  ├─ watcher (notify)       │                │                │           │
│  ├─ op queue + op log      │                │                │           │
│  └─ parsers (porcelain v2) │                │                │           │
└─────────────┬──────────────┴────────────────┴────────────────┴───────────┘
              │ reads: object db, refs, index      writes: `git …` subprocess
              ▼
        .git directory  ◄──────────── system git (Git for Windows ≥ 2.40)
```

Only `crates/git-core` and `src-tauri` exist in the initial scaffold. The
other crates are added in the phase that needs them.

## Process and crate layout

| Path | Role |
| --- | --- |
| `src/` | React frontend. Uses no Node APIs; it talks to Rust only through generated bindings. |
| `src-tauri/` | Tauri app. Command handlers are thin: validate input, call a crate, map errors. |
| `crates/git-core` | All Git logic. Has no Tauri dependency, so it can be tested with `cargo test` against fixture repos. |
| `crates/graph` | Pure lane-layout algorithm over a commit/parent list. Property-tested. |
| `crates/hosting` | GitHub and GitLab clients plus the OAuth device flow. |
| `crates/pty` | ConPTY terminal sessions (`portable-pty`). |

## Git engine: hybrid

**Reads go through gitoxide (`gix`)**, in process:
- Commit walking and graph data, using the commit-graph file when present.
- Refs, reflog, config values, object and blob reads, tree diffs for commit
  details, blame and file history.

**Writes and anything config-sensitive go through the `git` CLI:**
- Commit, checkout, merge, rebase, cherry-pick, revert, reset, stash, tag,
  branch operations, fetch/pull/push, submodule, worktree and LFS commands.
- This picks up hooks, credential helpers (Git Credential Manager), GPG/SSH
  signing, LFS filters, `core.autocrlf`, sparse checkout and fsmonitor
  automatically.

**Status** starts on the CLI (`git status --porcelain=v2 -z --branch
--untracked-files=all`), because on Windows the CLI with the built-in
fsmonitor and untracked cache is the fastest option on large repos. It sits
behind a trait, so `gix` status can replace it once benchmarks favor it.

### CLI runner rules

- Resolve `git.exe` once at startup and check the version. Show a guided
  error if it is missing or older than 2.40.
- Always pass arguments as an argv vector, never through a shell. Put user
  values after `--end-of-options` or `--` so a branch named `--force` cannot
  inject options.
- Environment: `GIT_TERMINAL_PROMPT=0` (credentials come from GCM's GUI or
  the app's askpass), `GIT_OPTIONAL_LOCKS=0` for read-only background calls,
  `LC_ALL=C` for stable messages. Use machine formats (`-z`, porcelain v2,
  `--format` with `%x00` separators) everywhere.
- Network commands get `--progress`. Stderr is parsed into progress events
  (`Receiving objects: 42% (…)`) and streamed to the UI over a Tauri channel.
- Every process is cancellable (killed via its handle), and its output is
  redacted before logging (URLs with userinfo, tokens).
- `GIT_ASKPASS` and `SSH_ASKPASS` point to a small bundled helper binary.
  It talks to the app over a named pipe to show a passphrase or credential
  prompt when GCM or ssh needs one.

## RepoSession

One `RepoSession` per open repo tab, held in Tauri state behind an
`Arc`. It owns:

- `gix::ThreadSafeRepository` for reads.
- **Op queue:** a single writer task (tokio mpsc). Mutating commands run
  strictly one at a time, so two clicks cannot race on `index.lock`. Reads run
  concurrently and never block on the queue.
- **Watcher:** `notify` (ReadDirectoryChangesW) on the work tree and `.git`,
  debounced by 150 ms and classified into `RefsChanged`, `IndexChanged`,
  `WorktreeChanged` and `OpStateChanged` (MERGE_HEAD, rebase-merge/, …).
  Changes the app made itself are suppressed while its own op runs, then one
  consolidated refresh is sent afterward.
- **Repo version counters:** `refs_version` and `worktree_version`. The
  frontend's query keys include these, so events only invalidate what
  changed.
- **Operation state** detection: merge, rebase (apply/merge), cherry-pick,
  revert, bisect, with step `n/m`. It drives the banner.

## Commit graph pipeline (100k+ commits)

1. **Walk** (gix): all refs (+ HEAD, stashes), topological order with date
   tiebreaks. Produce a compact `Vec<CommitNode { oid_idx, parents:
   SmallVec<[u32;2]>, time, author_idx }>`. OIDs and authors are interned.
   The commit-graph file makes this mostly a memory scan.
2. **Layout** (`crates/graph`): one pass assigns each commit a column and
   produces per-row edge segments:
   - Keep `lanes: Vec<Option<target_oid_idx>>`.
   - A commit takes the leftmost lane expecting it, or a new free lane. Other
     lanes expecting the same commit converge into it (merge-in edges).
   - The first parent inherits the commit's lane. Each additional parent
     reuses a lane already expecting that parent, or claims the leftmost free
     lane (branch-out edge).
   - Free lanes are compacted lazily, so lines do not jump sideways.
   - Color = lane index at the branch start (stable per branch line).
   Output per row: `node_col: u16`, `color: u8`,
   `edges: SmallVec<[(from_col, to_col, color, kind)]>`. That is O(n) time
   and about 40 bytes per row.
3. **Paging:** the layout lives in Rust. The frontend calls
   `graph_rows(session, start, count)` and receives rows plus commit
   summaries (subject, author, time, refs) for the visible window ± 200 rows.
   Nothing proportional to the full history crosses IPC.
4. **First paint:** stream the first 2,000 laid-out rows while the walk
   continues. Rows above the frontier are stable because layout is a single
   forward pass.
5. **Refresh:** on `RefsChanged`, relayout in the background and swap
   atomically. The selection is preserved by OID.
6. **Rendering:** a virtualized list (TanStack Virtual) of DOM rows for text
   columns, plus one `<canvas>` for lanes covering the visible window and
   redrawn on scroll. That avoids per-row SVG nodes.
7. **Search/filter** runs in Rust over the in-memory list (message, author,
   OID prefix, date). It returns matching row indices. `file:` and `change:`
   (pickaxe) use `git log -S/-G -- path` through the CLI and stream results.
8. **Hide/solo branch:** recompute layout from the chosen ref subset. The
   walk is cached, so layout alone is fast.

## Diff, blame, merge editor

- Diffs are computed in Rust (`gix` diff / `imara-diff`, histogram) and sent
  as hunks with line numbers and intraline ranges. They are rendered with
  **CodeMirror 6**: unified view, split view through `@codemirror/merge`,
  syntax highlighting by language, virtualized for huge files. Binary files
  get a placeholder; images get side-by-side, swipe and onion-skin views.
- Partial staging builds a patch from the selected hunks or lines and
  applies it with `git apply --cached` (`--reverse` to unstage). Line ends
  follow the file's original encoding.
- **Merge editor:** when a file is conflicted, read stages 1/2/3 from the
  index, run a 3-way merge in Rust (`gix-merge` or `diff3`) to get conflict
  chunks, and render ours | theirs (read-only) above an editable result.
  Saving writes the file and runs `git add`. An external tool can be
  configured instead (`git mergetool --tool=…`).
- **Blame / file history:** `gix` blame where it is supported, with `git
  blame --porcelain --incremental` as the fallback. Results stream in.

## Interactive rebase

1. The UI builds a todo list (pick/reword/edit/squash/fixup/drop, order).
2. Rust writes it to a temp file and runs
   `git -c sequence.editor="<helper> todo <file>" rebase -i [--rebase-merges] <base>`.
   The helper replaces Git's todo file with ours.
3. `reword` and `squash` messages use `GIT_EDITOR=<helper> msg`. The helper
   asks the app over the named pipe for the message the user already typed.
4. Stops (edit, conflict, failed exec) surface through operation state. The
   banner offers Continue / Skip / Abort, which map to `git rebase --continue`
   etc. A rebase started in the terminal is detected the same way, so
   GitKraken's "must finish where you started" limit does not apply.

## Undo / redo (operation log)

Before every mutating op, the op queue records an **OpRecord**:

```rust
struct OpRecord {
    id: u64, label: String, at: SystemTime,
    head_before: HeadState,             // symbolic ref or detached oid
    refs_before: Vec<(RefName, Option<Oid>)>, // refs this op may touch
    worktree_snapshot: Option<Oid>,     // `git stash create` before discard/reset --hard
    refs_after: Vec<(RefName, Option<Oid>)>,
}
```

- Undo restores `refs_before` with `git update-ref` and the HEAD state. For
  ops that changed the work tree, it restores files with
  `git checkout <snapshot> -- .` or `git stash apply <snapshot>`. Redo
  replays `refs_after`.
- Undo is refused (with an explanation) if a ref has moved since the op,
  for example after an external commit.
- Ops that cannot be undone (push, remote delete, tag push) are excluded and
  confirmed up front.
- The log is stored per repo in `.git/trellis/oplog.jsonl` and capped at 100
  entries. Snapshot OIDs are pinned under `refs/trellis/undo/<id>` so GC
  keeps them, and they are pruned with the log.

## Profiles

A profile contains a name, author name and email, an optional signing key
and format (gpg/ssh), and linked hosting accounts. It is applied per
invocation with `-c user.name=… -c user.email=… -c user.signingkey=…`. It is
never written to global config. A repo can store a default profile in app
settings, keyed by repo path. Optional "write to repo config" sets the values
in `.git/config`.

## Hosting integration (GitHub, GitLab)

- **Auth:** OAuth device flow, or a PAT for self-managed GitLab and GHES.
  Tokens are stored in Windows Credential Manager (`keyring` crate) and are
  never sent to the frontend.
- **Remote detection:** parse remote URLs (https/ssh/scp-like) into
  `{host, owner, repo}` and map them to an account by host.
- **Features:** PR/MR list for the repo (cached, polled with ETag), PR
  branches in the left panel, checkout PR (`refs/pull/N/head` or
  `refs/merge-requests/N/head`), create PR from a branch, CI status badges
  on graph rows by commit OID.
- Git transport never depends on these tokens. Fetch and push still go
  through the user's credential helper.

## Terminal

`portable-pty` (ConPTY) in `crates/pty`, rendered with `xterm.js` in the
bottom dock. It starts in the repo root with the user's shell (pwsh, Git
Bash or cmd, configurable). Output flows over a Tauri channel. The watcher
picks up any Git changes made in the terminal.

## Submodules, worktrees, LFS

- **Submodules:** listed from `.gitmodules` + `git submodule status`.
  Supports init/update/sync, opening a submodule in a new tab, and a
  "submodule moved" diff row.
- **Worktrees:** `git worktree list --porcelain`. Supports add, remove,
  lock, prune, open in a tab, and a worktree badge on its branch.
- **LFS:** detected via `.gitattributes` filter=lfs and `git lfs env`.
  Supports track/untrack patterns, lock/unlock (`git lfs locks --json`),
  pointer-aware diffs, and an LFS indicator in the status bar.

## IPC and frontend state

- Commands and types are generated with `tauri-specta`. Errors are a typed
  enum (`GitError { kind, message, stderr? }`) that the UI maps to toasts and
  dialogs.
- Read results live in TanStack Query, keyed by
  `[sessionId, kind, version, …args]`. Watcher events bump versions.
- UI state (layout, selection, open tabs, palette) lives in Zustand.
  Settings are persisted by Rust to `%APPDATA%\Trellis\settings.json`.
- Long operations return an op id immediately and stream progress events.
  The UI shows a progress toast with Cancel.

## Security

- Tauri capabilities are least-privilege. The frontend has no shell, fs or
  http plugin access; everything goes through typed commands.
- A strict CSP is set. Avatars and remote images go through a Rust-side
  fetch with a host allowlist.
- Repo paths are canonicalized. Commands take a `session_id`, not a path,
  after the repo is open.
- Repo content is untrusted. Hooks only run when the user's own git would
  run them. The app never executes repo-provided config or scripts on its
  own. Opening a repo the user does not own runs into git's
  `safe.directory`, and the UI explains how to trust it.
- Logs are redacted (tokens, URL userinfo). Crash reports are opt-in.

## Testing

- **git-core:** integration tests create fixture repos with the real `git`
  in `tempfile` directories, covering merges, conflicts, rebases,
  submodules, LFS (when installed), CRLF and unicode paths.
- **graph:** unit and property tests (random DAGs). Check no overlapping
  nodes, edge continuity and determinism. Benchmark against a cloned
  linux.git in a separate `bench` job.
- **Frontend:** Vitest + Testing Library for components, plus a mocked IPC
  layer.
- **E2E:** WebdriverIO with `tauri-driver` (Edge WebDriver) on Windows CI,
  covering open repo, stage, commit, branch, rebase, conflict resolve and
  undo.
- **CI:** GitHub Actions on `windows-latest`: `cargo fmt --check`, `clippy -D
  warnings`, `cargo test`, `tsc`, `eslint`, `vitest`, then an E2E smoke test.
