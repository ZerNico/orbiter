// The app's button, on ui-sdk's, in a few variants.

import { Button as Base } from "@ui-sdk/react/button";
import type { ComponentProps } from "react";

const variants = {
  default: "border border-line bg-surface hover:bg-active",
  primary: "bg-accent text-white hover:bg-accent/85",
  ghost: "text-muted hover:bg-hover hover:text-fg",
  danger: "border border-line bg-surface text-danger hover:bg-danger/10",
  /** The final step of something that can't be undone. */
  destructive: "bg-danger text-white hover:bg-danger/85",
  /** On a danger strip: its text colour, a danger outline. */
  alert: "border border-danger/40 hover:bg-danger/15",
  /** Go ahead in a game window (Start, Buy). */
  go: "border border-ok bg-ok text-bg hover:bg-ok/85",
};

/** Height, padding and text size: given once here, as Tailwind orders a property's classes by
 * value, not by their order in `className`. The icon sizes are square. */
const sizes = {
  md: "h-7 px-2.5 text-[13px]",
  lg: "h-8 px-2.5 text-[13px]",
  /** A game window's header. */
  sm: "h-[26px] px-2.5 text-[12px]",
  /** A game window's row. */
  xs: "h-[22px] px-2 text-[11.5px]",
  icon: "size-7",
  "icon-sm": "size-6",
  "icon-lg": "size-8",
  "icon-xs": "size-[22px]",
};

export type ButtonSize = keyof typeof sizes;

export const buttonClass = (variant: keyof typeof variants = "default", size: ButtonSize = "md") =>
  `inline-flex shrink-0 items-center justify-center gap-1.5 rounded-md font-medium transition-colors disabled:pointer-events-none disabled:opacity-50 data-pending:opacity-60 [&_svg]:size-3.5 ${sizes[size]} ${variants[variant]}`;

type Props = Omit<ComponentProps<typeof Base>, "className"> & {
  variant?: keyof typeof variants;
  size?: ButtonSize;
  className?: string;
};

/** Returning a Promise from `onClick` keeps the button pending until it settles. */
export function Button({ variant, size, className = "", ...props }: Props) {
  return <Base className={`${buttonClass(variant, size)} ${className}`} {...props} />;
}
