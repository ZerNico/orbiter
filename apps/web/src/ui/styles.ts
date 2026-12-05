// Class names shared by popups and form controls.

export const backdrop =
  "fixed inset-0 bg-black/60 transition-opacity duration-150 data-starting-style:opacity-0 data-ending-style:opacity-0";

/** A large window (Accounts, Bot settings…): centred, its height, width and background set
 * where it's used. */
export const windowFrame =
  "fixed top-1/2 left-1/2 flex -translate-1/2 flex-col overflow-hidden rounded-xl border border-line text-fg shadow-2xl transition-[opacity,scale] duration-150 data-starting-style:scale-97 data-starting-style:opacity-0 data-ending-style:scale-97 data-ending-style:opacity-0";

/** Every dialog: a header with title and ✕, a body, a footer (see `ui/dialog.tsx`), as tall as
 * its content. Its width is set where it's used (`w-[min(26.25rem,calc(100vw-2rem))]`). */
export const dialog = `${windowFrame} max-h-[calc(100dvh-2rem)] bg-surface`;

/** A short question (a confirmation, naming something): the dialog without header or footer bar. */
export const confirmDialog = `${dialog} w-[min(23.75rem,calc(100vw-2rem))]`;

/** A section's or group's heading: small, upper-case, muted. Padding is added where it's used. */
export const sectionLabel = "text-[11px] font-semibold tracking-wider text-muted uppercase";

export const popup =
  "min-w-40 rounded-lg border border-line bg-surface p-1 text-fg shadow-xl outline-none transition-opacity duration-100 data-starting-style:opacity-0 data-ending-style:opacity-0";

/** A select's list: as wide as its trigger at least, its names at most 32rem. */
export const selectPopup = `${popup} max-h-[min(20rem,var(--available-height))] w-max min-w-(--anchor-width) max-w-[min(32rem,var(--available-width))] overflow-y-auto`;

export const popupItem =
  "flex h-7 cursor-default items-center gap-2 rounded-md px-2 outline-none pointer-coarse:h-9 data-disabled:opacity-50 data-highlighted:bg-active [&_svg]:size-3.5 [&_svg]:text-muted";

/** An input's look without a size. Tailwind orders a property's classes by value, not by their
 * order in `className`, so a height or width is given once, where it's used (`h-7 w-56`). */
export const inputBase =
  "rounded-md border border-line bg-bg px-2.5 text-[13px] outline-none transition-colors placeholder:text-muted/60 focus:border-accent";

/** A form's or dialog's input: full width. */
export const input = `${inputBase} h-8 w-full`;

/** A select's trigger: an input's look, its width given where it's used (`w-40`, as a number's). */
export const selectTrigger = `${inputBase} h-8`;
