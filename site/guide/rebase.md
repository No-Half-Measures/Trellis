# Rebase and conflicts

## Quick edits

Right-click a commit on your current branch:

| Action | Result |
| --- | --- |
| Edit message | change its message |
| Squash into parent | combine it with the commit before it |
| Add staged changes to this commit | put what you have staged into it |
| Drop this commit | remove it |

To squash or drop several commits, select the first, hold `Shift` and click
the last. Then use the buttons on the right, or right-click the selection.

The commits after the one you change are rewritten too. If you had already
pushed them, the next push has to be a force push; Trellis warns you first.
Your uncommitted changes are kept, and **Undo** brings the old commits back.

Trellis refuses an edit that crosses a merge commit or conflicts with a later
commit, and changes nothing. Use an interactive rebase for those.

## Interactive rebase

Right-click a commit or branch and choose **Interactively rebase**. For each
commit, choose what to do:

| Action | Result |
| --- | --- |
| pick | keep it |
| reword | change its message |
| edit | stop there, so you can change the commit |
| squash | combine it with the one before, and both messages |
| fixup | combine it, and drop its message |
| drop | remove it |

Drag a commit to move it. With the keyboard, `P` `R` `E` `S` `F` `D` set the
action of the focused commit, `↑` and `↓` go to another one, and `Alt+↑` and
`Alt+↓` move it.

If you made commits with `git commit --fixup`, tick **Move fixup! and squash!
commits next to the commits they fix** when you start the rebase.

## Conflicts

When a merge, rebase, cherry-pick or revert stops on conflicts, a banner above
the graph shows what is in progress.

![Choosing a side for each conflict](/conflict.png)

1. Open a file under **Conflicted**.
2. For each conflict, take the **Current** side, the **Incoming** side or
   **Both**. You can then edit the result.
3. Choose **Save and mark resolved**.
4. When no conflicts are left, choose **Continue** in the banner. **Abort**
   puts everything back as it was.

During a rebase the sides are the other way round from a merge: *current* is
the branch you are rebasing onto, and *incoming* is your own commit.

**Merge tool** opens the one set in your Git config instead.
