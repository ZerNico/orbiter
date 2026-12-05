// The settings window's search ("Filter by name"): a box over the pages that finds a setting by the
// words of its label, its section's or its page's, and jumps there. The index is read from the
// pages themselves, rendered once out of sight when the box is first focused: their section
// headings, labels, column heads and list items.

import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { clean, dedupe, search, type Entry } from "./search";
import { SearchField } from "../ui/search-field";

type Page = { id: string; label: string };

/** What a label is, by its element. */
const LABELS = "h3, h4, label, th, nav[aria-label] button";

/** Labels longer than this are a control's content, not a name. */
const MAX_LABEL = 60;

/** A label's own text, without its info's. */
function textOf(el: Element | null | undefined) {
  if (!el) return "";
  if (!el.querySelector("[data-info]")) return clean(el.textContent);
  const copy = el.cloneNode(true) as Element;
  for (const info of copy.querySelectorAll("[data-info]")) info.remove();
  return clean(copy.textContent);
}

/** A label's info text: inside it (a heading's) or right after it (a row's). */
function infoOf(el: HTMLElement) {
  const info =
    el.querySelector("[data-info]") ?? el.parentElement?.querySelector(":scope > [data-info]");
  return info?.getAttribute("data-info") ?? undefined;
}

/** The heading of the section `el` is in; none for a heading. */
function sectionOf(el: HTMLElement) {
  if (el.tagName === "H3") return "";
  return textOf(el.closest("section")?.querySelector(":scope > h3"));
}

/** The index of the pages rendered under `root`, each in a `[data-page]` element. */
function harvest(root: HTMLElement, pages: readonly Page[]): Entry[] {
  const entries: Entry[] = [];
  for (const el of root.querySelectorAll<HTMLElement>("[data-page]")) {
    const page = pages.find((p) => p.id === el.dataset.page);
    if (!page) continue;
    const at = { page: page.id, pageLabel: page.label };
    entries.push({ ...at, section: "", label: page.label, kind: "page" });
    for (const found of el.querySelectorAll<HTMLElement>(LABELS)) {
      const label = textOf(found);
      if (label.length > MAX_LABEL) continue;
      const section = sectionOf(found);
      const kind =
        found.tagName === "H3" ? "section" : found.tagName === "BUTTON" ? "item" : "field";
      entries.push({ ...at, section, label, kind, info: infoOf(found) });
    }
  }
  return dedupe(entries);
}

/** Shows `entry` on the page now in the pane: a list item picked, else its row (or its
 * section, for a heading) scrolled to and outlined for a moment. */
function reveal(entry: Entry) {
  const pane = document.querySelector("[data-settings-pane]");
  if (!pane || entry.kind === "page") return;
  const named = [...pane.querySelectorAll<HTMLElement>(LABELS)].filter(
    (el) => textOf(el) === entry.label,
  );
  // The one in its section, where the label comes again in another.
  const found = named.find((el) => sectionOf(el) === entry.section) ?? named[0];
  if (!found) return;
  if (entry.kind === "item") {
    found.click();
    return;
  }
  const target =
    found.tagName === "H3"
      ? (found.closest("section") ?? found)
      : (found.closest<HTMLElement>("[data-row]") ?? found);
  centerIn(target);
  target.animate(
    [
      { boxShadow: "0 0 0 2px var(--color-accent)", borderRadius: "6px" },
      { boxShadow: "0 0 0 2px var(--color-accent)", borderRadius: "6px", offset: 0.7 },
      { boxShadow: "0 0 0 2px transparent", borderRadius: "6px" },
    ],
    { duration: 1800, easing: "ease-in" },
  );
}

/** Scrolls the nearest scroller around `el` to have it in the middle; not `scrollIntoView`,
 * which would also scroll the window's clipped box. */
function centerIn(el: HTMLElement) {
  let box = el.parentElement;
  while (box && !/auto|scroll/.test(getComputedStyle(box).overflowY)) box = box.parentElement;
  if (!box) return;
  const at = el.getBoundingClientRect();
  const view = box.getBoundingClientRect();
  box.scrollBy({ top: at.top - view.top - (view.height - at.height) / 2 });
}

