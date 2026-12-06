// An In-Game Window's page as the server builds it: a strip of key numbers, then sections of
// cards, tiles, strips of slots or tables, each item with its one main button on the right,
// the rest in its ⋯ menu, its inputs beside the button they go in, and why a button can't be
// used beside it. Read the first time: a skeleton in the page's shape; unanswered: the error
// and its Refresh; nothing there: a quiet empty box. Shown data stays while it's read again.

import { AlertDialog, createConfirm } from "@ui-sdk/react/alert-dialog";
import { Button as BaseButton } from "@ui-sdk/react/button";
import { Input as TextInput } from "@ui-sdk/react/input";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/react/menu";
import {
  NumberInput,
  NumberInputControl,
  NumberInputDecrement,
  NumberInputGroup,
  NumberInputIncrement,
} from "@ui-sdk/react/number-input";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/react/segmented-control";
import {
  ChevronDownIcon,
  ChevronRightIcon,
  EllipsisIcon,
  RefreshCwIcon,
  SearchIcon,
  TriangleAlertIcon,
  XIcon,
} from "lucide-react";
import {
  createContext,
  type CSSProperties,
  Fragment,
  useContext,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type { Act } from "../generated/Act";
import type { FieldValue } from "../generated/FieldValue";
import type { Input } from "../generated/Input";
import type { Item } from "../generated/Item";
import type { Kpi } from "../generated/Kpi";
import type { Look } from "../generated/Look";
import type { PageState } from "../generated/PageState";
import type { Section } from "../generated/Section";
import type { Tab } from "../generated/Tab";
import type { WindowPage } from "../generated/WindowPage";
import { buttonClass } from "../ui/button";
import { ConfirmBody, ConfirmContent } from "../ui/dialog";
import { Checkbox } from "../ui/checkbox";
import { Tag, Meter, MoneyText, Ring, toneText } from "../ui/game-page";
import { GameIcon } from "../ui/game-icon";
import { popup, popupItem } from "../ui/styles";
import { matches, words } from "../ui/words";
import { compact, duration } from "../ui/format";

/** What the page's buttons need: whether they work now, and how to run one with its inputs. */
export type Runner = {
  /** Why no button works now (offline, not on a map); none: they do. */
  off: (act: Act) => string | null;
  run: (act: Act, values: Record<string, unknown>) => Promise<void>;
};

const segment =
  "h-5 rounded-[5px] px-2.5 text-[11.5px] whitespace-nowrap text-muted data-checked:bg-white/10 data-checked:text-fg";
/** Its segments wrap where the row is too narrow for them (a shop's tabs on a phone). */
const segmented =
  "inline-flex max-w-full shrink-0 flex-wrap gap-0.5 rounded-md border border-line bg-panel p-0.5";

/** The page's form fields as edited, by field, and how to edit one. */
export const FormEdits = createContext<{
  edits: Record<string, FieldValue>;
  set: (field: string, value: FieldValue) => void;
}>({ edits: {}, set: () => {} });

/** Every form field of the page, as edited or else as shown: what a form button sends. */
export function formValues(
  page: WindowPage | undefined,
  edits: Record<string, FieldValue>,
): Record<string, FieldValue> {
  const values: Record<string, FieldValue> = {};
  for (const s of page?.sections ?? []) {
    if (s.layout.type !== "form") continue;
    for (const f of s.layout.fields) {
      const k = f.kind;
      if (k.type === "number" || k.type === "toggle" || k.type === "key")
        values[f.field] = edits[f.field] ?? k.value;
    }
  }
  return values;
}

/** An act's button look: primary, go, or plain. */
const variant = (style: Act["style"]) =>
  style === "primary" ? "primary" : style === "go" ? "go" : "default";

const smallButton = (style: Act["style"]) => buttonClass(variant(style), "xs");

/** The page below its header. */
export function PageBody({
  page,
  runner,
  tab: pageTab,
}: {
  page: WindowPage;
  runner: Runner;
  /** The header tab picked (Config 1 / 2), if the page has tabs. */
  tab: string | null;
}) {
  const inTab = (i: Item) => !page.tabs.length || !i.group || i.group === pageTab;
  const main = page.sections.filter((s) => !s.side);
  const side = page.sections.filter((s) => s.side);
  return (
    <>
      {page.kpis.length > 0 && <Kpis kpis={page.kpis} runner={runner} />}
      {page.state.type !== "ready" ? (
        <PageStatus
          state={page.state}
          kpis={page.kpis.length}
          refresh={page.refresh}
          runner={runner}
        />
      ) : (
        <div
          className={
            side.length
              ? "grid grid-cols-1 items-start gap-3 @xl:grid-cols-[minmax(0,1fr)_260px]"
              : ""
          }
        >
          <div className="flex min-w-0 flex-col gap-4">
            {main.map((s, i) => (
              <SectionView key={`${s.title}${i}`} section={s} runner={runner} inTab={inTab} />
            ))}
          </div>
          {side.length > 0 && (
            <div className="flex flex-col gap-3">
              {side.map((s) => (
                <aside
                  key={s.title}
                  className="flex flex-col gap-2.5 rounded-[9px] border border-line bg-panel p-3"
                >
                  <SectionView section={s} runner={runner} inTab={() => true} />
                </aside>
              ))}
            </div>
          )}
        </div>
      )}
      {page.foot && <p className="text-[11px] text-muted/70">{page.foot}</p>}
    </>
  );
}

export function Segments({
  tabs,
  value,
  pick,
  label,
}: {
  tabs: Tab[];
  value: string;
  pick: (id: string) => void;
  label: string;
}) {
  return (
    <SegmentedControl
      aria-label={label}
      value={value}
      onValueChange={(v) => v !== null && pick(v)}
      className={segmented}
    >
      {tabs.map((t) => (
        <SegmentedControlItem key={t.id} value={t.id} className={segment}>
          {t.label}
        </SegmentedControlItem>
      ))}
    </SegmentedControl>
  );
}

/** A page not shown: its skeleton while read, the error and its Refresh, or nothing there. */
export function PageStatus({
  state,
  kpis,
  refresh,
  runner,
}: {
  state: Exclude<PageState, { type: "ready" }>;
  /** Key numbers the page shows already (the skeleton adds none then). */
  kpis: number;
  refresh: Act | null;
  runner: Runner;
}) {
  switch (state.type) {
    case "loading":
      return (
        <div className="flex flex-col gap-3" aria-busy="true">
          <span className="flex items-center gap-1.5 text-[11.5px] text-muted" role="status">
            <RefreshCwIcon aria-hidden="true" className="size-3 animate-spin" />
            {state.text}
          </span>
          {kpis === 0 && state.kpis > 0 && <KpiSkeleton count={state.kpis} />}
          <RowsSkeleton look={state.look} />
        </div>
      );
    case "failed":
      return (
        <div
          role="alert"
          className="flex flex-wrap items-center gap-2.5 rounded-[9px] border border-danger/30 bg-danger/6 px-3 py-2.5 text-[12px] text-danger"
        >
          <TriangleAlertIcon aria-hidden="true" className="size-3.5 shrink-0" />
          <span className="flex-1">{state.text}</span>
          {refresh && <ActButton act={refresh} runner={runner} />}
        </div>
      );
    case "empty":
      return <Empty text={state.text} />;
  }
}

const bar = "rounded bg-white/7 motion-safe:animate-pulse";

function KpiSkeleton({ count }: { count: number }) {
  return (
    <div className="flex flex-wrap rounded-[9px] border border-line bg-panel">
      {Array.from({ length: count }, (_, i) => (
        <div
          key={i}
          className="flex min-w-28 flex-1 flex-col gap-2 border-l border-line px-3 py-2.5 first:border-l-0"
        >
          <div className={`h-2 w-1/2 ${bar}`} />
          <div className={`h-3 w-3/4 ${bar}`} />
        </div>
      ))}
    </div>
  );
}

/** Rows of the page's look: a table's lines, cards or tiles. */
function RowsSkeleton({ look }: { look: Look }) {
  if (look === "table")
    return (
      <div className="flex flex-col rounded-[9px] border border-line bg-panel">
        <div className="flex gap-6 border-b border-line px-2 py-2">
          {[16, 24, 12, 10].map((w, i) => (
            <div key={i} className={`h-2 ${bar}`} style={{ width: `${w}%` }} />
          ))}
        </div>
        {[0, 1, 2, 3, 4, 5].map((row) => (
          <div key={row} className="flex gap-6 border-b border-line/60 px-2 py-2.5 last:border-b-0">
            {[22, 30, 14, 12].map((w, i) => (
              <div key={i} className={`h-2.5 ${bar}`} style={{ width: `${w - (row % 3) * 2}%` }} />
            ))}
          </div>
        ))}
      </div>
    );
  const tiles = look === "tiles";
  return (
    <div
      className={`grid gap-2 ${tiles ? "grid-cols-[repeat(auto-fill,minmax(4.5rem,1fr))]" : "grid-cols-1 @2xl:grid-cols-2 @4xl:grid-cols-3"}`}
    >
      {Array.from({ length: tiles ? 12 : 6 }, (_, i) => (
        <div
          key={i}
          className={`flex flex-col gap-2 rounded-[9px] border border-line bg-panel p-2.5 ${tiles ? "aspect-square" : "min-h-[96px]"}`}
        >
          <div className={`h-2.5 w-3/5 ${bar}`} />
          <div className={`h-2 w-2/5 ${bar}`} />
          {!tiles && <div className={`mt-auto h-[5px] ${bar}`} />}
        </div>
      ))}
    </div>
  );
}

/** The page's Refresh, always in one place: it turns while asked. */
export function RefreshButton({
  act,
  runner,
  asking,
}: {
  act: Act;
  runner: Runner;
  asking: boolean;
}) {
  const why = act.disabled ?? runner.off(act);
  return (
    <BaseButton
      className={buttonClass("default", "sm")}
      disabled={!!why}
      title={why ?? undefined}
      onClick={() => runner.run(act, {})}
    >
      <RefreshCwIcon
        aria-hidden="true"
        className={asking ? "animate-spin" : "in-data-pending:animate-spin"}
      />
      {act.label}
    </BaseButton>
  );
}

function Kpis({ kpis, runner }: { kpis: Kpi[]; runner: Runner }) {
  return (
    <div className="flex flex-wrap rounded-[9px] border border-line bg-panel">
      {kpis.map((k) => (
        <div
          key={k.label}
          className={`min-w-28 border-l border-line px-3 py-2 first:border-l-0 @max-xl:min-w-[9.5rem] ${k.act ? "flex-[3.6]" : k.wide ? "flex-[2.2]" : "flex-1"}`}
        >
          <div className="flex justify-between gap-1.5 text-[10.5px] text-muted">
            <span>{k.label}</span>
            {k.hint && <span className="tabular-nums">{k.hint}</span>}
          </div>
          {k.act ? (
            <div className="mt-0.5">
              <ActWithInputs act={k.act} runner={runner} id={`kpi/${k.label}`} />
            </div>
          ) : k.chips.length ? (
            <div className="mt-1 flex flex-wrap gap-1">
              {k.chips.map((c) => (
                <Tag key={c.text} chip={c} />
              ))}
            </div>
          ) : k.bar && !k.value ? (
            <div className="mt-2">
              <Meter fill={k.bar} />
            </div>
          ) : (
            <>
              <div
                className={`flex items-center gap-1.5 truncate text-[15px] font-semibold tabular-nums ${toneText[k.tone]}`}
                title={k.value ?? undefined}
              >
                {k.icon && <GameIcon icon={k.icon} px={22} />}
                {k.money ? (
                  <MoneyText money={k.money} tinted />
                ) : (
                  <span className="truncate">{k.value}</span>
                )}
                {k.sub && (
                  <small className="truncate text-[11px] font-normal text-muted">{k.sub}</small>
                )}
              </div>
              {k.bar && (
                <div className="mt-1">
                  <Meter fill={k.bar} />
                </div>
              )}
            </>
          )}
        </div>
      ))}
    </div>
  );
}

function SectionView({
  section,
  runner,
  inTab,
}: {
  section: Section;
  runner: Runner;
  inTab: (i: Item) => boolean;
}) {
  const [tab, setTab] = useState<string | null>(null);
  const [filter, setFilter] = useState("");
  const [open, setOpen] = useState(!section.folded);
  const current = tab ?? section.tabs.find((t) => t.on)?.id ?? section.tabs[0]?.id ?? "";
  const picked = section.tabs.find((t) => t.id === current);
  const find = words(filter);
  // A switching tab (a hangar) shows what the game says; the others show their group.
  const tabItems = section.items.filter(
    (i) =>
      inTab(i) &&
      (!picked || picked.switch || current === "" || i.group === current) &&
      matches(`${i.title} ${i.subtitle ?? ""}`, find),
  );
  // A tab's own button (a shop tab's Load list): beside the tabs, or in place of no list.
  const ask = picked?.act && !picked.switch ? picked.act : null;
  const head = section.title || section.tabs.length > 0 || section.filter;
  return (
    <section className="flex min-w-0 flex-col gap-2">
      {head && (
        <div className="flex min-h-6 flex-wrap items-center gap-2">
          {section.folded ? (
            <BaseButton
              onClick={() => setOpen(!open)}
              className="flex items-center gap-1 text-[10.5px] font-semibold tracking-[0.07em] text-muted uppercase hover:text-fg"
            >
              {open ? (
                <ChevronDownIcon className="size-3" />
              ) : (
                <ChevronRightIcon className="size-3" />
              )}
              {section.title}
            </BaseButton>
          ) : (
            section.title && (
              <h4 className="text-[10.5px] font-semibold tracking-[0.07em] text-muted uppercase">
                {section.title}
              </h4>
            )
          )}
          {section.count && (
            <span className="text-[11px] text-muted/70 tabular-nums">{section.count}</span>
          )}
          <span className="flex-1" />
          {section.tabs.length > 0 && (
            <Segments
              tabs={section.tabs}
              value={current}
              label={section.title || "Tab"}
              pick={(id) => {
                setTab(id);
                const t = section.tabs.find((x) => x.id === id);
                // A hangar is switched in the game; a shop tab with no list yet asks for it.
                const unread = !section.items.some((i) => i.group === id);
                if (t?.act && (t.switch || (unread && !runner.off(t.act))))
                  void runner.run(t.act, {});
              }}
            />
          )}
          {ask && tabItems.length > 0 && (
            <ActButton act={{ ...ask, style: "plain" }} runner={runner} />
          )}
          {section.filter && (
            <label className="flex h-[22px] w-40 items-center gap-1.5 rounded-md border border-line bg-panel px-2 text-[11.5px] text-muted">
              <SearchIcon aria-hidden="true" className="size-3" />
              <TextInput
                aria-label={`Filter ${section.title || "items"}`}
                placeholder="Filter"
                value={filter}
                onValueChange={setFilter}
                className="min-w-0 flex-1 bg-transparent text-fg outline-none placeholder:text-muted/60"
              />
            </label>
          )}
        </div>
      )}
      {open &&
        (section.layout.type === "form" ? (
          <Layout section={section} items={[]} runner={runner} />
        ) : section.layout.type === "chat" ? (
          <Layout section={section} items={tabItems} runner={runner} tab={current} />
        ) : ask && picked && !tabItems.length ? (
          <Empty text={`No list for ${picked.label} yet`}>
            <ActButton act={{ ...ask, style: "primary" }} runner={runner} />
          </Empty>
        ) : !tabItems.length ? (
          section.empty || filter ? (
            <Empty text={filter ? `Nothing matches “${filter}”` : section.empty} />
          ) : null
        ) : (
          <Layout section={section} items={tabItems} runner={runner} />
        ))}
    </section>
  );
}

function Empty({ text, children }: { text: string; children?: ReactNode }) {
  return (
    <div className="flex flex-col items-center gap-2 rounded-[9px] border border-dashed border-line px-3 py-4 text-center text-muted">
      <b className="font-medium text-fg/80">{text}</b>
      {children}
    </div>
  );
}

const GRID: Record<number, string> = {
  0: "grid-cols-[repeat(auto-fill,minmax(14.5rem,1fr))]",
  1: "grid-cols-1",
  2: "grid-cols-1 @3xl:grid-cols-2",
  3: "grid-cols-1 @2xl:grid-cols-2 @4xl:grid-cols-3",
  4: "grid-cols-2 @4xl:grid-cols-4",
  5: "grid-cols-2 @3xl:grid-cols-3 @5xl:grid-cols-5",
  6: "grid-cols-3 @3xl:grid-cols-4 @5xl:grid-cols-6",
};

function Layout({
  section,
  items,
  runner,
  tab = "",
}: {
  section: Section;
  items: Item[];
  runner: Runner;
  /** The section's tab picked. */
  tab?: string;
}) {
  const layout = section.layout;
  switch (layout.type) {
    case "cards":
      return (
        <div className={`grid gap-2 ${GRID[layout.columns] ?? GRID[0]}`}>
          {items.map((i) =>
            layout.columns >= 6 ? (
              <TileCard key={i.key} item={i} runner={runner} />
            ) : (
              <Card key={i.key} item={i} runner={runner} />
            ),
          )}
        </div>
      );
    case "tiles":
      return <Tiles items={items} runner={runner} small={layout.small} />;
    case "strips":
      return (
        <div className="flex flex-col gap-2">
          {items.map((i) => (
            <div key={i.key} className="flex items-start gap-2">
              <span className="w-24 shrink-0 truncate pt-2.5 text-muted" title={i.title}>
                {i.title}
              </span>
              <div className="flex flex-wrap gap-1">
                {i.tiles.map((t) => (
                  <Slot key={t.key} slot={t} fits={i.actions} row={i.title} runner={runner} />
                ))}
              </div>
            </div>
          ))}
        </div>
      );
    case "table":
      return <Table columns={layout.columns} items={items} runner={runner} />;
    case "hero":
      return (
        <>
          {items.map((i) => (
            <Hero key={i.key} item={i} runner={runner} />
          ))}
        </>
      );
    case "text":
      return (
        <>
          {items.map((i) => (
            <p key={i.key} className="max-w-[760px] whitespace-pre-line text-fg/80">
              {i.title}
            </p>
          ))}
        </>
      );
    case "placement":
      return <Placement items={items} />;
    case "form":
      return <Form columns={layout.columns} fields={layout.fields} />;
    case "chat":
      return (
        <ChatLines
          items={items}
          room={tab}
          send={layout.send}
          retry={layout.retry}
          runner={runner}
        />
      );
  }
}

/**
 * A chat room's lines (time, sender, text), kept at the newest unless scrolled up, and the line
 * to send to it, filling the height it's given. Down, the chat says so beside its Retry.
 */
export function ChatLines({
  items,
  room,
  send,
  retry,
  runner,
}: {
  items: Item[];
  room: string;
  send: Act;
  retry: Act | null;
  runner: Runner;
}) {
  const [text, setText] = useState("");
  const list = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  const shown = useRef(room);
  useLayoutEffect(() => {
    // Another room starts at its newest line.
    if (shown.current !== room) {
      shown.current = room;
      following.current = true;
    }
    const el = list.current;
    if (el && following.current) el.scrollTop = el.scrollHeight;
  }, [items, room]);
  const why = send.disabled ?? runner.off(send);
  const submit = () => {
    if (why || !text.trim()) return;
    setText("");
    void runner.run(send, { room, text });
  };
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2">
      {retry && (
        <div className="flex h-[30px] items-center gap-2 rounded-[7px] bg-warn/8 px-2.5 text-[11.5px] text-warn">
          Chat is disconnected.
          <span className="flex-1" />
          <ActButton act={retry} runner={runner} />
        </div>
      )}
      <div
        ref={list}
        onScroll={(e) => {
          const el = e.currentTarget;
          following.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
        }}
        className="h-80 overflow-y-auto rounded-[9px] border border-line bg-panel px-2 py-1.5 text-xs leading-[1.45] wide:h-0 wide:min-h-24 wide:flex-1"
      >
        {items.map((i) => {
          const [time, sender, line] = i.cells;
          return (
            <p
              key={i.key}
              className={`break-words whitespace-pre-wrap ${i.tone === "mute" ? "text-muted" : ""}`}
            >
              <span className="mr-1.5 font-mono text-[11px] text-muted/70 tabular-nums">
                [{time?.text}]
              </span>
              <span className={`font-medium ${toneText[sender?.tone ?? "none"]}`}>
                {sender?.text}:
              </span>{" "}
              {line?.text}
            </p>
          );
        })}
      </div>
      <form
        className="flex items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <label className="flex h-7 min-w-0 flex-1 items-center rounded-md border border-line bg-panel px-2.5">
          <TextInput
            aria-label="Message"
            placeholder="Message…"
            title={why ?? undefined}
            disabled={!!why}
            value={text}
            onValueChange={setText}
            className="min-w-0 flex-1 bg-transparent text-fg outline-none placeholder:text-muted/60 disabled:opacity-50"
          />
        </label>
        <BaseButton
          type="submit"
          className={buttonClass("primary")}
          disabled={!!why || !text.trim()}
          title={why ?? "Send to the selected room; /help lists the commands"}
        >
          {send.label}
        </BaseButton>
      </form>
    </div>
  );
}

