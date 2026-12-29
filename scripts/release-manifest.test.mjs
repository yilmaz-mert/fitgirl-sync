import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { CONTRACT, MANIFEST, check, manifest, packageVersion } from "./release-manifest.mjs";

const own = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const PROGRAM = "fitgirl-sync-x86_64-pc-windows-msvc.exe";
const FILES = { [PROGRAM]: "a program", "THIRD-PARTY-LICENSES.txt": "a", "RUST-STANDARD-LIBRARY-LICENSES.html": "b" };
const version = "1.2.3";
const reader = (files) => (name) => {
  if (!(name in files)) throw new Error(`no ${name}`);
  return Buffer.from(files[name]);
};

/** A key and signatures in the form `tauri signer` writes. */
function signer() {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const id = Buffer.from("12345678");
  const x = Buffer.from(publicKey.export({ format: "jwk" }).x, "base64url");
  const twice = (...lines) => Buffer.from(lines.join("\n")).toString("base64");
  return {
    publicKey: twice("untrusted comment: key", Buffer.concat([Buffer.from("Ed"), id, x]).toString("base64")),
    sign(bytes, comment = `timestamp:1\tfile:${MANIFEST}\tversion:${version}`) {
      const signature = sign(null, createHash("blake2b512").update(bytes).digest(), privateKey);
      const global = sign(null, Buffer.concat([signature, Buffer.from(comment)]), privateKey);
      const first = Buffer.concat([Buffer.from("ED"), id, signature]).toString("base64");
      return twice("untrusted comment: signature", first, `trusted comment: ${comment}`, global.toString("base64"));
    },
  };
}

test("a signed release passes, anything else does not", () => {
  const key = signer();
  const bytes = manifest({ version, read: reader(FILES) });
  const released = { ...FILES, [MANIFEST]: bytes, [`${MANIFEST}.sig`]: key.sign(bytes) };
  const checked = (files, other = {}) =>
    check({ version, publicKey: key.publicKey, read: reader({ ...released, ...files }), ...other });
  checked({});
  assert.throws(() => checked({ [PROGRAM]: "another program" }), /does not describe these files/);
  assert.throws(() => checked({ [MANIFEST]: "{}" }), /the signature is not one of this/);
  assert.throws(() => checked({}, { publicKey: signer().publicKey }), /the signature is not one of this/);
  assert.throws(() => checked({}, { version: "1.2.4" }), /not for version:1\.2\.4/);
  assert.throws(() => checked({ [`${MANIFEST}.sig`]: key.sign(bytes, "file:other.json") }), /not for file/);
  assert.throws(() => checked({ [`${MANIFEST}.sig`]: "" }), /not a signature/);
});

test("the manifest names the files of its own release", () => {
  const { program, licences, contract } = JSON.parse(manifest({ version, read: reader(FILES) }));
  assert.equal(program.url, `https://github.com/yilmaz-mert/fitgirl-sync/releases/download/v1.2.3/${PROGRAM}`);
  assert.deepEqual([program.name, program.size, licences.length, contract], ["fitgirl-sync.exe", 9, 2, CONTRACT]);
  assert.throws(() => manifest({ version, read: reader({ ...FILES, [PROGRAM]: "" }) }), /is empty/);
});

test("this repository can be released", () => {
  packageVersion(own("Cargo.toml"));
  for (const wrong of ["1.2", "1.2.3-rc.1", "v1.2.3"]) {
    assert.throws(() => packageVersion(`[package]\nversion = "${wrong}"\n`), /not x\.y\.z/);
  }
  assert.ok(own("docs/contract.md").includes(`\`contract\` is \`${CONTRACT}\``), "the document names the same contract");
});
