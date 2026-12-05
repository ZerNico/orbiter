// The P.E.T. page: off, it shows only Enabled.

import type { Profile } from "../generated/Profile";
import { Checkbox, Choice, type Save, Section, section } from "./fields";

/** The gears, by the game's ids. */
export const GEARS: [number, string][] = [
  [1, "Passive"],
  [2, "Guard"],
  [4, "Auto Loot"],
  [5, "Resource Collector"],
  [6, "Enemy Locator"],
  [7, "Resource Locator"],
  [8, "Trade Pod"],
  [9, "Repair Pet"],
  [10, "Kamikaze"],
  [11, "Combo Ship Repair"],
  [12, "Combo Guard"],
  [14, "Sacrificial Flame"],
  [15, "Retargeting"],
  [16, "HP Link"],
  [17, "Mega Mine"],
  [18, "Combat Beacon"],
  [19, "HP Beacon"],
  [20, "Heat Release"],
];

export function PetPage({ profile, save }: { profile: Profile; save: Save }) {
  const pet = profile.pet;
  const set = section(save, "pet");
  return (
    <Section title="P.E.T.">
      <Checkbox checked={pet.enabled} onChange={(enabled) => set({ enabled })}>
        Enabled
      </Checkbox>
      {pet.enabled && (
        <>
          <Checkbox checked={pet.repair} onChange={(repair) => set({ repair })}>
            Auto repair P.E.T.
          </Checkbox>
          <Checkbox checked={pet.buyFuel} onChange={(buyFuel) => set({ buyFuel })}>
            Auto buy fuel
          </Checkbox>
          <Choice
            label="Gear"
            width="w-48"
            value={pet.gear}
            options={GEARS.map(([id]) => id)}
            name={(id) => GEARS.find(([g]) => g === id)?.[1] ?? String(id)}
            onChange={(gear) => gear !== null && set({ gear })}
          />
        </>
      )}
    </Section>
  );
}
