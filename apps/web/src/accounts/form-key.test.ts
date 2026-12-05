import assert from "node:assert/strict";
import { test } from "node:test";
import type { AccountView } from "../generated/AccountView.ts";
import { formKey, savedFields } from "./form-key.ts";

const account = {
  id: "a1",
  name: "main",
  server: null,
  login: { type: "Password", username: "pilot" },
  options: { connectOnLaunch: false, startOnConnect: false, record: false },
  proxy: null,
  profile: "default",
  status: "offline",
  group: null,
} as unknown as AccountView;

void test("an added account rebuilds the form once it arrives", () => {
  const before = formKey("a1", 0, savedFields(undefined), null);
  assert.notEqual(formKey("a1", 0, savedFields(account), null), before);
});

void test("a saved proxy rebuilds the form when it arrives after the save returned", () => {
  const afterSave = formKey("a1", 1, savedFields(account), null);
  const proxy = {
    kind: "SOCKS5",
    host: "1.2.3.4",
    port: 1080,
    username: "",
    hasPassword: false,
    enabled: true,
  };
  const arrived = { ...account, proxy } as AccountView;
  assert.notEqual(formKey("a1", 1, savedFields(arrived), null), afterSave);
});

void test("status changes and unsaved edits keep the form", () => {
  const saved = savedFields(account);
  const key = formKey("a1", 0, saved, null);
  const online = { ...account, status: "online", problem: null } as AccountView;
  assert.equal(formKey("a1", 0, savedFields(online), null), key);
  const renamed = savedFields({ ...account, name: "other" });
  assert.equal(formKey("a1", 0, renamed, saved), key);
});
