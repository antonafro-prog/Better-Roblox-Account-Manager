import { useEffect, useState } from "react";
import { Copy, Download, Eye, LogIn, Play, RefreshCw, Square, Trash2, X } from "lucide-react";
import { save } from "@tauri-apps/plugin-dialog";
import { api } from "../api";
import type { Account } from "../bindings/Account";
import type { Settings } from "../bindings/Settings";
import type { TotpCode } from "../bindings/TotpCode";
import { ago, label, num, since, stripColor, stripState, targetText, until } from "../lib/format";
import { useAction, useFleet, useToast } from "../store";
import { ActivityFeed } from "./ActivityFeed";
import { Button, Dialog, Field, IconButton } from "./ui";

export function AccountPanel({ id, onClose, onLaunch, groups }: { id: string; onClose: () => void; onLaunch: (ids: string[]) => void; groups: string[] }) {
  const { accounts, sessions } = useFleet();
  const run = useAction();
  const a = accounts.find((x) => x.id === id);
  const s = sessions[id];
  const [tab, setTab] = useState<"session" | "details">("session");
  const [confirmRemove, setConfirmRemove] = useState(false);
  const [sharing, setSharing] = useState(false);

  if (!a) return null;
  const st = stripState(a, s);
  const active = !!s && ["queued", "launching", "joining", "inGame", "rejoining"].includes(s.state);

  return (
    <aside className="flex h-full w-[380px] shrink-0 flex-col border-l border-line bg-bay max-2xl:w-[340px]" aria-label={`${label(a)} details`}>
      <header className="relative border-b border-line px-5 pt-4 pb-4">
        <span className="absolute top-0 bottom-0 left-0 w-1.5" style={{ background: stripColor[st.key] }} />
        <div className="flex items-start justify-between gap-2">
          <div className="min-w-0">
            <h2 className="truncate font-cond text-[26px] leading-tight font-semibold">{label(a)}</h2>
            <p className="truncate text-[13px] text-dim">
              @{a.username}
              {a.displayName && a.displayName !== a.username ? `, shown as ${a.displayName}` : ""}
            </p>
          </div>
          <IconButton label="Close details" onClick={onClose}>
            <X size={16} />
          </IconButton>
        </div>
        <p className="mt-2 text-[13px]" style={{ color: stripColor[st.key] }}>
          {st.text}
          {s && st.key !== "idle" && <span className="text-faint"> for {since(s.stateSince)}</span>}
        </p>
        {a.moderationNote && <p className="mt-2 rounded-md bg-st-flag/12 px-3 py-2 text-[13px] text-[#ffb3b5]">{a.moderationNote}</p>}
        <div className="mt-3 flex flex-wrap gap-2">
          {active ? (
            <Button variant="ghost" icon={<Square size={14} />} onClick={() => run(() => api.kill({ accountIds: [a.id] }), `Stopped ${label(a)}`)}>
              Stop
            </Button>
          ) : (
            <Button variant="primary" icon={<Play size={14} />} disabled={a.status === "banned" || a.status === "warned" || a.status === "expired"} onClick={() => onLaunch([a.id])}>
              Launch
            </Button>
          )}
          <Button variant="ghost" icon={<LogIn size={14} />} onClick={() => run(() => api.openLogin(a.id), "Sign in again in the new window to refresh this account's session.")}>
            Sign in again
          </Button>
          <IconButton label="Check session now" onClick={() => run(() => api.validate(a.id), (r) => `${label(r)}: ${r.status}`)}>
            <RefreshCw size={15} />
          </IconButton>
        </div>
      </header>

      {a.hasTotp && <Totp account={a} />}

      <div className="flex gap-1 border-b border-line px-5" role="tablist">
        {(["session", "details"] as const).map((t) => (
          <button
            key={t}
            role="tab"
            aria-selected={tab === t}
            onClick={() => setTab(t)}
            className={`-mb-px border-b-2 px-2 py-2 text-[13px] capitalize ${tab === t ? "border-amber text-ink" : "border-transparent text-dim hover:text-ink"}`}
          >
            {t}
          </button>
        ))}
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
        {tab === "session" ? (
          <SessionTab account={a} />
        ) : (
          <DetailsTab
            key={a.id}
            account={a}
            groups={groups}
            onShare={() => setSharing(true)}
            onRemove={() => setConfirmRemove(true)}
          />
        )}
      </div>

      <Dialog
        open={confirmRemove}
        onClose={() => setConfirmRemove(false)}
        title={`Remove ${label(a)}?`}
        footer={
          <>
            <Button variant="quiet" onClick={() => setConfirmRemove(false)}>
              Keep account
            </Button>
            <Button
              variant="danger"
              onClick={async () => {
                setConfirmRemove(false);
                onClose();
                await run(() => api.removeAccount(a.id), `Removed ${label(a)}`);
              }}
            >
              Remove account
            </Button>
          </>
        }
      >
        <p className="text-[13px] text-dim">
          Stops its client if it's running and deletes its saved session and authenticator secret from this PC. The Roblox account
          itself isn't affected.
        </p>
      </Dialog>
      <ShareDialog account={a} open={sharing} onClose={() => setSharing(false)} />
    </aside>
  );
}

