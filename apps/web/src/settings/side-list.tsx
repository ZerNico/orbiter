// A page that lists things on the left and shows the one picked beside it, as the Modules and
// Behaviours pages do: groups, a mark or a switch per row, the list and the detail scrolling
// apart. Narrow, the list is a select above the detail. It goes in the settings pane, an
// `@container` its layout follows.

import { Button as BaseButton } from "@ui-sdk/react/button";
import { Switch, SwitchThumb } from "@ui-sdk/react/switch";
import { Fragment, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Choice } from "./fields";
import { sectionLabel } from "../ui/styles";

/** What a page last showed (its picked row, a scroll position), kept while the page is rebuilt
 * for another profile. */
const kept = new Map<string, unknown>();

/** `useState` that outlives the page: the value last set under `key`, else `initial`. */
export function useKept<T>(key: string, initial: () => T): [T, (next: T) => void] {
  const [value, setValue] = useState<T>(() => (kept.has(key) ? (kept.get(key) as T) : initial()));
  return [
    value,
    (next) => {
      kept.set(key, next);
      setValue(next);
    },
  ];
}

/** The element's scroll position kept under `key`: restored when it mounts, saved as it scrolls. */
export function useKeptScroll<E extends HTMLElement>(key: string) {
  const ref = useRef<E>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.scrollTop = (kept.get(key) as number | undefined) ?? 0;
    const save = () => kept.set(key, el.scrollTop);
    el.addEventListener("scroll", save, { passive: true });
    return () => el.removeEventListener("scroll", save);
  }, [key]);
  return ref;
}

/** A row: its id and name, its group (a heading where it changes), and what's at its end. */
export type SideItem = {
  id: string;
  label: string;
  group?: string;
  /** A mark or a switch at the row's end; `icon` is its look in the narrow select. */
  end?: ReactNode;
  icon?: ReactNode;
};

export function SideList({
  label,
  items,
  picked,
  pick,
  children,
}: {
  label: string;
  items: SideItem[];
  picked: string;
  pick: (id: string) => void;
  /** The picked one's detail. */
  children: ReactNode;
}) {
  const detail = useKeptScroll<HTMLDivElement>(`scroll:${label}:${picked}`);
  return (
    // Sized by the settings pane's container: wide, the list and the detail scroll apart in the
    // pane's height; narrow, the select and the detail scroll with the pane, so nothing is cut
    // at the edge of a second, small scroller.
    <div className="h-full">
      <div className="flex flex-col gap-4 @2xl:grid @2xl:h-full @2xl:grid-cols-[14rem_1fr] @2xl:grid-rows-[minmax(0,1fr)] @2xl:gap-6">
        <div className="@2xl:hidden">
          <Choice
            label={label}
            compact
            width="w-full"
            value={picked}
            options={items.map((it) => it.id)}
            name={(id) => items.find((it) => it.id === id)?.label ?? id}
            renderIcon={(id) => items.find((it) => it.id === id)?.icon}
            onChange={(id) => id && pick(id)}
          />
        </div>
        <nav
          aria-label={label}
          className="hidden min-h-0 flex-col gap-0.5 overflow-y-auto pr-1 @2xl:flex"
        >
          {items.map((it, i) => (
            <Fragment key={it.id}>
              {it.group && it.group !== items[i - 1]?.group && (
                <span className={`${i ? "mt-3" : ""} px-2 pb-1 ${sectionLabel}`}>{it.group}</span>
              )}
              <div
                className={`flex h-7 shrink-0 items-center gap-2 rounded-md pr-1.5 pl-2 ${
                  it.id === picked ? "bg-active text-fg" : "text-muted hover:bg-hover hover:text-fg"
                }`}
              >
                <BaseButton
                  aria-current={it.id === picked}
                  onClick={() => pick(it.id)}
                  className="h-full min-w-0 flex-1 truncate text-left"
                >
                  {it.label}
                </BaseButton>
                {it.end}
              </div>
            </Fragment>
          ))}
        </nav>
        <div
          ref={detail}
          className="flex min-w-0 flex-col gap-3 @2xl:min-h-0 @2xl:flex-1 @2xl:overflow-y-auto"
        >
          {children}
        </div>
      </div>
    </div>
  );
}

/** The on/off switch of a row (and of the detail's heading, narrow). */
export function RowSwitch({
  label,
  on,
  turn,
}: {
  label: string;
  on: boolean;
  turn: (on: boolean) => void;
}) {
  return (
    <Switch
      aria-label={`${label} on`}
      checked={on}
      onCheckedChange={turn}
      className="relative h-4 w-7 shrink-0 rounded-full bg-line transition-colors data-checked:bg-accent"
    >
      <SwitchThumb className="block size-3 translate-x-0.5 rounded-full bg-white transition-transform data-checked:translate-x-3.5" />
    </Switch>
  );
}

/** A dot: green, blue or none (Modules' running and planned marks; on/off in the narrow select). */
export function Dot({ tone, label }: { tone: "ok" | "accent" | "none"; label?: string }) {
  const bg = tone === "ok" ? "bg-ok" : tone === "accent" ? "bg-accent" : "";
  return <span aria-label={label} className={`size-1.5 shrink-0 rounded-full ${bg}`} />;
}
