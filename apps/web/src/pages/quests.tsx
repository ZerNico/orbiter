// An account's Quests tab: where the ship stands with the quest giver and the one action for it,
// the quests running and their progress, then those on offer. The offer list is whole only at a
// quest giver (the server sends every quest there), and a quest is taken only there.

import { useState } from "react";
import { call, useGame } from "../client";
import type { AccountView } from "../generated/AccountView";
import type { GameView } from "../generated/GameView";
import type { QuestView } from "../generated/QuestView";
import { QuestChips, questName, questWords } from "../settings/quest-picker";
import { Button } from "../ui/button";
import { attempt } from "../ui/attempt";
import { SearchField } from "../ui/search-field";
import { sectionLabel } from "../ui/styles";
import { timeLeft } from "../ui/format";
import { matches, words } from "../ui/words";

/** Where the ship stands with the quest giver, and the button for it. */
function GiverStrip({ id, game, running }: { id: string; game: GameView; running: number }) {
  const going = !game.atQuestGiver && game.doing === "Quest giver";
  const where = game.atQuestGiver
    ? "At the quest giver"
    : going
      ? "Flying to the quest giver"
      : "Away from the quest giver";
  const slots =
    game.questSlots === undefined
      ? null
      : `${game.questSlots} slot${game.questSlots === 1 ? "" : "s"} free`;
  return (
    <div className="flex items-center gap-3">
      <div className="flex min-w-0 flex-col text-xs">
        <span className="inline-flex items-center gap-1.5">
          <span
            aria-hidden="true"
            className={`size-1.5 rounded-full ${game.atQuestGiver ? "bg-ok" : going ? "bg-accent" : "bg-muted"}`}
          />
          {where}
        </span>
        <span className="text-muted">
          {running} running{slots && ` · ${slots}`}
        </span>
      </div>
      <Button
        variant="primary"
        className="ml-auto"
        disabled={game.atQuestGiver || going}
        onClick={() =>
          void attempt("Couldn't send the ship", () => call({ type: "VisitQuestGiver", id }))
        }
      >
        Visit quest giver
      </Button>
    </div>
  );
}

export function QuestsPage({ account }: { account: AccountView | undefined }) {
  const [search, setSearch] = useState("");
  const game = useGame(account?.id);
  if (!account || !game) {
    return <p className="text-xs text-muted">Quests show once the account is in the game.</p>;
  }
  const id = account.id;
  const running = game.quests.filter((q) => q.status === "running");
  const offered = game.quests.filter((q) => q.status === "available");
  const shown = offered
    .filter((q) => matches(questWords(q), words(search)))
    .toSorted((a, b) => a.minLevel - b.minLevel || a.id - b.id);
  const urgent = game.urgent;
  const urgentLeft = game.urgentLeftS === undefined ? null : timeLeft(game.urgentLeftS);
  const accept = (quest: number, isUrgent: boolean) => (
    <Button
      size="xs"
      disabled={!game.atQuestGiver}
      title={game.atQuestGiver ? undefined : "Only at the quest giver"}
      onClick={() =>
        void attempt("Couldn't take the quest", () =>
          call({ type: "AcceptQuest", id, quest, urgent: isUrgent }),
        )
      }
    >
      Accept
    </Button>
  );
  return (
    <div className="flex flex-col gap-4">
      <GiverStrip id={id} game={game} running={running.length} />
      {urgent?.status === "available" && (
        <section className="flex flex-col gap-1.5">
          <h3 className={`flex justify-between ${sectionLabel}`}>
            <span>Urgent</span>
            {urgentLeft && (
              <span className="font-normal tracking-normal normal-case">{urgentLeft} left</span>
            )}
          </h3>
          <Row quest={urgent}>{accept(urgent.id, true)}</Row>
        </section>
      )}
      <section className="flex flex-col gap-1.5">
        <h3 className={sectionLabel}>Running</h3>
        {running.length === 0 ? (
          <p className="text-xs text-muted">No running quest.</p>
        ) : (
          <div className="flex flex-col">
            {running.map((q) => (
              <Row
                key={q.id}
                quest={q}
                progress
                note={urgent?.id === q.id && urgentLeft ? `${urgentLeft} left` : undefined}
              />
            ))}
          </div>
        )}
      </section>
      <section className="flex flex-col gap-1.5">
        <h3 className={sectionLabel}>On offer</h3>
        {offered.length > 0 && (
          <SearchField
            small
            label="Search quests on offer"
            value={search}
            onValueChange={setSearch}
          />
        )}
        {shown.length === 0 ? (
          <p className="text-xs text-muted">
            {offered.length === 0
              ? "The quest giver shows what's on offer: visit it."
              : "No quest matches."}
          </p>
        ) : (
          <div className="flex flex-col">
            {shown.map((q) => (
              <Row key={q.id} quest={q}>
                {accept(q.id, false)}
              </Row>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}

function Row({
  quest: q,
  progress = false,
  note,
  children,
}: {
  quest: QuestView;
  progress?: boolean;
  /** Said after its type (the time left on an urgent quest). */
  note?: string;
  children?: React.ReactNode;
}) {
  const state = q.status !== "running" && q.status !== "available" ? q.status : null;
  return (
    <div className="flex items-start gap-3 border-b border-line/60 py-2 last:border-b-0">
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <span className="flex items-baseline gap-2 text-sm">
          <span className={q.workable || progress ? "text-fg" : "text-muted"}>{questName(q)}</span>
          {q.selected && <span className="text-[10px] text-accent uppercase">tracked</span>}
          {!q.workable && q.conditions.length > 0 && (
            <span
              className="rounded border border-line px-1 text-[10px] text-muted uppercase"
              title="The Quest module can't work this one"
            >
              manual
            </span>
          )}
          <span className="ml-auto shrink-0 text-xs text-muted">
            {q.kind}
            {q.minLevel > 0 && ` · Lv ${q.minLevel}`}
            {state && ` · ${state}`}
            {note && ` · ${note}`}
          </span>
        </span>
        <QuestChips quest={q} progress={progress} />
      </div>
      {children && <span className="inline-flex shrink-0 self-center">{children}</span>}
    </div>
  );
}