function Totp({ account }: { account: Account }) {
  const [code, setCode] = useState<TotpCode | null>(null);
  const toast = useToast();
  useEffect(() => {
    let alive = true;
    const load = () =>
      api
        .totp(account.id)
        .then((c) => alive && setCode(c))
        .catch(() => alive && setCode(null));
    load();
    const t = window.setInterval(load, 1000);
    return () => {
      alive = false;
      window.clearInterval(t);
    };
  }, [account.id]);
  if (!code) return null;
  const frac = code.remainingSecs / code.period;
  const r = 9;
  const c = 2 * Math.PI * r;
  return (
    <div className="flex items-center gap-3 border-b border-line px-5 py-3">
      <svg width="24" height="24" viewBox="0 0 24 24" aria-hidden className="-rotate-90">
        <circle cx="12" cy="12" r={r} fill="none" stroke="var(--color-line)" strokeWidth="3" />
        <circle
          cx="12"
          cy="12"
          r={r}
          fill="none"
          stroke={code.remainingSecs <= 5 ? "var(--color-st-rejoin)" : "var(--color-amber)"}
          strokeWidth="3"
          strokeDasharray={c}
          strokeDashoffset={c * (1 - frac)}
          strokeLinecap="round"
        />
      </svg>
      <div className="flex-1">
        <p className="text-xs text-faint">Authenticator code, {code.remainingSecs}s left</p>
        <p className="font-cond text-[28px] leading-none font-semibold tracking-[0.12em]">
          {code.code.slice(0, 3)} {code.code.slice(3)}
        </p>
      </div>
      <IconButton
        label="Copy code"
        onClick={() => {
          void navigator.clipboard.writeText(code.code);
          toast("ok", "Code copied");
        }}
      >
        <Copy size={15} />
      </IconButton>
    </div>
  );
}

