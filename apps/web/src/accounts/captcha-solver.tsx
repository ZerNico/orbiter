// The Captcha Solver dialog (Tools → Captcha solver… in the Accounts window): who solves the
// captcha a login meets, for every account. Manual is the desktop app's window, so a server without
// a screen offers only YesCaptcha. YesCaptcha's API URL can point at a compatible self-hosted solver.

import { Dialog, DialogBackdrop, DialogClose, DialogContent } from "@ui-sdk/react/dialog";
import { Input } from "@ui-sdk/react/input";
import { ArrowUpRightIcon } from "lucide-react";
import { useState } from "react";
import { call, useClient } from "../client";
import type { CaptchaProvider } from "../generated/CaptchaProvider";
import { Button, buttonClass } from "../ui/button";
import { Checkbox } from "../ui/checkbox";
import { DialogHeader, dialogBody, dialogFooter, FormRow, formGrid, Result } from "../ui/dialog";
import { backdrop, dialog, input } from "../ui/styles";
import { errorText } from "../ui/attempt";
import { Picker } from "../ui/select";
import { num } from "../ui/format";

const NAMES: Record<CaptchaProvider, string> = {
  YesCaptcha: "YesCaptcha",
  Manual: "Manual (your browser)",
};

/** Opened from the Accounts window's Tools menu. */
export function CaptchaSolverDialog({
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
        <DialogHeader>Captcha Solver</DialogHeader>
        <Form onSaved={() => setOpen(false)} />
      </DialogContent>
    </Dialog>
  );
}

/** A check's or save's outcome: `ok` null while it runs. */
type Outcome = { ok: boolean | null; text: string };

function Form({ onSaved }: { onSaved: () => void }) {
  const captcha = useClient((s) => s.captcha);
  const offered: CaptchaProvider[] = captcha.manual ? ["YesCaptcha", "Manual"] : ["YesCaptcha"];
  const [enabled, setEnabled] = useState(captcha.enabled);
  const [provider, setProvider] = useState<CaptchaProvider>(
    offered.includes(captcha.provider) ? captcha.provider : "YesCaptcha",
  );
  const [key, setKey] = useState("");
  const [url, setUrl] = useState(captcha.apiUrl);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const keyless = provider === "Manual";
  const solver = url.trim() === "" ? NAMES[provider] : "Solver";
  const off = !enabled;

  async function test() {
    setOutcome({ ok: null, text: "Checking…" });
    try {
      const { balance } = await call({
        type: "TestCaptchaKey",
        apiKey: key === "" ? null : key,
        apiUrl: url,
      });
      setOutcome({
        ok: true,
        text:
          balance === null
            ? `${solver}: key accepted, no balance reported`
            : `${solver}: balance ${num(balance)}`,
      });
    } catch (err) {
      setOutcome({ ok: false, text: errorText(err) });
    }
  }

  async function save() {
    try {
      await call({
        type: "SaveCaptcha",
        enabled,
        provider,
        apiKey: key === "" ? null : key,
        apiUrl: url,
      });
      onSaved();
    } catch (err) {
      setOutcome({ ok: false, text: errorText(err) });
    }
  }

  return (
    <>
      <div className={`${dialogBody} ${formGrid}`}>
        <span />
        <Checkbox checked={enabled} onChange={setEnabled}>
          Solve captchas during login
        </Checkbox>
        <FormRow label="Provider">
          <Picker
            label="Provider"
            value={provider}
            options={offered}
            name={(p) => NAMES[p]}
            disabled={off}
            className={input}
            onChange={(next) => next && setProvider(next)}
          />
        </FormRow>
        {!keyless && (
          <>
            <FormRow label="API URL">
              <Input
                className={`${input} min-w-0 flex-1 disabled:opacity-50`}
                value={url}
                onValueChange={(value) => {
                  setUrl(value);
                  setOutcome(null);
                }}
                autoComplete="off"
                spellCheck={false}
                disabled={off}
                placeholder="https://api.yescaptcha.com"
              />
            </FormRow>
            <FormRow label="API key">
              <Input
                className={`${input} min-w-0 flex-1 disabled:opacity-50`}
                type="password"
                value={key}
                onValueChange={(value) => {
                  setKey(value);
                  setOutcome(null);
                }}
                autoComplete="off"
                disabled={off}
                placeholder={captcha.hasKey ? "Saved" : undefined}
              />
              <Button
                size="lg"
                disabled={off || (key === "" && !captcha.hasKey)}
                onClick={() => test()}
              >
                Test key
              </Button>
            </FormRow>
            {outcome && <Result ok={outcome.ok}>{outcome.text}</Result>}
          </>
        )}
        {keyless && outcome && <Result ok={outcome.ok}>{outcome.text}</Result>}
      </div>
      <div className={dialogFooter}>
        {!keyless && url.trim() === "" && (
          <a
            href="https://yescaptcha.com/"
            target="_blank"
            rel="noreferrer"
            className="mr-auto inline-flex items-center gap-1 text-xs text-muted underline underline-offset-2 hover:text-fg"
          >
            Register at yescaptcha.com
            <ArrowUpRightIcon aria-hidden="true" className="size-3" />
          </a>
        )}
        <DialogClose className={buttonClass()}>Cancel</DialogClose>
        <Button variant="primary" onClick={() => save()}>
          Save
        </Button>
      </div>
    </>
  );
}
