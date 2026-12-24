# Changelog

Each version has a section named after it, which becomes the text of its
release and of the update notice in the app.

## 1.4.1-rc.1

A test build of the new release process. There are no changes to the app since
1.4.0, so there is no need to install it.

## 1.4.0

You can now edit a commit's message, squash or drop commits, and add staged
changes to an older commit from the graph. In an interactive rebase you can
drag commits or use the keyboard.

You can now compare any two commits or branches, or compare one with your
uncommitted changes.

The staging view now shows syntax colors and highlights changed words.

Trellis now keeps unfinished commit messages when you close the tab or the app.

You can now view changed files as a folder tree in uncommitted changes and
commits.

You can filter changed files by path in uncommitted changes and commits.

You can now name a stash and choose whether to include untracked files.

You can right-click a file in your changes or in a commit to see its history,
check blame, copy its path, open the current version in your editor or show
it in Explorer.

Fixed the interactive rebase list and the message editor opening twice,
which could lose your changes, when an antivirus such as Avast checks Trellis.

## 1.3.0

You can select several changed files at once with Ctrl+click or Shift+click,
then stage, unstage, stash or discard them together.

Trellis does much less work in the background. A fetch that finds nothing new
no longer reloads the repository, and tabs you are not looking at wait until
you open them to load or refresh. A tab restored at startup starts fetching
automatically once you have opened it.

The commit graph stays on screen and keeps its scroll position while it
refreshes, and no longer jumps when uncommitted changes appear or disappear.

## 1.2.0

You can drag tabs to reorder them or move them with Ctrl+Shift+PageUp/PageDown,
and Trellis remembers the order the next time you open it.

Commits written with an AI tool such as Claude, Copilot or Codex show the
tool's logo on the graph, and the commit panel lists every co-author. The
commit panel has a cleaner layout, with the SHA and branches at the top and
lines between its sections. It also no longer repeats the author and time
after an amend or rebase.

Branches checked out in another worktree now sit in their own "In worktrees"
folder in the sidebar.

## 1.1.0

Trellis now reopens the repositories you had open when you last closed it,
in the same order and with the same tab selected. Repositories that were
moved or deleted are skipped. A repository you open from the command line
still opens too and becomes the selected tab.

## 1.0.0

Trellis 1.0 is the first stable Windows release. Follow local changes,
branches and pull requests on one graph, then open the files behind a commit
without leaving your repository.

### Install or upgrade

Download **Trellis_1.0.0_x64-setup.exe** for Windows 10 or 11 (x64).
You need Git for Windows 2.40 or newer. The installer has no Windows publisher
certificate. Compare the download against **SHA256SUMS** before opening it.
If you installed the release candidate, check for updates in Settings.

### What's included

- Search commits by author, file, date or changed text.
- Stage individual lines, split changes into commits and undo local Git actions.
- Drag branches to merge or rebase, edit commit history and resolve conflicts
  in the three-way editor.
- Work with GitHub pull requests, GitLab merge requests, CI results,
  worktrees, submodules and Git LFS.

[Read the guide](https://no-half-measures.github.io/Trellis/) or
[report an issue](https://github.com/No-Half-Measures/Trellis/issues/new/choose).

## 1.0.0-rc.1

The first release candidate for Trellis 1.0 brings a visual Git workflow to
Windows 10 and 11 (x64). Install Git for Windows 2.40 or newer first.

Download the x64 setup executable from the release assets. This preview
has no Windows publisher certificate. Please try it on a test repository
first and report any problems through GitHub Issues.

### Highlights

- Start in Midnight, switch to Light or follow your Windows theme.
- See all branches, tags and stashes in one commit graph, and search it.
- Stage files, hunks or single lines, then commit, amend or stash.
- Create, check out, merge, rebase and push branches, also by dragging them.
- Rebase interactively and resolve conflicts in a 3-way merge editor.
- Undo and redo Git actions, including discarded changes and deleted branches.
- Read diffs, file history and blame.
- List, check out and create GitHub pull requests and GitLab merge requests,
  and see CI results on commits.
- Use submodules, worktrees and Git LFS.
- Keep a profile per identity, and choose one for each repository.
- Run any command from the palette or a shortcut, or use the built-in terminal.
