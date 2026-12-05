import assert from "node:assert/strict";
import { test } from "node:test";
import { clean, dedupe, search, type Entry } from "./search.ts";

const entry = (
  label: string,
  section = "",
  pageLabel = "General",
  kind: Entry["kind"] = "field",
): Entry => ({ page: pageLabel.toLowerCase(), pageLabel, section, label, kind });

const entries = [
  entry("General", "", "General", "page"),
  entry("Safety", "", "General", "section"),
  entry("Repair when HP below", "Safety"),
  entry("Run config", "Ship config per activity"),
  entry("Roam config", "Ship config per activity"),
  entry("Box table", "", "Collect", "section"),
  entry("Collect radius", "Collecting", "Collect"),
  entry("Pet gear", "", "P.E.T."),
  entry("Auto repair", "Repair", "P.E.T."),
];

const labels = (q: string) => search(entries, q).map((e) => e.label);

void test("every word must be somewhere in the label, section or page, case aside", () => {
  assert.deepEqual(labels("repair"), ["Repair when HP below", "Auto repair"]);
  assert.deepEqual(labels("REPAIR hp"), ["Repair when HP below"]);
  assert.deepEqual(labels("safety"), ["Safety", "Repair when HP below"]);
  assert.deepEqual(labels("nothing like it"), []);
  assert.deepEqual(labels("   "), []);
});

void test("the label's own match first: whole, its start, a word's start, inside it", () => {
  assert.deepEqual(labels("run config"), ["Run config"]);
  assert.deepEqual(labels("config"), ["Run config", "Roam config"]);
  assert.deepEqual(labels("collect"), ["Collect radius", "Box table"]);
  assert.deepEqual(labels("p.e.t."), ["Pet gear", "Auto repair"]);
});

void test("labels are cleaned and repeats dropped", () => {
  assert.equal(clean("  Repair \n when  HP "), "Repair when HP");
  const twice = dedupe([entry("A"), entry("A"), entry("A", "Other"), entry("")]);
  assert.deepEqual(
    twice.map((e) => [e.label, e.section]),
    [
      ["A", ""],
      ["A", "Other"],
    ],
  );
});

void test("a setting is found by its info text too, after those found by a name", () => {
  const withInfo = [
    ...entries,
    {
      ...entry("Revive at base after deaths", "Safety"),
      info: "revive at base to escape whoever is camping",
    },
  ];
  const found = (q: string) => search(withInfo, q).map((e) => e.label);
  assert.deepEqual(found("camping"), ["Revive at base after deaths"]);
  assert.deepEqual(found("safety camping"), ["Revive at base after deaths"]);
  assert.deepEqual(found("base escape"), ["Revive at base after deaths"]);
  assert.deepEqual(found("revive"), ["Revive at base after deaths"]);
});
