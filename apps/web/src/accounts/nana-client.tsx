// NaNaClient, the third-party game client each account's Watch opens on its session: where it is
// and its licence key, for every account (beside the Captcha solver, in the Accounts window).

import { Dialog, DialogBackdrop, DialogClose, DialogContent } from "@ui-sdk/react/dialog";
import { Input } from "@ui-sdk/react/input";
import { ArrowUpRightIcon } from "lucide-react";
import { useState } from "react";
import { call, useClient } from "../client";
import { Button, buttonClass } from "../ui/button";
import { DialogHeader, dialogBody, dialogFooter, FormRow, formGrid, Result } from "../ui/dialog";
import { backdrop, dialog, input } from "../ui/styles";
import { errorText } from "../ui/attempt";
import { useCall } from "../ui/call";

/** Opened from the Accounts window's Tools menu. */
export function NanaClientDialog({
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
        <DialogHeader>NaNaClient</DialogHeader>
        <Form onSaved={() => setOpen(false)} />
      </DialogContent>
    </Dialog>
  );
}

function Form({ onSaved }: { onSaved: () => void }) {
  const nana = useClient((s) => s.nana);
  const [path, setPath] = useState(nana.path);
  const [key, setKey] = useState("");
  const [failed, setFailed] = useState<string | null>(null);
  // This machine's download, asked for once the dialog opens; a string if that failed.
  const asked = useCall(() => call({ type: "NanaDownload" }), []);
  const download = asked.error === undefined ? (asked.data ?? null) : errorText(asked.error);

  async function save() {
    try {
      await call({ type: "SaveNana", path, key: key === "" ? null : key });
      onSaved();
    } catch (err) {
      setFailed(errorText(err));
    }
  }

  return (
    <>
      <div className={`${dialogBody} ${formGrid}`}>
        <FormRow label="Client path">
          <Input
            className={`${input} min-w-0 flex-1 font-mono text-xs`}
            value={path}
            onValueChange={setPath}
            placeholder="…/NaNaClient.exe or …/DarkOrbit.app"
            spellCheck={false}
          />
          {typeof download === "object" && download && (
            <a
              href={download.url}
              target="_blank"
              rel="noreferrer"
              title="Download"
              aria-label={`Download ${download.version}`}
              className={`${buttonClass("default", "lg")} tabular-nums`}
            >
              {download.version}
              <ArrowUpRightIcon aria-hidden="true" />
            </a>
          )}
        </FormRow>
        {typeof download === "string" && <Result ok={false}>Download: {download}</Result>}
        <FormRow label="Key">
          <Input
            className={input}
            type="password"
            value={key}
            onValueChange={setKey}
            autoComplete="off"
            placeholder={nana.hasKey ? "Saved" : "XXXX-XXXX-XXXX-XXXX"}
          />
        </FormRow>
        {failed && <Result ok={false}>{failed}</Result>}
      </div>
      <div className={dialogFooter}>
        <DialogClose className={buttonClass()}>Cancel</DialogClose>
        <Button variant="primary" onClick={() => save()}>
          Save
        </Button>
      </div>
    </>
  );
}
