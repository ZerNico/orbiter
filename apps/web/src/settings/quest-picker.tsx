// The Quest module's quests to take: every quest an account was shown, by its title, what it
// asks for, and whether the module can work it; filtered by name, type and what's ticked.

import { useState } from "react";
import { useClient } from "../client";
import type { QuestView } from "../generated/QuestView";
import { Checkbox } from "../ui/checkbox";
import { Choice, SubLabel } from "./fields";
import { SearchField } from "../ui/search-field";

const ALL_TYPES = "All types";

/** A quest's conditions as chips: `Kill Saimon 100`, `Within 1 min`. */
export function QuestChips({ quest, progress }: { quest: QuestView; progress?: boolean }) {
  // The same condition more than once (four spots on one map, say) shows once, counted.
  const chips: { c: QuestView["conditions"][number]; times: number }[] = [];
  for (const c of quest.conditions) {
    const same = progress
      ? undefined
      : chips.find((x) => x.c.what === c.what && x.c.goal === c.goal);
    if (same) same.times += 1;
    else chips.push({ c, times: 1 });
  }
  return (
    <span className="flex flex-wrap gap-1">
      {chips.map(({ c, times }, i) => (
        <span
          key={i}
          className={`inline-flex items-center gap-1 rounded bg-hover px-1.5 py-0.5 text-[11px] ${
            c.done ? "text-muted line-through" : "text-fg"
          }`}
        >
          {c.what}
          {c.goal > 1 && (
            <span className="text-muted tabular-nums">
              {progress ? `${c.progress}/${c.goal}` : c.goal}
            </span>
          )}
          {times > 1 && <span className="text-muted">×{times}</span>}
        </span>
      ))}
    </span>
  );
}

/** What a quest is searched by: its title, id, type and conditions. */
export const questWords = (q: QuestView) =>
  `${q.name} ${q.id} ${q.kind} ${q.conditions.map((c) => c.what).join(" ")}`.toLowerCase();

/** Its title, else its type and id. */
export const questName = (q: QuestView) => q.name || `${q.kind} ${q.id}`;

export function QuestPicker({
  take,
  toggle,
}: {
  take: number[];
  /** Ticks or unticks one, on the newest list (quick ticks don't undo each other). */
  toggle: (id: number, on: boolean) => void;
}) {
  const [search, setSearch] = useState("");
  const [type, setType] = useState<string | null>(null);
  const [tickedOnly, setTickedOnly] = useState(false);
  const [doable, setDoable] = useState(true);
  const seen = useClient((s) => s.quests);
  const known = seen.filter((q) => take.includes(q.id) || q.conditions.length > 0);
  const types = [...new Set(known.map((q) => q.kind))].toSorted();
  const shown = known
    .filter((q) => !search || questWords(q).includes(search.toLowerCase()))
    .filter((q) => !type || q.kind === type)
    .filter((q) => !tickedOnly || take.includes(q.id))
    .filter((q) => !doable || q.workable || take.includes(q.id))
    .toSorted(
      (a, b) =>
        Number(take.includes(b.id)) - Number(take.includes(a.id)) ||
        a.minLevel - b.minLevel ||
        a.id - b.id,
    );
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-baseline justify-between">
        <SubLabel>Quests to take</SubLabel>
        <span className="text-xs text-muted tabular-nums">
          {take.length} ticked · {shown.length} shown
        </span>
      </div>
      <div className="flex flex-wrap items-center gap-3">
        <SearchField
          small
          label="Search quests"
          value={search}
          onValueChange={setSearch}
          className="w-56"
        />
        <Choice
          compact
          label="Quest type"
          width="w-36"
          value={type}
          options={types}
          name={(t) => t}
          none={ALL_TYPES}
          onChange={setType}
        />
        <Checkbox checked={doable} onChange={setDoable}>
          <span className="text-xs">Bot can do</span>
        </Checkbox>
        <Checkbox checked={tickedOnly} onChange={setTickedOnly}>
          <span className="text-xs">Ticked only</span>
        </Checkbox>
      </div>
      <div className="flex max-h-96 flex-col overflow-auto rounded-md border border-line">
        {shown.length === 0 && (
          <span className="p-3 text-xs text-muted">
            {known.length === 0
              ? "Quests show once an account visited a quest giver."
              : "No quest matches."}
          </span>
        )}
        {shown.map((q) => (
          <div
            key={q.id}
            className="border-b border-line/60 px-2.5 py-2 last:border-b-0 hover:bg-hover"
          >
            <Checkbox
              className="w-full items-start"
              checked={take.includes(q.id)}
              onChange={(on) => toggle(q.id, on)}
            >
              <span className="flex min-w-0 flex-1 flex-col gap-1">
                <span className="flex items-baseline gap-2 text-sm">
                  <span className={q.workable ? "text-fg" : "text-muted"}>{questName(q)}</span>
                  {!q.workable && (
                    <span
                      className="rounded border border-line px-1 text-[10px] text-muted uppercase"
                      title="The Quest module can't work this one: it can be taken, then done by hand"
                    >
                      manual
                    </span>
                  )}
                  <span className="ml-auto shrink-0 text-xs text-muted">
                    {q.kind}
                    {q.minLevel > 0 && ` · Lv ${q.minLevel}`}
                  </span>
                </span>
                <QuestChips quest={q} />
              </span>
            </Checkbox>
          </div>
        ))}
      </div>
    </div>
  );
}
