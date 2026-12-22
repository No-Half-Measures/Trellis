# Trellis — Product Design

> Licensed GPL-3.0-or-later.

Trellis is an open-source desktop Git client for Windows with a
GitKraken-style workflow: a visual commit graph, direct manipulation of
branches, a built-in merge editor, and PR integration for GitHub and GitLab.
It is a Git client only. It has no AI features, cloud workspaces, issue
trackers or team dashboards.

## Goals

1. Make Git's state visible at a glance: graph, refs, working tree, and any
   in-progress operation (merge, rebase, cherry-pick, bisect).
2. Make every common operation one gesture away (click, drag or keystroke)
   without hiding what Git is doing.
3. Stay fast on large repositories (100k+ commits, 100k+ files).
4. Behave exactly like the user's `git`: same config, hooks, credential
   helpers, signing, LFS and attributes.
5. Never lose work. Destructive actions are confirmed or undoable.

## Non-goals

- AI commit messages, AI conflict resolution, natural-language search.
- Cloud workspaces, Launchpad, Cloud Patches, Team View, issue trackers.
- macOS and Linux builds for v1. The code stays portable, but only Windows
  is built, tested and shipped.
- A replacement for the CLI. An embedded terminal is provided instead.

## Feature inventory

Mapped from GitKraken Desktop's Git features. Phases are the order they were
planned in for 1.0. What is still missing is in [ROADMAP.md](ROADMAP.md).

| Area | Trellis feature | Phase |
| --- | --- | --- |
| Repos | Open / clone / init, multi-repo tabs, recent & favorite repos | 1 |
| Graph | Lane graph of all refs, avatars/initials, change-size bar, configurable columns, compact mode | 1 |
| Graph | Hide/solo branches, hide remotes/tags/stashes, dim merges | 1 |
| Graph | Drag branch onto branch → merge / rebase / interactive rebase menu | 3 |
| Search | Commit search: `message:` `author:` `file:` `change:` `commit:` `before:` `after:` `@me` | 1 |
| Inspect | Commit details, file tree, diff (unified / split), image diff, file history, blame | 1 |
| Working tree | Live status, stage/unstage file / hunk / line, discard, ignore | 2 |
| Commit | Summary + body editor with 50/72 guides, amend, sign-off, GPG/SSH signing (via git), hooks | 2 |
| Stash | Stash (incl. untracked, partial), apply, pop, drop, show in graph | 2 |
| Branches | Create, checkout, rename, delete, set upstream, track remote, detached HEAD handling | 3 |
| Tags | Lightweight / annotated, push, delete local & remote | 3 |
| Remotes | Add/edit/remove, fetch (auto-fetch interval), pull (ff / merge / rebase), push (force-with-lease) with progress | 3 |
| History edits | Merge, cherry-pick, revert, reset (soft / mixed / hard) | 3 |
| Rebase | Interactive rebase editor: pick, reword, edit, squash, fixup, drop, reorder | 4 |
| Conflicts | Conflict list, 3-way merge editor (ours / theirs / output), external merge tool | 4 |
| Undo | Undo / redo of the last Git actions (checkout, commit, reset, branch ops, discard, …) | 5 |
| Profiles | Identity profiles (name, email, signing key, hosting accounts), per-repo default | 5 |
| Productivity | Command palette, full keyboard shortcuts, embedded terminal | 5 |
| Advanced | Submodules, worktrees, Git LFS (track, lock, status) | 6 |
| Hosting | GitHub & GitLab (incl. self-managed): sign in, list/create/checkout PRs, CI status on graph | 7 |
| Ship | Installer, auto-update, settings, themes (dark / light) | 8 |

GitKraken features deliberately left out: Gitflow buttons, GitHub Actions
editing, Cloud Patches, deep links to cloud services, Team View.

## Layout

