// Dispatch and Gate Dispatch: the retrievers and galaxy gates to send, as tables.

import type { DispatchEntry } from "../generated/DispatchEntry";
import type { DispatchGateView } from "../generated/DispatchGateView";
import type { DispatchSettings } from "../generated/DispatchSettings";
import type { GateDispatchSettings } from "../generated/GateDispatchSettings";
import { Checkbox as Tick } from "../ui/checkbox";
import {
  Cell,
  Checkbox,
  type Setter,
  TableHead,
  Table,
  cellSmall,
  narrowOnly,
  wideOnly,
} from "./fields";

/** The dispatch's retrievers: each kind's tiers, how long out. */
const RETRIEVERS = [
  ...(["a", "b", "r"] as const).flatMap((kind) =>
    [3, 6, 6, 9, 12, 12].map((hours, i) => ({
      icon: `dispatch_retriever_${kind}0${i + 1}`,
      name: `${kind.toUpperCase()}-0${i + 1}`,
      type: { a: "ammo", b: "basic", r: "resource" }[kind],
      tier: i + 1,
      hours,
    })),
  ),
  ...[5, 7, 9].map((hours, i) => ({
    icon: `dispatch_retriever_h0${i + 3}`,
    name: `H-0${i + 3}`,
    type: "hitac",
    tier: i + 3,
    hours,
  })),
];

export function Dispatch({
  value: d,
  set,
}: {
  value: DispatchSettings;
  set: Setter<DispatchSettings>;
}) {
  const row = (icon: string, tier: number): DispatchEntry =>
    d.retrievers[icon] ?? { hire: false, quick: false, amount: 0, priority: tier };
  const setRow = (icon: string, tier: number, change: Partial<DispatchEntry>) =>
    set((now) => {
      const was = now.retrievers[icon] ?? { hire: false, quick: false, amount: 0, priority: tier };
      return { retrievers: { ...now.retrievers, [icon]: { ...was, ...change } } };
    });
  return (
    <>
      <Checkbox
        checked={d.useQuickCoupons}
        onChange={(useQuickCoupons) => set({ useQuickCoupons })}
      >
        Use quick coupons
      </Checkbox>
      <Checkbox checked={d.logStatus} onChange={(logStatus) => set({ logStatus })}>
        Log status
      </Checkbox>
      <Table>
        <TableHead
          columns={["Retriever", "Type", "Duration", "Hire", "Quick", "Amount", "Priority"]}
          wide={["Type", "Duration"]}
        />
        <tbody>
          {RETRIEVERS.map((r) => {
            const e = row(r.icon, r.tier);
            return (
              <tr key={r.icon} className="border-b border-line/60">
                <td className="py-1 pr-2">
                  {r.name}
                  <span className={`block text-xs text-muted ${narrowOnly}`}>
                    {r.type} · {r.hours}h 0m
                  </span>
                </td>
                <td className={`py-1 pr-2 text-muted ${wideOnly}`}>{r.type}</td>
                <td className={`py-1 pr-2 text-muted tabular-nums ${wideOnly}`}>{r.hours}h 0m</td>
                <td className="py-1 pr-2">
                  <Tick checked={e.hire} onChange={(hire) => setRow(r.icon, r.tier, { hire })}>
                    <span className="sr-only">Hire {r.name}</span>
                  </Tick>
                </td>
                <td className="py-1 pr-2">
                  <Checkbox
                    checked={e.quick}
                    onChange={(quick) => setRow(r.icon, r.tier, { quick })}
                  >
                    <span className="sr-only">Quick {r.name}</span>
                  </Checkbox>
                </td>
                <td className="py-1 pr-2">
                  <Cell
                    label={`${r.name} amount`}
                    value={e.amount}
                    min={0}
                    max={5}
                    width={cellSmall}
                    onCommit={(amount) => setRow(r.icon, r.tier, { amount })}
                  />
                </td>
                <td className="py-1">
                  <Cell
                    label={`${r.name} priority`}
                    value={e.priority}
                    min={0}
                    max={99}
                    width={cellSmall}
                    onCommit={(priority) => setRow(r.icon, r.tier, { priority })}
                  />
                </td>
              </tr>
            );
          })}
        </tbody>
      </Table>
    </>
  );
}

/** The gates the dispatch sends, by their settings key. */
const DISPATCH_GATES = [
  "Alpha",
  "Beta",
  "Gamma",
  "Delta",
  "Epsilon",
  "Kappa",
  "Kronos",
  "Lambda",
  "Zeta",
  "Hades",
].map((name, i) => ({
  key: `dispatch_gate_g${String(i + 1).padStart(2, "0")}`,
  name,
  // The server's gate id.
  id: [1, 2, 3, 5, 8, 10, 12, 11, 9, 19][i],
}));

export function GateDispatch({
  value: g,
  gates,
  set,
}: {
  value: GateDispatchSettings;
  gates: DispatchGateView[] | undefined;
  set: Setter<GateDispatchSettings>;
}) {
  const row = (key: string) => g.gates[key] ?? { enabled: false, priority: 0 };
  const setRow = (key: string, change: Partial<{ enabled: boolean; priority: number }>) =>
    set((now) => {
      const was = now.gates[key] ?? { enabled: false, priority: 0 };
      return { gates: { ...now.gates, [key]: { ...was, ...change } } };
    });
  return (
    <>
      <Checkbox checked={g.logStatus} onChange={(logStatus) => set({ logStatus })}>
        Log status
      </Checkbox>
      <Table>
        <TableHead columns={["Gate", "Status", "Enabled", "Priority"]} />
        <tbody>
          {DISPATCH_GATES.map(({ key, name, id }) => (
            <tr key={key} className="border-b border-line/60">
              <td className="py-1 pr-2">{name}</td>
              <td className="py-1 pr-2 text-muted">
                {gates?.find((gate) => gate.id === id)?.status ?? "–"}
              </td>
              <td className="py-1 pr-2">
                <Checkbox
                  checked={row(key).enabled}
                  onChange={(enabled) => setRow(key, { enabled })}
                >
                  <span className="sr-only">Dispatch {name}</span>
                </Checkbox>
              </td>
              <td className="py-1">
                <Cell
                  label={`${name} priority`}
                  value={row(key).priority}
                  min={0}
                  max={99}
                  width={cellSmall}
                  onCommit={(priority) => setRow(key, { priority })}
                />
              </td>
            </tr>
          ))}
        </tbody>
      </Table>
    </>
  );
}
