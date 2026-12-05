// The Players page (Group & Social › Players, kept per profile): adding players by name, id or
// link with their tags in one go (or from those in view and the fleet's own accounts), the tags
// with what each is used for, and the players kept, tagged and removed one by one or picked
// together. Names not in view are looked up by the Username Updater task, as are players kept
// without a name.

import { Input } from "@ui-sdk/react/input";
import {
  Menu,
  MenuCheckboxItem,
  MenuContent,
  MenuItemIndicator,
  MenuTrigger,
} from "@ui-sdk/react/menu";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/react/popover";
import { CheckIcon, PlusIcon, RefreshCwIcon, TagIcon, XIcon } from "lucide-react";
import { useState } from "react";
import { call, useAccounts } from "../client";
import type { GameView } from "../generated/GameView";
import type { PlayerInfo } from "../generated/PlayerInfo";
import type { PlayerLookup } from "../generated/PlayerLookup";
import type { PlayerTag } from "../generated/PlayerTag";
import type { Profile } from "../generated/Profile";
import { inGame, userId } from "../pages/ingame-groups";
import { attempt } from "../ui/attempt";
import { Button, buttonClass } from "../ui/button";
import { BareCheckbox } from "../ui/checkbox";
import { withItem } from "../ui/list";
import { Pill } from "../ui/pill";
import { inputBase, popup, popupItem } from "../ui/styles";
import { type Save, Section, SubLabel } from "./fields";
import { dropTag, tagUses } from "./player-tags";

/** The tag colours. */
const PALETTE = [
  "#e53935",
  "#fb8c00",
  "#fdd835",
  "#43a047",
  "#00897b",
  "#1e88e5",
  "#5e35b1",
  "#d81b60",
  "#6d4c41",
  "#546e7a",
];

type Players = Profile["players"];

function TagBadge({ tag }: { tag: PlayerTag }) {
  return (
    <span
      className="inline-flex h-5 items-center rounded px-1.5 text-[11px] font-medium text-white"
      style={{ backgroundColor: tag.color }}
    >
      {tag.name}
    </span>
  );
}

