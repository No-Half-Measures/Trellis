# Rebase and conflicts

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

The arrows change the order.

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
