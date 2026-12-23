<p align="center">
  <img src="site/public/icon.svg" width="88" height="88" alt="">
</p>

<h1 align="center">Trellis</h1>

<p align="center">
  <strong>An open-source visual Git client for Windows</strong><br>
  Follow a branch from your first local edit to a merged pull request.
</p>

<p align="center">
  <a href="https://github.com/No-Half-Measures/Trellis/releases/download/v1.4.0/Trellis_1.4.0_x64-setup.exe"><img src="docs/download.svg" width="314" height="48" alt="Download Trellis 1.4.0 for Windows x64"></a>
</p>

<p align="center">
  <a href="#run-trellis">Run Trellis</a> ·
  <a href="https://no-half-measures.github.io/Trellis/guide/getting-started.html">User guide</a> ·
  <a href="https://no-half-measures.github.io/Trellis/guide/shortcuts.html">Shortcuts</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

![Trellis in Midnight with three repository tabs open, showing the alerts branch one commit ahead of origin/alerts, AI tool logos on commit authors, a night-mode branch in another worktree, and the selected commit’s Claude, Codex and Gemini co-authors](site/public/graph.png)

**What would you push right now?** In the graph above, `alerts` is one commit
ahead of `origin/alerts`. Push now and **Warn before entering the harbour**
goes up. The two edits in **// WIP** stay on your machine.

Trellis puts local branches, remotes, tags, stashes and work in progress on
one graph. Select a commit to inspect its files, open a diff or trace a line
back to the change that introduced it.

## Try it on your own history

- **Find the commit that changed a line.** Press <kbd>Ctrl</kbd> + <kbd>F</kbd>
  and search for `change:retryCount` to find commits that added or removed
  that text. Narrow the results with `author:` or `file:`.
  [Search examples](site/guide/graph.md#search)
- **Split a messy change into clean commits.** Open **// WIP** and stage a
  whole file, a hunk or just the lines that belong together.
  [Staging and committing](site/guide/changes.md)
- **Bring branches together.** Drag one branch onto another to choose merge
  or rebase. Drag a single commit onto a branch to cherry-pick it. Resolve
  conflicts in a three-way editor.
  [Branch actions](site/guide/branches.md) · [Rebase and conflicts](site/guide/rebase.md)
- **Get a deleted branch back.** Hover over Undo to see what it will reverse,
  then press <kbd>Ctrl</kbd> + <kbd>Z</kbd>. Trellis remembers the last 100
  actions across restarts, including discarded changes. Pushes and fetches
  can't be undone. [How undo works](site/guide/undo.md)

## Run Trellis

**Windows 10 or 11 (x64)** · [Git for Windows](https://git-scm.com/download/win) 2.40 or newer

[Download 1.4.0](https://github.com/No-Half-Measures/Trellis/releases/download/v1.4.0/Trellis_1.4.0_x64-setup.exe)
or read the [release notes](https://github.com/No-Half-Measures/Trellis/releases/tag/v1.4.0).
The installer has no Windows publisher certificate.
[Verify the installer](SECURITY.md#verifying-downloads) before running it.

### Build from source

To build from source on **Windows 10 or 11**, you'll need
[Git for Windows](https://git-scm.com/download/win) 2.40 or newer, Node.js
(24 recommended), stable Rust, the Microsoft C++ Build Tools and the WebView2 runtime.

Clone this repository, then run these commands from its root directory.

```powershell
npm ci
npm run tauri dev
```

Choose **Open repository**, **Clone** or **New repository**. Each repository
opens in its own tab. Press <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>P</kbd>
to search commands, branches and files.

### Your Git setup comes with you

Trellis uses your installed Git for repository changes, so your configuration,
hooks, credentials and signing settings still apply. Open the built-in
terminal for shell commands, or switch between worktrees and repositories
without leaving the app. [Worktrees, submodules and Git LFS](site/guide/advanced.md)

You can work locally without an account. Connect [GitHub or GitLab](site/guide/hosting.md)
to create and check out pull requests or merge requests and see CI results
beside commits.

## Contributing

Trellis uses React and TypeScript for the interface and Rust for the Tauri
desktop shell and Git engine. Start with the [contributing guide](CONTRIBUTING.md)
and [architecture overview](docs/ARCHITECTURE.md).

<details>
<summary>Project layout and development commands</summary>

| Directory | What lives here |
| --- | --- |
| `src/` | React interface and keyboard commands |
| `src-tauri/` | Desktop window, settings and Rust commands |
| `crates/git-core/` | Repository operations |
| `crates/graph/` | Commit graph layout |
| `crates/hosting/` | GitHub and GitLab integrations |
| `crates/pty/` | Terminal sessions |
| `site/` | VitePress user guide |

```powershell
npm run build          # Type-check and build the frontend
cargo test --workspace # Run Rust tests using local Git fixtures
```

With `npm run dev` serving the frontend, you can open a repository directly
in an existing debug build or benchmark the graph against its history.

```powershell
.\target\debug\trellis.exe C:\src\my-repo
cargo run --release -p git-core --example graph_bench -- C:\src\my-repo
```

To preview the user guide, run `npm ci` and `npm run dev` in `site/`.

</details>

### Browser sign-in

<details>
<summary>Enable optional GitHub and GitLab OAuth sign-in in your build</summary>

Personal access tokens work without OAuth setup. For browser sign-in,
register an application with the provider and set its client ID in the
build environment. Neither flow needs a client secret.

| Environment variable | Application settings |
| --- | --- |
| `TRELLIS_GITHUB_CLIENT_ID` | GitHub OAuth app with device flow enabled |
| `TRELLIS_GITLAB_CLIENT_ID` | GitLab application with the `api` scope and **Confidential** turned off |

</details>

[Report a bug](https://github.com/No-Half-Measures/Trellis/issues/new/choose) · [Security policy](SECURITY.md) · [Product design](docs/DESIGN.md) · [Roadmap](docs/ROADMAP.md) · [Release guide](docs/RELEASING.md)

## License

Trellis is open source under the [GNU General Public License v3.0 or later](LICENSE).