const FORM_GRID: Record<number, string> = {
  1: "grid-cols-1",
  2: "grid-cols-1 @2xl:grid-cols-2",
  3: "grid-cols-1 @2xl:grid-cols-2 @4xl:grid-cols-3",
};

/** Fields to edit, the edits kept on the page until a form button sends them. */
function Form({ columns, fields }: { columns: number; fields: Input[] }) {
  const { edits, set } = useContext(FormEdits);
  const value = (f: Input) => edits[f.field] ?? ("value" in f.kind ? f.kind.value : null);
  return (
    <div className={`grid gap-x-6 gap-y-1.5 ${FORM_GRID[columns] ?? FORM_GRID[3]}`}>
      {fields.map((f) =>
        f.kind.type === "key" ? (
          <KeyField
            key={f.field}
            input={f}
            value={Number(value(f))}
            set={(v) => set(f.field, v)}
            boundTo={(code) =>
              fields.find(
                (o) => o.field !== f.field && o.kind.type === "key" && Number(value(o)) === code,
              )?.label ?? null
            }
          />
        ) : f.kind.type === "number" ? (
          <span key={f.field} className="flex items-center justify-between gap-2">
            <span className="text-[11.5px] text-muted">{f.label}</span>
            <InputField
              input={{ ...f, label: null }}
              value={value(f)}
              set={(v) => set(f.field, Number(v))}
            />
          </span>
        ) : (
          <InputField
            key={f.field}
            input={f}
            value={value(f)}
            set={(v) => set(f.field, Boolean(v))}
          />
        ),
      )}
    </div>
  );
}

