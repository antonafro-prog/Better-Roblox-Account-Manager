import { useEffect, useState } from "react";
import { Home, Link2, Users } from "lucide-react";
import { api } from "../api";
import type { LaunchTarget } from "../bindings/LaunchTarget";
import type { ParsedLinkView } from "../bindings/ParsedLinkView";
import { errorText, label } from "../lib/format";
import { useAction, useFleet } from "../store";
import { Button, Dialog, Field } from "./ui";

const RECENT_KEY = "mastermind.recentLinks";

export function recentLinks(): string[] {
  try {
    return JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
  } catch {
    return [];
  }
}

export function rememberLink(link: string) {
  const list = [link, ...recentLinks().filter((l) => l !== link)].slice(0, 6);
  localStorage.setItem(RECENT_KEY, JSON.stringify(list));
}

type Mode = "link" | "follow" | "home";

export function LaunchDialog({ accountIds, onClose }: { accountIds: string[] | null; onClose: () => void }) {
  const { accounts } = useFleet();
  const run = useAction();
  const [mode, setMode] = useState<Mode>("link");
  const [link, setLink] = useState(recentLinks()[0] ?? "");
  const [parsed, setParsed] = useState<ParsedLinkView | null>(null);
  const [parseError, setParseError] = useState<string | null>(null);
  const [leader, setLeader] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!accountIds || mode !== "link" || !link.trim()) {
      setParsed(null);
      setParseError(null);
      return;
    }
    const t = window.setTimeout(() => {
      api.parseLink(link)
        .then((p) => {
          setParsed(p);
          setParseError(null);
        })
        .catch((e) => {
          setParsed(null);
          setParseError(errorText(e));
        });
    }, 250);
    return () => window.clearTimeout(t);
  }, [link, mode, accountIds]);

  if (!accountIds) return null;
  const chosen = accounts.filter((a) => accountIds.includes(a.id));
  const leaders = accounts.filter((a) => !accountIds.includes(a.id) || accountIds.length > 1);
  const canLaunch = mode === "home" || (mode === "link" && !!parsed) || (mode === "follow" && !!leader);

  async function launch() {
    if (!accountIds) return;
    setBusy(true);
    let target: LaunchTarget | null = null;
    let linkArg: string | null = null;
    if (mode === "home") target = { kind: "home" };
    if (mode === "follow") target = { kind: "follow", leaderAccountId: leader };
    if (mode === "link") {
      linkArg = link.trim();
      rememberLink(linkArg);
    }
    const ids = mode === "follow" ? accountIds.filter((id) => id !== leader) : accountIds;
    const r = await run(
      () => api.launch({ accountIds: ids, group: null, target, link: linkArg }),
      (res) =>
        `Queued ${res.queued.length} launch${res.queued.length === 1 ? "" : "es"}` +
        (res.skipped.length ? `, skipped ${res.skipped.length}` : ""),
    );
    setBusy(false);
    if (r) onClose();
  }

  const tabs: { id: Mode; text: string; icon: React.ReactNode }[] = [
    { id: "link", text: "Game or server", icon: <Link2 size={15} /> },
    { id: "follow", text: "Follow an account", icon: <Users size={15} /> },
    { id: "home", text: "Roblox home", icon: <Home size={15} /> },
  ];

  return (
    <Dialog
      open
      onClose={onClose}
      title={chosen.length === 1 ? `Launch ${label(chosen[0])}` : `Launch ${chosen.length} accounts`}
      footer={
        <>
          <Button variant="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" disabled={!canLaunch || busy} onClick={launch}>
            {chosen.length === 1 ? "Launch" : `Launch ${chosen.length}`}
          </Button>
        </>
      }
    >
      <div className="mb-4 flex gap-1 rounded-md bg-bay p-1" role="tablist">
        {tabs.map((t) => (
          <button
            key={t.id}
            role="tab"
            aria-selected={mode === t.id}
            onClick={() => setMode(t.id)}
            className={`flex flex-1 items-center justify-center gap-1.5 rounded px-2 py-1.5 text-[13px] ${
              mode === t.id ? "bg-strip-hi text-ink" : "text-dim hover:text-ink"
            }`}
          >
            {t.icon}
            {t.text}
          </button>
        ))}
      </div>

      {mode === "link" && (
        <div className="flex flex-col gap-3">
          <Field
            label="Place ID or link"
            hint="A place ID, a game page link, a private server link, a share link, or a place ID followed by a server ID."
          >
            {(id) => (
              <input
                id={id}
                className="field"
                autoFocus
                placeholder="920587237 or https://www.roblox.com/games/…"
                value={link}
                onChange={(e) => setLink(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && canLaunch && launch()}
              />
            )}
          </Field>
          <p className={`min-h-5 text-[13px] ${parseError ? "text-[#ff8f92]" : "text-st-game"}`}>
            {parseError ?? (parsed ? `Joins ${parsed.description}` : "")}
          </p>
          {recentLinks().length > 0 && (
            <div>
              <p className="mb-1.5 text-[13px] text-faint">Recent</p>
              <div className="flex flex-wrap gap-1.5">
                {recentLinks().map((l) => (
                  <button
                    key={l}
                    onClick={() => setLink(l)}
                    className="max-w-full truncate rounded border border-line px-2 py-0.5 text-[13px] text-dim hover:text-ink"
                  >
                    {l}
                  </button>
                ))}
              </div>
            </div>
          )}
        </div>
      )}

      {mode === "follow" && (
        <Field label="Join this account's server" hint="Mastermind looks up where the account is playing right now and sends the others into the same server.">
          {(id) => (
            <select id={id} className="field" value={leader} onChange={(e) => setLeader(e.target.value)}>
              <option value="">Choose an account…</option>
              {leaders.map((a) => (
                <option key={a.id} value={a.id}>
                  {label(a)}
                </option>
              ))}
            </select>
          )}
        </Field>
      )}

      {mode === "home" && <p className="text-[13px] text-dim">Opens Roblox signed in to each account, without joining a game.</p>}

      <p className="mt-4 text-[13px] text-faint">
        Launches go through the queue with a short random gap between each, and pause if memory runs high.
      </p>
    </Dialog>
  );
}
