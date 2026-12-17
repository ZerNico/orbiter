// The Account backup dialog: one backup file of every account with a saved password, each with
// its proxy and group, sealed with a password. Restore opens a file and brings back the groups
// ticked: missing accounts added, existing ones updated, nothing removed.

import { Dialog, DialogBackdrop, DialogClose, DialogContent } from "@ui-sdk/react/dialog";
import { FileInput, FileInputTrigger } from "@ui-sdk/react/file-input";
import { Input } from "@ui-sdk/react/input";
import { useState } from "react";
import { call, useAccounts } from "../client";
import type { BackupGroup } from "../generated/BackupGroup";
import { Button, buttonClass } from "../ui/button";
import { Checkbox } from "../ui/checkbox";
import { DialogHeader, dialogBody, dialogFooter, FormRow, formGrid, Result } from "../ui/dialog";
import { backdrop, dialog, input } from "../ui/styles";
import { errorText } from "../ui/attempt";
import { withItem } from "../ui/list";
import { Swatch } from "./groups";

const MIN_PASSWORD = 10;

/** What the last step said: `ok` null while it runs. */
type Note = { ok: boolean | null; text: string };
const failed = (text: string): Note => ({ ok: false, text });
const plural = (n: number) => `${n} ${n === 1 ? "account" : "accounts"}`;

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

function Save() {
  const saveable = useAccounts().filter((a) => a.login.type === "Password").length;
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const [note, setNote] = useState<Note | null>(null);

  if (saveable === 0) {
    return <p className="text-muted">Nothing to save: no account here has a saved password.</p>;
  }

  async function save() {
    if (password.length < MIN_PASSWORD) return setNote(failed("Use at least 10 characters."));
    if (password !== again) return setNote(failed("The two passwords differ."));
    setNote({ ok: null, text: "Saving…" });
    try {
      const { file, accounts } = await call({ type: "ExportAccounts", password });
      const link = document.createElement("a");
      link.href = URL.createObjectURL(new Blob([file], { type: "application/json" }));
      link.download = `orbiter-accounts-${new Date().toISOString().slice(0, 10)}.json`;
      link.click();
      URL.revokeObjectURL(link.href);
      setNote({ ok: true, text: `Saved ${plural(accounts)}.` });
      setPassword("");
      setAgain("");
    } catch (e) {
      setNote(failed(errorText(e)));
    }
  }

  return (
    <section className="flex flex-col gap-2">
      <h3 className="text-xs font-semibold text-muted">Save</h3>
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
          Save {plural(saveable)}
        </Button>
      </div>
    </section>
  );
}

function Restore() {
  const [files, setFiles] = useState<File[]>([]);
  const [password, setPassword] = useState("");
  // The file's text and groups once opened.
  const [opened, setOpened] = useState<{ text: string; groups: BackupGroup[] } | null>(null);
  const [ticked, setTicked] = useState<string[]>([]);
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
      setOpened({ text, groups: reply.groups });
      setTicked(reply.groups.map((g) => g.key));
      setNote(null);
    } catch (e) {
      setNote(failed(errorText(e)));
    }
  }

  async function restore() {
    if (!opened) return;
    if (ticked.length === 0) return setNote(failed("Tick at least one group."));
    setNote({ ok: null, text: "Restoring…" });
    try {
      const done = await call({
        type: "ImportAccounts",
        file: opened.text,
        password,
        groups: ticked,
      });
      setOpened(null);
      setPassword("");
      const skipped =
        done.skipped.length > 0 ? ` Skipped, not offline: ${done.skipped.join(", ")}.` : "";
      setNote({
        ok: true,
        text: `Added ${plural(done.added)}, updated ${done.updated}.${skipped}`,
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
          <div className="flex max-h-48 flex-col gap-1.5 overflow-y-auto rounded-md border border-line p-2">
            {opened.groups.map((g) => (
              <div key={g.key} className="flex flex-col">
                <Checkbox
                  checked={ticked.includes(g.key)}
                  onChange={(on) => setTicked(withItem(ticked, g.key, on))}
                >
                  <span className="flex items-center gap-1.5">
                    <Swatch colour={g.colour ?? undefined} />
                    {g.name} ({g.accounts.length})
                  </span>
                </Checkbox>
                <span className="truncate pl-6 text-xs text-muted" title={g.accounts.join(", ")}>
                  {g.accounts.join(", ")}
                </span>
              </div>
            ))}
          </div>
          <div className="flex flex-wrap items-center justify-end gap-2">
            <Button onClick={() => reset()}>Cancel</Button>
            <Button variant="primary" onClick={() => restore()}>
              Restore ticked groups
            </Button>
          </div>
        </>
      ) : (
        <div className="flex justify-end">
          <Button variant="primary" onClick={() => open()}>
            Restore…
          </Button>
        </div>
      )}
    </section>
  );
}
