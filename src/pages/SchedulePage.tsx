import { useEffect, useState } from "react";
import { Pencil, Play, Plus, Trash2 } from "lucide-react";
import { api } from "../api";
import type { LaunchTarget } from "../bindings/LaunchTarget";
import type { Schedule } from "../bindings/Schedule";
import type { ScheduleAction } from "../bindings/ScheduleAction";
import { Button, Dialog, Field, IconButton, PageHeader } from "../components/ui";
import { ago, errorText, targetText } from "../lib/format";
import { useAction, useFleet } from "../store";

const DAYS = ["Sundays", "Mondays", "Tuesdays", "Wednesdays", "Thursdays", "Fridays", "Saturdays"];

/** Plain-English reading of the common cron shapes; anything else is shown as-is. */
export function describeCron(cron: string): string {
  const f = cron.trim().split(/\s+/);
  if (f.length !== 5) return cron;
  const [m, h, dom, mon, dow] = f;
  const time = (hh: string, mm: string) => {
    const d = new Date();
    d.setHours(Number(hh), Number(mm), 0, 0);
    return d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  };
  if (/^\*\/\d+$/.test(m) && h === "*" && dom === "*" && mon === "*" && dow === "*") return `Every ${m.slice(2)} minutes`;
  if (/^\d+$/.test(m) && /^\*\/\d+$/.test(h) && dom === "*" && mon === "*" && dow === "*") return `Every ${h.slice(2)} hours`;
  if (/^\d+$/.test(m) && /^\d+$/.test(h) && dom === "*" && mon === "*") {
    if (dow === "*") return `Every day at ${time(h, m)}`;
    if (dow === "1-5") return `Weekdays at ${time(h, m)}`;
    if (dow === "0,6" || dow === "6,0") return `Weekends at ${time(h, m)}`;
    if (/^\d$/.test(dow)) return `${DAYS[Number(dow) % 7]} at ${time(h, m)}`;
  }
  return cron;
}

function actionText(a: ScheduleAction): string {
  switch (a.kind) {
    case "launchGroup":
      return `Launch ${a.group} into ${targetText(a.target).toLowerCase()}`;
    case "killGroup":
      return `Stop ${a.group}`;
    case "killAll":
      return "Stop every client";
    case "validateAll":
      return "Check every session";
    case "refreshEconomy":
      return "Refresh Robux balances";
  }
}

export function SchedulePage() {
  const run = useAction();
  const [list, setList] = useState<Schedule[]>([]);
  const [editing, setEditing] = useState<Schedule | "new" | null>(null);
  const load = () => api.schedules().then(setList).catch(() => {});
  useEffect(() => {
    void load();
    const t = window.setInterval(load, 15000);
    return () => window.clearInterval(t);
  }, []);

  return (
    <div className="h-full overflow-y-auto">
      <PageHeader
        title="Schedule"
        description="Run launches, stops and checks on a timer, even while this window is closed."
        actions={
          <Button variant="primary" icon={<Plus size={15} />} onClick={() => setEditing("new")}>
            New schedule
          </Button>
        }
      />
      <div className="max-w-[960px] px-6 py-5">
        {list.length === 0 ? (
          <div className="py-12 text-center">
            <p className="text-ink">Nothing scheduled</p>
            <p className="mt-1 text-[13px] text-faint">For example: launch your farm group at 11 PM and stop it at 7 AM.</p>
          </div>
        ) : (
          <ul className="flex flex-col gap-1.5">
            {list.map((s) => (
              <li key={s.id} className={`grid grid-cols-[1fr_auto] items-center gap-4 rounded-[5px] bg-strip px-4 py-3 ${s.enabled ? "" : "opacity-60"}`}>
                <div className="min-w-0">
                  <p className="font-cond text-[17px] font-semibold">{s.name}</p>
                  <p className="text-[13px] text-dim">
                    {describeCron(s.cron)}: {actionText(s.action)}
                  </p>
                  <p className="text-xs text-faint">
                    {s.enabled && s.nextRun ? `Next run ${new Date(s.nextRun).toLocaleString([], { weekday: "short", hour: "numeric", minute: "2-digit" })}` : "Paused"}
                    {s.lastRun ? `. Last ran ${ago(s.lastRun)}` : ""}
                  </p>
                </div>
                <div className="flex items-center gap-1">
                  <Button
                    size="sm"
                    variant="quiet"
                    onClick={async () => {
                      await run(() => api.updateSchedule(s.id, { name: s.name, cron: s.cron, action: s.action, enabled: !s.enabled }), s.enabled ? "Schedule paused" : "Schedule resumed");
                      void load();
                    }}
                  >
                    {s.enabled ? "Pause" : "Resume"}
                  </Button>
                  <IconButton label="Run now" onClick={() => run(() => api.runSchedule(s.id), `Ran ${s.name}`)}>
                    <Play size={15} />
                  </IconButton>
                  <IconButton label="Edit" onClick={() => setEditing(s)}>
                    <Pencil size={15} />
                  </IconButton>
                  <IconButton
                    label="Delete"
                    onClick={async () => {
                      await run(() => api.deleteSchedule(s.id), "Schedule deleted");
                      void load();
                    }}
                  >
                    <Trash2 size={15} />
                  </IconButton>
                </div>
              </li>
            ))}
          </ul>
        )}
      </div>
      {editing && (
        <ScheduleDialog
          initial={editing === "new" ? null : editing}
          onClose={() => setEditing(null)}
          onSaved={() => {
            setEditing(null);
            void load();
          }}
        />
      )}
    </div>
  );
}

