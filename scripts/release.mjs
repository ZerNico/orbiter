// Prepares a release on main: `pnpm release 0.2.0` sets the workspace's version in Cargo.toml
// (the one every crate and the desktop app use), commits it and tags the commit `v0.2.0`. Pushing
// the tag starts `.github/workflows/release.yaml`.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const ROOT = fileURLToPath(new URL("..", import.meta.url));
const MANIFEST = `${ROOT}Cargo.toml`;

function fail(message) {
  console.error(message);
  process.exit(1);
}

const run = (command, ...args) =>
  execFileSync(command, args, { cwd: ROOT, encoding: "utf8" }).trim();

const version = process.argv[2]?.replace(/^v/, "");
if (!version || !/^\d+\.\d+\.\d+$/.test(version)) fail("Usage: pnpm release <major.minor.patch>");
const tag = `v${version}`;

if (run("git", "branch", "--show-current") !== "main") fail("Releases are tagged on main.");
if (run("git", "status", "--porcelain")) fail("Commit or stash your changes first.");
if (run("git", "tag", "--list", tag)) fail(`${tag} exists already.`);

const text = readFileSync(MANIFEST, "utf8");
const current = text.match(/^version = "(.*)"$/m)?.[1];
if (!current) fail("Cargo.toml has no workspace version.");
if (current === version) fail(`The workspace is at ${version} already.`);
// Only the version line changes, so the file keeps its formatting.
writeFileSync(MANIFEST, text.replace(`version = "${current}"`, `version = "${version}"`));
// Cargo.lock records the workspace crates' versions too. The metadata itself isn't needed (and is
// too large for a captured output).
execFileSync("cargo", ["metadata", "--format-version", "1", "--quiet"], {
  cwd: ROOT,
  stdio: "ignore",
});

run("git", "add", "Cargo.toml", "Cargo.lock");
run("git", "commit", "--message", `chore(release): ${tag}`);
run("git", "tag", "--annotate", tag, "--message", tag);
console.log(`Tagged ${tag}. Push it to build the draft release:\n  git push origin main ${tag}`);
