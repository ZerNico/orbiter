// The toasts in the corner: errors, successes and work under way.

import { Toast, ToastClose, ToastDescription, ToastRegion, ToastTitle } from "@ui-sdk/react/toast";
import { CheckIcon, LoaderIcon, XIcon } from "lucide-react";

const ALERT = { error: "bg-danger", warning: "bg-warn" };

/** The mark before a toast's title: red for an error, green for a success. */
function Mark({ type }: { type: string | undefined }) {
  const round = "mt-px grid size-4 shrink-0 place-items-center rounded-full text-white";
  if (type === "error" || type === "warning") {
    return (
      <span aria-hidden="true" className={`${round} ${ALERT[type]} text-[10px] font-bold`}>
        !
      </span>
    );
  }
  if (type === "success") {
    return (
      <span aria-hidden="true" className={`${round} bg-ok`}>
        <CheckIcon className="size-2.5" strokeWidth={3.5} />
      </span>
    );
  }
  if (type === "loading") {
    return (
      <LoaderIcon aria-hidden="true" className="mt-px size-4 shrink-0 animate-spin text-muted" />
    );
  }
  return null;
}

/** Where `toast()` calls show up. Rendered once, in the shell. */
export function Toasts() {
  return (
    <ToastRegion
      side="bottom"
      align="end"
      className="fixed right-[max(1rem,env(safe-area-inset-right))] bottom-[calc(2.5rem+env(safe-area-inset-bottom))] z-50 flex w-[min(20rem,calc(100vw-2rem))] flex-col-reverse gap-2"
    >
      {(item) => (
        <Toast className="relative flex gap-2.5 rounded-lg border border-line bg-surface p-3 pr-8 shadow-xl transition-[opacity,translate] duration-200 data-ending-style:opacity-0 data-starting-style:translate-y-2 data-starting-style:opacity-0 data-[type=error]:border-danger/45 data-[type=error]:bg-[color-mix(in_srgb,var(--color-danger)_7%,var(--color-surface))]">
          <Mark type={item.type} />
          <div className="min-w-0">
            <ToastTitle className="font-medium" />
            <ToastDescription className="mt-0.5 text-xs break-words text-muted" />
          </div>
          <ToastClose
            aria-label="Dismiss"
            className="absolute top-2.5 right-2.5 rounded p-0.5 text-muted hover:bg-hover hover:text-fg"
          >
            <XIcon aria-hidden="true" className="size-3.5" />
          </ToastClose>
        </Toast>
      )}
    </ToastRegion>
  );
}