```
┌───────────────────────────────────────────────────────────────────────┐
│ [repo-a] [repo-b] [+]                                 tabs           │
├───────────────────────────────────────────────────────────────────────┤
│ ↶ ↷ │ Fetch Pull Push │ Branch Stash Pop │ Terminal │ ⌕ Search  profile│ toolbar
├──────────────┬───────────────────────────────────────┬────────────────┤
│ LOCAL        │ ● main  ─┐ Fix login race      2h  ▮▮ │ Commit details │
│  ▸ main      │ │ ● feat │ Add token refresh   5h  ▮  │  or            │
│  ▸ feat/x    │ ●─┘      Merge PR #12          1d  ▮▮▮│ Working tree:  │
│ REMOTE       │ ●        Bump deps             2d  ▮  │  Unstaged (3)  │
│  ▸ origin    │ …                                     │  Staged (1)    │
│ PULL REQS    │                                       │  [summary   ]  │
│ TAGS         │                                       │  [body      ]  │
│ STASHES      │                                       │  [Commit]      │
│ SUBMODULES   │                                       │                │
│ WORKTREES    ├───────────────────────────────────────┤                │
│              │ Diff / merge editor / terminal (dock) │                │
└──────────────┴───────────────────────────────────────┴────────────────┘
│ status bar: branch ↑2 ↓0 · rebase 3/7 · fetch 2m ago                  │
└───────────────────────────────────────────────────────────────────────┘
```

- **Left panel:** refs tree (local, remote, PRs, tags, stashes, submodules,
  worktrees) with filter box. Double-click to check out. Drag a branch onto
  another branch or onto the graph.
- **Center:** commit graph. The top row is the working tree ("// WIP") when
  it is dirty. Selecting a row fills the right panel. Opening a file shows the
  diff in the center (replacing the graph, Esc to return), as GitKraken does.
- **Right panel:** commit details for a selected commit, or the staging and
  commit view when WIP is selected.
- **Banner** above the graph during an in-progress operation (merge, rebase,
  cherry-pick, revert) with Continue / Skip / Abort.
- Repository actions are reachable from the command palette
  (`Ctrl+Shift+P`). Those that don't name a specific branch, tag, stash or
  file have a rebindable shortcut.

## Key interactions

- **Drag and drop:** branch → branch opens *Merge into / Rebase onto /
  Interactive rebase*. Branch → remote section opens *Push to*. Commit →
  branch opens *Cherry-pick*.
- **Context menus** on commits, refs, files and hunks list the full set of
  applicable actions. Destructive ones are marked and confirmed unless
  undoable.
- **Interactive rebase:** a list of commits with an action per row (keys
  `P R E S F D`), drag to reorder, inline reword. It writes a todo file and
  runs real `git rebase -i` (see ARCHITECTURE.md). Unlike GitKraken it
  supports edit, fixup, reorder and branches with merge commits
  (`--rebase-merges`).
- **Conflicts:** the conflicted files list replaces the staging list. Opening
  one shows the 3-way editor: ours | theirs on top, editable result below,
  with per-chunk "take ours / theirs / both" and Mark resolved.
- **Undo:** `Ctrl+Z` outside text fields undoes the last Git action and shows
  a toast describing what was undone.

## Accessibility

- Every action works from the keyboard; only resizing panels needs a mouse.
  Lists are one tab stop,
  arrow keys move inside them, and the menu key or `Shift+F10` opens the
  context menu, which also has what dragging does.
- Text has a contrast of at least 4.5:1 in both themes, on every background
  it is used on. State is never shown by color alone.
- Dialogs keep the focus and give it back when they close.

## Safety rules

- Force push is always `--force-with-lease --force-if-includes`.
- Discard, hard reset, branch delete and stash drop are undoable through the
  operation log (see ARCHITECTURE.md § Undo). Anything that is not undoable
  is confirmed.
- No background operation ever mutates refs or the working tree, apart from
  auto-fetch, which only updates remote-tracking refs.
- The app never rewrites the user's global Git config. Profiles apply
  identity per command or per repo (`.git/config`), and only when the user
  chooses to.

## Performance targets

Measured on a mid-range Windows laptop with an SSD.

| Scenario | Target |
| --- | --- |
| Open linux.git (~1.3M commits) to first graph paint | < 1.5 s |
| Full graph layout of linux.git | < 4 s, in the background |
| Graph scroll | 60 fps, no blank rows during normal scrolling |
| Status refresh, 100k-file repo with fsmonitor | < 300 ms |
| Diff of a 10k-line file | < 200 ms to render |
| Idle memory with one large repo open | < 400 MB |

## Open questions

- Whether to bundle MinGit or require Git for Windows. The current plan
  requires Git ≥ 2.40 and shows a guided install prompt if it is missing.
- Avatars: Gravatar lookups leak email hashes to a third party, so they are
  opt-in. Hosting-provider avatars are shown when signed in.