function SessionTab({ account }: { account: Account }) {
  const { sessions, accounts } = useFleet();
  const run = useAction();
  const s = sessions[account.id];
  const [lines, setLines] = useState<string[]>([]);
  const [logFile, setLogFile] = useState<string | null>(null);

  useEffect(() => {
    if (!s) {
      setLines([]);
      return;
    }
    let alive = true;
    const load = () =>
      api
        .sessionLog(account.id)
        .then((l) => {
          if (!alive) return;
          setLines(l.lines);
          setLogFile(l.logFile);
        })
        .catch(() => {});
    load();
    const t = window.setInterval(load, 2000);
    return () => {
      alive = false;
      window.clearInterval(t);
    };
  }, [account.id, !!s]);

  const rows: [string, string][] = [];
  if (s) {
    rows.push(["Target", targetText(s.target, accounts)]);
    if (s.placeId) rows.push(["Place", String(s.placeId)]);
    if (s.jobId) rows.push(["Server", s.jobId]);
    if (s.pid) rows.push(["Process", String(s.pid)]);
    if (s.desktop) rows.push(["Desktop", `Hidden: ${s.desktop.replace(/^Mastermind-/, "").replace(/-/g, " ")}`]);
    if (s.profile) rows.push(["Profile", s.profile]);
    if (s.memoryMb != null && s.pid) rows.push(["Memory", `${num(s.memoryMb)} MB${s.trimMemory ? ", trimmed while in the background" : ""}`]);
    rows.push(["Started", ago(s.startedAt)]);
    if (s.rejoinAttempts) rows.push(["Rejoins in a row", String(s.rejoinAttempts)]);
    if (s.nextRejoinAt) rows.push(["Next rejoin", `in ${until(s.nextRejoinAt)}`]);
    if (s.lastDisconnectReason) rows.push(["Last problem", `${s.lastDisconnectCode ? `Error ${s.lastDisconnectCode}: ` : ""}${s.lastDisconnectReason}`]);
  }
  rows.push(["Last launched", ago(account.lastLaunched)]);
  rows.push(["Session checked", ago(account.lastValidated)]);
  rows.push(["User ID", String(account.userId)]);

  return (
    <div className="flex flex-col gap-5">
      <dl className="grid grid-cols-[112px_1fr] gap-x-3 gap-y-1.5 text-[13px]">
        {rows.map(([k, v]) => (
          <div key={k} className="contents">
            <dt className="text-faint">{k}</dt>
            <dd className="min-w-0 break-words text-dim">{v}</dd>
          </div>
        ))}
      </dl>

      {s?.desktop && (
        <Button
          icon={<Eye size={14} />}
          className="self-start"
          onClick={() => run(() => api.viewDesktop(s.desktop!), (r) => `Showing the hidden desktop. Back in ${r.returnsInMinutes} min, or press Esc.`)}
        >
          View its desktop
        </Button>
      )}

      {s && (
        <div>
          <h3 className="mb-1.5 flex items-baseline justify-between text-[13px] font-medium text-dim">
            Client log
            {logFile && <span className="truncate pl-3 text-xs font-normal text-faint" title={logFile}>{logFile.split(/[\\/]/).pop()}</span>}
          </h3>
          <pre className="h-56 overflow-auto rounded-md border border-line bg-[#0a1018] p-2.5 text-[11.5px] leading-relaxed whitespace-pre-wrap text-dim">
            {lines.length ? lines.slice(-200).join("\n") : "Waiting for the client to write its log…"}
          </pre>
        </div>
      )}

      <div>
        <h3 className="mb-1.5 text-[13px] font-medium text-dim">Activity</h3>
        <ActivityFeed accountId={account.id} limit={40} />
      </div>
    </div>
  );
}

function DetailsTab({ account, groups, onShare, onRemove }: { account: Account; groups: string[]; onShare: () => void; onRemove: () => void }) {
  const run = useAction();
  const [alias, setAlias] = useState(account.alias ?? "");
  const [group, setGroup] = useState(account.group ?? "");
  const [tags, setTags] = useState(account.tags.join(", "));
  const [notes, setNotes] = useState(account.notes);
  const [totp, setTotp] = useState("");
  const dirty = alias !== (account.alias ?? "") || group !== (account.group ?? "") || tags !== account.tags.join(", ") || notes !== account.notes;

  return (
    <div className="flex flex-col gap-3.5">
      <Field label="Nickname">{(id) => <input id={id} className="field" value={alias} placeholder={account.username} onChange={(e) => setAlias(e.target.value)} />}</Field>
      <Field label="Group">
        {(id) => (
          <>
            <input id={id} className="field" list="panel-groups" value={group} onChange={(e) => setGroup(e.target.value)} />
            <datalist id="panel-groups">
              {groups.map((g) => (
                <option key={g} value={g} />
              ))}
            </datalist>
          </>
        )}
      </Field>
      <Field label="Tags" hint="Separate with commas.">
        {(id) => <input id={id} className="field" value={tags} onChange={(e) => setTags(e.target.value)} />}
      </Field>
      <Field label="Notes">{(id) => <textarea id={id} className="field h-20 resize-y" value={notes} onChange={(e) => setNotes(e.target.value)} />}</Field>
      <div>
        <Button
          variant="primary"
          disabled={!dirty}
          onClick={() =>
            run(
              () => api.updateAccount(account.id, { alias, group, tags: tags.split(","), notes, totpSecret: null, cookie: null }),
              "Changes saved",
            )
          }
        >
          Save changes
        </Button>
      </div>

      <ProfilePicker account={account} />

      <div className="mt-2 border-t border-line pt-4">
        <h3 className="mb-1 text-[13px] font-medium text-dim">Authenticator</h3>
        <p className="mb-2.5 text-xs text-faint">
          {account.hasTotp ? "A secret is saved, so codes appear above and fill in when you sign in again." : "Save the setup key from Roblox's authenticator 2-step verification to get codes here."}
        </p>
        <div className="flex gap-2">
          <input
            className="field"
            placeholder={account.hasTotp ? "Replace secret" : "Setup key or otpauth:// link"}
            aria-label="Authenticator secret"
            spellCheck={false}
            autoComplete="off"
            value={totp}
            onChange={(e) => setTotp(e.target.value)}
          />
          <Button
            disabled={!totp.trim()}
            onClick={async () => {
              const r = await run(() => api.updateAccount(account.id, { totpSecret: totp, alias: null, group: null, tags: null, notes: null, cookie: null }), "Authenticator secret saved");
              if (r) setTotp("");
            }}
          >
            Save
          </Button>
        </div>
        {account.hasTotp && (
          <Button
            variant="quiet"
            size="sm"
            className="mt-2"
            onClick={() => run(() => api.updateAccount(account.id, { totpSecret: "", alias: null, group: null, tags: null, notes: null, cookie: null }), "Authenticator secret removed")}
          >
            Remove secret
          </Button>
        )}
      </div>

      <div className="mt-2 flex flex-wrap gap-2 border-t border-line pt-4">
        <Button icon={<Download size={14} />} onClick={onShare}>
          Export to file
        </Button>
        <Button variant="danger" icon={<Trash2 size={14} />} onClick={onRemove}>
          Remove account
        </Button>
      </div>
    </div>
  );
}

