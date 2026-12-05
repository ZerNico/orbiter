// A filter box's words: what a list's items are matched against.

/** The words typed, lower-cased: an item matches when its text has every one. */
export const words = (typed: string) => typed.trim().toLowerCase().split(/\s+/).filter(Boolean);

/** Whether `text` has every word `typed` (from `words`), case aside. */
export const matches = (text: string, typed: readonly string[]) => {
  const hay = text.toLowerCase();
  return typed.every((w) => hay.includes(w));
};
