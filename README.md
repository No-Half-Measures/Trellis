# Trellis

An open-source desktop Git client for Windows, with a visual commit graph,
drag-and-drop branching, interactive rebase, a 3-way merge editor and
GitHub/GitLab pull requests.

![The commit graph, with branches on the left and the selected commit on the right](site/public/graph.png)

Status: **in development, not released yet.** See [docs/ROADMAP.md](docs/ROADMAP.md).

- [User guide](site/guide/getting-started.md)
- [Product design](docs/DESIGN.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Roadmap](docs/ROADMAP.md)
- [Releasing](docs/RELEASING.md)

## Development

Requirements: Rust (stable), Node.js 20+, Git for Windows 2.40+, and the
WebView2 runtime (preinstalled on Windows 11).

```sh
npm install
npm run tauri dev      # run the app
cargo test             # Rust tests (uses the system git for fixtures)
npm run build          # type-check and build the frontend
```

Layout: `src/` is the React frontend, `src-tauri/` the Tauri shell,
`crates/git-core/` the Git engine, `crates/graph/` the commit graph layout,
`crates/hosting/` the GitHub and GitLab client and `crates/pty/` the terminal.
`site/` is the user guide; run `npm install` and `npm run dev` there to see it.
Passing a repository path opens it on launch, e.g.
`target/debug/trellis.exe C:/src/repo` (with `npm run dev` serving the
frontend for debug builds).

To time the graph pipeline on a real repository:
`cargo run --release -p git-core --example graph_bench -- <repo>`.

### Browser sign-in

Personal access tokens always work. To also offer signing in through the
browser, register an OAuth app and set its client ID when building. Client IDs
are not secret, and no client secret is needed.

- `TRELLIS_GITHUB_CLIENT_ID`: a GitHub OAuth app with device flow enabled.
- `TRELLIS_GITLAB_CLIENT_ID`: a GitLab application with the `api` scope and
  "Confidential" turned off.

See [CONTRIBUTING.md](CONTRIBUTING.md) for the full check list.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