/** `text` with the words found in it marked. */
function Marked({ text, words }: { text: string; words: string[] }) {
  const escaped = words.filter(Boolean).map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  if (escaped.length === 0) return <>{text}</>;
  const parts = text.split(new RegExp(`(${escaped.join("|")})`, "gi"));
  return (
    <>
      {parts.map((part, i) =>
        i % 2 ? (
          <mark key={i} className="rounded-sm bg-accent/25 px-px text-fg">
            {part}
          </mark>
        ) : (
          part
        ),
      )}
    </>
  );
}

/** The search box over the nav (`children`); typing puts the settings found in its place. */
export function SettingsSearch({
  pages,
  renderPage,
  open,
  children,
}: {
  pages: readonly Page[];
  /** A page's settings, for the index; null while there's no profile. */
  renderPage: ((page: string) => ReactNode) | null;
  /** Opens a page. */
  open: (page: string) => void;
  children: ReactNode;
}) {
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState<Entry[] | null>(null);
  const [building, setBuilding] = useState(false);
  const [at, setAt] = useState(0);
  const box = useRef<HTMLInputElement>(null);
  const results = index ? search(index, query) : [];
  const words = clean(query).toLowerCase().split(" ");
  const searching = query.trim() !== "";

  // `/` from anywhere while the window is open (it's modal), but a field being typed in.
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "/" || e.metaKey || e.ctrlKey || e.altKey) return;
      const t = e.target as HTMLElement | null;
      if (t?.closest("input, textarea, select, [contenteditable]")) return;
      if (!box.current?.isConnected) return;
      e.preventDefault();
      box.current.focus();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  function jump(entry: Entry) {
    setQuery("");
    open(entry.page);
    // Once the page is there.
    requestAnimationFrame(() => requestAnimationFrame(() => reveal(entry)));
  }

  function keyDown(event: KeyboardEvent) {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      setAt((i) => Math.max(0, Math.min(results.length - 1, i + step)));
    } else if (event.key === "Enter" && results[at]) {
      event.preventDefault();
      jump(results[at]);
    } else if (event.key === "Escape" && query) {
      event.preventDefault();
      event.stopPropagation();
      setQuery("");
    }
  }

  return (
    <>
      <SearchField
        ref={box}
        label="Filter by name"
        placeholder="Filter by name"
        value={query}
        onValueChange={(v) => {
          setQuery(v);
          setAt(0);
        }}
        onFocus={() => setBuilding(index === null && renderPage !== null)}
        onKeyDown={keyDown}
        end={searching ? "Esc" : "/"}
        className="mb-1.5 shrink-0"
      />
      {searching ? (
        <div
          role="listbox"
          aria-label="Settings found"
          className="flex min-h-0 flex-col gap-0.5 overflow-y-auto"
        >
          {results.length === 0 && (
            <p className="px-2 py-1 text-muted">{index ? "Nothing found" : "Reading…"}</p>
          )}
          {results.map((r, i) => (
            <button
              key={`${r.page}/${r.section}/${r.label}`}
              type="button"
              role="option"
              aria-selected={i === at}
              onClick={() => jump(r)}
              onMouseMove={() => setAt(i)}
              ref={(el) => {
                if (i === at) el?.scrollIntoView({ block: "nearest" });
              }}
              className="flex shrink-0 flex-col gap-0.5 rounded-md px-2 py-1.5 text-left aria-selected:bg-active"
            >
              <span className="line-clamp-2">
                <Marked text={r.label} words={words} />
              </span>
              <span className="truncate text-[11px] text-muted">
                {r.pageLabel}
                {r.section && ` › ${r.section}`}
              </span>
            </button>
          ))}
        </div>
      ) : (
        children
      )}
      {building && renderPage && (
        <div
          hidden
          aria-hidden="true"
          ref={(root) => {
            if (!root) return;
            setIndex(harvest(root, pages));
            setBuilding(false);
          }}
        >
          {pages.map((p) => (
            <div key={p.id} data-page={p.id}>
              {renderPage(p.id)}
            </div>
          ))}
        </div>
      )}
    </>
  );
}
