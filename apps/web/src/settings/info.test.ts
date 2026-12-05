import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { INFO } from "./info.ts";

void test("every info text is shown somewhere, without an em dash", () => {
  const src = new URL("..", import.meta.url);
  const code = readdirSync(src, { recursive: true, encoding: "utf8" })
    .filter((f) => f.endsWith(".tsx"))
    .map((f) => readFileSync(new URL(f, src), "utf8"))
    .join("\n");
  const unused = Object.keys(INFO).filter((key) => !code.includes(`"${key}"`));
  assert.deepEqual(unused, []);
  const texts: Record<string, string> = INFO;
  const dashed = Object.entries(texts).filter(([, text]) => text.includes("\u2014"));
  assert.deepEqual(dashed, []);
});
