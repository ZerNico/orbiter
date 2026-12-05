// The settings search's index and matching: a setting matches when every word typed is in its
// label, its section's or its page's, or its info text, case aside. Pure, for the tests
// (`node --test`).

/** A label of a settings page: a field, a section heading, an item of the page's list, or the
 * page itself. */
export type Entry = {
  page: string;
  pageLabel: string;
  /** The section heading it's under, if any. */
  section: string;
  label: string;
  kind: "page" | "section" | "field" | "item";
  /** Its info text, if it has one. */
  info?: string;
};

/** Whitespace in one, around it none. */
export function clean(text: string) {
  return text.replaceAll(/\s+/g, " ").trim();
}

/** `entries` without repeats (the same label in the same place), in their order. */
export function dedupe(entries: Entry[]): Entry[] {
  const seen = new Set<string>();
  return entries.filter((e) => {
    const key = `${e.page}\u0000${e.section}\u0000${e.label}`;
    if (!e.label || seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

/** How well `entry` answers the words: lower is better; null if it doesn't. */
function score(entry: Entry, query: string, words: string[]): number | null {
  const label = entry.label.toLowerCase();
  const all = `${label} ${entry.section.toLowerCase()} ${entry.pageLabel.toLowerCase()}`;
  if (!words.every((w) => all.includes(w))) {
    // Found by its info text, after everything found by a name.
    const info = entry.info?.toLowerCase();
    return info && words.every((w) => info.includes(w) || all.includes(w)) ? 6 : null;
  }
  if (label === query) return 0;
  if (label.startsWith(query)) return 1;
  const starts = label.split(/[^\p{L}\p{N}.]+/u);
  if (words.every((w) => starts.some((s) => s.startsWith(w)))) return 2;
  if (words.every((w) => label.includes(w))) return 3;
  // Found by its section or page only.
  return 4 + (entry.kind === "field" ? 0 : 1);
}

/** The entries matching `query`, best first, at most `limit`. */
export function search(entries: Entry[], query: string, limit = 50): Entry[] {
  const q = clean(query).toLowerCase();
  if (!q) return [];
  const words = q.split(" ");
  return entries
    .map((entry, i) => ({ entry, i, score: score(entry, q, words) }))
    .filter((m): m is { entry: Entry; i: number; score: number } => m.score !== null)
    .toSorted(
      (a, b) => a.score - b.score || a.entry.label.length - b.entry.label.length || a.i - b.i,
    )
    .slice(0, limit)
    .map((m) => m.entry);
}