/** Asks whether to bind a key that another action has too. */
const confirmKey = createConfirm<{ key: string; other: string }>();

/** A key's name, from its key code. */
function keyLabel(code: number): string {
  if (code === -1) return "Not set";
  const named: Record<number, string> = {
    8: "Backspace",
    9: "Tab",
    13: "Enter",
    16: "Shift",
    17: "Ctrl",
    18: "Alt",
    19: "Pause",
    20: "CapsLock",
    27: "Esc",
    32: "Space",
    33: "Page Up",
    34: "Page Down",
    35: "End",
    36: "Home",
    37: "Left",
    38: "Up",
    39: "Right",
    40: "Down",
    45: "Insert",
    46: "Delete",
    91: "Win",
    92: "Win",
    93: "Win",
    106: "Num *",
    107: "Num +",
    109: "Num -",
    110: "Num .",
    111: "Num /",
    144: "NumLock",
    145: "ScrollLock",
    186: ";",
    187: "=",
    188: ",",
    189: "-",
    190: ".",
    191: "/",
    192: "`",
    219: "[",
    220: "\\",
    221: "]",
    222: "'",
  };
  if (named[code]) return named[code];
  if (code >= 96 && code <= 105) return `Num ${code - 96}`;
  if ((code >= 48 && code <= 57) || (code >= 65 && code <= 90)) return String.fromCharCode(code);
  if (code >= 112 && code <= 135) return `F${code - 111}`;
  return String(code);
}

