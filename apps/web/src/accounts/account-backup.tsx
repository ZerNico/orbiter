// The Account backup dialog: a set of accounts is a file. Save seals the ticked accounts (password
// logins) with a password; Restore opens a file, ticks its accounts and adds them or replaces the
// accounts here with them.

import { Dialog, DialogBackdrop, DialogClose, DialogContent } from "@ui-sdk/react/dialog";
import { FileInput, FileInputTrigger } from "@ui-sdk/react/file-input";
import { Input } from "@ui-sdk/react/input";
import { useState } from "react";
import { call, useClient } from "../client";
import type { BackupAccount } from "../generated/BackupAccount";
import { Button, buttonClass } from "../ui/button";
import { Checkbox } from "../ui/checkbox";
import { DialogHeader, dialogBody, dialogFooter, FormRow, formGrid, Result } from "../ui/dialog";
import { backdrop, dialog, input } from "../ui/styles";
import { confirmDelete } from "./actions";
import { errorText } from "../ui/attempt";
import { withItem } from "../ui/list";

const MIN_PASSWORD = 10;

/** What the last step said: `ok` null while it runs. */
type Note = { ok: boolean | null; text: string };
const failed = (text: string): Note => ({ ok: false, text });

/** Opened from the Accounts window's Tools menu. */
export function AccountBackupDialog({
  open,
  setOpen,
}: {
  open: boolean;
  setOpen: (open: boolean) => void;
}) {
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogBackdrop className={backdrop} />
      <DialogContent className={`${dialog} w-[min(26.25rem,calc(100vw-2rem))]`}>
        <DialogHeader>Account backup</DialogHeader>
        <div className={`${dialogBody} gap-4`}>
          <Save />
          <hr className="border-line" />
          <Restore />
        </div>
        <div className={dialogFooter}>
          <DialogClose className={buttonClass()}>Close</DialogClose>
        </div>
      </DialogContent>
    </Dialog>
  );
}

/** A tick for each item, with All / none above them. */
function Checklist({
  items,
  ticked,
  setTicked,
}: {
  items: { key: string; label: string }[];
  ticked: string[];
  setTicked: (ticked: string[]) => void;
}) {
  const all = items.every((i) => ticked.includes(i.key));
  return (
    <div className="flex max-h-40 flex-col gap-1 overflow-y-auto rounded-md border border-line p-2">
      <Checkbox checked={all} onChange={(on) => setTicked(on ? items.map((i) => i.key) : [])}>
        All / none
      </Checkbox>
      {items.map((i) => (
        <Checkbox
          key={i.key}
          checked={ticked.includes(i.key)}
          onChange={(on) => setTicked(withItem(ticked, i.key, on))}
        >
          {i.label}
        </Checkbox>
      ))}
    </div>
  );
}

function Save() {
  const { accounts } = useClient();
  const saveable = accounts.filter((a) => a.login.type === "Password");
  const [ticked, setTicked] = useState(() => saveable.map((a) => a.id));
  const [proxies, setProxies] = useState(false);
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const [note, setNote] = useState<Note | null>(null);

  if (saveable.length === 0) {
    return <p className="text-muted">Nothing to save: no account here has a saved password.</p>;
  }

  async function save() {
    const ids = saveable.map((a) => a.id).filter((id) => ticked.includes(id));
    if (ids.length === 0) return setNote(failed("Pick at least one account"));
    if (password.length < MIN_PASSWORD) return setNote(failed("Use at least 10 characters."));
    if (password !== again) return setNote(failed("The two passwords differ."));
    setNote({ ok: null, text: "Saving…" });
    try {
      const { file } = await call({ type: "ExportAccounts", ids, password, proxies });
      const link = document.createElement("a");
      link.href = URL.createObjectURL(new Blob([file], { type: "application/json" }));
      link.download = `orbiter-accounts-${new Date().toISOString().slice(0, 10)}.json`;
      link.click();
      URL.revokeObjectURL(link.href);
      setNote({
        ok: true,
        text: `Saved ${ids.length} ${ids.length === 1 ? "account" : "accounts"}.`,
      });
      setPassword("");
      setAgain("");
    } catch (e) {
      setNote(failed(errorText(e)));
    }
  }

  return (
    <section className="flex flex-col gap-2">
      <h3 className="text-xs font-semibold text-muted">Save</h3>
      <Checklist
        items={saveable.map((a) => ({ key: a.id, label: a.name }))}
        ticked={ticked}
        setTicked={setTicked}
      />
      <Checkbox checked={proxies} onChange={setProxies}>
        Include each account's proxy
      </Checkbox>
      <div className={formGrid}>
        <FormRow label="Password:">
          <Input
            className={input}
            type="password"
            autoComplete="new-password"
            value={password}
            onValueChange={setPassword}
          />
        </FormRow>
        <FormRow label="Again:">
          <Input
            className={input}
            type="password"
            autoComplete="new-password"
            value={again}
            onValueChange={setAgain}
          />
        </FormRow>
        {note && <Result ok={note.ok}>{note.text}</Result>}
      </div>
      <div className="flex justify-end">
        <Button variant="primary" onClick={() => save()}>
          Save
        </Button>
      </div>
    </section>
  );
}

