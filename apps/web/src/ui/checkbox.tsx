// The app's checkbox, on ui-sdk's: the box alone, or with its label.

import { Checkbox as Base, CheckboxIndicator } from "@ui-sdk/react/checkbox";
import { CheckIcon, MinusIcon } from "lucide-react";
import type { MouseEvent, ReactNode } from "react";

/** The box: on, off, or mixed (some of a group's). Named by `label` where nothing labels it. */
export function BareCheckbox({
  checked,
  onChange,
  label,
  onClick,
}: {
  checked: boolean | "mixed";
  onChange: (checked: boolean) => void;
  label?: string;
  onClick?: (e: MouseEvent) => void;
}) {
  return (
    <Base
      aria-label={label}
      checked={checked === "mixed" ? "indeterminate" : checked}
      onCheckedChange={(next) => onChange(next === true)}
      onClick={onClick}
      className="grid size-4 shrink-0 place-items-center rounded border border-line bg-bg transition-colors data-checked:border-accent data-checked:bg-accent data-indeterminate:border-accent data-indeterminate:bg-accent"
    >
      <CheckboxIndicator>
        {(state) =>
          state.indeterminate ? (
            <MinusIcon aria-hidden="true" className="size-3 text-white" strokeWidth={3} />
          ) : (
            <CheckIcon aria-hidden="true" className="size-3 text-white" strokeWidth={3} />
          )
        }
      </CheckboxIndicator>
    </Base>
  );
}

/** The box with its label after it. */
export function Checkbox({
  checked,
  onChange,
  children,
  className = "w-fit items-center",
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  children: ReactNode;
  /** The label's width and alignment. */
  className?: string;
}) {
  return (
    <label className={`flex cursor-default gap-2 ${className}`}>
      <BareCheckbox checked={checked} onChange={onChange} />
      {children}
    </label>
  );
}
