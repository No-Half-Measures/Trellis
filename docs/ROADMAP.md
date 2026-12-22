# Trellis — Roadmap

What is still to be built, most useful first. Finished work is in the
[changelog](../CHANGELOG.md).

Sizes are rough: S is a day or two of work, M is up to a week, L is longer.

## Next release

- [ ] **Named stashes** (S): give a stash a message and choose whether it
      includes untracked files. The one-click Stash stays.
- [ ] **File menu** (M): right-click a changed file to open it in an editor,
      show it in Explorer, copy its path, or see its history and blame.
- [ ] **Changed-file filter** (S), then a **tree view** (M), for uncommitted
      changes and commits.
- [ ] **Word highlights and syntax colors** in the staging view (M).
- [ ] **Saved commit drafts** (S–M): keep an unfinished message after closing
      the tab or the app.

## After that

- [ ] **Compare** any two commits or branches, or one with the working tree
      (M–L).
- [ ] **Quick history edits** (M): select commits in the graph to squash them,
      or right-click one to reword, drop or fix it up. Includes autosquash, and
      drag and single-key actions in the interactive rebase list.
- [ ] **Find any file** (M–L): search the whole repository, browse it at a
      commit, and restore one file from an older version.
- [ ] **Diff options** (M): ignore whitespace, show more context, wrap lines,
      and search inside a diff.
- [ ] **Switch branches with uncommitted changes** (M–L): offer to bring the
      changes along or stash them. Offer the same for pull and rebase.
- [ ] **Pull request details** (L): read the description, commits, files and
      comments. Reviewing and merging come later. Needs Compare first.

## Smaller additions

### Branches and repositories

- [ ] Clean up local branches whose remote branch is gone
- [ ] Favorite repositories and pinned branches
- [ ] Choose from your GitHub or GitLab repositories when cloning
- [ ] Clone options: submodules, branch, shallow

### Commits and stashes

- [ ] Commit message templates (`commit.template`)
- [ ] Cherry-pick several commits at once
- [ ] Export and apply patch files
- [ ] Stash only staged changes, or keep them staged
- [ ] Ignore by file type or folder

### Conflicts

- [ ] Jump to the next unresolved conflict, and to the next file after saving

### Graph and search

- [ ] Configurable columns, compact rows and dimmed merges
- [ ] Change-size bar
- [ ] List only the commits that match a search

### Recovery

- [ ] Reflog browser, to find lost commits and branch from them
- [ ] Log of recent operations and errors, including failed background fetches

### Under the hood

- [ ] Measure linux.git against the [performance targets](DESIGN.md#performance-targets)
- [ ] Compute commit diffs in Rust, as the staging view does
- [ ] Code signing: needs a certificate, see
      [RELEASING.md](RELEASING.md#code-signing)

## Later, if people ask

- macOS and Linux builds
- Starting a bisect and marking commits in the app
- Sparse checkout and partial clone

## Not planned

- AI features, cloud workspaces, team dashboards and issue trackers
- Gitflow buttons
- Plugin API
