import { api } from "../api";
import type { FleetSummary } from "../bindings/FleetSummary";
import { useAction, useFleet } from "../store";
import { num, stripColor, stripName, stripState, type StripKey } from "../lib/format";
import { Meter } from "./ui";

const ORDER: StripKey[] = ["game", "launch", "rejoin", "queued", "down", "idle", "expired", "flag"];

/** Top board: the whole fleet as one proportional bar, plus machine load. */
export function Board() {
  const { summary, accounts, sessions, offline } = useFleet();
  const counts = new Map<StripKey, number>();
  for (const a of accounts) {
    const k = stripState(a, sessions[a.id]).key;
    counts.set(k, (counts.get(k) ?? 0) + 1);
  }
  const total = accounts.length;
  const stats = summary?.stats;

  return (
    <header className="col-span-2 flex h-[60px] items-center gap-6 border-b border-line bg-bay px-4">
      <div className="flex w-[180px] shrink-0 items-center gap-2.5 max-xl:w-auto">
        <Mark />
        <span className="font-cond text-[22px] font-bold tracking-wide max-xl:hidden">Mastermind</span>
      </div>

      <div className="min-w-0 flex-1">
        <div
          className={`flex h-2.5 w-full gap-[2px] ${total === 0 ? "rounded-full bg-line" : ""}`}
          role="img"
          aria-label={ORDER.filter((k) => counts.get(k)).map((k) => `${counts.get(k)} ${stripName[k].toLowerCase()}`).join(", ") || "No accounts"}
        >
          {total > 0 &&
            ORDER.filter((k) => counts.get(k)).map((k) => (
              <span
                key={k}
                title={`${counts.get(k)} ${stripName[k].toLowerCase()}`}
                className="h-full rounded-[3px] transition-[flex-grow] duration-500"
                style={{ flexGrow: counts.get(k), background: stripColor[k] }}
              />
            ))}
        </div>
        <div className="mt-1.5 flex flex-wrap gap-x-4 gap-y-0.5 text-[13px] text-dim">
          {total === 0 && <span>No accounts yet</span>}
          {ORDER.filter((k) => counts.get(k)).map((k) => (
            <span key={k} className="inline-flex items-center gap-1.5">
              <span className="size-2 rounded-[2px]" style={{ background: stripColor[k] }} />
              <span className="font-semibold text-ink">{counts.get(k)}</span> {stripName[k].toLowerCase()}
            </span>
          ))}
          {summary?.queuePausedReason && <span className="text-amber">Queue paused: {summary.queuePausedReason}</span>}
          {summary?.multiInstanceWaiting && (
            <span className="inline-flex items-center gap-2 text-amber" title={blockedHelp(summary)}>
              {blockedShort(summary)}
              {blocker(summary) === "tray" && <CloseTrayButton />}
            </span>
          )}
          {offline && <span className="text-st-flag">Service unreachable</span>}
        </div>
      </div>

      <dl className="flex shrink-0 items-center gap-5 text-[13px]">
        <div className="text-right">
          <dt className="text-faint">Robux</dt>
          <dd className="font-cond text-lg leading-tight font-semibold">R$ {num(summary?.totalRobux ?? 0)}</dd>
        </div>
        <Load label="RAM" value={stats?.ramUsedPct ?? 0} detail={stats ? `${num(stats.ramUsedMb)} of ${num(stats.ramTotalMb)} MB` : ""} />
        <Load label="CPU" value={stats?.cpuPct ?? 0} />
        <div className="text-right">
          <dt className="text-faint">Clients</dt>
          <dd className="font-cond text-lg leading-tight font-semibold">{stats?.robloxProcesses ?? 0}</dd>
        </div>
      </dl>
    </header>
  );
}

type BlockInfo = Pick<FleetSummary, "outsideClients" | "trayProcesses">;

/** Which program most likely holds the lock that lets clients run side by side. */
export function blocker(s: BlockInfo): "window" | "tray" | "other" {
  return s.outsideClients > 0 ? "window" : s.trayProcesses > 0 ? "tray" : "other";
}

export function blockedShort(s: BlockInfo) {
  return { window: "Close Roblox to run more than one", tray: "Roblox's tray app is blocking extra clients", other: "Another program is blocking extra clients" }[blocker(s)];
}

/** Why extra clients are blocked and what to do. */
export function blockedHelp(s: BlockInfo) {
  return {
    window: "A Roblox window opened outside Mastermind is blocking extra clients. Close it, then launch from Mastermind. Extra clients are allowed again within a second.",
    tray: "Roblox's background tray app (no window, just the icon by the clock) is blocking extra clients. Close it and they're allowed again within a second.",
    other: "Another program, probably another account manager, is blocking extra clients. Close it and Mastermind allows them again within a second.",
  }[blocker(s)];
}

export function CloseTrayButton() {
  const run = useAction();
  return (
    <button
      type="button"
      className="rounded px-1.5 font-semibold text-amber underline underline-offset-2 hover:text-ink"
      onClick={() => run(() => api.closeTray(), (r) => (r.closed ? "Closed Roblox's tray app" : "Roblox's tray app had already closed"))}
    >
      Close it
    </button>
  );
}

function Load({ label, value, detail }: { label: string; value: number; detail?: string }) {
  return (
    <div className="w-[88px]" title={detail}>
      <div className="flex items-baseline justify-between">
        <dt className="text-faint">{label}</dt>
        <dd className="font-cond text-lg leading-tight font-semibold">{Math.round(value)}%</dd>
      </div>
      <Meter value={value} />
    </div>
  );
}

export function Mark({ size = 26 }: { size?: number }) {
  const rows: [string, number][] = [
    ["var(--color-st-game)", 0.92],
    ["var(--color-st-game)", 0.76],
    ["var(--color-amber)", 0.86],
    ["var(--color-st-flag)", 0.6],
  ];
  return (
    <svg width={size} height={size} viewBox="0 0 26 26" aria-hidden>
      <rect width="26" height="26" rx="6" fill="#1b2635" />
      {rows.map(([c, w], i) => (
        <g key={i}>
          <rect x="4.5" y={4.6 + i * 4.6} width={17 * w} height="2.9" rx="1" fill="#2c3d57" />
          <rect x="4.5" y={4.6 + i * 4.6} width="2.4" height="2.9" rx="0.8" fill={c} />
        </g>
      ))}
    </svg>
  );
}
