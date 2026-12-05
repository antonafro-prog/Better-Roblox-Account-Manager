import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, type DaemonStatus } from "./api";
import type { Account } from "./bindings/Account";
import { Board, Mark } from "./components/Board";
import { Nav, type Page } from "./components/Nav";
import { Button } from "./components/ui";
import { errorText } from "./lib/format";
import { AccountsPage } from "./pages/AccountsPage";
import { PerformancePage } from "./pages/PerformancePage";
import { SchedulePage } from "./pages/SchedulePage";
import { ServersPage } from "./pages/ServersPage";
import { SettingsPage } from "./pages/SettingsPage";
import { StatsPage } from "./pages/StatsPage";
import { FleetProvider, ToastProvider, useFleet, useToast } from "./store";

export default function App() {
  const [status, setStatus] = useState<DaemonStatus | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function start() {
    setError(null);
    setStatus(null);
    try {
      const s = await api.ensureDaemon();
      setStatus(s);
      if (!s.running) setError(s.error ?? "The background service didn't start.");
    } catch (e) {
      setError(errorText(e));
    }
  }

  useEffect(() => {
    void start();
  }, []);

  if (!status?.running) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
        <Mark size={48} />
        {error ? (
          <>
            <h1 className="font-cond text-2xl font-semibold">Mastermind's service isn't running</h1>
            <p className="max-w-md text-[13px] text-dim">{error}</p>
            <Button variant="primary" onClick={start}>
              Try again
            </Button>
          </>
        ) : (
          <p className="text-dim">Starting Mastermind…</p>
        )}
      </div>
    );
  }

  return (
    <ToastProvider>
      <FleetProvider>
        <Shell />
      </FleetProvider>
    </ToastProvider>
  );
}

function Shell() {
  const [page, setPage] = useState<Page>("accounts");
  const toast = useToast();
  const { refresh } = useFleet();

  useEffect(() => {
    const un = listen<{ ok: boolean; cancelled?: boolean; error?: string; account?: Account }>("login-finished", (e) => {
      const p = e.payload;
      if (p.ok && p.account) toast("ok", `Signed in as ${p.account.username}`);
      else if (p.error) toast("error", p.error);
      void refresh();
    });
    return () => {
      void un.then((f) => f());
    };
  }, [toast, refresh]);

  return (
    <div className="grid h-full grid-cols-[196px_1fr] grid-rows-[auto_1fr] max-xl:grid-cols-[60px_1fr]">
      <Board />
      <Nav page={page} onChange={setPage} />
      <main className="min-h-0 min-w-0 overflow-hidden">
        {page === "accounts" && <AccountsPage />}
        {page === "servers" && <ServersPage />}
        {page === "performance" && <PerformancePage />}
        {page === "schedule" && <SchedulePage />}
        {page === "stats" && <StatsPage />}
        {page === "settings" && <SettingsPage />}
      </main>
    </div>
  );
}