/** An action and its key: click, then press the new key (Esc cancels); × clears it. */
function KeyField({
  input,
  value,
  set,
  boundTo,
}: {
  input: Input;
  value: number;
  set: (code: number) => void;
  boundTo: (code: number) => string | null;
}) {
  const [listening, setListening] = useState(false);
  return (
    <span className="flex items-center justify-between gap-2">
      <span className="text-[11.5px] text-muted">{input.label}</span>
      <span className="inline-flex items-center gap-1">
        <BaseButton
          className={`h-[22px] min-w-24 rounded-md border px-2 text-[11.5px] ${
            listening ? "border-accent text-accent" : "border-line bg-panel"
          } ${value === -1 && !listening ? "text-muted/70" : ""}`}
          onClick={() => setListening(true)}
          onBlur={() => setListening(false)}
          onKeyDown={(e) => {
            if (!listening) return;
            e.preventDefault();
            const code = e.keyCode;
            setListening(false);
            if (code === 27) return;
            const other = boundTo(code);
            if (!other) return set(code);
            void confirmKey({ key: keyLabel(code), other }).then((yes) => yes && set(code));
          }}
        >
          {listening ? "Press a key… (Esc to cancel)" : keyLabel(value)}
        </BaseButton>
        <BaseButton
          aria-label={`Clear ${input.label ?? input.field}`}
          title="Clear"
          disabled={value === -1}
          onClick={() => set(-1)}
          className="grid size-[22px] place-items-center rounded-md text-muted hover:bg-active hover:text-fg disabled:opacity-30"
        >
          <XIcon aria-hidden="true" className="size-3" />
        </BaseButton>
      </span>
    </span>
  );
}

