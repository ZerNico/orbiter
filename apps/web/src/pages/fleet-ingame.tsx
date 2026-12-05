// The Fleet's In-game groups: per game server, the groups the fleet's accounts are in (each a
// card: its leader, members and their maps; lead, kick, leave, add, disband, keep together),
// then the accounts in none, to pick and form a new group from.

import { Input } from "@ui-sdk/react/input";
import {
  Menu,
  MenuContent,
  MenuGroup,
  MenuGroupLabel,
  MenuItem,
  MenuSeparator,
  MenuTrigger,
} from "@ui-sdk/react/menu";
import { PlusIcon } from "lucide-react";
import { useState } from "react";
import { serverOf } from "../accounts/groups";
import { call, useClient } from "../client";
import type { AccountView } from "../generated/AccountView";
import type { GroupAction } from "../generated/GroupAction";
import { attempt } from "../ui/attempt";
import { Button, buttonClass } from "../ui/button";
import { Checkbox } from "../ui/checkbox";
import { popup, popupItem, sectionLabel, inputBase } from "../ui/styles";
import { buildGroups, type Card, inGame, type Row } from "./ingame-groups";

const act = (account: AccountView, action: GroupAction) =>
  attempt("Couldn't do that", () => call({ type: "Group", id: account.id, action }));

export function IngameGroups({ accounts }: { accounts: AccountView[] }) {
  const online = accounts.filter(inGame);
  const servers = [...new Set(online.map(serverOf))].toSorted();
  if (servers.length === 0) {
    return <p className="mt-24 text-center text-muted">No account in the game</p>;
  }
  return (
    <div className="flex flex-col gap-6 px-4 pt-2.5 pb-6 sm:px-5">
      {servers.map((server) => (
        <Server
          key={server}
          server={server}
          accounts={online.filter((a) => serverOf(a) === server)}
        />
      ))}
    </div>
  );
}

