import { invoke } from "@tauri-apps/api/core";
import type { Account } from "./bindings/Account";
import type { AddAccountRequest } from "./bindings/AddAccountRequest";
import type { AnalyticsSummary } from "./bindings/AnalyticsSummary";
import type { CleanReport } from "./bindings/CleanReport";
import type { DesktopInfo } from "./bindings/DesktopInfo";
import type { EventEntry } from "./bindings/EventEntry";
import type { FFlagState } from "./bindings/FFlagState";
import type { FileRequest } from "./bindings/FileRequest";
import type { FleetSummary } from "./bindings/FleetSummary";
import type { ImportReport } from "./bindings/ImportReport";
import type { KillRequest } from "./bindings/KillRequest";
import type { LaunchRequest } from "./bindings/LaunchRequest";
import type { LaunchTarget } from "./bindings/LaunchTarget";
import type { ParsedLinkView } from "./bindings/ParsedLinkView";
import type { ProtocolStatus } from "./bindings/ProtocolStatus";
import type { RobloxInstall } from "./bindings/RobloxInstall";
import type { Schedule } from "./bindings/Schedule";
import type { ScheduleInput } from "./bindings/ScheduleInput";
import type { ServerPage } from "./bindings/ServerPage";
import type { Session } from "./bindings/Session";
import type { SessionLog } from "./bindings/SessionLog";
import type { Settings } from "./bindings/Settings";
import type { TotpCode } from "./bindings/TotpCode";
import type { UpdateAccountRequest } from "./bindings/UpdateAccountRequest";

export interface DaemonStatus {
  running: boolean;
  startedNow: boolean;
  dataDir: string;
  error: string | null;
}

export interface LaunchResult {
  queued: string[];
  skipped: { accountId: string; reason: string }[];
  target: LaunchTarget;
}

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  try {
    return await invoke<T>("daemon_request", { method, path, body: body ?? null });
  } catch (e) {
    throw new Error(typeof e === "string" ? e : e instanceof Error ? e.message : "Request failed");
  }
}

const enc = encodeURIComponent;

export const api = {
  ensureDaemon: () => invoke<DaemonStatus>("ensure_daemon"),
  openLogin: (accountId?: string) => invoke<void>("open_login", { accountId: accountId ?? null }),

  status: () => call<FleetSummary>("GET", "/v1/status"),
  events: (after: number) => call<EventEntry[]>("GET", `/v1/events?after=${after}`),

  accounts: () => call<Account[]>("GET", "/v1/accounts"),
  addAccount: (req: AddAccountRequest) => call<Account>("POST", "/v1/accounts", req),
  updateAccount: (id: string, req: UpdateAccountRequest) => call<Account>("PATCH", `/v1/accounts/${enc(id)}`, req),
  removeAccount: (id: string) => call<unknown>("DELETE", `/v1/accounts/${enc(id)}`),
  validate: (id: string) => call<Account>("POST", `/v1/accounts/${enc(id)}/validate`),
  validateAll: () => call<unknown>("POST", "/v1/accounts/validate-all"),
  totp: (id: string) => call<TotpCode>("GET", `/v1/accounts/${enc(id)}/totp`),
  exportShare: (id: string, req: FileRequest) => call<{ path: string }>("POST", `/v1/accounts/${enc(id)}/share`, req),
  importShare: (req: FileRequest) => call<ImportReport>("POST", "/v1/share/import", req),

  sessions: () => call<Session[]>("GET", "/v1/sessions"),
  sessionLog: (id: string) => call<SessionLog>("GET", `/v1/sessions/${enc(id)}/log`),
  launch: (req: LaunchRequest) => call<LaunchResult>("POST", "/v1/launch", req),
  kill: (req: Partial<KillRequest>) =>
    call<{ stopped: number }>("POST", "/v1/kill", { accountIds: [], group: null, all: false, ...req }),
  follow: (leaderAccountId: string, followerAccountIds: string[]) =>
    call<{ queued: number; skipped: number }>("POST", "/v1/follow", { leaderAccountId, followerAccountIds }),
  retile: () => call<{ placed: number }>("POST", "/v1/retile"),
  desktops: () => call<DesktopInfo[]>("GET", "/v1/desktops"),
  viewDesktop: (name: string) => call<{ viewing: string; returnsInMinutes: number }>("POST", "/v1/desktops/view", { name }),
  returnDesktop: () => call<unknown>("POST", "/v1/desktops/return"),
  clearQueue: () => call<{ removed: number }>("POST", "/v1/queue/clear"),
  parseLink: (link: string) => call<ParsedLinkView>("POST", "/v1/links/parse", { link }),
  servers: (placeId: number, cursor: string | null, desc: boolean) =>
    call<ServerPage>("GET", `/v1/servers/${placeId}?order=${desc ? "desc" : "asc"}${cursor ? `&cursor=${enc(cursor)}` : ""}`),

  settings: () => call<Settings>("GET", "/v1/settings"),
  saveSettings: (s: Settings) => call<Settings>("PUT", "/v1/settings", s),
  setWebhook: (url: string) => call<Settings>("PUT", "/v1/settings/webhook", { url }),
  testWebhook: () => call<unknown>("POST", "/v1/webhook/test"),

  schedules: () => call<Schedule[]>("GET", "/v1/schedules"),
  createSchedule: (s: ScheduleInput) => call<Schedule>("POST", "/v1/schedules", s),
  updateSchedule: (id: string, s: ScheduleInput) => call<Schedule>("PUT", `/v1/schedules/${enc(id)}`, s),
  deleteSchedule: (id: string) => call<unknown>("DELETE", `/v1/schedules/${enc(id)}`),
  runSchedule: (id: string) => call<unknown>("POST", `/v1/schedules/${enc(id)}/run`),

  fflags: () => call<FFlagState>("GET", "/v1/fflags"),
  applyFflags: () => call<FFlagState>("POST", "/v1/fflags/apply"),
  clearFflags: () => call<FFlagState>("POST", "/v1/fflags/clear"),
  cleanCache: () => call<CleanReport>("POST", "/v1/maintenance/clean-cache"),
  protocol: () => call<ProtocolStatus>("GET", "/v1/maintenance/protocol"),
  repairProtocol: () => call<ProtocolStatus>("POST", "/v1/maintenance/protocol"),
  refreshInstall: () => call<RobloxInstall | null>("POST", "/v1/maintenance/refresh-install"),
  closeTray: () => call<{ closed: number }>("POST", "/v1/maintenance/close-tray"),

  exportVault: (req: FileRequest) => call<{ path: string }>("POST", "/v1/vault/export", req),
  importVault: (req: FileRequest) => call<ImportReport>("POST", "/v1/vault/import", req),
  analytics: () => call<AnalyticsSummary>("GET", "/v1/analytics"),
  shutdown: () => call<unknown>("POST", "/v1/shutdown"),
};