/** Rendered once, beside the pages. */
export function ConfirmKeyDialog() {
  return (
    <AlertDialog controller={confirmKey.controller}>
      <ConfirmContent<{ key: string; other: string }>>
        {(payload) => (
          <ConfirmBody
            title="Key already assigned"
            description={`${payload?.key} is already bound to “${payload?.other}”. Bind it to this action as well?`}
            confirm="Bind"
          />
        )}
      </ConfirmContent>
    </AlertDialog>
  );
}

const cardTone: Record<Item["tone"], string> = {
  none: "border-line",
  ok: "border-ok/45 inset-ring inset-ring-ok/8",
  run: "border-accent/35",
  warn: "border-warn/45",
  bad: "border-danger/45",
  mute: "border-line bg-panel! text-muted",
};

/** An item's picture: its icon, else its initials. */
function Picture({ item, px }: { item: Item; px: number }) {
  if (!item.icon && !item.initials) return null;
  return (
    <span
      className="grid shrink-0 place-items-center overflow-hidden rounded-md border border-white/5 bg-tile text-[10px] font-semibold text-muted"
      style={{ width: px, height: px }}
    >
      {item.icon ? <GameIcon icon={item.icon} px={px - 2} /> : item.initials}
    </span>
  );
}

const pictureSize = (i: Item) =>
  i.icon?.startsWith("gate/") || i.icon?.includes("/ship_") || i.icon?.includes("/pet") ? 48 : 30;

function Card({ item, runner }: { item: Item; runner: Runner }) {
  const [open, setOpen] = useState(false);
  if (item.empty)
    return (
      <div className="grid min-h-[96px] place-items-center rounded-[9px] border border-dashed border-line text-muted/70">
        {item.title}
      </div>
    );
  const details = item.actions.find((a) => a.label === "Details");
  return (
    <div
      className={`relative flex min-w-0 flex-col gap-[7px] rounded-[9px] border bg-surface px-2.5 py-[9px] ${cardTone[item.tone]} ${item.faded ? "opacity-50" : ""}`}
    >
      <div className="flex min-w-0 items-center gap-2">
        <Picture item={item} px={pictureSize(item)} />
        <div className="min-w-0 flex-1">
          <b className="block truncate font-semibold" title={item.title}>
            {item.title}
          </b>
          {(item.subtitle || item.price) && (
            <span className="flex items-center gap-1 truncate text-[11px] text-muted">
              {item.price && (
                <>
                  <MoneyText money={item.price} /> {item.subtitle ? "· " : "each"}
                </>
              )}
              {item.subtitle}
            </span>
          )}
        </div>
        {item.timer && <TimerChip left={item.timer.leftS} />}
        {item.chip && <Tag chip={item.chip} />}
        {item.big && <b className="text-xl font-semibold tabular-nums">{item.big}</b>}
        {item.level && !item.big && <span className="text-[11px] text-muted">{item.level}</span>}
      </div>
      {item.bar && <Meter fill={item.bar} />}
      <Lines item={item} />
      {item.meta.length > 0 && <Meta pairs={item.meta} />}
      {item.tiles.length > 0 && (
        <div className="flex flex-wrap gap-1">
          {item.tiles.map((t) => (
            <Tile key={t.key} item={t} small />
          ))}
        </div>
      )}
      {open && item.details.length > 0 && (
        <div className="border-t border-line pt-[7px]">
          <Meta pairs={item.details} />
        </div>
      )}
      <Foot
        item={item}
        runner={runner}
        onDetails={details ? () => setOpen((o) => !o) : undefined}
        open={open}
      />
    </div>
  );
}

function TimerChip({ left }: { left: number }) {
  return <Tag chip={{ text: duration(left), tone: left < 900 ? "warn" : "run" }} />;
}

/** A gate or a slot as a small upright card: picture, name, its one button or state. */
function TileCard({ item, runner }: { item: Item; runner: Runner }) {
  const act = item.actions[0];
  return (
    <div
      className={`flex min-w-0 flex-col items-center gap-[7px] rounded-[9px] border bg-surface px-2 py-[9px] text-center ${cardTone[item.tone]}`}
    >
      <span className="grid size-[72px] place-items-center overflow-hidden rounded-[10px] border border-white/5 bg-tile">
        {item.icon ? (
          <GameIcon icon={item.icon} px={64} />
        ) : (
          <span className="text-muted">{item.initials}</span>
        )}
      </span>
      <b className="truncate">{item.title}</b>
      {item.timer ? (
        <TimerChip left={item.timer.leftS} />
      ) : item.chip ? (
        <Tag chip={item.chip} />
      ) : act ? (
        <ActButton act={act} runner={runner} />
      ) : null}
    </div>
  );
}

function Lines({ item }: { item: Item }) {
  if (!item.lines.length) return null;
  return (
    <div className="flex flex-col gap-1 text-[11px]">
      {item.lines.map((l, i) => (
        <Fragment key={i}>
          <div className="flex items-center gap-2">
            <span className="min-w-0 flex-1 truncate text-muted">{l.label}</span>
            {l.fill ? (
              <span
                className={`tabular-nums ${l.fill.have < l.fill.need && l.fill.tone === "bad" ? "text-danger" : ""}`}
              >
                {compact(l.fill.have)} / {compact(l.fill.need)}
              </span>
            ) : l.text ? (
              <span className="text-muted tabular-nums">{l.text}</span>
            ) : (
              <span className={l.done ? "text-ok" : "text-muted/60"}>{l.done ? "✓" : "–"}</span>
            )}
          </div>
          {l.fill && <Meter fill={l.fill} />}
        </Fragment>
      ))}
    </div>
  );
}

function Meta({ pairs }: { pairs: [string, string][] }) {
  return (
    <div className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-[3px] text-[11.5px]">
      {pairs.map(([k, v], i) => (
        <Fragment key={`${k}${i}`}>
          <span className="text-muted">{k}</span>
          <b className="text-right font-normal tabular-nums">{v}</b>
        </Fragment>
      ))}
    </div>
  );
}

/** The main button right-most. */
const rank = (a: Act) => (a.style === "primary" || a.style === "go" ? 1 : 0);

