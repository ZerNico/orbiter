// The Ore Seller's settings: at a cargo level, off to a refinery to sell. Its switch is on the
// Behaviours page.

import type { Profile } from "../generated/Profile";
import type { SellMap } from "../generated/SellMap";
import type { SellOre } from "../generated/SellOre";
import { Checkbox, Choice, NumberField, type Save, section, SubLabel } from "./fields";
import { capitalize } from "../ui/names";
import { withItem } from "../ui/list";

const SELL_MAPS: Record<SellMap, string> = {
  homeBase: "x-1 Home base",
  outpostBase: "x-8 Home base",
  pirateBase: "5-2 Pirate base",
};

const ORES: SellOre[] = [
  "prometium",
  "endurium",
  "terbium",
  "prometid",
  "duranium",
  "promerium",
  "seprom",
  "osmium",
];

export function OreSellerSettings({ profile, save }: { profile: Profile; save: Save }) {
  const o = profile.oreSeller;
  const set = section(save, "oreSeller");
  return (
    <>
      <NumberField
        label="Sell at cargo"
        value={o.sellAtCargoPercent}
        min={1}
        max={100}
        step={5}
        onCommit={(sellAtCargoPercent) => set({ sellAtCargoPercent })}
      />
      <Choice
        label="Sell on map"
        value={o.sellMap}
        names={SELL_MAPS}
        onChange={(m) => m && set({ sellMap: m })}
      />
      <div className="flex flex-col gap-1.5">
        <SubLabel>Ores to sell</SubLabel>
        <div className="grid grid-cols-4 gap-x-4 gap-y-1.5">
          {ORES.map((ore) => (
            <Checkbox
              key={ore}
              checked={o.ores.includes(ore)}
              onChange={(on) =>
                save((p) => {
                  const { ores } = p.oreSeller;
                  const next = withItem(ores, ore, on);
                  return { ...p, oreSeller: { ...p.oreSeller, ores: next } };
                })
              }
            >
              {capitalize(ore)}
            </Checkbox>
          ))}
        </div>
      </div>
      <NumberField
        label="Time between sell clicks"
        value={o.sellIntervalMs}
        min={250}
        max={2000}
        step={50}
        onCommit={(sellIntervalMs) => set({ sellIntervalMs })}
      />
      <NumberField
        label="Retry an unsold ore after"
        value={o.retryAfterS}
        min={5}
        max={300}
        step={5}
        onCommit={(retryAfterS) => set({ retryAfterS })}
      />
      <NumberField
        label="Wait after the last sale"
        value={o.waitAfterMs}
        min={100}
        max={5000}
        step={100}
        onCommit={(waitAfterMs) => set({ waitAfterMs })}
      />
      <NumberField
        label="Give up docking after"
        value={o.dockTimeoutS}
        min={30}
        max={300}
        step={10}
        onCommit={(dockTimeoutS) => set({ dockTimeoutS })}
      />
    </>
  );
}
