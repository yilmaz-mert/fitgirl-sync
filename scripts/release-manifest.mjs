#!/usr/bin/env node
/**
 * `fitgirl-sync.json`, by which another program finds and checks a new release (docs/contract.md, "Releases").
 *
 *   node scripts/release-manifest.mjs write <tag> <folder>
 *     Describes the release files in <folder>.
 *   node scripts/release-manifest.mjs check <tag> <folder>
 *     After the signing: the signature is by the key of release.pub, for this file and version, and the
 *     files are the ones described. To be run before anything is published.
 *
 * It never signs and never sees the private key: that is a step of its own in release.yml.
 */
import { createHash, createPublicKey, verify } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const RELEASES = "https://github.com/yilmaz-mert/fitgirl-sync/releases/download";
export const MANIFEST = "fitgirl-sync.json";

/** Goes up only with a change that breaks a program written for docs/contract.md as it was. */
export const CONTRACT = 1;

const PROGRAM = { name: "fitgirl-sync.exe", file: "fitgirl-sync-x86_64-pc-windows-msvc.exe" };
const LICENCES = ["THIRD-PARTY-LICENSES.txt", "RUST-STANDARD-LIBRARY-LICENSES.html"].map((name) => ({ name, file: name }));

/** Plain `x.y.z`, from [package] of Cargo.toml. */
export function packageVersion(cargoToml) {
  const section = cargoToml.split(/^(?=\[)/m).find((part) => part.startsWith("[package]")) ?? "";
  const version = /^version\s*=\s*"([^"]*)"/m.exec(section)?.[1] ?? "";
  if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(version)) throw new Error(`the version "${version}" is not x.y.z`);
  return version;
}

/** `read` gives the bytes of a file of the release. */
export function manifest({ version, read }) {
  const describe = ({ name, file }) => {
    const bytes = read(file);
    if (bytes.length === 0) throw new Error(`${file} is empty`);
    const sha256 = createHash("sha256").update(bytes).digest("hex");
    return { name, url: `${RELEASES}/v${version}/${file}`, sha256, size: bytes.length };
  };
  const content = { contract: CONTRACT, version, program: describe(PROGRAM), licences: LICENCES.map(describe) };
  return Buffer.from(`${JSON.stringify(content, null, 2)}\n`);
}

/** Tauri writes the text of minisign in base64 once more. */
function lines(file) {
  return Buffer.from(file.trim(), "base64").toString("utf8").split("\n");
}

function parsePublicKey(file) {
  const key = Buffer.from(lines(file)[1] ?? "", "base64");
  if (key.length !== 42 || key.toString("latin1", 0, 2) !== "Ed") throw new Error("not a public key of minisign");
  const x = key.subarray(10).toString("base64url");
  return { id: key.subarray(2, 10), key: createPublicKey({ key: { kty: "OKP", crv: "Ed25519", x }, format: "jwk" }) };
}

function parseSignature(file) {
  const [, first = "", second = "", global = ""] = lines(file);
  const bytes = Buffer.from(first, "base64");
  const prefix = "trusted comment: ";
  // "ED": not the file is signed, but its BLAKE2b-512.
  if (bytes.length !== 74 || bytes.toString("latin1", 0, 2) !== "ED" || !second.startsWith(prefix)) {
    throw new Error("not a signature of minisign");
  }
  const comment = second.slice(prefix.length);
  return { id: bytes.subarray(2, 10), signature: bytes.subarray(10), comment, global: Buffer.from(global, "base64") };
}

/** Throws unless `signature` is one of `bytes` by `publicKey`, made for this file name and version. */
export function verifySignature({ bytes, signature, publicKey, file, version }) {
  const trusted = parsePublicKey(publicKey);
  const signed = parseSignature(signature);
  if (!signed.id.equals(trusted.id)) throw new Error("signed with another key than that of release.pub");
  const digest = createHash("blake2b512").update(bytes).digest();
  if (!verify(null, digest, trusted.key, signed.signature)) throw new Error(`the signature is not one of this ${file}`);
  const all = Buffer.concat([signed.signature, Buffer.from(signed.comment)]);
  if (!verify(null, all, trusted.key, signed.global)) throw new Error("the comment of the signature was changed");
  const fields = signed.comment.split("\t");
  for (const field of [`file:${file}`, `version:${version}`]) {
    if (!fields.includes(field)) throw new Error(`the signature is not for ${field}`);
  }
}

/** Throws unless the signed manifest and the files beside it are what a release of `version` has to be. */
export function check({ version, publicKey, read }) {
  const bytes = read(MANIFEST);
  verifySignature({ bytes, signature: read(`${MANIFEST}.sig`).toString("utf8"), publicKey, file: MANIFEST, version });
  if (!bytes.equals(manifest({ version, read }))) throw new Error(`${MANIFEST} does not describe these files`);
}

function main([command, tag, folder, ...rest]) {
  if (!["write", "check"].includes(command) || !tag || !folder || rest.length > 0) {
    throw new Error("usage: release-manifest.mjs write|check <tag> <folder>");
  }
  const own = (path) => readFileSync(join(ROOT, path), "utf8");
  const read = (file) => readFileSync(join(folder, file));
  const version = packageVersion(own("Cargo.toml"));
  if (tag !== `v${version}`) throw new Error(`the tag is ${tag}, but Cargo.toml says ${version}`);
  if (command === "write") writeFileSync(join(folder, MANIFEST), manifest({ version, read }));
  else check({ version, publicKey: own("release.pub"), read });
  console.log(`${command} ${MANIFEST} ${version}: done`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(`release-manifest: ${error instanceof Error ? error.message : error}`);
    process.exit(1);
  }
}