/** The item's buttons: a note or the reason left, ⋯ then the rest right. */
function Foot({
  item,
  runner,
  onDetails,
  open,
}: {
  item: Item;
  runner: Runner;
  onDetails?: () => void;
  open?: boolean;
}) {
  const menu = item.actions.filter((a) => a.style === "menu");
  const buttons = item.actions
    .filter((a) => a.style !== "menu")
    .toSorted((a, b) => rank(a) - rank(b));
  const reason = buttons.map((a) => a.disabled ?? runner.off(a)).find((r) => r) ?? null;
  const note = item.note ?? (reason ? { text: reason, tone: "mute" as const } : null);
  if (!menu.length && !buttons.length && !note) return null;
  return (
    <div className="mt-auto flex flex-wrap items-center justify-end gap-1.5">
      {note && (
        <span className={`mr-auto text-[11px] ${toneText[note.tone] || "text-muted"}`}>
          {note.text}
        </span>
      )}
      {menu.length > 0 && <MoreMenu acts={menu} runner={runner} title={item.title} />}
      {buttons.map((a) =>
        a.label === "Details" && onDetails ? (
          <BaseButton
            key={a.label}
            className={smallButton("plain")}
            onClick={() => {
              if (!open) void runner.run(a, {});
              onDetails();
            }}
            disabled={!!runner.off(a)}
          >
            {open ? "Hide" : "Details"}
          </BaseButton>
        ) : (
          <ActWithInputs key={a.label} act={a} runner={runner} id={`${item.key}/${a.label}`} />
        ),
      )}
    </div>
  );
}

function MoreMenu({ acts, runner, title }: { acts: Act[]; runner: Runner; title: string }) {
  return (
    <Menu>
      <MenuTrigger
        aria-label={`More for ${title}`}
        className={`${buttonClass("default", "icon-xs")} text-muted`}
      >
        <EllipsisIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end" className={popup}>
        {acts.map((a) => {
          const why = a.disabled ?? runner.off(a);
          return (
            <MenuItem
              key={a.label}
              disabled={!!why}
              className={popupItem}
              onSelect={() => runner.run(a, {})}
            >
              <span className="flex-1">{a.label}</span>
              {why && <span className="text-[11px] text-muted">{why}</span>}
            </MenuItem>
          );
        })}
      </MenuContent>
    </Menu>
  );
}

/** A button with what goes in it: its inputs, a total and what's short, then the button. */
export function ActWithInputs({
  act,
  runner,
  id,
  size = "small",
}: {
  act: Act;
  runner: Runner;
  id: string;
  size?: "small" | "header";
}) {
  const [values, setValues] = useState<Record<string, unknown>>(() => initial(act.inputs));
  const set = (field: string, v: unknown) => setValues((old) => ({ ...old, [field]: v }));
  const priced = act.inputs.flatMap((input) => {
    const k = input.kind;
    if (k.type !== "number" || !k.each) return [];
    const total = Number(values[input.field] ?? k.value) * k.each.amount;
    return [{ total, have: k.have, each: k.each.amount }];
  });
  const lacking = priced.find((p) => p.have !== null && p.total > p.have);
  const short = lacking ? `short ${compact(lacking.total - (lacking.have ?? 0))}` : null;
  const totals = lacking
    ? []
    : priced.filter((p) => p.each !== 1).map((p) => `= ${compact(p.total)}`);
  return (
    <span className="inline-flex flex-wrap items-center justify-end gap-1.5" data-act={id}>
      {act.inputs.map((input) => (
        <InputField
          key={input.field}
          input={input}
          value={values[input.field]}
          set={(v) => set(input.field, v)}
        />
      ))}
      {totals.map((t) => (
        <span key={t} className="text-[11px] text-muted tabular-nums">
          {t}
        </span>
      ))}
      {short && <span className="text-[11px] text-danger tabular-nums">{short}</span>}
      <ActButton
        act={act}
        runner={runner}
        values={values}
        extraOff={short ? "Not enough" : null}
        size={size}
      />
    </span>
  );
}

function initial(inputs: Input[]): Record<string, unknown> {
  return Object.fromEntries(
    inputs.map((i) => [
      i.field,
      i.kind.type === "text" || i.kind.type === "key" ? "" : i.kind.value,
    ]),
  );
}

function InputField({
  input,
  value,
  set,
}: {
  input: Input;
  value: unknown;
  set: (v: unknown) => void;
}) {
  const k = input.kind;
  const label = input.label ?? input.field;
  switch (k.type) {
    case "number":
      return (
        <span className="inline-flex items-center gap-1 text-[11.5px] text-muted">
          {input.label && <span>{input.label}</span>}
          <NumberInput
            value={Number(value)}
            min={k.min}
            max={k.max ?? undefined}
            step={k.step}
            onValueChange={(v) => v !== null && set(v)}
          >
            <NumberInputGroup className="inline-flex h-[22px] items-center rounded-md border border-line bg-panel text-[11.5px]">
              <NumberInputDecrement
                aria-label={`Less ${label}`}
                className="px-1.5 text-muted hover:text-fg"
              >
                −
              </NumberInputDecrement>
              <NumberInputControl
                aria-label={label}
                className="h-full w-16 border-x border-line bg-transparent text-center text-fg tabular-nums outline-none"
              />
              <NumberInputIncrement
                aria-label={`More ${label}`}
                className="px-1.5 text-muted hover:text-fg"
              >
                +
              </NumberInputIncrement>
            </NumberInputGroup>
          </NumberInput>
          {k.max !== null && k.min === 0 && (
            <BaseButton
              className="text-[11px] text-accent hover:underline"
              onClick={() => set(k.max)}
            >
              Max
            </BaseButton>
          )}
        </span>
      );
    case "choice":
      return (
        <SegmentedControl
          aria-label={label}
          value={String(value)}
          onValueChange={(v) => v !== null && set(v)}
          className={segmented}
        >
          {k.options.map(([v, text]) => (
            <SegmentedControlItem key={v} value={v} className={segment}>
              {text}
            </SegmentedControlItem>
          ))}
        </SegmentedControl>
      );
    case "toggle":
      return (
        <Checkbox
          checked={!!value}
          onChange={set}
          className="items-center text-[11.5px] text-muted"
        >
          {input.label}
        </Checkbox>
      );
    case "text":
      return (
        <TextInput
          aria-label={k.placeholder}
          placeholder={k.placeholder}
          value={typeof value === "string" ? value : ""}
          onValueChange={set}
          className="h-[26px] w-44 rounded-md border border-line bg-panel px-2 text-[12px] outline-none placeholder:text-muted/60 focus:border-accent"
        />
      );
    case "key":
      return null;
  }
}

