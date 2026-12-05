import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api } from "./api";
import type { Account } from "./bindings/Account";
import type { EventEntry } from "./bindings/EventEntry";
import type { FleetSummary } from "./bindings/FleetSummary";
import type { Session } from "./bindings/Session";
import { errorText } from "./lib/format";

interface Fleet {
  summary: FleetSummary | null;
  accounts: Account[];
  sessions: Record<string, Session>;
  events: EventEntry[];
  offline: string | null;
  refresh: () => Promise<void>;
}

const FleetCtx = createContext<Fleet | null>(null);

export function useFleet(): Fleet {
  const v = useContext(FleetCtx);
  if (!v) throw new Error("useFleet outside FleetProvider");
  return v;
}

const POLL_MS = 2000;
const MAX_EVENTS = 300;

export function FleetProvider({ children }: { children: ReactNode }) {
  const [summary, setSummary] = useState<FleetSummary | null>(null);
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [sessions, setSessions] = useState<Record<string, Session>>({});
  const [events, setEvents] = useState<EventEntry[]>([]);
  const [offline, setOffline] = useState<string | null>(null);
  const lastEvent = useRef(0);

  const refresh = useCallback(async () => {
    try {
      const [s, a, ss, ev] = await Promise.all([
        api.status(),
        api.accounts(),
        api.sessions(),
        api.events(lastEvent.current),
      ]);
      setSummary(s);
      setAccounts(a);
      setSessions(Object.fromEntries(ss.map((x) => [x.accountId, x])));
      if (ev.length) {
        lastEvent.current = Math.max(lastEvent.current, ev[ev.length - 1].id);
        // Overlapping polls can return the same events; merge by id.
        setEvents((prev) => {
          const byId = new Map(prev.map((e) => [e.id, e]));
          for (const e of ev) byId.set(e.id, e);
          return [...byId.values()].sort((a, b) => a.id - b.id).slice(-MAX_EVENTS);
        });
      }
      setOffline(null);
    } catch (e) {
      setOffline(errorText(e));
    }
  }, []);

  useEffect(() => {
    void refresh();
    const id = window.setInterval(() => void refresh(), POLL_MS);
    return () => window.clearInterval(id);
  }, [refresh]);

  const value = useMemo(
    () => ({ summary, accounts, sessions, events, offline, refresh }),
    [summary, accounts, sessions, events, offline, refresh],
  );
  return <FleetCtx.Provider value={value}>{children}</FleetCtx.Provider>;
}

// ------------------------------------------------------------------ toasts

type Toast = { id: number; tone: "ok" | "warn" | "error"; text: string };
const ToastCtx = createContext<(tone: Toast["tone"], text: string) => void>(() => {});

export const useToast = () => useContext(ToastCtx);

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const push = useCallback((tone: Toast["tone"], text: string) => {
    const id = Date.now() + Math.random();
    setToasts((t) => [...t.slice(-3), { id, tone, text }]);
    window.setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), tone === "error" ? 7000 : 4000);
  }, []);
  const bar = { ok: "bg-st-game", warn: "bg-amber", error: "bg-st-flag" };
  return (
    <ToastCtx.Provider value={push}>
      {children}
      <div className="pointer-events-none fixed right-4 bottom-4 z-50 flex w-[360px] flex-col gap-2" aria-live="polite">
        {toasts.map((t) => (
          <div
            key={t.id}
            className="pointer-events-auto flex overflow-hidden rounded-md border border-line bg-strip-hi shadow-lg shadow-black/40"
            role={t.tone === "error" ? "alert" : "status"}
          >
            <span className={`w-1.5 shrink-0 ${bar[t.tone]}`} />
            <p className="px-3 py-2.5 text-[13px] text-ink">{t.text}</p>
          </div>
        ))}
      </div>
    </ToastCtx.Provider>
  );
}

/** Run an action, toast its result or error, and refresh the fleet. */
export function useAction() {
  const toast = useToast();
  const { refresh } = useFleet();
  return useCallback(
    async <T,>(fn: () => Promise<T>, ok?: string | ((r: T) => string)): Promise<T | undefined> => {
      try {
        const r = await fn();
        if (ok) toast("ok", typeof ok === "function" ? ok(r) : ok);
        void refresh();
        return r;
      } catch (e) {
        toast("error", errorText(e));
        return undefined;
      }
    },
    [toast, refresh],
  );
}
