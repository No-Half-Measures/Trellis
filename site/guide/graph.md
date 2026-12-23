# Graph and search

Each row is a commit, newest at the top. Uncommitted changes are the **// WIP**
row above them.

Select a commit to see its message, author and files. Click a file for its
diff, or choose **History** or **Blame** next to it.
Use **Filter files** to find a path, or **Show as a tree** to browse by folder.

## Select several commits

Select a commit, then hold `Shift` and click another one on the same line of
history. You can [squash or drop](./rebase.md#quick-edits) the selected
commits together.

## Compare

Select a commit, then hold `Ctrl` and click a second commit or the **// WIP**
row to compare them. Right-click a commit, branch or tag for more options.

Enter any branch, tag or SHA in **From** or **To**. Choose **Only changes
since they split** to hide changes made only in **From** after the two
histories diverged.

## Show less

- Use **Graph visibility** in the toolbar to show or hide remotes, tags and
  stashes.
- Point at a branch on the left to hide it (◉) or to show only it (**S**).
  Choose **Reset refs** under **Graph visibility** to clear these filters.

## Search

Press `Ctrl+F` and type. Matching commits stay bright, and `Enter` and
`Shift+Enter` go through them. Words match the message, author and SHA. To be
more specific:

| Type | To find commits |
| --- | --- |
| `message:login` | with "login" in the message |
| `author:ann` | by Ann |
| `@me` | by you |
| `file:src/app.ts` | that changed this file |
| `change:retryCount` | that added or removed this text |
| `commit:1a2b3c` | whose SHA starts like this |
| `after:2026-01-01` | after a date, or `before:` one |

Combine them, and put quotes around values with spaces: `author:"Ann Lee" file:docs`.
