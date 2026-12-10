# Pull requests and CI

Open **Settings → Hosting accounts** and sign in with a personal access token.
GitHub tokens need the `repo` scope and GitLab tokens need `api`. Self-hosted
servers work too: enter their address under **Server**. Some builds also offer
to sign in through the browser.

Tokens are stored in Windows Credential Manager. Each is only sent to its own
server.

## Pull requests

![Pull requests on the left, CI results in the graph](/pulls.png)

The left panel lists the 100 most recently updated open pull requests, or
merge requests on GitLab.

- **Double-click** one to check it out. One from a fork becomes a local branch
  such as `pr/12`.
- **+** creates one from the current branch, and pushes the branch first if
  needed.

In a fork, name the original repository's remote `upstream`. Trellis then
shows its pull requests and creates new ones there.

## CI results

Commits and pull requests show whether CI passed (✓), failed (✕) or is running
(●). Click the mark for details. On GitLab, only the project's 100 newest
pipelines are looked at.
