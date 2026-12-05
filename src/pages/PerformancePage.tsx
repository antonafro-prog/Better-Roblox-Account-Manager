import { useEffect, useState } from "react";
import { Eraser, Eye, LayoutGrid, Link2, RefreshCw } from "lucide-react";
import { api } from "../api";
import type { DesktopInfo } from "../bindings/DesktopInfo";
import type { FFlagPreset } from "../bindings/FFlagPreset";
import type { FFlagState } from "../bindings/FFlagState";
import type { ProtocolStatus } from "../bindings/ProtocolStatus";
import type { Settings } from "../bindings/Settings";
import { blockedHelp, blocker, CloseTrayButton } from "../components/Board";
import { Button, Field, NumberInput, PageHeader, Section, Toggle } from "../components/ui";
import { errorText, mb } from "../lib/format";
import { useAction, useFleet, useToast } from "../store";
import { ProfilesSection } from "./ProfilesSection";

const PRESETS: { id: FFlagPreset; name: string; text: string }[] = [
  { id: "none", name: "Roblox default", text: "No graphics changes." },
  { id: "balanced", name: "Balanced", text: "Turns off grass and anti-aliasing. Hardly noticeable." },
  { id: "low", name: "Low", text: "Lower render quality and textures. Good for 5–10 clients." },
  { id: "potato", name: "Potato", text: "Lowest quality, grey sky, no lighting updates, 30 FPS. For 15+ clients." },
  { id: "ultraPotato", name: "Ultra potato", text: "Everything in Potato, capped at 15 FPS. For idle clients." },
];

function HiddenDesktops({ settings, onSave }: { settings: Settings; onSave: (s: Settings, ok: string) => Promise<Settings | undefined> }) {
  const run = useAction();
  const { summary } = useFleet();
  const [desktops, setDesktops] = useState<DesktopInfo[]>([]);
  const [minutes, setMinutes] = useState(settings.viewMinutes);
  useEffect(() => {
    const load = () => api.desktops().then(setDesktops).catch(() => {});
    void load();
    const t = window.setInterval(load, 4000);
    return () => window.clearInterval(t);
  }, []);

  return (
    <Section
      title="Hidden desktops"
      description="Runs each group's clients on its own invisible Windows desktop, so they never pop up, steal focus or cover what you're doing. They keep running and rejoining as normal."
    >
      <Toggle
        checked={settings.hiddenDesktops}
        onChange={(v) => onSave({ ...settings, hiddenDesktops: v }, v ? "New launches go to hidden desktops" : "New launches open on your desktop")}
        label="Run clients on hidden desktops"
        description="Applies to clients launched from now on. Hidden clients still draw every frame, so pair this with the Potato preset or a frame rate cap."
      />
      <div className="mt-2 flex items-end gap-3">
        <Field label="View a hidden desktop for" hint="Then you're switched back automatically. Esc, Ctrl+Shift+M or the Back button return sooner.">
          {(id) => <NumberInput id={id} value={minutes} min={1} max={60} suffix="minutes" onChange={setMinutes} />}
        </Field>
        <Button disabled={minutes === settings.viewMinutes} onClick={() => onSave({ ...settings, viewMinutes: minutes }, "Saved")}>
          Save
        </Button>
      </div>
      {desktops.length > 0 && (
        <ul className="mt-4 flex flex-col gap-1">
          {desktops.map((d) => (
            <li key={d.name} className="flex items-center justify-between rounded-[5px] bg-strip px-3 py-2">
              <div>
                <p className="font-cond text-[16px] font-semibold">{d.label}</p>
                <p className="text-xs text-faint">
                  {d.clients} client{d.clients === 1 ? "" : "s"} running
                </p>
              </div>
              <Button
                size="sm"
                icon={<Eye size={13} />}
                disabled={summary?.viewingDesktop}
                onClick={() => run(() => api.viewDesktop(d.name), (r) => `Showing ${d.label}. You'll be back in ${r.returnsInMinutes} min, or press Esc.`)}
              >
                View
              </Button>
            </li>
          ))}
        </ul>
      )}
    </Section>
  );
}

