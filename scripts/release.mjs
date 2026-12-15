// Helps .github/workflows/release.yml. Run from the repository root:
//   node scripts/release.mjs check <tag>   fails unless the tag is the version
//   node scripts/release.mjs config        writes release.conf.json for `tauri build`
//   node scripts/release.mjs manifest      writes latest.json, which the app's updater reads
//   node scripts/release.mjs notes         writes notes.md from the changelog
// RELEASE_URL is the address of the project's releases page, and UPDATER_PUBKEY
// the public half of the key that signs updates.
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const BUNDLE = "target/release/bundle/nsis";

function env(name) {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set`);
  return value;
}

const version = /^\[workspace\.package\][^[]*?^version = "(.+?)"/ms.exec(
  readFileSync("Cargo.toml", "utf8"),
)[1];

/** The changelog's section for this version, without its heading. */
function notes() {
  const sections = readFileSync("CHANGELOG.md", "utf8").split(/^## /m);
  const section = sections.find((s) => s.split(/\s/)[0] === version);
  if (!section) throw new Error(`CHANGELOG.md has no section for ${version}`);
  return section.slice(section.indexOf("\n")).trim();
}

const commands = {
  check(tag) {
    if (tag !== `v${version}`)
      throw new Error(`The tag is ${tag}, but Cargo.toml has version ${version}`);
    notes();
  },
  config() {
    const config = {
      bundle: { createUpdaterArtifacts: true },
      plugins: {
        updater: {
          pubkey: env("UPDATER_PUBKEY"),
          endpoints: [`${env("RELEASE_URL")}/latest/download/latest.json`],
        },
      },
    };
    writeFileSync("release.conf.json", JSON.stringify(config, null, 2));
  },
  manifest() {
    const installers = readdirSync(BUNDLE).filter((f) => f.endsWith(`_${version}_x64-setup.exe`));
    if (installers.length !== 1) throw new Error(`Found ${installers.length} installers`);
    const manifest = {
      version,
      notes: notes(),
      pub_date: new Date().toISOString(),
      platforms: {
        "windows-x86_64": {
          url: `${env("RELEASE_URL")}/download/v${version}/${installers[0]}`,
          signature: readFileSync(join(BUNDLE, `${installers[0]}.sig`), "utf8").trim(),
        },
      },
    };
    writeFileSync(join(BUNDLE, "latest.json"), JSON.stringify(manifest, null, 2));
    const digest = createHash("sha256")
      .update(readFileSync(join(BUNDLE, installers[0])))
      .digest("hex");
    writeFileSync(join(BUNDLE, "SHA256SUMS"), `${digest}  ${installers[0]}\n`);
  },
  notes() {
    writeFileSync("notes.md", notes());
  },
};

const [name, ...args] = process.argv.slice(2);
if (!Object.hasOwn(commands, name)) throw new Error(`Unknown command: ${name}`);
commands[name](...args);
