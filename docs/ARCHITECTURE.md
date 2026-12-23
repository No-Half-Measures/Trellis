# Trellis — Architecture

## Overview

```
┌──────────────────────── WebView2 (React + TS) ───────────────────────┐
│ UI components ─ useAsync data hooks ─ component state                 │
│ Canvas graph · CodeMirror 6 diff/merge · xterm.js terminal            │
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

**Status** starts on the CLI (`git --no-optional-locks status
--porcelain=v2 -z --branch --untracked-files=all`), because on Windows the CLI with the built-in
fsmonitor and untracked cache is the fastest option on large repos. It sits
behind a trait, so `gix` status can replace it once benchmarks favor it.

### CLI runner rules

- Resolve `git.exe` once at startup and check the version. Show a guided
  error if it is missing or older than 2.40.
- Always pass arguments as an argv vector, never through a shell. Put user
  values after `--end-of-options` or `--` so a branch named `--force` cannot
  inject options.
- Environment: `GIT_TERMINAL_PROMPT=0` (credentials come from GCM's GUI or
  the app's helper), `GIT_OPTIONAL_LOCKS=0` for read-only background calls,
  `LC_ALL=C` for stable messages. Use machine formats (`-z`, porcelain v2,
  `--format` with `%x00` separators) everywhere.
- Network commands get `--progress`. Stderr is parsed into progress events
  (`Receiving objects: 42% (…)`) and streamed to the UI over a Tauri channel.
- Network processes are cancellable: a `Cancel` token records the child's
  pid, and cancelling kills the whole process tree (`taskkill /T /F`), since
  git spawns `git-remote-https` and ssh children. Output is redacted before
  logging (URLs with userinfo, tokens).
- `trellis.exe` doubles as git's helper. During network commands,
  `GIT_ASKPASS` and `SSH_ASKPASS` (with `SSH_ASKPASS_REQUIRE=force`) point
  at it; during rebases, `GIT_EDITOR` and `GIT_SEQUENCE_EDITOR` run it with
  `--trellis-edit <file>`. Started with the helper environment, it opens no
  window: it sends the prompt or the file's content over a named pipe
  (random name, `reject_remote_clients`, plus a random token) to the
  running app, which shows a dialog and sends back the answer or the edited
  text. Cancelling makes the helper exit 1, so git abandons the step. Git
  Credential Manager, when configured, still answers first with its own UI.
  Identical pending requests share one dialog. Some antivirus products run
  a sandboxed helper first, so the app keeps an abandoned editor open for
  two seconds and reuses recent edit answers when the purpose, content and
  file modification time match. Background fetches pass no helper and set
  `GCM_INTERACTIVE=never`, so they fail instead of prompting.

## RepoSession

One `RepoSession` per open repo tab, held in Tauri state behind an
`Arc`. It owns:

- `gix::ThreadSafeRepository` for reads.
- **Single writer:** mutating commands hold a per-session write lock, so they
  run strictly one at a time and two clicks cannot race on `index.lock`.
  Reads run concurrently and never take the lock. (The op log in Phase 4
  will turn this into a queue that records each op.)
- **Watcher:** `notify` (ReadDirectoryChangesW) on the work tree and `.git`,
  debounced by 250 ms. Each batch is classified as a refs change (HEAD,
  `refs/`, `packed-refs`, `FETCH_HEAD`, …), a worktree change (`index`, or
  any work-tree path that is not gitignored), or both (MERGE_HEAD,
  `rebase-*`). `.lock` files, `objects/` and `logs/` are ignored. The app's
  own writes are not suppressed; they produce the same events, which the
  frontend handles like any other refresh. Only `refs/trellis/`, where the
  undo log keeps its objects, is ignored.
- **Refresh counters:** the frontend keeps a refs counter and a worktree
  counter. The typed `repo-changed` event bumps whichever changed, and the
  `useAsync` keys include them, so an event only reloads what changed.
  Before bumping the refs counter it compares `refs_state`, a hash of refs,
  HEAD, stashes, config and linked worktrees read without starting git, so a
  fetch that found nothing or the echo of the app's own write reloads
  nothing. F5 skips the comparison. Watcher events are at least 500 ms apart
  from the previous refresh, and those of a hidden tab wait until it is shown;
  a restored tab loads when first shown (`src/lib/useRefresh.ts`).
- **Operation state** detection: merge, rebase (apply/merge), cherry-pick,
  revert, bisect, with step `n/m`. It drives the banner.

## Commit graph pipeline (100k+ commits)

Implemented in Phase 1 (`crates/graph`, `crates/git-core/src/history.rs`).

1. **Walk** (gix): tips are local branches, remote branches, tags and HEAD,
   filtered by the hide/solo options. gix walks them in date order (`git log
   --date-order`: children before parents, newest first otherwise), using the
   commit-graph file when present. Date order keeps unrelated histories such
   as git.git's `todo` branch from stretching every lane above them. Only ids
   and parent ids are read; commit objects are decoded per visible page.
2. **Stashes** are spliced in directly above the commit they were made on,
   with that commit as their only parent; their index and untracked commits
   stay out of the graph.
3. **Layout** (`crates/graph`): one forward pass assigns each row a column.
   - Keep `lanes: Vec<Option<(target_row, color)>>`.
   - A commit takes the leftmost lane heading to it, or the leftmost free
     lane. Every other lane heading to it ends there (incoming edges).
   - The first parent continues in the commit's lane. Each other parent joins
     a lane already heading to it, or claims the leftmost free lane with a
     new color (outgoing edges).
   - Freed lanes are reused in place rather than compacted, so lines never
     shift sideways. The cost is width: git.git peaks at ~280 columns versus
     ~158 for `git log --graph`.
   - Only edges that touch a node are stored (about 2–3 per row). Lanes that
     pass through a row are reconstructed for a page by replaying from a
     checkpoint of the lane state taken every 256 rows, so memory is O(rows),
     not O(rows × lanes).
4. **Paging:** the layout lives in Rust. The frontend calls
   `graph_rows(session, start, count)` per 200-row page and receives node,
   edges, passes, refs and the decoded subject/author/time. Nothing
   proportional to the full history crosses IPC.
5. **Refresh:** on watcher refs events and F5. The selection is preserved by
   OID, and the old graph stays on screen, scroll position included, until
   the new one's rows in view are loaded. Uncommitted changes appear as a WIP row above the graph, joined to
   HEAD by a dashed line.
6. **Rendering:** a virtualized list (TanStack Virtual) of DOM rows plus one
   sticky `<canvas>` for the visible window's lanes, redrawn on scroll. The
   graph column is resizable; lanes beyond its width are pinned to the edge
   and their nodes drawn hollow.
7. **Search** runs in Rust over the graph's commits (`message:`, `author:`,
   `commit:`, `before:`, `after:`, `@me`, bare words), decoding each commit.
   `file:` and `change:` (pickaxe `-S`) run `git log` from the graph's tips,
   passed on stdin, and intersect the result. At most 5,000 hits are
   returned.
8. **Hide/solo** rebuilds the graph from the chosen ref subset; the walk is
   fast enough not to need caching.

Measured with `cargo run --release -p git-core --example graph_bench --
<repo>` on git.git (86,568 commits, blobless clone, commit-graph written):
open 8 ms, walk + layout 240 ms, a 200-row page 1.5–2 ms, a `message:`
search 110 ms. linux.git has not been measured yet.

## Diff, blame, merge editor

- **Phase 1 (read-only):** Rust sends both sides of a file (text, image as a
  data URL, or binary/too-large markers; 8 MB cap) and **CodeMirror 6**
  computes and renders the diff: split view (`MergeView`) or unified
  (`unifiedMergeView`), unchanged regions collapsed, syntax highlighting by
  file name. Images are shown side by side. Blobs missing from a partial
  clone are read with `git cat-file`, which fetches them from the promisor
  remote.
- **Working-tree diffs (Phase 2)** come from `git diff` (`--cached` for the
  staged side; `--no-index` against `/dev/null` for untracked files), parsed
  into hunks in Rust and sent with a `diff_id` hash of git's raw output.
  Hunks are shown in the app's own virtualized line view, not CodeMirror, so
  lines can be selected.
- **Partial staging:** the UI sends only hunk and line indices plus the
  `diff_id`. Rust re-runs the diff and refuses with a `stale` error if the
  id changed, then builds the patch from git's raw bytes, so encodings, CRLF
  and trailing whitespace never pass through the frontend. Unselected lines
  are rewritten (forward: `-` becomes context and `+` is dropped; reverse
  for unstage/discard: `+` becomes context and `-` is dropped) and the patch
  goes to `git apply --recount` (`--cached` for the index, `--reverse` to
  unstage or discard).
- Commit diffs still use CodeMirror's diff; moving them to Rust hunks (with
  intraline ranges) is open.
- **Merge editor:** when a file is conflicted, read stages 1/2/3 from the
  index (`ls-files -u`, `cat-file`) and run `git merge-file -p --diff3` on
  them with fixed labels. Rust splits the output into common text and
  conflicts (ours/base/theirs). The UI shows current | incoming per
  conflict with Current / Incoming / Both, then an editable result. Saving
  writes the file and runs `git add`. A file that one side deleted, or that
  is not UTF-8 text, only offers a whole-file choice (`checkout
  --ours/--theirs` or `git rm`). The configured external tool runs via
  `git mergetool --no-prompt` (without `.orig` backups).
- **Blame / file history:** `gix` blame where it is supported, with `git
  blame --porcelain --incremental` as the fallback. Results stream in.

## Interactive rebase

1. Rust runs `git rebase [-i] [--rebase-merges] --end-of-options <onto>`
   with the helper as `GIT_SEQUENCE_EDITOR` and `GIT_EDITOR`.
2. Git writes its todo list and runs the helper, which sends it to the app.
   The todo editor parses it (pick/reword/edit/squash/fixup/drop, with
   abbreviations), lets the user change actions and reorder commits, and
   sends back the new list. With `--rebase-merges`, label/reset/merge lines
   pin the order, so only actions can change.
3. `reword`, `squash`, and continuing after a conflict open the message
   editor the same way, showing git's comment lines as notes.
4. Stops (edit, conflict, failed exec) surface through operation state and
   the outcome's `stopped`/`conflicts` flags. The banner offers Continue /
   Skip / Abort, which map to `git rebase --continue` etc. (continue runs
   with the helper too, for later reword and squash steps). A rebase started
   in the terminal is detected the same way, so GitKraken's "must finish
   where you started" limit does not apply.

Quick history edits (reword, squash, drop, add staged changes) do not run a
rebase (`crates/git-core/src/edit.rs`). A rebase checks out old versions, which
can overwrite ignored files and disturb staged changes. Instead, Rust writes
the new commits with `git commit-tree`, using `git merge-tree` where a tree has
to change, and then moves the branch. Only a drop changes files, and only those
that differ. An edit that would conflict is refused before anything changes.

## Undo / redo (operation log)

Every undoable action runs through `Session::tracked`, which captures the
repository state before and after it (`crates/git-core/src/undo.rs`):

- HEAD (branch name or detached oid) and every branch and tag, read with
  gix. Only the refs that changed are stored.
- For actions that rewrite files (discard, discard lines, hard reset,
  stash): the index as a tree (`git write-tree`) and the working tree as a
  tree, built by `git add --all` into a copy of the index, so untracked
  files are included and the real index is untouched.
- For stash actions: the entry pushed or dropped.

Undo checks that the changed refs, HEAD and (when snapshotted) the files
are still exactly as the action left them, and refuses with an explanation
otherwise, so nothing done since (in the app or a terminal) is overwritten.
It then moves the refs back in one `update-ref --stdin` transaction,
switches branch or resets HEAD (`--soft` for commits, `--mixed`, or `--keep`
for merges, rebases, picks and pulls), restores files from the snapshot,
and drops or re-stores the stash entry. If git refuses part-way (say,
`switch` would overwrite a local edit), refs already moved are put back.
Redo is the same in the other direction.

- Covered: commit and amend, checkout, branch create/rename/delete, tag
  create/delete, reset, discard, stash push/apply/pop/drop, merge, rebase,
  cherry-pick, revert and pull. One that stops on conflicts is recorded
  when it finishes, or forgotten if it is aborted.
- Not covered: fetch, push and remote changes (they affect other
  machines, so they are confirmed up front), staging, upstream and remote
  config. A rename undone this way leaves the branch's config under the
  new name.
- The log lives in `.git/trellis/oplog.json` (undo and redo stacks, at most
  100 entries). Every object a record needs is pinned under
  `refs/trellis/undo/<id>/<n>` so GC keeps it; pins go when the record is
  dropped. A new action clears the redo stack.
- UI: Undo/Redo toolbar buttons, `Ctrl+Z` / `Ctrl+Y` (or `Ctrl+Shift+Z`)
  outside text fields, and an Undo button on the toast after each recorded
  action. Discard, stash drop, branch delete and tag delete are no longer
  confirmed, since they can be undone.

## Settings

Theme, size and background fetching are in `settings.json` in the app's config
folder. Midnight (dark) is the default. The theme is set on the window, so
the title bar and native dialogs follow it, and the page sees it as
`prefers-color-scheme`. Shortcuts and
layout choices are only used by the page and stay in its local storage.

## Updates

`tauri-plugin-updater` looks at `latest.json` in the newest GitHub release and
only installs files signed with the project's update key. The address and
public key are passed in when a release is built (`scripts/release.mjs`), so
other builds never look for updates. The steps are in
[RELEASING.md](RELEASING.md).

Installing ends the app, so it is refused while a git operation runs, and new
ones are held back meanwhile (`Session::pause`). The updater starts the
installer before the app has finished closing; `installer-hooks.nsh` waits for
that.

## Profiles

A profile (`Profile` in the app settings) has a label, author name and email,
an optional signing key and format (gpg/ssh), and the hosting accounts to
prefer.

- **Choosing:** each repository can have one, stored in app settings by
  repository path. Without one, Git's own config applies.
- **Applying:** each session's `Git` handle passes `-c user.name=… -c
  user.email=…` to every command it runs, plus the same `author.*` and
  `committer.*` settings, which would otherwise win. Nothing is written to
  any config file.
- **Signing:** a profile with a key signs every commit (`user.signingkey`,
  `gpg.format`, `commit.gpgsign`). Without one, signing is left to Git's
  config. Tags follow Git's config. A passphrase is asked for by the GPG
  agent; SSH keys with one must be loaded in `ssh-agent`.
- **Write to repository config:** on request, stores the values in
  `.git/config` for other tools. This replaces the repository's signing
  settings, and removes them if the profile has no key. Global config is
  never written.

## Hosting integration (GitHub, GitLab)

- **Auth:** a personal access token works on every server. github.com and
  gitlab.com can also use the OAuth device flow, if the build has the app's
  client id (`TRELLIS_GITHUB_CLIENT_ID`, `TRELLIS_GITLAB_CLIENT_ID`; these are
  not secret). Expiring GitLab tokens are refreshed when needed.
- **Tokens** are stored in Windows Credential Manager (`keyring` crate) and
  are never sent to the frontend or to another server than the account's.
  Servers must use HTTPS, except on localhost. The account list, without
  tokens, is in the app settings.
- **Remote detection:** remote URLs (https/ssh/scp-like) are parsed into host
  and path. Pull requests go to the `upstream` remote if there is one, else
  `origin`. The account is the one the repository's profile links, else the
  first for that host.
- **Pull requests** (GitLab merge requests): the 100 most recently updated
  open ones are in the left panel, reloaded every two minutes for the active
  tab.
  - Checking one out uses its branch. One from a fork is fetched from
    `refs/pull/N/head` or `refs/merge-requests/N/head` into `pr/N`, which is
    also used if the local branch of that name is something else. A branch
    that exists already is fast-forwarded, or refused if it diverged.
  - Creating one pushes the branch first if needed, always to a remote branch
    of the same name. A new branch often tracks the shared branch it was
    started from, which must not receive the commits.
- **CI status** is shown for the commits in view and pull request heads, and
  asked for again after a minute while the tab is active. GitHub answers for
  up to 50 commits per GraphQL query. GitLab has no such query, so only its
  100 newest pipelines are used.
- Git transport never depends on these tokens. Fetch and push still go
  through the user's credential helper.

## Terminal

`crates/pty` runs a shell in a pseudo console (ConPTY, via `portable-pty`),
and `TerminalPanel` renders it with `xterm.js` in a dock below the graph.

- Each repository tab has at most one terminal, started in the repo root.
  Hiding the dock keeps the shell running; closing it or the tab ends it.
- The shells offered are the installed ones out of PowerShell 7, Windows
  PowerShell, Git Bash and cmd. The last choice is remembered.
- Output flows over a Tauri channel. The frontend acknowledges chunks once
  xterm has processed them, and the backend stops reading at 64 unprocessed
  chunks, which pauses a command that floods the terminal.
- The terminal gets every key except the shortcuts in `TERMINAL_COMMANDS`
  (palette, switching tabs, hiding the terminal).
- Commands typed there are outside the app's control: they are not in the
  undo log, and use Git's own identity rather than the selected profile. The
  watcher picks up the changes they make.

## Submodules, worktrees, LFS

- **Submodules:** URLs come from `.gitmodules`, recorded commits from the
  index, and the checked-out commit from opening the folder with gix. Only
  paths the index has as submodules are listed. Supports add, update, sync,
  remove and opening in a tab, and diffs show which commits it moved between.
  - A submodule with only uncommitted changes inside is marked in the sidebar
    but not listed as a change, because this repository cannot stage it.
  - Git can neither discard nor stash a moved submodule, so "Reset" checks out
    the recorded commit with `git submodule update` instead.
  - These actions are not in the undo log. Removing is refused while a tab has
    the submodule open or it has local changes.
- **Worktrees:** `git worktree list --porcelain`. Supports add, remove,
  lock, prune, open in a tab, and a worktree badge on its branch. Checking out
  a branch that another worktree has opens that worktree instead. Adding and
  removing are not in the undo log. Removing is refused while a tab has the
  folder open, because Windows would then delete only part of it.
- **LFS:** the toolbar has an LFS button when `.git/lfs` exists or the root
  `.gitattributes` has `filter=lfs`; the command palette always has it. Its
  dialog lists patterns, files and locks from `git lfs … --json`. Locks need
  the server, so they load only on request.
  - Diffs of commits read the contents from the local LFS storage instead of
    showing the pointer, or say that they are not downloaded.
  - Uncommitted LFS files show only their sizes and are staged as a whole,
    because a partly staged pointer would be broken. Conflicts take one side.
  - Status and working diffs run one at a time in these repositories. The LFS
    filter fails on Windows when two processes store the same new contents.

## Command palette and shortcuts

- `src/lib/shortcuts.ts` lists every command that can have a shortcut, with
  its default keys. Changed shortcuts are kept in `localStorage`. Giving a
  key to one command takes it from any other.
- `App` has the only shortcut listener. It looks the key up and runs the
  matching app command, or the one the active `RepoView` provides through its
  `RepoHandle`. Toolbar buttons use the same command definitions.
- Shortcuts are off while a dialog or menu is open. Undo and cursor keys stay
  with the text field that has focus.
- The palette also lists the context-menu actions of every branch, tag and
  remote, plus files, stashes, profiles, tabs and recent repositories. These
  have no shortcut of their own. A large repository has thousands, so only
  the best 100 matches are rendered.

## IPC and frontend state

- Commands and types are generated with `tauri-specta`. Errors are a typed
  enum (`IpcError { kind, message, stderr? }`) that the UI maps to toasts and
  dialogs.
- Read results are fetched with a small `useAsync(key, fn)` hook, where the
  key encodes every input (session, oid, path, the refresh counters). An
  optional group keeps the previous result visible while the same view
  refreshes. A query library can replace it if caching across views
  becomes necessary.
- Writes go through one `run(label, fn)` helper in the repo view. It
  disables write buttons while busy, reports failures as toasts with git's
  stderr (including hook output), and bumps the refresh counters afterward.
- Selection and search stay in React component state. Rust saves recent
  repos, open tabs in order and the active tab in
  `%APPDATA%\dev.trellis.app\settings.json`. View preferences (diff layout,
  graph width, shortcuts) use `localStorage`.
- Network operations (clone, fetch, pull, push) take an op id chosen by the
  frontend and a `Channel<Progress>`. The command resolves when git exits;
  meanwhile the UI shows the parsed progress with a Cancel button that calls
  `cancel_op(op_id)`, and a cancelled op fails with the `cancelled` error
  kind. Fetch and push do not take the session write lock, so local work
  continues during them; pull does, because it changes the work tree.
- Remotes are fetched in the background every 10 minutes while a repo is
  open and idle; those failures are silent.
- A rejected push offers a force push, which always uses
  `--force-with-lease --force-if-includes`.
- Drag and drop uses HTML5 drag events with an app-specific MIME type
  (branches and commits from the sidebar and graph, dropped on local
  branches or remotes). A drop opens a menu of the actions that fit, such as
  merge, cherry-pick or push. Tauri's file-drop handler is turned off
  (`dragDropEnabled: false`) because on Windows it swallows HTML5 drags.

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
