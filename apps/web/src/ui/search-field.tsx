// A list's filter box: a magnifier, then the words to match.

import { Input } from "@ui-sdk/react/input";
import { SearchIcon } from "lucide-react";
import type { ComponentProps, ReactNode } from "react";
import { inputBase } from "./styles";

type Props = Omit<ComponentProps<typeof Input>, "className" | "aria-label"> & {
  label: string;
  /** A row's height (h-7), as in settings sections; else a toolbar's (h-8). */
  small?: boolean;
  /** Its width and place; it fills that. */
  className?: string;
  /** A key hint at the right end, inside. */
  end?: ReactNode;
};

export function SearchField({
  label,
  small = false,
  className = "",
  end,
  placeholder = "Filter…",
  ...props
}: Props) {
  return (
    <div className={`relative ${className}`}>
      <SearchIcon
        aria-hidden="true"
        className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted"
      />
      <Input
        aria-label={label}
        placeholder={placeholder}
        className={`${inputBase} ${small ? "h-7" : "h-8"} w-full pl-7 ${end ? "pr-9" : ""}`}
        {...props}
      />
      {end && (
        <kbd className="pointer-events-none absolute top-1/2 right-2 -translate-y-1/2 font-sans text-[11px] text-muted/70">
          {end}
        </kbd>
      )}
    </div>
  );
}
