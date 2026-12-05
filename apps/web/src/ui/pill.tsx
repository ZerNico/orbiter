// A pill: one filter or brush picked from a row of them, or one of several turned on.

import { Toggle } from "@ui-sdk/react/toggle";
import type { ReactNode } from "react";

/** Pressing it calls `onPick`: picking it (pressed again, it stays picked), or turning it on or off. */
export function Pill({
  pressed,
  onPick,
  title,
  children,
}: {
  pressed: boolean;
  onPick: () => void;
  title?: string;
  children: ReactNode;
}) {
  return (
    <Toggle
      pressed={pressed}
      title={title}
      onPressedChange={onPick}
      className="inline-flex h-7 items-center gap-1.5 rounded-md border border-line px-2 text-xs text-muted hover:text-fg data-pressed:border-accent data-pressed:bg-accent/15 data-pressed:text-fg"
    >
      {children}
    </Toggle>
  );
}
