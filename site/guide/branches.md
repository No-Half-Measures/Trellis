# Branches and remotes

Create a branch with `Ctrl+B`, or right-click any commit and choose **Create
branch here**. Double-click a branch to check it out.

## Merge and rebase by dragging

Drop a branch on another one, on the left or in the graph, and choose whether
to merge or rebase. Drop a branch on a remote to push it there, or a commit on
a branch to cherry-pick it. Right-click menus have the same actions.

## Fetch, pull and push

The toolbar buttons work on the current branch. The merge icon next to **Pull**
chooses what happens when both sides have new commits: only fast-forward,
merge or rebase.

Trellis also fetches in the background, every 10 minutes unless you change it
in the [settings](./settings). This never touches your branches or files.

A force push is only done when you choose it, and Git refuses it if someone
else has pushed in the meantime.
