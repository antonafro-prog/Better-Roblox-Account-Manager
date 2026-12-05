import { useEffect, useState } from "react";
import { Download, Plus, Trash2, Upload } from "lucide-react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { api } from "../api";
import type { Settings } from "../bindings/Settings";
import type { TriggerAction } from "../bindings/TriggerAction";
import { Button, Dialog, Field, IconButton, NumberInput, PageHeader, Section, Toggle } from "../components/ui";
import { useAction, useFleet } from "../store";

const parseCodes = (s: string) =>
  s
    .split(/[\s,]+/)
    .map((x) => Number(x))
    .filter((n) => Number.isInteger(n) && n > 0);

export function SettingsPage() {
  const run = useAction();
  const { summary } = useFleet();
  const [saved, setSaved] = useState<Settings | null>(null);
  const [draft, setDraft] = useState<Settings | null>(null);
  const [webhookUrl, setWebhookUrl] = useState("");
  const [stopCodes, setStopCodes] = useState("");
  const [flagCodes, setFlagCodes] = useState("");
  const [fileAction, setFileAction] = useState<null | "export" | "import" | "share">(null);

  useEffect(() => {
    api.settings().then((s) => {
      setSaved(s);
      setDraft(s);
      setStopCodes(s.stopCodes.join(", "));
      setFlagCodes(s.flagCodes.join(", "));
    });
  }, []);

  if (!draft || !saved) return null;
  const set = (patch: (s: Settings) => void) =>
    setDraft((d) => {
      if (!d) return d;
      const n = structuredClone(d);
      patch(n);
      return n;
    });
  const withCodes = { ...draft, stopCodes: parseCodes(stopCodes), flagCodes: parseCodes(flagCodes) };
  const dirty = JSON.stringify(withCodes) !== JSON.stringify(saved);

  async function saveAll() {
    const r = await run(() => api.saveSettings(withCodes), "Settings saved");
    if (r) {
      setSaved(r);
      setDraft(r);
    }
  }

  return (
    <div className="flex h-full flex-col">
      <PageHeader title="Settings" />
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="max-w-[860px] px-6 py-5">
          <Section title="Launching" description="Launches run one at a time with a random gap, so Roblox doesn't rate-limit you and your PC doesn't stall.">
            <div className="flex flex-wrap gap-6">
              <Field label="Shortest gap">
                {(id) => <NumberInput id={id} value={draft.launchDelayMinMs / 1000} min={1} max={120} step={0.5} suffix="seconds" onChange={(v) => set((s) => (s.launchDelayMinMs = Math.round(v * 1000)))} />}
              </Field>
              <Field label="Longest gap">
                {(id) => <NumberInput id={id} value={draft.launchDelayMaxMs / 1000} min={1} max={300} step={0.5} suffix="seconds" onChange={(v) => set((s) => (s.launchDelayMaxMs = Math.round(v * 1000)))} />}
              </Field>
              <Field label="Pause when memory use passes">
                {(id) => <NumberInput id={id} value={draft.ramThresholdPct} min={30} max={99} suffix="%" onChange={(v) => set((s) => (s.ramThresholdPct = v))} />}
              </Field>
            </div>
            <Toggle checked={draft.lowerPriority} onChange={(v) => set((s) => (s.lowerPriority = v))} label="Run clients at lower priority" description="Keeps this PC responsive while many clients run. Games may run slightly slower." />
          </Section>

          <Section title="Reconnecting" description="When a client disconnects or crashes, Mastermind closes it and joins again, waiting longer after each failure in a row.">
            <Toggle checked={draft.autoRejoin} onChange={(v) => set((s) => (s.autoRejoin = v))} label="Rejoin automatically" />
            <Toggle checked={draft.rejoinServerHop} onChange={(v) => set((s) => (s.rejoinServerHop = v))} label="Join any server when rejoining" description="Off: go back to the same server if it still exists." />
            <div className="mt-2 flex flex-wrap gap-6">
              <Field label="First wait">{(id) => <NumberInput id={id} value={draft.rejoinBaseDelaySecs} min={1} max={600} suffix="seconds" onChange={(v) => set((s) => (s.rejoinBaseDelaySecs = v))} />}</Field>
              <Field label="Longest wait">{(id) => <NumberInput id={id} value={draft.rejoinMaxDelaySecs} min={1} max={3600} suffix="seconds" onChange={(v) => set((s) => (s.rejoinMaxDelaySecs = v))} />}</Field>
              <Field label="Give up after">{(id) => <NumberInput id={id} value={draft.maxRejoinAttempts} min={1} max={100} suffix="tries in a row" onChange={(v) => set((s) => (s.maxRejoinAttempts = v))} />}</Field>
            </div>
            <div className="mt-4 grid grid-cols-2 gap-6 max-lg:grid-cols-1">
              <Field label="Don't rejoin after these errors" hint="264 and 273 mean the account signed in somewhere else.">
                {(id) => <input id={id} className="field" value={stopCodes} onChange={(e) => setStopCodes(e.target.value)} />}
              </Field>
              <Field label="Flag the account after these errors" hint="Flagged accounts are left out of launches until you check them.">
                {(id) => <input id={id} className="field" value={flagCodes} onChange={(e) => setFlagCodes(e.target.value)} />}
              </Field>
            </div>
          </Section>

          <Section title="Background checks">
            <div className="flex flex-wrap gap-6">
              <Field label="Check sessions and bans every" hint="Accounts with a ban or warning are taken out of launches.">
                {(id) => <NumberInput id={id} value={draft.validateIntervalMins} min={5} max={1440} suffix="minutes" onChange={(v) => set((s) => (s.validateIntervalMins = v))} />}
              </Field>
              <Field label="Refresh Robux every">
                {(id) => <NumberInput id={id} value={draft.economyIntervalMins} min={5} max={1440} suffix="minutes" onChange={(v) => set((s) => (s.economyIntervalMins = v))} />}
              </Field>
            </div>
          </Section>

          <Section title="Discord alerts" description="Posts to a Discord channel through a webhook. Repeats of the same alert are held back for a minute.">
            <div className="flex items-end gap-2">
              <div className="flex-1">
                <Field label="Webhook link" hint={saved.webhook.hasUrl ? "A link is saved. Paste a new one to replace it." : "Channel settings → Integrations → Webhooks → Copy webhook URL."}>
                  {(id) => (
                    <input id={id} className="field" type="password" placeholder={saved.webhook.hasUrl ? "Saved" : "https://discord.com/api/webhooks/…"} value={webhookUrl} onChange={(e) => setWebhookUrl(e.target.value)} />
                  )}
                </Field>
              </div>
              <Button
                disabled={!webhookUrl.trim()}
                onClick={async () => {
                  const r = await run(() => api.setWebhook(webhookUrl), "Webhook link saved");
                  if (r) {
                    setSaved(r);
                    set((s) => (s.webhook.hasUrl = r.webhook.hasUrl));
                    setWebhookUrl("");
                  }
                }}
              >
                Save link
              </Button>
              <Button variant="quiet" disabled={!saved.webhook.hasUrl} onClick={() => run(() => api.testWebhook(), "Test alert sent")}>
                Send test
              </Button>
            </div>
            <Toggle checked={draft.webhook.enabled} onChange={(v) => set((s) => (s.webhook.enabled = v))} label="Send alerts" />
            <div className="grid grid-cols-2 gap-x-8 max-lg:grid-cols-1">
              <Toggle checked={draft.webhook.notifyDisconnects} onChange={(v) => set((s) => (s.webhook.notifyDisconnects = v))} label="Disconnects" />
              <Toggle checked={draft.webhook.notifyCrashLoop} onChange={(v) => set((s) => (s.webhook.notifyCrashLoop = v))} label="Gave up rejoining" />
              <Toggle checked={draft.webhook.notifyModeration} onChange={(v) => set((s) => (s.webhook.notifyModeration = v))} label="Bans, warnings and flags" />
              <Toggle checked={draft.webhook.notifyExpired} onChange={(v) => set((s) => (s.webhook.notifyExpired = v))} label="Expired sessions" />
              <Toggle checked={draft.webhook.notifyRobuxChanges} onChange={(v) => set((s) => (s.webhook.notifyRobuxChanges = v))} label="Robux going down" />
              <Toggle checked={draft.webhook.notifyTriggers} onChange={(v) => set((s) => (s.webhook.notifyTriggers = v))} label="Log triggers" />
            </div>
          </Section>

          <Section
            title="Log triggers"
            description="Watch each client's log for a pattern (a regular expression) and alert, stop or rejoin when it appears."
            aside={
              <Button
                size="sm"
                icon={<Plus size={13} />}
                onClick={() =>
                  set((s) =>
                    s.triggers.push({ id: crypto.randomUUID(), name: "New trigger", pattern: "", action: "alert", enabled: true }),
                  )
                }
              >
                Add trigger
              </Button>
            }
          >
            {draft.triggers.length === 0 ? (
              <p className="text-[13px] text-faint">No triggers. Example: alert when the log contains "You have been kicked".</p>
            ) : (
              <div className="flex flex-col gap-2">
                {draft.triggers.map((t, i) => (
                  <div key={t.id} className="grid grid-cols-[1fr_1.6fr_120px_auto_auto] items-center gap-2">
                    <input className="field" aria-label="Trigger name" value={t.name} onChange={(e) => set((s) => (s.triggers[i].name = e.target.value))} />
                    <input className="field font-[monospace] text-xs" aria-label="Pattern" placeholder="kicked|banned" value={t.pattern} onChange={(e) => set((s) => (s.triggers[i].pattern = e.target.value))} />
                    <select className="field" aria-label="Action" value={t.action} onChange={(e) => set((s) => (s.triggers[i].action = e.target.value as TriggerAction))}>
                      <option value="alert">Alert</option>
                      <option value="rejoin">Rejoin</option>
                      <option value="kill">Stop client</option>
                    </select>
                    <input type="checkbox" className="accent-amber" aria-label="Enabled" checked={t.enabled} onChange={(e) => set((s) => (s.triggers[i].enabled = e.target.checked))} />
                    <IconButton label="Delete trigger" onClick={() => set((s) => s.triggers.splice(i, 1))}>
                      <Trash2 size={14} />
                    </IconButton>
                  </div>
                ))}
              </div>
            )}
          </Section>

          <Section title="Backup" description="An encrypted file with every account, session, authenticator secret and setting. Keep it somewhere safe; anyone with the file and passphrase can sign in to your accounts.">
            <div className="flex flex-wrap gap-2">
              <Button icon={<Download size={14} />} onClick={() => setFileAction("export")}>
                Back up everything
              </Button>
              <Button icon={<Upload size={14} />} onClick={() => setFileAction("import")}>
                Restore a backup
              </Button>
              <Button icon={<Upload size={14} />} onClick={() => setFileAction("share")}>
                Import one account
              </Button>
            </div>
          </Section>

          <Section title="Background service" description="Mastermind's service keeps watching and rejoining clients after you close this window.">
            <dl className="mb-3 grid grid-cols-[140px_1fr] gap-y-1 text-[13px]">
              <dt className="text-faint">Data folder</dt>
              <dd className="break-all text-dim">{summary?.dataDir}</dd>
              <dt className="text-faint">Mode</dt>
              <dd className="text-dim">{summary?.portable ? "Portable (data stays next to the app)" : "Installed"}</dd>
              <dt className="text-faint">Version</dt>
              <dd className="text-dim">{summary?.version}</dd>
            </dl>
            <Button variant="danger" onClick={() => run(() => api.shutdown(), "Service stopped. Roblox clients keep running; reopen Mastermind to start it again.")}>
              Stop service
            </Button>
          </Section>
        </div>
      </div>

      {dirty && (
        <div className="flex items-center justify-end gap-3 border-t border-line bg-strip px-6 py-3">
          <span className="text-[13px] text-dim">You have unsaved changes</span>
          <Button
            variant="quiet"
            onClick={() => {
              setDraft(saved);
              setStopCodes(saved.stopCodes.join(", "));
              setFlagCodes(saved.flagCodes.join(", "));
            }}
          >
            Discard
          </Button>
          <Button variant="primary" onClick={saveAll}>
            Save settings
          </Button>
        </div>
      )}

      <FileDialog mode={fileAction} onClose={() => setFileAction(null)} />
    </div>
  );
}

