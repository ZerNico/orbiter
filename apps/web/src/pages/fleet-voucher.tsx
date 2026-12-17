// Redeem voucher, from the Fleet: one code on every account in the game, then each account's
// answer.

import { Dialog, DialogBackdrop, DialogClose, DialogContent } from "@ui-sdk/react/dialog";
import { Input } from "@ui-sdk/react/input";
import { useState } from "react";
import { call } from "../client";
import type { VoucherOutcome } from "../generated/VoucherOutcome";
import { Button, buttonClass } from "../ui/button";
import { DialogHeader, dialogBody, dialogFooter, FormRow, formGrid, Result } from "../ui/dialog";
import { errorText } from "../ui/attempt";
import { backdrop, dialog, input } from "../ui/styles";

/** `3/5 redeemed CODE: 2 ALREADY_USED`: how many took it, then the others by verdict. */
export function summary(code: string, outcomes: VoucherOutcome[]) {
  const others = new Map<string, number>();
  for (const o of outcomes) {
    if (o.redeemed) continue;
    const verdict = o.answer.split(":")[0] ?? o.answer;
    others.set(verdict, (others.get(verdict) ?? 0) + 1);
  }
  const redeemed = outcomes.filter((o) => o.redeemed).length;
  const head = `${redeemed}/${outcomes.length} redeemed ${code}`;
  const rest = [...others].map(([verdict, n]) => `${n} ${verdict}`).join(", ");
  return rest ? `${head}: ${rest}` : head;
}

export function RedeemVoucherDialog({
  open,
  setOpen,
  inGame,
}: {
  open: boolean;
  setOpen: (open: boolean) => void;
  /** How many accounts are in the game. */
  inGame: number;
}) {
  const [code, setCode] = useState("");
  const [note, setNote] = useState<{ ok: boolean | null; text: string } | null>(null);
  const [outcomes, setOutcomes] = useState<VoucherOutcome[]>([]);
  const [busy, setBusy] = useState(false);

  async function redeem() {
    const typed = code.trim();
    if (busy) return;
    if (!typed) return setNote({ ok: false, text: "Type a voucher code" });
    setBusy(true);
    setOutcomes([]);
    setNote({ ok: null, text: `Redeeming ${typed}…` });
    try {
      const reply = await call({ type: "RedeemVoucherAll", code: typed });
      setOutcomes(reply.outcomes);
      setNote({
        ok: reply.outcomes.some((o) => o.redeemed),
        text: summary(typed, reply.outcomes),
      });
    } catch (e) {
      setNote({ ok: false, text: errorText(e) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) {
          setNote(null);
          setOutcomes([]);
        }
      }}
    >
      <DialogBackdrop className={backdrop} />
      <DialogContent className={`${dialog} w-[min(30rem,calc(100vw-2rem))]`}>
        <DialogHeader>Redeem voucher</DialogHeader>
        <form
          className="contents"
          onSubmit={(e) => {
            e.preventDefault();
            void redeem();
          }}
        >
          <div className={dialogBody}>
            <div className={formGrid}>
              <FormRow label="Code:">
                <Input
                  className={input}
                  autoComplete="off"
                  spellCheck={false}
                  value={code}
                  onValueChange={setCode}
                />
              </FormRow>
              <p className="col-start-2 text-xs text-muted">
                On all {inGame} {inGame === 1 ? "account" : "accounts"} in the game
              </p>
              {note && <Result ok={note.ok}>{note.text}</Result>}
            </div>
            {outcomes.length > 0 && (
              <ul className="flex max-h-60 flex-col gap-0.5 overflow-y-auto rounded-md border border-line p-2 text-xs">
                {outcomes.map((o, i) => (
                  <li key={i} className={o.redeemed ? "text-ok" : "text-muted"}>
                    <span className="font-medium text-fg">{o.account}</span>: {o.answer}
                  </li>
                ))}
              </ul>
            )}
          </div>
          <div className={dialogFooter}>
            <DialogClose className={buttonClass()}>Close</DialogClose>
            <Button variant="primary" disabled={inGame === 0} onClick={() => redeem()}>
              Redeem
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}