/** A button: off with a reason as its title; returns its promise so it shows pending. */
export function ActButton({
  act,
  runner,
  values = {},
  extraOff = null,
  size = "small",
}: {
  act: Act;
  runner: Runner;
  values?: Record<string, unknown>;
  extraOff?: string | null;
  size?: "small" | "header";
}) {
  const why = act.disabled ?? runner.off(act) ?? extraOff;
  const textInput = act.inputs.find((i) => i.kind.type === "text" && !i.kind.optional);
  const empty =
    textInput &&
    !(typeof values[textInput.field] === "string" && (values[textInput.field] as string).trim());
  const cls = size === "header" ? buttonClass(variant(act.style), "sm") : smallButton(act.style);
  return (
    <BaseButton
      className={cls}
      disabled={!!why || !!empty}
      title={why ?? undefined}
      onClick={() => runner.run(act, values)}
    >
      {act.label}
    </BaseButton>
  );
}

/** Icon tiles; one with details opens them in the side panel, else a click is its button. */
function Tiles({ items, runner, small }: { items: Item[]; runner: Runner; small: boolean }) {
  const [picked, setPicked] = useState<string | null>(null);
  const withDetails = items.some((i) => i.details.length);
  const shown = items.find((i) => i.key === picked) ?? (withDetails ? items[0] : undefined);
  const grid = (
    <div
      className={`grid gap-1.5 ${small ? "grid-cols-[repeat(auto-fill,40px)]" : "grid-cols-[repeat(auto-fill,64px)]"}`}
    >
      {items.map((i) => {
        const act = i.actions[0];
        const off = act ? (act.disabled ?? runner.off(act)) : null;
        return (
          <BaseButton
            key={i.key}
            title={[i.title, i.subtitle, off].filter(Boolean).join("\n")}
            onClick={() => {
              if (withDetails) setPicked(i.key);
              else if (act && !off) void runner.run(act, {});
            }}
            className="rounded-lg"
          >
            <Tile
              item={{ ...i, selected: i.selected || (withDetails && shown?.key === i.key) }}
              small={small}
            />
          </BaseButton>
        );
      })}
    </div>
  );
  if (!withDetails || !shown) return grid;
  return (
    <div className="grid grid-cols-1 items-start gap-3 @xl:grid-cols-[minmax(0,1fr)_260px]">
      {grid}
      <aside className="flex flex-col gap-2.5 rounded-[9px] border border-line bg-panel p-3">
        <div className="flex items-center gap-2">
          <Picture item={shown} px={48} />
          <div className="min-w-0">
            <b>{shown.title}</b>
            {shown.subtitle && (
              <div className="truncate font-mono text-[11px] text-muted">{shown.subtitle}</div>
            )}
          </div>
        </div>
        <Meta pairs={shown.details} />
      </aside>
    </div>
  );
}

/**
 * A slot of a row: a fitted item's menu has its own buttons (Take off); an empty one's lists
 * what the row takes (`fits`); one with neither is only shown.
 */
function Slot({
  slot,
  fits,
  row,
  runner,
}: {
  slot: Item;
  fits: Act[];
  row: string;
  runner: Runner;
}) {
  const acts = slot.empty ? fits : slot.actions;
  if (!acts.length) return <Tile item={slot} small tag={slot.subtitle} />;
  return (
    <Menu>
      <MenuTrigger
        aria-label={slot.empty ? `Fit into ${row}` : `${slot.title} in ${row}`}
        title={slot.empty ? undefined : [slot.title, slot.subtitle].filter(Boolean).join(" · ")}
        className="rounded-lg hover:brightness-125 focus-visible:outline-2 focus-visible:outline-accent"
      >
        {slot.empty ? (
          <div className="size-10 rounded-lg border border-dashed border-line hover:border-muted" />
        ) : (
          <Tile item={slot} small tag={slot.subtitle} />
        )}
      </MenuTrigger>
      <MenuContent align="start" className={`${popup} max-h-72 overflow-y-auto`}>
        {acts.map((a) => {
          const why = a.disabled ?? runner.off(a);
          return (
            <MenuItem
              key={a.label}
              disabled={!!why}
              className={popupItem}
              onSelect={() => runner.run(a, {})}
            >
              <span className="flex-1">{a.label}</span>
              {why && <span className="text-[11px] text-muted">{why}</span>}
            </MenuItem>
          );
        })}
      </MenuContent>
    </Menu>
  );
}

/** An item's icon; `tag`, a word on it (the ammo a CPU buys). */
function Tile({ item, small, tag }: { item: Item; small?: boolean; tag?: string | null }) {
  const size = small ? "size-10" : "size-16";
  if (item.empty) return <div className={`${size} rounded-lg border border-dashed border-line`} />;
  return (
    <div
      className={`relative grid ${size} place-items-center rounded-lg border bg-surface ${
        item.selected
          ? "border-accent shadow-[0_0_0_1px_var(--color-accent)]"
          : item.tone === "ok"
            ? "border-ok/60"
            : "border-line"
      } ${item.faded ? "opacity-35" : ""}`}
      title={small ? item.title : undefined}
    >
      {item.icon ? (
        <GameIcon icon={item.icon} px={small ? 32 : 46} />
      ) : (
        <span className="text-[10px] font-semibold text-muted">
          {item.initials ?? item.title.slice(0, 2)}
        </span>
      )}
      {item.level && (
        <span className="absolute top-0.5 left-[3px] text-[9.5px] font-semibold text-warn">
          {item.level}
        </span>
      )}
      {item.equipped && <span className="absolute top-1 right-1 size-1.5 rounded-full bg-ok" />}
      {tag && (
        <span className="absolute inset-x-0 bottom-0 truncate px-px text-center text-[8.5px] leading-tight font-semibold text-accent [text-shadow:0_1px_2px_#000]">
          {tag}
        </span>
      )}
      {item.amount !== null && (
        <span className="absolute right-[3px] bottom-0.5 text-[10px] tabular-nums [text-shadow:0_1px_2px_#000]">
          {compact(item.amount)}
        </span>
      )}
    </div>
  );
}

