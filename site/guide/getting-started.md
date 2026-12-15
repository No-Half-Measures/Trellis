# Getting started

## Install

You need Windows 10 or 11 and
[Git for Windows](https://git-scm.com/download/win) 2.40 or newer.

Download the x64 installer from the [Trellis releases page](https://github.com/No-Half-Measures/Trellis/releases).
The preview installer has no Windows publisher certificate. Check the
[installer hash](https://github.com/No-Half-Measures/Trellis/blob/main/SECURITY.md#verifying-downloads)
before running it. Installation is per user.

## Open a repository

The start page opens a folder, clones a URL or creates a new repository. Each
repository gets its own tab, and **+** shows the start page again.

You can also pass folders on the command line:

```sh
trellis.exe C:\src\my-repo
```

## Find your way around

![The main window](/graph.png)

- **Left:** branches, remotes, pull requests, tags, stashes, submodules and
  worktrees. Click one to find it in the graph, double-click to check it out,
  right-click for everything else.
- **Middle:** the [commit graph](./graph). Files you open replace it. `Esc`
  goes back.
- **Right:** the selected commit, or your [uncommitted changes](./changes).

Press `Ctrl+Shift+P` to search all commands, branches and files.

## Signing in to remotes

Fetching and pushing use Git's own credentials, so a remote that works in a
terminal works in Trellis. If Git or SSH asks for a password or passphrase,
Trellis shows the question.

A GitHub or GitLab account is only needed for
[pull requests and CI results](./hosting).
