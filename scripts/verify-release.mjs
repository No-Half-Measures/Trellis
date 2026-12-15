import assert from "node:assert/strict";
import { createHash, verify } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const tag = process.argv[2];
const version = tag.slice(1);
const name = `Trellis_${version}_x64-setup.exe`;
const read = (file) => readFileSync(join("target/release/bundle/nsis", file));
const manifest = JSON.parse(read("latest.json"));
assert.equal(manifest.version, version);
const { url, signature } = manifest.platforms["windows-x86_64"];
assert.equal(
  url,
  `https://github.com/${process.env.GITHUB_REPOSITORY}/releases/download/${tag}/${name}`,
);
const installer = read(name);
const hash = createHash("sha256").update(installer).digest("hex");
assert.equal(read("SHA256SUMS").toString().trim(), `${hash}  ${name}`);

// Tauri wraps Minisign's text files in base64. The binary packets start
// with a two-byte algorithm and an eight-byte key ID.
const decode = (value) => Buffer.from(value, "base64");
const lines = (value) => decode(value).toString().split(/\r?\n/);
const key = decode(lines(process.env.UPDATER_PUBKEY)[1]);
const [, encoded, comment, global] = lines(signature);
const packet = decode(encoded);
assert.deepEqual(packet.subarray(2, 10), key.subarray(2, 10));
const publicKey = {
  format: "jwk",
  key: { kty: "OKP", crv: "Ed25519", x: key.subarray(10).toString("base64url") },
};
const algorithm = packet.toString("ascii", 0, 2);
assert.ok(algorithm === "Ed" || algorithm === "ED");
const payload =
  algorithm === "ED" ? createHash("blake2b512").update(installer).digest() : installer;
const sig = packet.subarray(10);
assert.ok(verify(null, payload, publicKey, sig), "Invalid installer signature");
assert.match(comment, /^trusted comment: /);
const signedComment = Buffer.concat([sig, Buffer.from(comment.slice("trusted comment: ".length))]);
assert.ok(verify(null, signedComment, publicKey, decode(global)), "Invalid trusted comment");
console.log(`Verified ${name} (SHA-256 ${hash})`);
