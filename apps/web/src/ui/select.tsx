// The app's select, on ui-sdk's: a trigger with the chosen name and a chevron, a list of names.

import {
  Select,
  SelectContent,
  SelectItem,
  SelectItemIcon,
  SelectTrigger,
  SelectValue,
  SelectValueIcon,
} from "@ui-sdk/react/select";
import { ChevronDownIcon } from "lucide-react";
import type { ReactNode } from "react";
import { popupItem, selectPopup, selectTrigger } from "./styles";

/** The value of "none": no name (a profile's, say) can be it. */
const NONE = "\u0000none";

/** One of `options`; `none` names the empty choice where there is one. */
export function Picker<T extends string | number>({
  label,
  value,
  options,
  name,
  renderIcon,
  none,
  placeholder,
  disabled,
  className = `${selectTrigger} w-40`,
  trigger,
  onChange,
}: {
  label: string;
  value: T | null;
  options: readonly T[];
  name: (option: T) => string;
  /** An icon before each option's name, and the chosen one's in the trigger. */
  renderIcon?: (option: T) => ReactNode;
  none?: string;
  /** Shown while nothing is chosen and there's no `none`. */
  placeholder?: string;
  disabled?: boolean;
  /** The trigger's look and size: an input's at a form's height, 10rem wide. */
  className?: string;
  /** The trigger's content, where it isn't the chosen name and a chevron. */
  trigger?: ReactNode;
  onChange: (value: T | null) => void;
}) {
  return (
    <Select
      value={value ?? (none === undefined ? null : NONE)}
      onValueChange={(next) => next !== null && onChange(next === NONE ? null : (next as T))}
      placeholder={placeholder}
      disabled={disabled}
    >
      <SelectTrigger
        aria-label={label}
        className={`flex max-w-full min-w-0 items-center gap-2 text-left data-disabled:opacity-50 ${className}`}
      >
        {trigger ?? (
          <>
            {renderIcon && <SelectValueIcon />}
            <SelectValue className="flex-1 truncate data-placeholder:text-muted" />
            <ChevronDownIcon aria-hidden="true" className="size-3.5 shrink-0 text-muted" />
          </>
        )}
      </SelectTrigger>
      <SelectContent className={selectPopup}>
        {none !== undefined && (
          <SelectItem value={NONE} className={popupItem}>
            {none}
          </SelectItem>
        )}
        {options.map((option) => (
          <SelectItem key={option} value={option} label={name(option)} className={popupItem}>
            {renderIcon && <SelectItemIcon>{renderIcon(option)}</SelectItemIcon>}
            {name(option)}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