function Restore() {
  const { accounts } = useClient();
  const [files, setFiles] = useState<File[]>([]);
  const [password, setPassword] = useState("");
  // The file's text and accounts once opened.
  const [opened, setOpened] = useState<{ text: string; accounts: BackupAccount[] } | null>(null);
  const [ticked, setTicked] = useState<string[]>([]);
  const [proxies, setProxies] = useState(false);
  const [note, setNote] = useState<Note | null>(null);

  function reset() {
    setOpened(null);
    setNote(null);
  }

  async function open() {
    const file = files[0];
    if (!file) return setNote(failed("Choose a file."));
    setNote({ ok: null, text: "Opening…" });
    try {
      const text = await file.text();
      const reply = await call({ type: "ReadBackup", file: text, password });
      setOpened({ text, accounts: reply.accounts });
      setTicked(reply.accounts.map((a) => a.name));
      setNote(null);
    } catch (e) {
      setNote(failed(errorText(e)));
    }
  }

  async function restore(replace: boolean) {
    if (!opened) return;
    if (ticked.length === 0) return setNote(failed("Pick at least one account"));
    const removed = accounts.filter((a) => !ticked.includes(a.name)).map((a) => a.name);
    if (replace && removed.length > 0) {
      const detail = "Replace my accounts removes them from this Orbiter. This can't be undone.";
      if (!(await confirmDelete({ name: removed.join(", "), detail }))) return;
    }
    setNote({ ok: null, text: "Restoring…" });
    try {
      const done = await call({
        type: "ImportAccounts",
        file: opened.text,
        password,
        names: ticked,
        replace,
        proxies,
      });
      const count = `${done.accounts} ${done.accounts === 1 ? "account" : "accounts"}`;
      setOpened(null);
      setPassword("");
      setNote({
        ok: true,
        text: `Restored ${count}.${done.proxies > 0 ? " A proxy applies from that account's next login." : ""}`,
      });
    } catch (e) {
      setNote(failed(errorText(e)));
    }
  }

  return (
    <section className="flex flex-col gap-2">
      <h3 className="text-xs font-semibold text-muted">Restore</h3>
      <FileInput
        accept={[".json", "application/json"]}
        value={files}
        onValueChange={(value) => {
          setFiles(value);
          reset();
        }}
      >
        {(state) => (
          <div className="flex items-center gap-2">
            <FileInputTrigger className={buttonClass()}>Choose file…</FileInputTrigger>
            <span className="truncate text-muted">{state.value[0]?.name ?? "No file"}</span>
          </div>
        )}
      </FileInput>
      <div className={formGrid}>
        <FormRow label="Password:">
          <Input
            className={input}
            type="password"
            autoComplete="off"
            value={password}
            onValueChange={(value) => {
              setPassword(value);
              reset();
            }}
          />
        </FormRow>
        {note && <Result ok={note.ok}>{note.text}</Result>}
      </div>
      {opened ? (
        <>
          <Checklist
            items={opened.accounts.map((a) => ({
              key: a.name,
              label: a.hasProxy ? `${a.name} (proxy)` : a.name,
            }))}
            ticked={ticked}
            setTicked={setTicked}
          />
          {opened.accounts.some((a) => a.hasProxy) && (
            <Checkbox checked={proxies} onChange={setProxies}>
              Restore proxies too
            </Checkbox>
          )}
          <div className="flex flex-wrap items-center justify-end gap-2">
            <Button onClick={() => reset()}>Cancel</Button>
            <Button onClick={() => restore(true)}>Replace my accounts</Button>
            <Button variant="primary" onClick={() => restore(false)}>
              Add to my accounts
            </Button>
          </div>
        </>
      ) : (
        <div className="flex justify-end">
          <Button variant="primary" onClick={() => open()}>
            Restore
          </Button>
        </div>
      )}
    </section>
  );
}
