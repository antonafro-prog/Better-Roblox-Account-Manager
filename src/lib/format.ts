import type { Account } from "../bindings/Account";
import type { LaunchTarget } from "../bindings/LaunchTarget";
import type { Session } from "../bindings/Session";

export const num = (n: number) => n.toLocaleString("en-US");

export function ago(iso: string | null | undefined, now = Date.now()): string {
  if (!iso) return "never";
  const s = Math.max(0, Math.round((now - new Date(iso).getTime()) / 1000));
  if (s < 60) return `${s}s ago`;
  if (s < 3600) return `${Math.floor(s / 60)}m ago`;
  if (s < 86400) return `${Math.floor(s / 3600)}h ago`;
  return `${Math.floor(s / 86400)}d ago`;
}

export function until(iso: string | null | undefined, now = Date.now()): string {
  if (!iso) return "";
  const s = Math.max(0, Math.round((new Date(iso).getTime() - now) / 1000));
  return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${s % 60}s`;
}

export function span(secs: number): string {
  if (secs < 60) return `${secs}s`;
  const m = Math.floor(secs / 60);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  if (h < 48) return `${h}h ${m % 60}m`;
  return `${Math.floor(h / 24)}d ${h % 24}h`;
}

export function since(iso: string, now = Date.now()): string {
  return span(Math.max(0, Math.round((now - new Date(iso).getTime()) / 1000)));
}

export function mb(bytes: number): string {
  return bytes >= 1_073_741_824 ? `${(bytes / 1_073_741_824).toFixed(1)} GB` : `${(bytes / 1_048_576).toFixed(1)} MB`;
}

export const label = (a: Account) => (a.alias && a.alias.trim() ? a.alias : a.username);

/** The state a strip shows: account problems win over session state. */
export type StripKey = "idle" | "queued" | "launch" | "game" | "rejoin" | "down" | "flag" | "expired";

export const stripColor: Record<StripKey, string> = {
  idle: "var(--color-st-idle)",
  queued: "var(--color-st-queued)",
  launch: "var(--color-st-launch)",
  game: "var(--color-st-game)",
  rejoin: "var(--color-st-rejoin)",
  down: "var(--color-st-down)",
  flag: "var(--color-st-flag)",
  expired: "var(--color-st-expired)",
};

export const stripName: Record<StripKey, string> = {
  idle: "Idle",
  queued: "Queued",
  launch: "Launching",
  game: "In game",
  rejoin: "Rejoining",
  down: "Disconnected",
  flag: "Flagged",
  expired: "Sign-in needed",
};

export function stripState(a: Account, s: Session | undefined): { key: StripKey; text: string } {
  if (a.status === "banned") return { key: "flag", text: "Banned" };
  if (a.status === "warned") return { key: "flag", text: "Flagged" };
  if (a.status === "expired") return { key: "expired", text: "Sign-in needed" };
  if (!s) return { key: "idle", text: "Idle" };
  switch (s.state) {
    case "queued":
      return { key: "queued", text: "Queued" };
    case "launching":
      return { key: "launch", text: "Launching" };
    case "joining":
      return { key: "launch", text: "Joining" };
    case "inGame":
      return { key: "game", text: "In game" };
    case "rejoining":
      return { key: "rejoin", text: "Rejoining" };
    case "disconnected":
      return { key: "down", text: s.lastDisconnectCode ? `Error ${s.lastDisconnectCode}` : "Disconnected" };
    case "stopped":
      return { key: "idle", text: "Stopped" };
  }
}

export function targetText(t: LaunchTarget, accounts: Account[] = []): string {
  switch (t.kind) {
    case "home":
      return "Roblox home";
    case "place":
      return `Place ${t.placeId}`;
    case "server":
      return `Place ${t.placeId}, server ${t.jobId.slice(0, 8)}`;
    case "private":
      return `Private server in ${t.placeId}`;
    case "follow": {
      const leader = accounts.find((a) => a.id === t.leaderAccountId);
      return `Following ${leader ? label(leader) : "leader"}`;
    }
  }
}

export function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}
