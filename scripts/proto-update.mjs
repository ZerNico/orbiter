// Pins a new protocol spec, and the data Orbiter takes from the client: `pnpm proto:update
// [source]`.
//
//   (nothing)        the current client: its version from DarkOrbit's update server, and the
//                    files the extractor reads downloaded from there
//   <client folder>  read from that client by `orbiter-protocol extract` and `data`
//   <spec .json>     that file (the spec only)
//
// It writes the NPC and map names, the maps' scales and the NPCs' maps (`crates/server/src/game/data/`, from the
// client's game.xml, maps-config.xml and spacemap-config.xml), then `crates/protocol/spec/` and its NOTICE, and builds and tests the protocol crate
// with the new spec; if that fails, the old spec is put back.
import { spawnSync } from "node:child_process";
import { mkdir, mkdtemp, readFile, readdir, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = fileURLToPath(new URL("..", import.meta.url));
const DIR = join(ROOT, "crates/protocol/spec");
/// Where the official launcher looks for updates (its `update.ini`), and what it reads there.
const UPDATES = "https://alicdn-oss-prod.darkorbit.com/";
const CLIENT_FILES = [
  "GameAssembly.dll",
  "DarkOrbit_Data/il2cpp_data/Metadata/global-metadata.dat",
  "DarkOrbit_Data/StreamingAssets/aa/BuildTarget/xml_assets_all.bundle",
];
const DATA = join(ROOT, "crates/server/src/game/data");
const DATA_FILES = ["npc_names.json", "map_names.json", "map_scales.json", "npc_spawns.json"].map(
  (file) => join(DATA, file),
);

const fail = (message) => {
  console.error(message);
  process.exit(1);
};

const run = (command, args) =>
  spawnSync(command, args, { cwd: ROOT, stdio: "inherit" }).status === 0;

/** Writes the NPC and map names and the NPCs' maps from a client folder's XML files. */
const data = (client) => {
  const args = ["run", "-q", "-p", "orbiter-protocol-tool", "--", "data", client, DATA];
  if (!run("cargo", args)) fail(`reading the XML files of ${client} failed`);
  if (!run("pnpm", ["exec", "oxfmt", ...DATA_FILES])) fail("formatting the data failed");
  console.log(`Wrote the NPC and map names and the NPCs' maps from ${basename(client)}.`);
};

/** Runs the extractor on a client folder. */
const extract = async (client, from) => {
  data(client);
  const out = join(await mkdtemp(join(tmpdir(), "orbiter-spec-")), "spec.json");
  const args = ["run", "-q", "-p", "orbiter-protocol-tool", "--", "extract", client, "-o", out];
  if (!run("cargo", args)) fail(`extracting the protocol from ${client} failed`);
  return { text: await readFile(out, "utf8"), from, origin: "client" };
};

/** Downloads what the extractor reads of the current client, as the launcher would. */
const download = async () => {
  const get = async (path) => {
    const response = await fetch(UPDATES + path);
    if (!response.ok) fail(`DarkOrbit's update server answered ${response.status} for ${path}`);
    return response;
  };
  const version = (await (await get("vc/current.txt")).text()).trim();
  if (!/^[\d.]+$/.test(version)) fail(`the update server names an odd version: ${version}`);
  const name = `DarkOrbit_Version${version}`;
  const dir = join(await mkdtemp(join(tmpdir(), "orbiter-client-")), name);
  for (const file of CLIENT_FILES) {
    console.log(`Downloading ${file} of client ${version}…`);
    const body = Buffer.from(await (await get(`release/${name}/${file}`)).arrayBuffer());
    await mkdir(join(dir, file, ".."), { recursive: true });
    await writeFile(join(dir, file), body);
  }
  return extract(dir, name);
};

const source = async (arg) => {
  if (!arg) return download();
  const info = await stat(arg).catch(() => fail(`${arg} doesn't exist`));
  if (info.isDirectory()) return extract(arg, basename(arg));
  return { text: await readFile(arg, "utf8"), from: basename(arg), origin: "file" };
};

const notice = (file, { from, origin }, hash) => {
  const regenerate = "Regenerate with `pnpm proto:update`; see the README's Game protocol section.";
  if (origin === "client") {
    return `\`${file}\` is the protocol spec of the DarkOrbit client ${from} (protocol hash
${hash}), read from the client's \`GameAssembly.dll\` and \`global-metadata.dat\` by
\`orbiter-protocol extract\` (\`crates/protocol-tool\`). ${regenerate}
`;
  }
  return `\`${file}\` is the protocol spec (protocol hash ${hash}) copied from \`${from}\`.
${regenerate}
`;
};

const picked = await source(process.argv[2]);
let spec;
try {
  spec = JSON.parse(picked.text);
} catch (error) {
  fail(`${picked.from} is not JSON: ${error.message}`);
}
const hash = spec.hash;
if (typeof hash !== "string" || !/^[0-9a-f]{32}$/.test(hash)) {
  fail(`${picked.from} has no protocol hash`);
}
const messages = Object.keys(spec).filter((key) => key.includes("#") && !key.startsWith("Enums#"));
if (!messages.length) fail(`${picked.from} has no messages`);

// What's pinned now, to compare and to put back.
const old = {};
for (const entry of await readdir(DIR)) old[entry] = await readFile(join(DIR, entry), "utf8");
const name = `darkorbit-protocol-${hash.slice(0, 8)}.json`;
const text = picked.text.endsWith("\n") ? picked.text : `${picked.text}\n`;
const noticeText = notice(name, picked, hash);
// The pinned file is formatted, so compare what it says, not how.
const same = (a) => a !== undefined && JSON.stringify(JSON.parse(a)) === JSON.stringify(spec);
if (same(old[name]) && old.NOTICE === noticeText) {
  console.log(`Protocol ${hash} from ${picked.from} is already pinned; see git for the names.`);
  process.exit(0);
}

const pin = async (files) => {
  for (const entry of await readdir(DIR)) await rm(join(DIR, entry));
  for (const [file, content] of Object.entries(files)) await writeFile(join(DIR, file), content);
};
await pin({ [name]: text, NOTICE: noticeText });
// As `pnpm fmt` would, so `pnpm check` passes.
if (!run("pnpm", ["exec", "oxfmt", join(DIR, name)])) fail("formatting the spec failed");
console.log(`Pinned protocol ${hash} (from ${picked.from}, ${messages.length} messages).`);

if (!run("cargo", ["test", "-q", "-p", "orbiter-protocol"])) {
  await pin(old);
  fail("The protocol crate fails with this spec, so the old one is back. See the errors above.");
}
if (!run("cargo", ["check", "-q", "-p", "orbiter-server", "--all-targets"])) {
  fail(
    "The new spec is pinned, but messages Orbiter uses changed: fix the errors above, then run `pnpm check`.",
  );
}
console.log(
  `Done. Commit crates/protocol/spec/${name}, its NOTICE and the data in crates/server/src/game/data.`,
);