function Table({
  columns,
  items,
  runner,
}: {
  columns: { label: string; numeric: boolean }[];
  items: Item[];
  runner: Runner;
}) {
  const [open, setOpen] = useState<string | null>(null);
  const bars = items.some((i) => i.bar);
  const acts = items.some((i) => i.actions.length || i.chip);
  // In a narrow pane the table keeps a width its columns read at and scrolls in its box.
  const least = `${columns.length * 5.5 + (bars ? 9 : 0) + (acts ? 5 : 0)}rem`;
  return (
    <div className="overflow-x-auto rounded-[9px] border border-line bg-panel">
      <table
        style={{ "--least": least } as CSSProperties}
        className="w-full border-collapse tabular-nums @max-xl:min-w-(--least)"
      >
        <thead>
          <tr className="border-b border-line text-left text-[10.5px] text-muted">
            {columns.map((c) => (
              <th
                key={c.label}
                className={`px-2 py-[5px] font-medium whitespace-nowrap ${c.numeric ? "text-right" : ""}`}
              >
                {c.label}
              </th>
            ))}
            {bars && <th aria-label="Fill" className="w-36" />}
            {acts && <th aria-label="Actions" />}
          </tr>
        </thead>
        <tbody>
          {items.map((i) => {
            const form = i.actions.find((a) => a.inputs.length);
            const isOpen = open === i.key;
            return (
              <Fragment key={i.key}>
                <tr
                  className={`border-b border-white/5 last:border-0 ${i.tone === "ok" ? "bg-ok/5" : ""} ${isOpen ? "bg-white/3" : ""} ${form ? "cursor-default" : ""}`}
                  onClick={form ? () => setOpen(isOpen ? null : i.key) : undefined}
                >
                  {i.cells.map((c, n) => (
                    <td
                      key={n}
                      className={`h-[34px] px-2 py-[5px] align-middle ${columns[n]?.numeric ? "text-right" : ""} ${
                        // Narrow: short cells keep to one line, long text wraps at a readable width.
                        c.text.length > 40 ? "@max-xl:min-w-56" : "@max-xl:whitespace-nowrap"
                      } ${
                        c.chip ? "" : toneText[c.tone]
                      } ${c.mono ? "font-mono text-[11.5px]" : ""}`}
                    >
                      {c.chip ? (
                        <Tag chip={{ text: c.text, tone: c.tone }} />
                      ) : c.icon ? (
                        <span className="flex items-center gap-2">
                          <span className="grid size-6 place-items-center overflow-hidden rounded-[5px] border border-white/5 bg-tile">
                            <GameIcon icon={c.icon} px={22} />
                          </span>
                          {c.text}
                        </span>
                      ) : (
                        c.text
                      )}
                    </td>
                  ))}
                  {bars && <td className="px-2">{i.bar && <Meter fill={i.bar} thick />}</td>}
                  {acts && (
                    <td
                      className="w-px px-2 text-right whitespace-nowrap"
                      onClick={(e) => e.stopPropagation()}
                    >
                      <span className="inline-flex items-center gap-1.5">
                        {i.chip && <Tag chip={i.chip} />}
                        {i.actions.filter((a) => a.style === "menu").length > 0 && (
                          <MoreMenu
                            acts={i.actions.filter((a) => a.style === "menu")}
                            runner={runner}
                            title={i.title}
                          />
                        )}
                        {i.actions
                          .filter((a) => a.style !== "menu" && !a.inputs.length)
                          .map((a) => (
                            <Fragment key={a.label}>
                              {a.disabled && (
                                <span className="text-[11px] text-muted">{a.disabled}</span>
                              )}
                              <ActButton act={a} runner={runner} />
                            </Fragment>
                          ))}
                        {form && (
                          <BaseButton
                            aria-label={isOpen ? `Close ${i.title}` : `Open ${i.title}`}
                            onClick={() => setOpen(isOpen ? null : i.key)}
                            className="text-muted hover:text-fg"
                          >
                            {isOpen ? (
                              <ChevronDownIcon className="size-3.5" />
                            ) : (
                              <ChevronRightIcon className="size-3.5" />
                            )}
                          </BaseButton>
                        )}
                      </span>
                    </td>
                  )}
                </tr>
                {isOpen && form && (
                  <tr className="bg-white/3">
                    <td
                      colSpan={columns.length + (bars ? 1 : 0) + (acts ? 1 : 0)}
                      className="px-2 pt-1 pb-3 pl-10"
                    >
                      <div className="flex justify-end">
                        <ActWithInputs act={form} runner={runner} id={`${i.key}/${form.label}`} />
                      </div>
                    </td>
                  </tr>
                )}
              </Fragment>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

/** One large card: a ring counting down, its title, chip and button, its lines below. */
function Hero({ item, runner }: { item: Item; runner: Runner }) {
  return (
    <div
      className={`flex items-center gap-4 rounded-[9px] border bg-surface p-3.5 ${cardTone[item.tone]}`}
    >
      {item.timer ? (
        <Ring left={item.timer.leftS} total={item.timer.totalS} size={120} />
      ) : (
        <div className="grid size-16 shrink-0 place-items-center rounded-full border-4 border-white/8 text-muted">
          –
        </div>
      )}
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <div className="flex items-center gap-2">
          <b className="text-sm">{item.title}</b>
          {item.chip && <Tag chip={item.chip} />}
          <span className="flex-1" />
          {item.actions.map((a) => (
            <ActButton key={a.label} act={a} runner={runner} size="header" />
          ))}
        </div>
        {item.subtitle && <span className="text-muted">{item.subtitle}</span>}
        <Lines item={item} />
        {item.actions.map((a) => {
          const why = a.disabled ?? runner.off(a);
          return why ? (
            <span key={a.label} className="text-[11px] text-muted">
              {why}
            </span>
          ) : null;
        })}
      </div>
    </div>
  );
}

/** The client's stage: each window's frame where it sits. */
const STAGE = { width: 1264, height: 761 };

function Placement({ items }: { items: Item[] }) {
  return (
    <svg
      role="img"
      aria-label="Window placement"
      viewBox={`0 0 ${STAGE.width} ${STAGE.height}`}
      className="aspect-[1264/761] w-full max-w-[720px] rounded-[9px] border border-line bg-panel"
    >
      <defs>
        <pattern id="stage-grid" width="40" height="40" patternUnits="userSpaceOnUse">
          <path d="M40 0H0V40" fill="none" stroke="rgb(255 255 255 / 0.03)" strokeWidth="2" />
        </pattern>
      </defs>
      <rect width={STAGE.width} height={STAGE.height} fill="url(#stage-grid)" />
      {items.map((i) => {
        const [x, y, w, h] = i.frame!;
        const open = i.tone === "ok";
        return (
          <g key={i.key} className={open ? "text-accent" : "text-muted"}>
            <title>{`${i.title}: ${x},${y}  ${w} × ${h}${open ? " (open)" : ""}`}</title>
            <rect
              x={x}
              y={y}
              width={w}
              height={h}
              rx={6}
              fill="currentColor"
              fillOpacity={open ? 0.08 : 0.02}
              stroke="currentColor"
              strokeWidth={2}
              strokeDasharray={open ? undefined : "8 6"}
            />
            <text x={x + 12} y={y + 34} fill="currentColor" fontSize={26}>
              {i.title}
            </text>
          </g>
        );
      })}
    </svg>
  );
}
