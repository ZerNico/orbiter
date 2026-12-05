// What the map shows, as the Map display menu's toggles, per viewer: kept in this browser, the same
// for every account.

import { useSyncExternalStore } from "react";

/** The toggles by section, each with its label and default. */
export const MAP_DISPLAY = [
  {
    group: "Map",
    items: [
      { key: "background", label: "Background", on: true },
      { key: "pois", label: "POIs", on: true },
      { key: "path", label: "Path", on: true },
      { key: "petLocator", label: "P.E.T. locator", on: true },
      { key: "zones", label: "Zones", on: true },
    ],
  },
  {
    group: "Entities",
    items: [
      { key: "npcs", label: "NPCs", on: true },
      { key: "npcNames", label: "NPC names", on: true },
      { key: "fleetNpcs", label: "Fleet NPCs", on: true },
      { key: "fleetShips", label: "Fleet ships", on: true },
      { key: "players", label: "Players", on: true },
      { key: "playerNames", label: "Player names", on: true },
      { key: "factionColors", label: "Faction colors", on: true },
      { key: "boxes", label: "Boxes", on: true },
      { key: "boxNames", label: "Box names", on: false },
      { key: "ores", label: "Ores", on: true },
      { key: "oreNames", label: "Ore names", on: false },
      { key: "portals", label: "Portals", on: true },
      { key: "portalNames", label: "Portal names", on: true },
      { key: "mines", label: "Mines", on: true },
      { key: "assets", label: "Assets", on: true },
      { key: "assetNames", label: "Asset names", on: false },
    ],
  },
  {
    group: "Your ship",
    items: [
      { key: "heroName", label: "Hero name", on: true },
      { key: "heroClanTag", label: "Hero clan tag", on: true },
      { key: "heroConfig", label: "Hero config", on: true },
      { key: "heroFormation", label: "Hero formation", on: true },
      { key: "heroCombatState", label: "Hero combat state", on: true },
      { key: "heroNanoBar", label: "Hero nano bar", on: true },
    ],
  },
  {
    group: "HUD",
    items: [
      { key: "uptime", label: "Uptime", on: true },
      { key: "log", label: "Log", on: true },
      { key: "hud", label: "HUD", on: true },
      { key: "hudPosition", label: "Ship location", on: false },
      { key: "hudState", label: "Ship state", on: false },
      { key: "hudEquipment", label: "Equipment ready", on: true },
      { key: "heroPanel", label: "Hero panel", on: true },
      { key: "ammoPanel", label: "Ammo panel", on: true },
      { key: "targetPanel", label: "Target panel", on: true },
      { key: "petPanel", label: "PET panel", on: true },
      { key: "groupPanel", label: "Group panel", on: true },
      { key: "groupMemberNames", label: "Group member names", on: true },
      { key: "boosterPanel", label: "Booster panel", on: true },
      { key: "statsPanel", label: "Stats panel", on: false },
    ],
  },
  {
    group: "Status line",
    items: [
      { key: "serverTime", label: "Server time", on: true },
      { key: "serverDate", label: "Server date", on: false },
    ],
  },
] as const;

/** The hero trail's length in seconds: its choices and default. */
export const HERO_TRAIL_STEPS = Array.from({ length: 25 }, (_, i) => i * 5);
const HERO_TRAIL = 30;

export type MapDisplayKey = (typeof MAP_DISPLAY)[number]["items"][number]["key"];
export type MapDisplay = Record<MapDisplayKey, boolean> & { heroTrail: number };

const STORAGE_KEY = "orbiter.mapDisplay";

const defaults = {
  ...Object.fromEntries(MAP_DISPLAY.flatMap((g) => g.items.map((i) => [i.key, i.on]))),
  heroTrail: HERO_TRAIL,
} as MapDisplay;

function load(): MapDisplay {
  try {
    const saved = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "{}") as Partial<MapDisplay>;
    const display = { ...defaults };
    for (const { items } of MAP_DISPLAY) {
      for (const { key } of items) {
        const on = saved[key];
        if (typeof on === "boolean") display[key] = on;
      }
    }
    const trail = saved.heroTrail;
    if (trail !== undefined && HERO_TRAIL_STEPS.includes(trail)) display.heroTrail = trail;
    return display;
  } catch {
    return defaults;
  }
}

let display = load();
const listeners = new Set<() => void>();

export function useMapDisplay(): MapDisplay {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => display,
  );
}

export function setMapDisplay<K extends keyof MapDisplay>(key: K, value: MapDisplay[K]) {
  display = { ...display, [key]: value };
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(display));
  } catch {
    // Not kept past this page; it still applies.
  }
  for (const listener of listeners) listener();
}