/** Which launch profile this account uses: its own pick, or its group's. */
function ProfilePicker({ account }: { account: Account }) {
  const run = useAction();
  const [settings, setSettings] = useState<Settings | null>(null);
  useEffect(() => {
    api.settings().then(setSettings).catch(() => {});
  }, []);
  if (!settings) return null;
  const profiles = settings.profiles;
  const own = profiles.find((p) => p.id === account.profile);
  const groupId = account.group ? settings.groupProfiles[account.group] : undefined;
  const fromGroup = profiles.find((p) => p.id === groupId);
  const inherit = fromGroup ? `From group: ${fromGroup.name}` : "Performance page settings";

  return (
    <div className="mt-2 border-t border-line pt-4">
      <Field label="Launch profile" hint={profiles.length ? "Takes effect the next time this account launches." : "Create profiles on the Performance page."}>
        {(id) => (
          <select
            id={id}
            className="field"
            value={own?.id ?? ""}
            disabled={!profiles.length}
            onChange={(e) => {
              const next = e.target.value;
              const name = profiles.find((p) => p.id === next)?.name;
              void run(
                () => api.updateAccount(account.id, { profile: next, alias: null, group: null, tags: null, notes: null, totpSecret: null, cookie: null }),
                name ? `${label(account)} will launch with the ${name} profile` : `${label(account)} follows its group again`,
              );
            }}
          >
            <option value="">{inherit}</option>
            {profiles.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
        )}
      </Field>
    </div>
  );
}

function ShareDialog({ account, open, onClose }: { account: Account; open: boolean; onClose: () => void }) {
  const run = useAction();
  const [pass, setPass] = useState("");
  const [hours, setHours] = useState(24);
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={`Export ${label(account)}`}
      footer={
        <>
          <Button variant="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="primary"
            disabled={pass.length < 8}
            onClick={async () => {
              const path = await save({ defaultPath: `${account.username}.ramshare`, filters: [{ name: "Mastermind account", extensions: ["ramshare"] }] });
              if (!path) return;
              const r = await run(() => api.exportShare(account.id, { path, passphrase: pass, expiresInHours: hours }), (x) => `Saved to ${x.path}`);
              if (r) {
                setPass("");
                onClose();
              }
            }}
          >
            Choose where to save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3.5">
        <p className="text-[13px] text-dim">
          Creates an encrypted file with this account's session and authenticator secret, for moving it to another PC. Anyone with
          the file and passphrase can sign in as this account.
        </p>
        <Field label="Passphrase" hint="At least 8 characters. Send it separately from the file.">
          {(id) => <input id={id} type="password" className="field" value={pass} onChange={(e) => setPass(e.target.value)} />}
        </Field>
        <Field label="Stops working after" hint="The file can't be imported after this. 0 means it never expires.">
          {(id) => (
            <select id={id} className="field" value={hours} onChange={(e) => setHours(Number(e.target.value))}>
              <option value={1}>1 hour</option>
              <option value={24}>1 day</option>
              <option value={168}>1 week</option>
              <option value={0}>Never</option>
            </select>
          )}
        </Field>
      </div>
    </Dialog>
  );
}