export function PlayersPage({
  name,
  profile,
  game,
  save,
}: {
  name: string;
  profile: Profile;
  game: GameView | undefined;
  save: Save;
}) {
  const tags = profile.playerTags.toSorted((a, b) => a.name.localeCompare(b.name));
  const players = profile.players;
  const uses = tagUses(profile);
  const [filter, setFilter] = useState<string | null>(null);
  const [picked, setPicked] = useState<ReadonlySet<number>>(new Set());
  const setPlayers = (change: (players: Players) => Players) =>
    save((p) => ({ ...p, players: change(p.players) }));
  /** The players `ids` with `tag` on or off. */
  const setTag = (ids: number[], tag: string, on: boolean) =>
    setPlayers((all) =>
      Object.fromEntries(
        Object.entries(all).map(([id, p]) => [
          id,
          p && ids.includes(Number(id)) ? { ...p, tags: withItem(p.tags, tag, on) } : p,
        ]),
      ),
    );
  const remove = (ids: number[]) => {
    setPlayers((all) =>
      Object.fromEntries(Object.entries(all).filter(([id]) => !ids.includes(Number(id)))),
    );
    setPicked(new Set([...picked].filter((id) => !ids.includes(id))));
  };
  const refresh = (id: number) =>
    attempt("Couldn't refresh the name", () =>
      call({ type: "RefreshPlayerName", profile: name, player: id }),
    );
  /** Kept with `tags` added; one without a name gets it looked up at once. */
  const add = (id: number, username: string, withTags: string[]) => {
    setPlayers((all) => {
      const had = all[id];
      const tagsNow = withTags.reduce((t, tag) => withItem(t, tag, true), had?.tags ?? []);
      return {
        ...all,
        [id]: { username: had?.username || username, clan: had?.clan ?? "", tags: tagsNow },
      };
    });
    if (!username && !players[id]?.username) void refresh(id);
  };
  const rows = Object.entries(players)
    .filter((entry): entry is [string, PlayerInfo] => entry[1] !== undefined)
    .filter(([, p]) => filter === null || p.tags.includes(filter))
    .map(([id, p]) => [Number(id), p] as const);
  const count = (tag: string) => Object.values(players).filter((p) => p?.tags.includes(tag)).length;
  const shownPicked = rows.filter(([id]) => picked.has(id)).map(([id]) => id);
  const allPicked =
    shownPicked.length === 0 ? false : shownPicked.length === rows.length ? true : "mixed";
  return (
    <>
      <Section title="Add player">
        <AddPlayer
          tags={tags}
          players={players}
          lookups={profile.playerLookups}
          ships={Object.values(game?.ships ?? {}).filter((s) => s.kind !== "npc")}
          onAdd={add}
          onQueue={(lookup, withTags) =>
            save((p) => ({
              ...p,
              playerLookups: [
                ...p.playerLookups,
                { name: lookup, tags: withTags, attempts: 0, error: null },
              ],
            }))
          }
        />
        {profile.playerLookups.length > 0 && (
          <div className="flex flex-col gap-1">
            <SubLabel>Lookups</SubLabel>
            {profile.playerLookups.map((l) => (
              <div key={l.name} className="flex items-center gap-3">
                <span className="w-80 truncate" title={l.error ?? undefined}>
                  {describeLookup(l)}
                </span>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label={`Stop looking up ${l.name}`}
                  onClick={() =>
                    save((p) => ({
                      ...p,
                      playerLookups: p.playerLookups.filter((x) => x.name !== l.name),
                    }))
                  }
                >
                  <XIcon aria-hidden="true" />
                </Button>
              </div>
            ))}
          </div>
        )}
      </Section>
      <Section title="Tags">
        <div className="flex flex-wrap items-center gap-2">
          <Pill pressed={filter === null} onPick={() => setFilter(null)}>
            All ({Object.keys(players).length})
          </Pill>
          {tags.map((tag) => (
            <Pill
              key={tag.name}
              pressed={filter === tag.name}
              title={uses.get(tag.name)?.join(", ")}
              onPick={() => setFilter(tag.name)}
            >
              <span className="size-2.5 rounded-sm" style={{ backgroundColor: tag.color }} />
              {tag.name} ({count(tag.name)})
              {uses.has(tag.name) && (
                <span className="text-[11px] text-muted">· {uses.get(tag.name)?.join(", ")}</span>
              )}
            </Pill>
          ))}
          <TagEditor
            tags={tags}
            onSave={(tag) => save((p) => ({ ...p, playerTags: [...p.playerTags, tag] }))}
          />
          {filter !== null && (
            <Button
              variant="danger"
              onClick={() => {
                save((p) => dropTag(p, filter));
                setFilter(null);
              }}
            >
              Delete tag
            </Button>
          )}
        </div>
      </Section>
      <Section title="Players">
        {shownPicked.length > 0 && (
          <div className="flex items-center gap-2 rounded-md border border-line bg-surface px-2.5 py-1.5">
            <span className="text-xs text-muted">{shownPicked.length} picked</span>
            <TagMenu
              tags={tags}
              label="Tags"
              has={(tag) => shownPicked.every((id) => players[id]?.tags.includes(tag) ?? false)}
              onToggle={(tag, on) => setTag(shownPicked, tag, on)}
            />
            <Button variant="danger" onClick={() => remove(shownPicked)}>
              Remove
            </Button>
            <span className="flex-1" />
            <Button variant="ghost" onClick={() => setPicked(new Set())}>
              Clear
            </Button>
          </div>
        )}
        {rows.length === 0 ? (
          <p className="text-xs text-muted">
            {filter === null ? "No players kept yet." : `No player has ${filter}.`}
          </p>
        ) : (
          <table className="w-full text-left">
            <thead className="text-xs text-muted">
              <tr className="border-b border-line">
                <th className="w-7 py-1.5">
                  <BareCheckbox
                    label="Pick all"
                    checked={allPicked}
                    onChange={(on) =>
                      setPicked(on ? new Set([...picked, ...rows.map(([id]) => id)]) : new Set())
                    }
                  />
                </th>
                <th className="py-1.5 font-medium">Username</th>
                <th className="py-1.5 font-medium">ID</th>
                <th className="py-1.5 font-medium">Tags</th>
                <th className="py-1.5 font-medium">Clan</th>
                <th className="w-16" />
              </tr>
            </thead>
            <tbody>
              {rows.map(([id, player]) => (
                <tr
                  key={id}
                  className={`group/row border-b border-line/60 ${picked.has(id) ? "bg-accent/8" : ""}`}
                >
                  <td className="py-1">
                    <BareCheckbox
                      label={`Pick ${player.username || id}`}
                      checked={picked.has(id)}
                      onChange={(on) => {
                        const next = new Set(picked);
                        if (on) next.add(id);
                        else next.delete(id);
                        setPicked(next);
                      }}
                    />
                  </td>
                  <td className="py-1 pr-2">
                    {player.username || <span className="text-muted">looking up…</span>}
                  </td>
                  <td className="py-1 pr-2 text-muted tabular-nums">{id}</td>
                  <td className="py-1 pr-2">
                    <span className="flex flex-wrap items-center gap-1">
                      {tags
                        .filter((t) => player.tags.includes(t.name))
                        .map((t) => (
                          <TagBadge key={t.name} tag={t} />
                        ))}
                      <TagMenu
                        tags={tags}
                        has={(tag) => player.tags.includes(tag)}
                        onToggle={(tag, on) => setTag([id], tag, on)}
                      />
                    </span>
                  </td>
                  <td className="py-1 pr-2 text-muted">{player.clan}</td>
                  <td className="py-1">
                    <span className="flex justify-end">
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Refresh name"
                        title="Refresh name"
                        onClick={() => void refresh(id)}
                      >
                        <RefreshCwIcon aria-hidden="true" />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Remove"
                        title="Remove"
                        onClick={() => remove([id])}
                      >
                        <XIcon aria-hidden="true" />
                      </Button>
                    </span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Section>
    </>
  );
}

/** A menu ticking tags on and off; `label` on its button, else a small tag icon. */
function TagMenu({
  tags,
  label,
  has,
  onToggle,
}: {
  tags: PlayerTag[];
  label?: string;
  has: (tag: string) => boolean;
  onToggle: (tag: string, on: boolean) => void;
}) {
  return (
    <Menu>
      <MenuTrigger
        aria-label={label ?? "Tags"}
        title="Tags"
        className={label ? buttonClass() : buttonClass("ghost", "icon-xs")}
      >
        {label ?? <TagIcon aria-hidden="true" />}
      </MenuTrigger>
      <MenuContent align="start" className={`${popup} max-h-(--available-height) overflow-y-auto`}>
        {tags.length === 0 && <p className="px-2 py-1 text-xs text-muted">No tags yet</p>}
        {tags.map((tag) => (
          <MenuCheckboxItem
            key={tag.name}
            value={tag.name}
            checked={has(tag.name)}
            onCheckedChange={(on) => onToggle(tag.name, on)}
            className={popupItem}
          >
            <MenuItemIndicator
              keepMounted
              className="grid size-3.5 place-items-center data-unchecked:invisible"
            >
              <CheckIcon aria-hidden="true" />
            </MenuItemIndicator>
            <TagBadge tag={tag} />
          </MenuCheckboxItem>
        ))}
      </MenuContent>
    </Menu>
  );
}

function TagEditor({ tags, onSave }: { tags: PlayerTag[]; onSave: (tag: PlayerTag) => void }) {
  const [name, setName] = useState("");
  const [color, setColor] = useState(PALETTE[0]!);
  const taken = tags.some((t) => t.name.toLowerCase() === name.trim().toLowerCase());
  return (
    <Popover>
      <PopoverTrigger className="inline-flex h-7 items-center rounded-md border border-dashed border-line px-2 text-xs text-muted hover:text-fg">
        + New tag
      </PopoverTrigger>
      <PopoverContent className={`${popup} flex w-60 flex-col gap-2 p-3`}>
        <Input
          aria-label="Tag name"
          placeholder="Name"
          value={name}
          onValueChange={setName}
          className={`${inputBase} h-7 w-full`}
        />
        <div className="flex flex-wrap gap-1.5">
          {PALETTE.map((c) => (
            <button
              key={c}
              type="button"
              aria-label={c}
              onClick={() => setColor(c)}
              className={`size-5 rounded ${c === color ? "ring-2 ring-fg" : ""}`}
              style={{ backgroundColor: c }}
            />
          ))}
        </div>
        {taken && <span className="text-xs text-danger">A tag with that name exists.</span>}
        <Button
          variant="primary"
          disabled={name.trim() === "" || taken}
          onClick={() => {
            onSave({ name: name.trim(), color });
            setName("");
          }}
        >
          Create
        </Button>
      </PopoverContent>
    </Popover>
  );
}

function describeLookup(l: PlayerLookup) {
  const tags = l.tags.length > 0 ? ` (${l.tags.join(", ")})` : "";
  if (l.error !== null) return `${l.name}${tags}: not found after ${l.attempts} tries: ${l.error}`;
  return l.attempts > 0
    ? `${l.name}${tags}: looking up (${l.attempts}/5 tries failed)`
    : `${l.name}${tags}: looking up`;
}

/** A base62 id (`0-9`, `A-Z`, `a-z`), as profile links carry it; null past 2^31 - 1. */
function base62(s: string): number | null {
  let n = 0;
  for (const c of s) {
    const d = /\d/.test(c)
      ? c.charCodeAt(0) - 48
      : /[A-Z]/.test(c)
        ? c.charCodeAt(0) - 55
        : c.charCodeAt(0) - 61;
    n = n * 62 + d;
    if (n > 2147483647) return null;
  }
  return n;
}

/** A user id, typed or in a profile link (`/p/<base62>-`, `/users/<n>`, `/profile/<n>`,
 * `?profile=<base62>`). */
function parseUserId(typed: string): number | null {
  const s = typed.trim();
  if (/^\d+$/.test(s)) {
    const n = Number(s);
    return n > 0 && n <= 2147483647 ? n : null;
  }
  if (!/^https?:\/\//i.test(s)) return null;
  const link = /\/p\/([0-9A-Za-z]+)-/.exec(s);
  if (link?.[1]) return base62(link[1]);
  const path = /\/(?:users|profile)\/(\d+)/.exec(s);
  if (path?.[1]) return Number(path[1]);
  const query = /[?&]profile=([0-9A-Za-z]+)/.exec(s);
  if (query?.[1]) return base62(query[1]);
  return null;
}

/** One box for a name, id or profile link, the tags to give, and one-click adds of the players in
 * view and the fleet's accounts in the game. */
function AddPlayer({
  tags,
  players,
  lookups,
  ships,
  onAdd,
  onQueue,
}: {
  tags: PlayerTag[];
  players: Players;
  lookups: PlayerLookup[];
  ships: { id: number; name: string }[];
  onAdd: (id: number, username: string, tags: string[]) => void;
  onQueue: (name: string, tags: string[]) => void;
}) {
  const accounts = useAccounts();
  const [typed, setTyped] = useState("");
  const [give, setGive] = useState<string[]>([]);
  const [status, setStatus] = useState("");
  const known = (id: number) => players[id] !== undefined;
  const inView = ships.filter((s) => !known(s.id));
  const fleet = accounts
    .filter(inGame)
    .map((a) => ({ id: userId(a), name: a.name }))
    .filter((a) => Number.isFinite(a.id) && !known(a.id));
  const added = (who: string) =>
    setStatus(give.length > 0 ? `Added ${who} as ${give.join(", ")}` : `Added ${who}`);

  function submit() {
    const text = typed.trim();
    if (!text) return;
    const id = parseUserId(text);
    if (id !== null) {
      onAdd(id, "", give);
      added(`id ${id}`);
    } else if (/^https?:\/\//i.test(text)) {
      setStatus("No user id in that link");
      return;
    } else {
      const lower = text.toLowerCase();
      const seen =
        ships.find((s) => s.name.toLowerCase() === lower) ??
        Object.entries(players)
          .filter(([, p]) => p?.username.toLowerCase() === lower)
          .map(([key, p]) => ({ id: Number(key), name: p?.username ?? text }))[0];
      if (seen) {
        onAdd(seen.id, seen.name, give);
        added(seen.name);
      } else if (lookups.some((l) => l.name.toLowerCase() === lower)) {
        setStatus(`${text} is already being looked up`);
        return;
      } else {
        onQueue(text, give);
        setStatus(`Looking up ${text}`);
      }
    }
    setTyped("");
  }

  return (
    <div className="flex flex-col gap-2">
      <form
        className="flex flex-wrap items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <Input
          aria-label="Name, id or profile link"
          placeholder="Name, id or profile link"
          value={typed}
          onValueChange={setTyped}
          className={`${inputBase} h-7 w-64`}
        />
        {tags.map((tag) => (
          <Pill
            key={tag.name}
            pressed={give.includes(tag.name)}
            onPick={() => setGive(withItem(give, tag.name, !give.includes(tag.name)))}
          >
            <span className="size-2.5 rounded-sm" style={{ backgroundColor: tag.color }} />
            {tag.name}
          </Pill>
        ))}
        <Button type="submit" variant="primary" disabled={typed.trim() === ""}>
          <PlusIcon aria-hidden="true" />
          Add
        </Button>
      </form>
      <QuickAdd
        label="In view"
        players={inView}
        onAdd={(p) => {
          onAdd(p.id, p.name, give);
          added(p.name);
        }}
      />
      <QuickAdd
        label="Your accounts"
        players={fleet}
        onAdd={(p) => {
          onAdd(p.id, "", give);
          added(p.name);
        }}
      />
      {status && <span className="text-xs text-muted">{status}</span>}
    </div>
  );
}

/** Players added with a click, with the tags picked above. */
function QuickAdd({
  label,
  players,
  onAdd,
}: {
  label: string;
  players: { id: number; name: string }[];
  onAdd: (player: { id: number; name: string }) => void;
}) {
  if (players.length === 0) return null;
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      <span className="w-24 text-xs text-muted">{label}</span>
      {players.map((p) => (
        <button
          key={p.id}
          type="button"
          onClick={() => onAdd(p)}
          className="inline-flex h-6 items-center gap-1 rounded-full border border-line px-2 text-xs hover:bg-hover"
        >
          <PlusIcon aria-hidden="true" className="size-3 text-muted" />
          {p.name}
        </button>
      ))}
    </div>
  );
}
