import { useMemo, useState } from "react";
import { FolderInput, LayoutGrid, LogIn, Play, Plus, RefreshCw, Search, Square, X } from "lucide-react";
import { api } from "../api";
import type { Account } from "../bindings/Account";
import type { Session } from "../bindings/Session";
import { AccountPanel } from "../components/AccountPanel";
import { ActivityFeed } from "../components/ActivityFeed";
import { AddAccountDialog } from "../components/AddAccountDialog";
import { LaunchDialog } from "../components/LaunchDialog";
import { Button, Dialog, Field, IconButton } from "../components/ui";
import { label, num, since, stripColor, stripState, targetText, until } from "../lib/format";
import { useAction, useFleet } from "../store";

const UNGROUPED = "Ungrouped";
const ACTIVE = new Set(["queued", "launching", "joining", "inGame", "rejoining"]);

export function AccountsPage() {
  const { accounts, sessions } = useFleet();
  const run = useAction();
  const [query, setQuery] = useState("");
  const [groupFilter, setGroupFilter] = useState<string | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [focus, setFocus] = useState<string | null>(null);
  const [launchFor, setLaunchFor] = useState<string[] | null>(null);
  const [adding, setAdding] = useState(false);
  const [moving, setMoving] = useState(false);

  const groups = useMemo(
    () => [...new Set(accounts.map((a) => a.group).filter((g): g is string => !!g))].sort((a, b) => a.localeCompare(b)),
    [accounts],
  );

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return accounts.filter((a) => {
      if (groupFilter && (a.group ?? UNGROUPED) !== groupFilter) return false;
      if (!q) return true;
      return [a.username, a.alias ?? "", a.displayName, a.group ?? "", String(a.userId), ...a.tags].some((f) => f.toLowerCase().includes(q));
    });
  }, [accounts, query, groupFilter]);

  const racks = useMemo(() => {
    const m = new Map<string, Account[]>();
    for (const a of filtered) {
      const g = a.group ?? UNGROUPED;
      m.set(g, [...(m.get(g) ?? []), a]);
    }
    return [...m.entries()].sort(([a], [b]) => (a === UNGROUPED ? 1 : b === UNGROUPED ? -1 : a.localeCompare(b)));
  }, [filtered]);

  const sel = [...selected].filter((id) => accounts.some((a) => a.id === id));
  const toggle = (id: string) =>
    setSelected((s) => {
      const n = new Set(s);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });
  const toggleRack = (ids: string[]) =>
    setSelected((s) => {
      const all = ids.every((id) => s.has(id));
      const n = new Set(s);
      ids.forEach((id) => (all ? n.delete(id) : n.add(id)));
      return n;
    });

  return (
    <div className="flex h-full min-h-0">
      <div className="flex min-w-0 flex-1 flex-col">
        <div className="flex flex-wrap items-center gap-2 border-b border-line px-5 py-3">
          <div className="relative w-64 max-lg:w-48">
            <Search size={15} className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-faint" />
            <input
              className="field pl-8"
              placeholder="Search name, group, tag or ID"
              aria-label="Search accounts"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
          <div className="flex flex-wrap gap-1" role="group" aria-label="Filter by group">
            {[null, ...groups, ...(accounts.some((a) => !a.group) && groups.length ? [UNGROUPED] : [])].map((g) => (
              <button
                key={g ?? "all"}
                onClick={() => setGroupFilter(g)}
                aria-pressed={groupFilter === g}
                className={`h-7 rounded-md px-2.5 text-[13px] ${groupFilter === g ? "bg-strip-hi text-ink" : "text-dim hover:text-ink"}`}
              >
                {g ?? "All"}
              </button>
            ))}
          </div>
          <div className="ml-auto flex gap-2">
            <IconButton label="Arrange client windows" onClick={() => run(() => api.retile(), (r) => `Arranged ${r.placed} window${r.placed === 1 ? "" : "s"}`)}>
              <LayoutGrid size={16} />
            </IconButton>
            <IconButton label="Check every session" onClick={() => run(() => api.validateAll(), "Checking every account's session")}>
              <RefreshCw size={16} />
            </IconButton>
            <Button variant="primary" icon={<Plus size={15} />} onClick={() => setAdding(true)}>
              Add account
            </Button>
          </div>
        </div>

        {sel.length > 0 && (
          <div className="flex items-center gap-2 border-b border-line bg-strip px-5 py-2">
            <span className="mr-2 text-[13px] text-ink">{sel.length} selected</span>
            <Button size="sm" variant="primary" icon={<Play size={13} />} onClick={() => setLaunchFor(sel)}>
              Launch
            </Button>
            <Button size="sm" icon={<Square size={13} />} onClick={() => run(() => api.kill({ accountIds: sel }), (r) => `Stopped ${r.stopped}`)}>
              Stop
            </Button>
            <Button size="sm" icon={<FolderInput size={13} />} onClick={() => setMoving(true)}>
              Move to group
            </Button>
            <Button size="sm" variant="quiet" icon={<X size={13} />} onClick={() => setSelected(new Set())}>
              Clear
            </Button>
          </div>
        )}

        <div className="min-h-0 flex-1 overflow-y-auto px-5 pt-3 pb-8">
          {accounts.length === 0 ? (
            <EmptyRack onAdd={() => setAdding(true)} />
          ) : filtered.length === 0 ? (
            <p className="py-10 text-center text-dim">No accounts match that search.</p>
          ) : (
            <div role="table" aria-label="Accounts" className="flex flex-col gap-5">
              <div role="row" className="grid grid-cols-[6px_28px_minmax(150px,1.5fr)_minmax(120px,1fr)_minmax(130px,1.3fr)_84px_92px] gap-x-3 px-0 text-xs text-faint max-lg:hidden">
                <span />
                <span />
                <span role="columnheader">Account</span>
                <span role="columnheader">State</span>
                <span role="columnheader">Where</span>
                <span role="columnheader" className="text-right">Robux</span>
                <span />
              </div>
              {racks.map(([g, list]) => (
                <div key={g} role="rowgroup">
                  <div className="mb-1.5 flex items-center gap-2.5">
                    <input
                      type="checkbox"
                      aria-label={`Select all in ${g}`}
                      className="accent-amber"
                      checked={list.every((a) => selected.has(a.id))}
                      onChange={() => toggleRack(list.map((a) => a.id))}
                    />
                    <h2 className="font-cond text-[15px] font-semibold text-dim">{g}</h2>
                    <span className="text-xs text-faint">{list.length}</span>
                    <span className="h-px flex-1 bg-line" />
                    <Button size="sm" variant="quiet" icon={<Play size={12} />} onClick={() => setLaunchFor(list.map((a) => a.id))}>
                      Launch group
                    </Button>
                  </div>
                  <div className="flex flex-col gap-1">
                    {list.map((a, i) => (
                      <Strip
                        key={a.id}
                        index={i}
                        account={a}
                        session={sessions[a.id]}
                        selected={selected.has(a.id)}
                        focused={focus === a.id}
                        onToggle={() => toggle(a.id)}
                        onFocus={() => setFocus(a.id)}
                        onLaunch={() => setLaunchFor([a.id])}
                        onStop={() => run(() => api.kill({ accountIds: [a.id] }), `Stopped ${label(a)}`)}
                      />
                    ))}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>

      {focus && accounts.some((a) => a.id === focus) ? (
        <AccountPanel id={focus} groups={groups} onClose={() => setFocus(null)} onLaunch={setLaunchFor} />
      ) : (
        <aside className="flex h-full w-[340px] shrink-0 flex-col border-l border-line bg-bay max-xl:hidden" aria-label="Activity">
          <h2 className="border-b border-line px-5 py-3.5 font-cond text-lg font-semibold">Activity</h2>
          <div className="min-h-0 flex-1 overflow-y-auto px-5 py-2">
            <ActivityFeed />
          </div>
        </aside>
      )}

      <LaunchDialog accountIds={launchFor} onClose={() => setLaunchFor(null)} />
      <AddAccountDialog open={adding} onClose={() => setAdding(false)} groups={groups} />
      <MoveDialog
        open={moving}
        groups={groups}
        onClose={() => setMoving(false)}
        onMove={async (g) => {
          setMoving(false);
          await run(async () => {
            for (const id of sel) await api.updateAccount(id, { group: g, alias: null, tags: null, notes: null, totpSecret: null, cookie: null });
          }, g ? `Moved ${sel.length} to ${g}` : `Removed ${sel.length} from their group`);
        }}
      />
    </div>
  );
}

function Strip({
  index,
  account: a,
  session: s,
  selected,
  focused,
  onToggle,
  onFocus,
  onLaunch,
  onStop,
}: {
  index: number;
  account: Account;
  session: Session | undefined;
  selected: boolean;
  focused: boolean;
  onToggle: () => void;
  onFocus: () => void;
  onLaunch: () => void;
  onStop: () => void;
}) {
  const { accounts } = useFleet();
  const run = useAction();
  const st = stripState(a, s);
  const active = !!s && ACTIVE.has(s.state);
  const blocked = a.status === "banned" || a.status === "warned" || a.status === "expired";

  let detail = "";
  if (s?.state === "rejoining" && s.nextRejoinAt) detail = `next try in ${until(s.nextRejoinAt)}`;
  else if (s && active) detail = `for ${since(s.stateSince)}`;
  else if (s?.state === "disconnected" && s.lastDisconnectReason) detail = s.lastDisconnectReason;
  else if (blocked && a.moderationNote) detail = a.moderationNote;

  let where = "";
  if (s && (active || s.state === "disconnected")) {
    where = s.placeId ? `Place ${s.placeId}` : targetText(s.target, accounts);
    if (s.jobId) where += `, server ${s.jobId.slice(0, 8)}`;
  }

  return (
    <div
      role="row"
      aria-selected={selected}
      onClick={onFocus}
      style={{ animationDelay: `${Math.min(index, 12) * 18}ms` }}
      className={`strip-enter grid cursor-pointer grid-cols-[6px_28px_minmax(150px,1.5fr)_minmax(120px,1fr)_minmax(130px,1.3fr)_84px_92px] items-center gap-x-3 rounded-[5px] py-2 pr-2 transition-colors max-lg:grid-cols-[6px_28px_1fr_1fr_92px] ${
        focused ? "bg-strip-hi ring-1 ring-amber/60" : selected ? "bg-strip-hi" : "bg-strip hover:bg-strip-hi"
      }`}
    >
      <span className="-my-2 self-stretch rounded-l-[5px]" style={{ background: stripColor[st.key] }} aria-hidden />
      <input
        type="checkbox"
        aria-label={`Select ${label(a)}`}
        className="justify-self-center accent-amber"
        checked={selected}
        onClick={(e) => e.stopPropagation()}
        onChange={onToggle}
      />
      <div role="cell" className="min-w-0">
        <button type="button" onClick={onFocus} className="block max-w-full truncate text-left font-cond text-[17px] leading-tight font-semibold text-ink">
          {label(a)}
        </button>
        <p className="truncate text-xs text-faint">
          @{a.username}
          {a.tags.length > 0 && <span className="text-dim"> {a.tags.map((t) => `#${t}`).join(" ")}</span>}
        </p>
      </div>
      <div role="cell" className="min-w-0">
        <p className="text-[13px] font-medium" style={{ color: stripColor[st.key] }}>
          {st.text}
          {a.hasTotp && <span className="ml-1.5 text-xs font-normal text-faint" title="Authenticator secret saved">2FA</span>}
        </p>
        <p className="truncate text-xs text-faint" title={detail}>
          {detail}
        </p>
      </div>
      <p role="cell" className="flex min-w-0 items-center gap-2 text-[13px] text-dim max-lg:hidden" title={where}>
        <span className="truncate">{where}</span>
        {s?.desktop && active && (
          <span className="shrink-0 rounded border border-line px-1.5 text-[11px] text-faint" title={`Running on hidden desktop ${s.desktop}`}>
            Hidden
          </span>
        )}
      </p>
      <p role="cell" className="text-right font-cond text-[16px] font-medium text-ink max-lg:hidden">
        {a.robux == null ? <span className="text-faint">–</span> : num(a.robux)}
      </p>
      <div role="cell" className="flex justify-end" onClick={(e) => e.stopPropagation()}>
        {active ? (
          <Button size="sm" icon={<Square size={12} />} onClick={onStop}>
            Stop
          </Button>
        ) : a.status === "expired" ? (
          <Button size="sm" icon={<LogIn size={12} />} onClick={() => run(() => api.openLogin(a.id), `Sign in as ${a.username} in the new window`)}>
            Sign in
          </Button>
        ) : blocked ? null : (
          <Button size="sm" variant="go" icon={<Play size={12} />} onClick={onLaunch}>
            Launch
          </Button>
        )}
      </div>
    </div>
  );
}

function EmptyRack({ onAdd }: { onAdd: () => void }) {
  return (
    <div className="mx-auto mt-16 max-w-md text-center">
      <div className="mx-auto mb-5 flex w-56 flex-col gap-1.5" aria-hidden>
        {["var(--color-st-game)", "var(--color-st-launch)", "var(--color-st-idle)"].map((c, i) => (
          <div key={i} className="flex h-7 overflow-hidden rounded-[4px] bg-strip" style={{ opacity: 1 - i * 0.28 }}>
            <span className="w-1.5" style={{ background: c }} />
          </div>
        ))}
      </div>
      <h2 className="font-cond text-2xl font-semibold">Add your first account</h2>
      <p className="mt-2 text-[13px] text-dim">
        Sign in through Mastermind's private window, or paste a session cookie. Sessions are encrypted with a key held by Windows
        Credential Manager.
      </p>
      <Button variant="primary" className="mt-5" icon={<Plus size={15} />} onClick={onAdd}>
        Add account
      </Button>
    </div>
  );
}

function MoveDialog({ open, groups, onClose, onMove }: { open: boolean; groups: string[]; onClose: () => void; onMove: (g: string) => void }) {
  const [g, setG] = useState("");
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title="Move to group"
      footer={
        <>
          <Button variant="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" onClick={() => onMove(g.trim())}>
            {g.trim() ? `Move to ${g.trim()}` : "Remove from group"}
          </Button>
        </>
      }
    >
      <Field label="Group name" hint="Pick an existing group or type a new one. Leave empty to ungroup.">
        {(id) => (
          <>
            <input id={id} className="field" list="move-groups" autoFocus value={g} onChange={(e) => setG(e.target.value)} />
            <datalist id="move-groups">
              {groups.map((x) => (
                <option key={x} value={x} />
              ))}
            </datalist>
          </>
        )}
      </Field>
    </Dialog>
  );
}
