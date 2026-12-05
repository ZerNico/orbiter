// The Players page (Group & Social › Players, kept per profile): tags with a colour, the players
// kept and their tags, and adding them by name, by id or from those in view. Names not in view are
// looked up by the Username Updater task, as are players kept without a name.

import { Input } from "@ui-sdk/react/input";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/react/popover";
import { useState } from "react";
import type { GameView } from "../generated/GameView";
import type { PlayerInfo } from "../generated/PlayerInfo";
import type { PlayerLookup } from "../generated/PlayerLookup";
import type { PlayerTag } from "../generated/PlayerTag";
import type { Profile } from "../generated/Profile";
import { Button } from "../ui/button";
import { Checkbox as Tick } from "../ui/checkbox";
import { inputBase, popup } from "../ui/styles";
import { type Save, Section, SubLabel } from "./fields";
import { Pill } from "../ui/pill";
import { withItem } from "../ui/list";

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
  profile,
  game,
  save,
}: {
  profile: Profile;
  game: GameView | undefined;
  save: Save;
}) {
  const tags = profile.playerTags;
  const players = profile.players;
  const [filter, setFilter] = useState<string | null>(null);
  const setPlayers = (change: (players: Players) => Players) =>
    save((p) => ({ ...p, players: change(p.players) }));
  const setPlayer = (id: number, change: Partial<PlayerInfo>) =>
    setPlayers((all) => {
      const player = all[id];
      return player ? { ...all, [id]: { ...player, ...change } } : all;
    });
  const add = (id: number, username: string) =>
    setPlayers((all) => (all[id] ? all : { ...all, [id]: { username, clan: "", tags: [] } }));
  const remove = (id: number) =>
    setPlayers((all) =>
      Object.fromEntries(Object.entries(all).filter(([key]) => key !== String(id))),
    );
  const rows = Object.entries(players)
    .filter((entry): entry is [string, PlayerInfo] => entry[1] !== undefined)
    .filter(([, p]) => filter === null || p.tags.includes(filter));
  const count = (tag: string) => Object.values(players).filter((p) => p?.tags.includes(tag)).length;
  const nearby = Object.values(game?.ships ?? {}).filter((s) => s.kind !== "npc" && !players[s.id]);
  return (
    <>
      <Section title="Tags">
        <div className="flex flex-wrap items-center gap-2">
          <Pill pressed={filter === null} onPick={() => setFilter(null)}>
            All ({Object.keys(players).length})
          </Pill>
          {tags
            .toSorted((a, b) => a.name.localeCompare(b.name))
            .map((tag) => (
              <Pill key={tag.name} pressed={filter === tag.name} onPick={() => setFilter(tag.name)}>
                <span className="size-2.5 rounded-sm" style={{ backgroundColor: tag.color }} />
                {tag.name} ({count(tag.name)})
              </Pill>
            ))}
          <TagEditor
            tags={tags}
            onSave={(tag) => save((p) => ({ ...p, playerTags: [...p.playerTags, tag] }))}
          />
          {filter !== null && (
            <Button
              variant="danger"
              onClick={() =>
                save((p) => ({
                  ...p,
                  playerTags: p.playerTags.filter((t) => t.name !== filter),
                  players: Object.fromEntries(
                    Object.entries(p.players).map(([id, player]) => [
                      id,
                      player && { ...player, tags: player.tags.filter((t) => t !== filter) },
                    ]),
                  ),
                  running: {
                    ...p.running,
                    enemyTag: p.running.enemyTag === filter ? null : p.running.enemyTag,
                  },
                  group: {
                    ...p.group,
                    acceptTag: p.group.acceptTag === filter ? null : p.group.acceptTag,
                    inviteTag: p.group.inviteTag === filter ? null : p.group.inviteTag,
                  },
                }))
              }
            >
              Delete tag
            </Button>
          )}
        </div>
      </Section>
      <Section title="Players">
        {rows.length === 0 ? (
          <p className="text-xs text-muted">No players kept yet.</p>
        ) : (
          <table className="w-full text-left">
            <thead className="text-xs text-muted">
              <tr className="border-b border-line">
                <th className="py-1.5 font-medium">Username</th>
                <th className="py-1.5 font-medium">ID</th>
                <th className="py-1.5 font-medium">Tags</th>
                <th className="py-1.5 font-medium">Clan</th>
                <th className="w-40" />
              </tr>
            </thead>
            <tbody>
              {rows.map(([id, player]) => (
                <tr key={id} className="border-b border-line/60">
                  <td className="py-1 pr-2">{player.username || "–"}</td>
                  <td className="py-1 pr-2 text-muted tabular-nums">{id}</td>
                  <td className="py-1 pr-2">
                    <PlayerTags
                      tags={tags}
                      chosen={player.tags}
                      onChange={(chosen) => setPlayer(Number(id), { tags: chosen })}
                    />
                  </td>
                  <td className="py-1 pr-2 text-muted">{player.clan}</td>
                  <td className="flex py-1">
                    <Button
                      variant="ghost"
                      disabled={player.username === ""}
                      onClick={() => setPlayer(Number(id), { username: "" })}
                    >
                      Refresh name
                    </Button>
                    <Button variant="ghost" onClick={() => remove(Number(id))}>
                      Remove
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Section>
      <Section title="Add player">
        <AddPlayer
          players={players}
          lookups={profile.playerLookups}
          inView={nearby}
          onAdd={add}
          onQueue={(name) =>
            save((p) => ({
              ...p,
              playerLookups: [...p.playerLookups, { name, attempts: 0, error: null }],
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
                  aria-label={`Stop looking up ${l.name}`}
                  onClick={() =>
                    save((p) => ({
                      ...p,
                      playerLookups: p.playerLookups.filter((x) => x.name !== l.name),
                    }))
                  }
                >
                  ×
                </Button>
              </div>
            ))}
          </div>
        )}
        {nearby.length > 0 && (
          <div className="flex flex-col gap-1">
            <SubLabel>In view, not added</SubLabel>
            {nearby.map((ship) => (
              <div key={ship.id} className="flex items-center gap-3">
                <span className="w-48 truncate">{ship.name}</span>
                <Button onClick={() => add(ship.id, ship.name)}>Add</Button>
              </div>
            ))}
          </div>
        )}
      </Section>
    </>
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

function PlayerTags({
  tags,
  chosen,
  onChange,
}: {
  tags: PlayerTag[];
  chosen: string[];
  onChange: (chosen: string[]) => void;
}) {
  const shown = tags.filter((t) => chosen.includes(t.name));
  return (
    <Popover>
      <PopoverTrigger className="flex min-h-7 flex-wrap items-center gap-1 rounded-md px-1 text-left hover:bg-hover">
        {shown.length > 0 ? (
          shown.map((t) => <TagBadge key={t.name} tag={t} />)
        ) : (
          <span className="text-muted">–</span>
        )}
      </PopoverTrigger>
      <PopoverContent className={`${popup} flex flex-col gap-1.5 p-2`}>
        {tags.length === 0 && <span className="text-xs text-muted">No tags yet.</span>}
        {tags.map((tag) => (
          <Tick
            key={tag.name}
            checked={chosen.includes(tag.name)}
            onChange={(on) => onChange(withItem(chosen, tag.name, on))}
          >
            <TagBadge tag={tag} />
          </Tick>
        ))}
      </PopoverContent>
    </Popover>
  );
}

function describeLookup(l: PlayerLookup) {
  if (l.error !== null) return `${l.name} - not found after ${l.attempts} tries: ${l.error}`;
  return l.attempts > 0
    ? `${l.name} - looking up (${l.attempts}/5 tries failed)`
    : `${l.name} - looking up`;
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

function AddPlayer({
  players,
  lookups,
  inView,
  onAdd,
  onQueue,
}: {
  players: Players;
  lookups: PlayerLookup[];
  inView: { id: number; name: string }[];
  onAdd: (id: number, username: string) => void;
  onQueue: (name: string) => void;
}) {
  const [name, setName] = useState("");
  const [id, setId] = useState("");
  const [status, setStatus] = useState("");
  const byName = () => {
    const wanted = name.trim();
    const seen =
      inView.find((s) => s.name.toLowerCase() === wanted.toLowerCase()) ??
      Object.entries(players)
        .filter(([, p]) => p?.username.toLowerCase() === wanted.toLowerCase())
        .map(([key, p]) => ({ id: Number(key), name: p?.username ?? wanted }))[0];
    if (seen) {
      onAdd(seen.id, seen.name);
      setStatus(`Added "${seen.name}" (id=${seen.id})`);
    } else if (lookups.some((l) => l.name.toLowerCase() === wanted.toLowerCase())) {
      setStatus(`"${wanted}" is already being looked up`);
    } else {
      onQueue(wanted);
      setStatus(`Queued "${wanted}" (not in view, resolving in background)`);
    }
    setName("");
  };
  const byId = () => {
    const user = parseUserId(id);
    if (user === null) {
      setStatus("Enter a numeric id or a profile URL");
      return;
    }
    onAdd(user, "");
    setStatus(`Added id=${user} (name resolves in background)`);
    setId("");
  };
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-2">
        <div className="w-56">
          <Input
            aria-label="Username"
            placeholder="Username"
            value={name}
            onValueChange={setName}
            className={`${inputBase} h-7 w-full`}
          />
        </div>
        <Button disabled={name.trim() === ""} onClick={byName}>
          Add by name
        </Button>
      </div>
      <div className="flex items-center gap-2">
        <div className="w-56">
          <Input
            aria-label="User id or profile URL"
            placeholder="User id or profile URL"
            value={id}
            onValueChange={setId}
            className={`${inputBase} h-7 w-full`}
          />
        </div>
        <Button disabled={id.trim() === ""} onClick={byId}>
          Add by ID
        </Button>
      </div>
      {status && <span className="text-xs text-muted">{status}</span>}
    </div>
  );
}