export function PerformancePage() {
  const run = useAction();
  const toast = useToast();
  const { summary, accounts } = useFleet();
  const [settings, setSettings] = useState<Settings | null>(null);
  const [flags, setFlags] = useState<FFlagState | null>(null);
  const [custom, setCustom] = useState("{}");
  const [customError, setCustomError] = useState<string | null>(null);
  const [protocol, setProtocol] = useState<ProtocolStatus | null>(null);

  useEffect(() => {
    api.settings().then((s) => {
      setSettings(s);
      setCustom(JSON.stringify(s.fflags.custom, null, 2));
    });
    api.fflags().then(setFlags);
    api.protocol().then(setProtocol);
  }, []);

  if (!settings) return null;
  const set = (patch: (s: Settings) => Settings) => setSettings((s) => (s ? patch(structuredClone(s)) : s));

  async function save(next: Settings, okText: string) {
    const r = await run(() => api.saveSettings(next), okText);
    if (r) setSettings(r);
    return r;
  }

  async function saveAndApply() {
    let parsed: Record<string, unknown>;
    try {
      parsed = JSON.parse(custom || "{}");
      if (typeof parsed !== "object" || Array.isArray(parsed) || parsed === null) throw new Error("Custom flags must be a JSON object");
    } catch (e) {
      setCustomError(errorText(e));
      return;
    }
    setCustomError(null);
    const next = { ...settings!, fflags: { ...settings!.fflags, custom: parsed as Settings["fflags"]["custom"] } };
    const saved = await save(next, "Graphics settings saved");
    if (!saved) return;
    const st = await run(() => api.applyFflags(), "Saved. Each client picks these up the next time it launches.");
    if (st) setFlags(st);
  }

  return (
    <div className="h-full overflow-y-auto">
      <PageHeader title="Performance" description="Make each Roblox client lighter so more of them fit on this PC, and fix a broken Roblox install." />
      <div className="max-w-[880px] px-6 py-5">
        <Section
          title="Graphics"
          description="For accounts without a launch profile. Each client gets its flags in its own settings file. Only flags Roblox lets players change are used, and flags you set yourself are kept."
        >
          <div className="grid grid-cols-5 gap-2 max-lg:grid-cols-2" role="radiogroup" aria-label="Graphics preset">
            {PRESETS.map((p) => {
              const on = settings.fflags.preset === p.id;
              return (
                <button
                  key={p.id}
                  role="radio"
                  aria-checked={on}
                  onClick={() => set((s) => ((s.fflags.preset = p.id), s))}
                  className={`flex flex-col rounded-md border p-3 text-left transition-colors ${on ? "border-amber bg-strip-hi" : "border-line bg-strip hover:bg-strip-hi"}`}
                >
                  <span className="font-cond text-[17px] font-semibold">{p.name}</span>
                  <span className="mt-1 text-xs text-faint">{p.text}</span>
                </button>
              );
            })}
          </div>
          <div className="mt-4 grid grid-cols-2 gap-x-8 max-lg:grid-cols-1">
            <Field label="Frame rate cap" hint="0 keeps the preset's cap, or Roblox's own if the preset has none.">
              {(id) => <NumberInput id={id} value={settings.fflags.fpsCap} min={0} max={360} suffix="FPS" onChange={(v) => set((s) => ((s.fflags.fpsCap = v), s))} />}
            </Field>
            <div>
              <Toggle
                checked={settings.fflags.applyOnLaunch}
                onChange={(v) => set((s) => ((s.fflags.applyOnLaunch = v), s))}
                label="Use for Mastermind's launches"
                description="Off: accounts without a profile launch with normal graphics."
              />
              <Toggle
                checked={settings.fflags.outsideClients}
                onChange={(v) => set((s) => ((s.fflags.outsideClients = v), s))}
                label="Also use for Roblox opened from the website"
                description="Writes these flags into Roblox's own install, so every Roblox window gets them."
              />
              <Toggle checked={settings.fflags.preferD3d11} onChange={(v) => set((s) => ((s.fflags.preferD3d11 = v), s))} label="Prefer DirectX 11" />
            </div>
          </div>
          <details className="mt-3">
            <summary className="cursor-pointer text-[13px] text-dim hover:text-ink">Extra flags (advanced)</summary>
            <textarea
              className="field mt-2 h-32 font-[monospace] text-xs"
              spellCheck={false}
              aria-label="Extra flags as JSON"
              value={custom}
              onChange={(e) => setCustom(e.target.value)}
            />
            {customError && <p className="mt-1 text-[13px] text-[#ff8f92]">{customError}</p>}
          </details>
          <div className="mt-4 flex flex-wrap items-center gap-2">
            <Button variant="primary" onClick={saveAndApply}>
              Save and apply
            </Button>
            {flags?.managedKeys.length ? (
              <>
                <Button variant="quiet" onClick={async () => setFlags((await run(() => api.clearFflags(), "Removed Mastermind's flags from Roblox's install")) ?? flags)}>
                  Remove from Roblox's install
                </Button>
                <span className="text-[13px] text-faint">{flags.managedKeys.length} of Mastermind's flags are in Roblox's own install</span>
              </>
            ) : null}
          </div>
        </Section>

        <ProfilesSection settings={settings} accounts={accounts} onSave={save} />

        <Section
          title="Multiple clients"
          description="Starts each client from its own path to the Roblox folder and keeps hold of Roblox's single-instance lock, so clients don't replace or close each other. Nothing in Roblox is injected or modified."
        >
          <Toggle checked={settings.multiInstance} onChange={(v) => save({ ...settings, multiInstance: v }, v ? "Multiple clients allowed" : "Back to one client at a time")} label="Allow multiple clients" />
          {summary?.multiInstanceWaiting && (
            <p className="mt-1 max-w-[70ch] text-[13px] text-amber">
              {blockedHelp(summary)} {blocker(summary) === "tray" && <CloseTrayButton />}
            </p>
          )}
        </Section>

        <HiddenDesktops settings={settings} onSave={save} />

        <Section
          title="Memory"
          description="Windows can take back memory a client isn't actively using. In testing, a hidden client using 1.7 GB settled around 0.4 to 0.5 GB after a trim and kept running normally."
        >
          <Toggle
            checked={settings.trimMemory}
            onChange={(v) => save({ ...settings, trimMemory: v }, v ? "Background clients will be trimmed" : "Memory trimming off")}
            label="Trim memory of background clients"
            description="For accounts without a launch profile, including clients already running. Starts 45 seconds after a client joins a game and repeats every 5 minutes. The window you're using is never trimmed."
          />
        </Section>


        <Section
          title="Window layout"
          description="Places each client in a grid across your screens as it opens."
          aside={
            <Button icon={<LayoutGrid size={14} />} onClick={() => run(() => api.retile(), (r) => `Arranged ${r.placed} windows`)}>
              Arrange now
            </Button>
          }
        >
          <Toggle checked={settings.tiling.enabled} onChange={(v) => set((s) => ((s.tiling.enabled = v), s))} label="Arrange windows automatically" />
          <Toggle checked={settings.tiling.allMonitors} onChange={(v) => set((s) => ((s.tiling.allMonitors = v), s))} label="Use every monitor" />
          <div className="mt-2 flex gap-6">
            <Field label="Window width">{(id) => <NumberInput id={id} value={settings.tiling.width} min={320} max={3840} suffix="px" onChange={(v) => set((s) => ((s.tiling.width = v), s))} />}</Field>
            <Field label="Window height">{(id) => <NumberInput id={id} value={settings.tiling.height} min={240} max={2160} suffix="px" onChange={(v) => set((s) => ((s.tiling.height = v), s))} />}</Field>
          </div>
          <Button className="mt-4" variant="primary" onClick={() => save(settings, "Window layout saved")}>
            Save layout
          </Button>
        </Section>

        <Section
          title="Roblox install"
          aside={
            <Button icon={<RefreshCw size={14} />} onClick={() => run(() => api.refreshInstall(), (r) => (r ? `Found ${r.version}` : "Roblox not found"))}>
              Look again
            </Button>
          }
        >
          {summary?.roblox ? (
            <dl className="grid grid-cols-[120px_1fr] gap-y-1 text-[13px]">
              <dt className="text-faint">Version</dt>
              <dd className="text-dim">{summary.roblox.version}</dd>
              <dt className="text-faint">Found in</dt>
              <dd className="text-dim">{summary.roblox.source}</dd>
              <dt className="text-faint">Program</dt>
              <dd className="break-all text-dim">{summary.roblox.exe}</dd>
            </dl>
          ) : (
            <p className="text-[13px] text-amber">RobloxPlayerBeta.exe wasn't found. Install Roblox, or point Mastermind at it below.</p>
          )}
          <div className="mt-3 flex items-end gap-2">
            <div className="flex-1">
              <Field label="Custom Roblox folder (optional)">
                {(id) => (
                  <input
                    id={id}
                    className="field"
                    placeholder="C:\\…\\Versions\\version-…"
                    value={settings.robloxPathOverride ?? ""}
                    onChange={(e) => set((s) => ((s.robloxPathOverride = e.target.value || null), s))}
                  />
                )}
              </Field>
            </div>
            <Button onClick={() => save(settings, "Roblox location saved")}>Save</Button>
          </div>
        </Section>

        <Section title="Repair">
          <div className="flex flex-col gap-4">
            <div className="flex items-start justify-between gap-4">
              <div>
                <p className="text-ink">Clear Roblox's logs and cache</p>
                <p className="text-[13px] text-faint">Fixes many crash-on-launch problems. Files a running client still uses are skipped.</p>
              </div>
              <Button
                icon={<Eraser size={14} />}
                onClick={() =>
                  run(
                    () => api.cleanCache(),
                    (r) => `Removed ${r.filesRemoved} files (${mb(r.bytesFreed)})${r.skippedInUse ? `, ${r.skippedInUse} in use` : ""}`,
                  )
                }
              >
                Clear cache
              </Button>
            </div>
            <div className="flex items-start justify-between gap-4">
              <div className="min-w-0">
                <p className="text-ink">Roblox link handler</p>
                <p className="text-[13px] text-faint">
                  {protocol?.command
                    ? protocol.pointsToExistingFile
                      ? "Play buttons on roblox.com open Roblox correctly."
                      : "Play buttons point at a Roblox version that no longer exists."
                    : "Play buttons on roblox.com aren't set up to open Roblox."}
                </p>
              </div>
              <Button
                icon={<Link2 size={14} />}
                onClick={async () => {
                  try {
                    setProtocol(await api.repairProtocol());
                    toast("ok", "Link handler repaired");
                  } catch (e) {
                    toast("error", errorText(e));
                  }
                }}
              >
                Repair links
              </Button>
            </div>
          </div>
        </Section>
      </div>
    </div>
  );
}