function FileDialog({ mode, onClose }: { mode: null | "export" | "import" | "share"; onClose: () => void }) {
  const run = useAction();
  const [pass, setPass] = useState("");
  if (!mode) return null;
  const title = { export: "Back up everything", import: "Restore a backup", share: "Import one account" }[mode];
  const ext = mode === "share" ? "ramshare" : "ramvault";

  async function go() {
    let path: string | null = null;
    if (mode === "export") {
      path = await save({ defaultPath: `mastermind-${new Date().toISOString().slice(0, 10)}.ramvault`, filters: [{ name: "Mastermind backup", extensions: ["ramvault"] }] });
    } else {
      const picked = await open({ multiple: false, directory: false, filters: [{ name: mode === "share" ? "Mastermind account" : "Mastermind backup", extensions: [ext] }] });
      path = typeof picked === "string" ? picked : null;
    }
    if (!path) return;
    const req = { path, passphrase: pass, expiresInHours: null };
    const r =
      mode === "export"
        ? await run(() => api.exportVault(req), (x) => `Backup saved to ${x.path}`)
        : mode === "import"
          ? await run(() => api.importVault(req), (x) => `Restored: ${x.added} added, ${x.updated} updated`)
          : await run(() => api.importShare(req), (x) => (x.added ? "Account imported" : "Account updated"));
    if (r) {
      setPass("");
      onClose();
    }
  }

  return (
    <Dialog
      open
      onClose={onClose}
      title={title}
      footer={
        <>
          <Button variant="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" disabled={pass.length < 8} onClick={go}>
            {mode === "export" ? "Choose where to save" : "Choose file"}
          </Button>
        </>
      }
    >
      <Field label="Passphrase" hint={mode === "export" ? "At least 8 characters. You'll need it to restore; it can't be recovered." : "The passphrase the file was saved with."}>
        {(id) => <input id={id} type="password" className="field" autoFocus value={pass} onChange={(e) => setPass(e.target.value)} onKeyDown={(e) => e.key === "Enter" && pass.length >= 8 && go()} />}
      </Field>
      {mode !== "export" && <p className="mt-3 text-[13px] text-faint">Accounts you already have are updated with the file's session; nothing is deleted.</p>}
    </Dialog>
  );
}