type Kind = ScheduleAction["kind"];

function ScheduleDialog({ initial, onClose, onSaved }: { initial: Schedule | null; onClose: () => void; onSaved: () => void }) {
  const { accounts } = useFleet();
  const run = useAction();
  const groups = [...new Set(accounts.map((a) => a.group).filter((g): g is string => !!g))].sort();
  const [name, setName] = useState(initial?.name ?? "");
  const [cron, setCron] = useState(initial?.cron ?? "0 23 * * *");
  const [kind, setKind] = useState<Kind>(initial?.action.kind ?? "launchGroup");
  const [group, setGroup] = useState(initial && "group" in initial.action ? initial.action.group : groups[0] ?? "");
  const [link, setLink] = useState(initial?.action.kind === "launchGroup" && "placeId" in initial.action.target ? String(initial.action.target.placeId) : "");
  const [error, setError] = useState<string | null>(null);

  async function submit() {
    setError(null);
    let action: ScheduleAction;
    if (kind === "launchGroup") {
      let target: LaunchTarget = { kind: "home" };
      if (link.trim()) {
        try {
          const p = await api.parseLink(link);
          if (!p.target) throw new Error("Share links can't be scheduled. Use the private server's link instead.");
          target = p.target;
        } catch (e) {
          setError(errorText(e));
          return;
        }
      }
      action = { kind, group, target };
    } else if (kind === "killGroup") {
      action = { kind, group };
    } else {
      action = { kind } as ScheduleAction;
    }
    const input = { name, cron, action, enabled: initial?.enabled ?? true };
    const r = await run(() => (initial ? api.updateSchedule(initial.id, input) : api.createSchedule(input)), initial ? "Schedule saved" : "Schedule created");
    if (r) onSaved();
  }

  const needsGroup = kind === "launchGroup" || kind === "killGroup";
  return (
    <Dialog
      open
      onClose={onClose}
      title={initial ? "Edit schedule" : "New schedule"}
      footer={
        <>
          <Button variant="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" disabled={!name.trim() || (needsGroup && !group)} onClick={submit}>
            {initial ? "Save schedule" : "Create schedule"}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3.5">
        <Field label="Name">{(id) => <input id={id} className="field" autoFocus placeholder="Night shift" value={name} onChange={(e) => setName(e.target.value)} />}</Field>
        <Field label="When" hint={<>Reads as: {describeCron(cron)}. Format is minute, hour, day, month, weekday (cron).</>}>
          {(id) => <input id={id} className="field" value={cron} onChange={(e) => setCron(e.target.value)} />}
        </Field>
        <div className="flex flex-wrap gap-1.5">
          {[
            ["0 23 * * *", "11 PM daily"],
            ["0 7 * * *", "7 AM daily"],
            ["0 */4 * * *", "Every 4 hours"],
            ["*/30 * * * *", "Every 30 min"],
            ["0 9 * * 1-5", "Weekdays 9 AM"],
          ].map(([c, l]) => (
            <button key={c} onClick={() => setCron(c)} className="rounded border border-line px-2 py-0.5 text-[13px] text-dim hover:text-ink">
              {l}
            </button>
          ))}
        </div>
        <Field label="Do this">
          {(id) => (
            <select id={id} className="field" value={kind} onChange={(e) => setKind(e.target.value as Kind)}>
              <option value="launchGroup">Launch a group</option>
              <option value="killGroup">Stop a group</option>
              <option value="killAll">Stop every client</option>
              <option value="validateAll">Check every session</option>
              <option value="refreshEconomy">Refresh Robux balances</option>
            </select>
          )}
        </Field>
        {needsGroup && (
          <Field label="Group" hint={groups.length === 0 ? "Put accounts in a group on the Accounts page first." : undefined}>
            {(id) => (
              <select id={id} className="field" value={group} onChange={(e) => setGroup(e.target.value)}>
                {groups.map((g) => (
                  <option key={g}>{g}</option>
                ))}
              </select>
            )}
          </Field>
        )}
        {kind === "launchGroup" && (
          <Field label="Into (optional)" hint="Place ID, game link or private server link. Leave empty to open Roblox home.">
            {(id) => <input id={id} className="field" value={link} onChange={(e) => setLink(e.target.value)} />}
          </Field>
        )}
        {error && <p className="text-[13px] text-[#ff8f92]">{error}</p>}
      </div>
    </Dialog>
  );
}