function Server({ server, accounts }: { server: string; accounts: AccountView[] }) {
  // In the order picked: the first leads.
  const [picked, setPicked] = useState<string[]>([]);
  const { cards, free } = buildGroups(accounts);
  const chosen = picked.filter((id) => free.some((a) => a.id === id));
  return (
    <section aria-label={server} className="flex flex-col gap-2.5">
      <div className="flex items-center gap-2">
        <h2 className="text-sm font-semibold">In-game groups</h2>
        <span className="rounded-full border border-line px-2 text-[11px] text-muted">
          {server}
        </span>
        <span className="flex-1" />
        <Button
          variant="primary"
          disabled={chosen.length < 2}
          onClick={() =>
            void attempt("Couldn't form the group", async () => {
              await call({ type: "FormGroup", ids: chosen });
              setPicked([]);
            })
          }
        >
          New group from selection
        </Button>
      </div>
      {cards.length > 0 && (
        <div className="grid gap-2.5 md:grid-cols-2">
          {cards.map((card) => (
            <GroupCard key={card.leader} card={card} free={free} />
          ))}
        </div>
      )}
      <div className="flex flex-col gap-1.5">
        <h3 className={sectionLabel}>Not in a group</h3>
        {free.length === 0 ? (
          <p className="text-xs text-muted">–</p>
        ) : (
          <div className="flex flex-wrap gap-1.5">
            {free.map((a) => {
              const at = chosen.indexOf(a.id);
              return (
                <button
                  key={a.id}
                  type="button"
                  aria-pressed={at >= 0}
                  onClick={() =>
                    setPicked(at >= 0 ? chosen.filter((id) => id !== a.id) : [...chosen, a.id])
                  }
                  className="inline-flex h-6 items-center gap-1.5 rounded-full border border-line px-2.5 text-xs hover:bg-hover aria-pressed:border-accent aria-pressed:bg-accent/15"
                >
                  <Dot on />
                  {a.name}
                  {at === 0 && <span className="text-warn">★</span>}
                  <span className="text-muted">{a.game?.mapName}</span>
                </button>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
}

function GroupCard({ card, free }: { card: Card; free: AccountView[] }) {
  const lead = card.leaderAccount;
  const profiles = useClient((s) => s.profiles);
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState("");
  const inCard = new Set(card.rows.map((r) => r.id));
  const known = Object.entries(
    profiles.find((p) => p.name === lead?.profile)?.profile.players ?? {},
  )
    .filter((entry) => entry[1] !== undefined && !inCard.has(Number(entry[0])))
    .map(([id, p]) => ({ id: Number(id), name: p?.username || id, tags: p?.tags ?? [] }));
  return (
    <div className="flex flex-col rounded-lg border border-line bg-surface px-3 py-2.5">
      <div className="mb-1.5 flex items-center gap-2">
        <h4 className="min-w-0 flex-1 truncate text-[13px] font-medium">Group of {card.name}</h4>
        {lead && (
          <Checkbox
            checked={lead.pact?.keep ?? false}
            onChange={(keep) =>
              void attempt("Couldn't change it", () =>
                call({ type: "KeepGroup", id: lead.id, keep }),
              )
            }
          >
            <span className="text-xs text-muted">Keep together</span>
          </Checkbox>
        )}
      </div>
      {card.rows.map((row) => (
        <Member key={row.id} row={row} card={card} />
      ))}
      {naming && lead && (
        <form
          className="mt-2 flex gap-1.5"
          onSubmit={(e) => {
            e.preventDefault();
            if (!name.trim()) return;
            void act(lead, { type: "invite", name: name.trim() });
            setName("");
            setNaming(false);
          }}
        >
          <Input
            autoFocus
            aria-label="Player name"
            placeholder="Player name"
            value={name}
            onValueChange={setName}
            className={`${inputBase} h-7 min-w-0 flex-1`}
          />
          <Button type="submit">Invite</Button>
          <Button variant="ghost" onClick={() => setNaming(false)}>
            Cancel
          </Button>
        </form>
      )}
      {lead && (
        <div className="mt-2 flex gap-1.5">
          <Menu>
            <MenuTrigger className={buttonClass()}>
              <PlusIcon aria-hidden="true" />
              Add
            </MenuTrigger>
            <MenuContent
              align="start"
              className={`${popup} max-h-(--available-height) w-60 overflow-y-auto`}
            >
              <MenuGroup>
                <MenuGroupLabel className={`px-2 py-1 ${sectionLabel}`}>
                  Your accounts
                </MenuGroupLabel>
                {free.length === 0 && <p className="px-2 py-1 text-xs text-muted">–</p>}
                {free.map((a) => (
                  <MenuItem
                    key={a.id}
                    className={popupItem}
                    onSelect={() =>
                      attempt("Couldn't add it", () =>
                        call({ type: "AddToGroup", id: lead.id, account: a.id }),
                      )
                    }
                  >
                    <Dot on />
                    <span className="min-w-0 flex-1 truncate">{a.name}</span>
                    <span className="text-xs text-muted">{a.game?.mapName}</span>
                  </MenuItem>
                ))}
              </MenuGroup>
              {known.length > 0 && (
                <MenuGroup>
                  <MenuGroupLabel className={`px-2 pt-2 pb-1 ${sectionLabel}`}>
                    Known players
                  </MenuGroupLabel>
                  {known.map((p) => (
                    <MenuItem
                      key={p.id}
                      className={popupItem}
                      onSelect={() => act(lead, { type: "inviteId", player: p.id })}
                    >
                      <span className="min-w-0 flex-1 truncate">{p.name}</span>
                      <span className="truncate text-xs text-muted">{p.tags.join(", ")}</span>
                    </MenuItem>
                  ))}
                </MenuGroup>
              )}
              <MenuSeparator className="my-1 h-px bg-line" />
              <MenuItem className={popupItem} onSelect={() => setNaming(true)}>
                Invite by name…
              </MenuItem>
            </MenuContent>
          </Menu>
          <Button
            variant="danger"
            onClick={() =>
              void attempt("Couldn't disband it", () => call({ type: "DisbandGroup", id: lead.id }))
            }
          >
            Disband
          </Button>
        </div>
      )}
    </div>
  );
}

/** A member's row: online or not, its map, and what can be done about it. */
function Member({ row, card }: { row: Row; card: Card }) {
  const lead = card.leaderAccount;
  const leader = row.id === card.leader;
  return (
    <div className="group/m -mx-1.5 flex h-6.5 items-center gap-2 rounded-md px-1.5 hover:bg-hover">
      <Dot on={!row.away} />
      <span className="min-w-0 flex-1 truncate">
        {row.name}
        {leader && <span className="ml-1.5 text-[11px] text-warn">★ leader</span>}
      </span>
      <span className="w-12 shrink-0 truncate text-xs text-muted">{row.map || "–"}</span>
      <span className="flex w-24 shrink-0 justify-end gap-2 text-[11.5px] text-muted">
        {row.invited ? (
          <span>invited…</span>
        ) : (
          <>
            {lead && !leader && (
              <>
                <Action onClick={() => act(lead, { type: "lead", member: row.id })}>Lead</Action>
                <Action onClick={() => act(lead, { type: "kick", member: row.id })}>Kick</Action>
              </>
            )}
            {row.account && !(lead && !leader) && (
              <Action onClick={() => row.account && act(row.account, { type: "leave" })}>
                Leave
              </Action>
            )}
          </>
        )}
      </span>
    </div>
  );
}

function Action({ onClick, children }: { onClick: () => unknown; children: string }) {
  return (
    <button type="button" onClick={() => void onClick()} className="hover:text-fg">
      {children}
    </button>
  );
}

function Dot({ on }: { on: boolean }) {
  return (
    <span
      aria-hidden="true"
      className={`size-1.5 shrink-0 rounded-full ${on ? "bg-ok" : "bg-muted/60"}`}
    />
  );
}
