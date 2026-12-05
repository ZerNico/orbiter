// The parts every dialog shares: a header with title and ✕, a body of label-left rows, a footer
// on the panel colour with the main button last; and the compact confirmation.

import {
  AlertDialogBackdrop,
  AlertDialogClose,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
} from "@ui-sdk/react/alert-dialog";
import { DialogClose, DialogTitle } from "@ui-sdk/react/dialog";
import { Field, FieldLabel } from "@ui-sdk/react/field";
import { CheckIcon, XIcon } from "lucide-react";
import type { ReactNode } from "react";
import { buttonClass } from "./button";
import { backdrop, confirmDialog } from "./styles";

export const dialogBody = "flex min-h-0 flex-col gap-3 overflow-y-auto p-4";

export const dialogFooter =
  "flex shrink-0 flex-wrap items-center justify-end gap-2 border-t border-line bg-panel px-4 py-3";

/** Label-left rows (`FormRow`s), as the Accounts window and Bot settings have them. */
export const formGrid = "grid grid-cols-[5.5rem_minmax(0,1fr)] items-center gap-x-3 gap-y-2";

/** A dialog's or window's header bar; `dialogTitle` and `CloseButton` go in it. */
export const dialogHeader = "flex h-11 shrink-0 items-center gap-2 border-b border-line pr-2 pl-4";
export const dialogTitle = "min-w-0 truncate text-sm font-semibold";

/** The ✕ that closes the dialog it's in. */
export function CloseButton() {
  return (
    <DialogClose aria-label="Close" className={buttonClass("ghost", "icon")}>
      <XIcon aria-hidden="true" />
    </DialogClose>
  );
}

/** The title, any `actions` (right-aligned), then ✕. */
export function DialogHeader({ children, actions }: { children: ReactNode; actions?: ReactNode }) {
  return (
    <div className={dialogHeader}>
      <DialogTitle className={`${dialogTitle} flex-1`}>{children}</DialogTitle>
      {actions}
      <CloseButton />
    </div>
  );
}

/** One row of a `formGrid`: the label on the left, its control on the right. */
export function FormRow({ label, children }: { label?: string; children: ReactNode }) {
  return (
    <Field className="col-span-2 grid grid-cols-subgrid items-center">
      <FieldLabel className="text-right text-[12.5px] text-muted">{label}</FieldLabel>
      <div className="flex min-w-0 items-center gap-1.5">{children}</div>
    </Field>
  );
}

/** What a check or a save said, under its field: green if it worked, red if not. */
export function Result({ ok, children }: { ok: boolean | null; children: ReactNode }) {
  const tone = ok === null ? "text-muted" : ok ? "text-ok" : "text-danger";
  return (
    <p role="status" className={`col-start-2 flex items-start gap-1.5 text-xs ${tone}`}>
      {ok === true && <CheckIcon aria-hidden="true" className="mt-px size-3.5 shrink-0" />}
      {ok === false && <XIcon aria-hidden="true" className="mt-px size-3.5 shrink-0" />}
      <span className="min-w-0 break-words">{children}</span>
    </p>
  );
}

/** A confirmation's frame, for an `AlertDialog`. Focus starts on Cancel. */
// oxlint-disable-next-line typescript/no-unnecessary-type-parameters -- the caller names the payload, as AlertDialogContent's
export function ConfirmContent<P>({
  children,
}: {
  children: (payload: P | undefined) => ReactNode;
}) {
  return (
    <>
      <AlertDialogBackdrop className={backdrop} />
      <AlertDialogContent<P> className={confirmDialog} initialFocus="[data-cancel]">
        {(state) => children(state.payload)}
      </AlertDialogContent>
    </>
  );
}

/** The question, what agreeing does, anything to show with it, then Cancel and `confirm`
 * (filled red when it `destroys`). */
export function ConfirmBody({
  title,
  description,
  confirm,
  destroys,
  children,
}: {
  title: ReactNode;
  description: ReactNode;
  confirm: string;
  destroys?: boolean;
  children?: ReactNode;
}) {
  return (
    <>
      <div className="flex min-h-0 flex-col gap-1.5 overflow-y-auto px-4.5 pt-4.5 pb-3.5">
        <AlertDialogTitle className="text-sm font-semibold">{title}</AlertDialogTitle>
        <AlertDialogDescription className="text-muted">{description}</AlertDialogDescription>
        {children}
      </div>
      <div className="flex shrink-0 justify-end gap-2 px-3.5 pt-1 pb-3.5">
        <AlertDialogClose data-cancel className={buttonClass()}>
          Cancel
          <kbd
            aria-hidden="true"
            className="font-sans text-[11px] font-normal text-muted max-sm:hidden"
          >
            Esc
          </kbd>
        </AlertDialogClose>
        <AlertDialogClose
          className={buttonClass(destroys ? "destructive" : "primary")}
          value="confirm"
        >
          {confirm}
        </AlertDialogClose>
      </div>
    </>
  );
}
