# Changes and commits

Select the **// WIP** row, or press `Ctrl+Shift+G`, to see uncommitted
changes.

![Staging single lines of a file](/changes.png)

## Stage

Choose **Show as a tree** next to **Filter files** to group files by folder.
Point at a folder to stage or unstage all matching files inside it.

Use **Filter files** to narrow the lists by path. **Stage shown** stages
only matching files, but a commit includes all staged files.

Point at a file to stage, discard or stash it. To stage part of it, open the
file, then use **Stage hunk**, or click single lines and choose **Stage
lines**. `Shift`+click selects a range.

The open file shows syntax colors and highlights changed words within
changed lines. Very large files appear without syntax colors.

Right-click a file here or in a commit to see its history, check blame, copy
its path, open the current version in your editor or show it in Explorer.
You can also right-click several selected changes to stage, unstage, stash or
discard them together.

Discarded changes can be brought back with [Undo](./undo).

## Commit

Write a summary and press `Ctrl+Enter`. The number next to the summary counts
down from 50 characters.

Trellis keeps your unfinished message for each repository when you close the
tab or Trellis.

- **Amend** replaces the previous commit and starts with its message.
  If the latest commit has changed since you turned on **Amend**, Trellis
  switches it off.
- **Sign off** adds a `Signed-off-by` line.

Your Git hooks run as usual, and their output is shown.

## Stash

**Stash** in the toolbar puts all changes aside, including new files, and
**Pop** brings the newest stash back. The others are listed on the left.

Use the arrow next to **Stash** to add a message or leave untracked files
in place.
