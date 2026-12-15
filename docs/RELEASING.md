# Releasing

Pushing a version tag builds the installer on GitHub and puts it in a draft
release. Nobody sees it, and no installed app updates, until you publish the
draft.

## Setup, once

1. Create the key that signs updates. Choose a password when asked.

   ```sh
   npx tauri signer generate -w trellis-updates.key
   ```

   Keep `trellis-updates.key` and its password somewhere safe, outside the
   repository. Installed apps only accept updates signed with it, so if it is
   lost, every user has to install the next version by hand.

2. In the GitHub repository, under Settings → Secrets and variables → Actions,
   add:

   | Kind | Name | Value |
   | --- | --- | --- |
   | Secret | `TAURI_SIGNING_PRIVATE_KEY` | contents of `trellis-updates.key` |
   | Secret | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | its password |
   | Variable | `UPDATER_PUBKEY` | contents of `trellis-updates.key.pub` |
   | Variable, optional | `TRELLIS_GITHUB_CLIENT_ID`, `TRELLIS_GITLAB_CLIENT_ID` | see the [README](../README.md#browser-sign-in) |

3. Under Settings → Pages, set the source to "GitHub Actions". The Site
   workflow then publishes the user guide whenever it changes on `main`.

The repository must be public. The app downloads updates from its releases
page without signing in.

## Each release

1. Set `version` under `[workspace.package]` in `Cargo.toml`, run
   `cargo check` to update `Cargo.lock`, and run
   `npm version --no-git-tag-version <version>` to sync the frontend.
2. In `CHANGELOG.md`, rename "Unreleased" to the version, such as `## 1.0.0`.
3. Commit, then tag and push:

   ```sh
   git tag v1.0.0
   git push origin main v1.0.0
   ```

4. The workflow checks installation and opens a disposable repository on
   Windows. Run **Verify Windows release** from Actions against the draft tag.
   It verifies the downloaded installer, checksums and updater signature,
   runs the installer in update mode and checks that recent repositories
   survive. Supply the previous tag for an upgrade across versions. Leave
   it blank on the first release to test reinstalling the same version.
   Keep tags such as `v1.0.0-rc.1` marked as pre-releases. Only publish a
   stable build as the latest release after testing the upgrade path.
5. After publishing, verify the public download and update the installer
   links in `README.md`, the version in `docs/download.svg`, and the checksum
   example in `SECURITY.md`.

Installed apps look for `latest.json` in the latest release at startup and
once a day. Pre-releases are not offered to them.

## Code signing

The installer is not signed with a Windows certificate yet, so SmartScreen
warns people who download it. This is separate from the update key above.

Two options:

- **[SignPath Foundation](https://signpath.org/terms)** is free for
  open-source projects. It only accepts projects that already have releases
  and some reputation, so it cannot sign the first version. Windows shows
  SignPath Foundation as the publisher. It signs files that are uploaded to
  it, so the workflow needs a step for that before the update signature is
  made.
- **Azure Artifact Signing** is paid and checks the publisher's identity. It
  runs on the build machine: set `bundle.windows.signCommand` in
  `src-tauri/tauri.conf.json` as described in
  [Tauri's guide](https://v2.tauri.app/distribute/sign/windows/), and the app
  and the installer are signed during the build.
