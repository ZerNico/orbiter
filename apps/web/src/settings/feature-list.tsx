// A page of features, behaviours or tasks: each with a switch in a list, the one picked showing
// what it does and, while on, its settings beside the list.

import type { ReactNode } from "react";

import { Info, Rows } from "./fields";
import type { InfoKey } from "./info";
import { Dot, RowSwitch, SideList, useKept } from "./side-list";

/** A feature: its name, what it does, whether it's on, and its settings. */
export type Feature = {
  name: string;
  about: string;
  /** The switch's text, after the name. */
  info?: InfoKey;
  on: boolean;
  turn: (on: boolean) => void;
  settings: ReactNode;
};

export function FeatureList({ label, list }: { label: string; list: Feature[] }) {
  const [picked, setPicked] = useKept(`picked:${label}`, () => list[0]?.name ?? "");
  const shown = list.find((it) => it.name === picked) ?? list[0];
  const items = list.map((it) => ({
    id: it.name,
    label: it.name,
    end: <RowSwitch label={it.name} on={it.on} turn={it.turn} />,
    icon: <Dot tone={it.on ? "accent" : "none"} />,
  }));
  return (
    <SideList label={label} items={items} picked={shown?.name ?? ""} pick={setPicked}>
      {shown && (
        <div className="flex max-w-[680px] flex-col gap-4">
          <div className="flex flex-col gap-1">
            <h3 className="flex items-center justify-between gap-2 font-semibold">
              <span className="flex items-center gap-1.5">
                {shown.name}
                {shown.info && <Info k={shown.info} />}
              </span>
              {/* Narrow, the list's switches are hidden: the picked one's is here. */}
              <span className="@2xl:hidden">
                <RowSwitch label={shown.name} on={shown.on} turn={shown.turn} />
              </span>
            </h3>
            <p className="text-xs text-muted">{shown.about}</p>
          </div>
          {shown.on && shown.settings && <Rows>{shown.settings}</Rows>}
        </div>
      )}
    </SideList>
  );
}
