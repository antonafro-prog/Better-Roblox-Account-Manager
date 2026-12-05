import { useState } from "react";
import { Pencil, Plus, Trash2 } from "lucide-react";
import type { Account } from "../bindings/Account";
import type { FFlagPreset } from "../bindings/FFlagPreset";
import type { LaunchProfile } from "../bindings/LaunchProfile";
import type { Settings } from "../bindings/Settings";
import { Button, Field, IconButton, NumberInput, Section, Toggle } from "../components/ui";
import { label } from "../lib/format";

export const PRESET_NAMES: Record<FFlagPreset, string> = {
  none: "Roblox default",
  balanced: "Balanced",
  low: "Low",
  potato: "Potato",
  ultraPotato: "Ultra potato",
};

/** The profile an account launches with: its own, else its group's. Mirrors `Settings::profile_for`. */
export function profileFor(settings: Settings, a: Account): LaunchProfile | undefined {
  const own = settings.profiles.find((p) => p.id === a.profile);
  if (own) return own;
  const gid = a.group ? settings.groupProfiles[a.group] : undefined;
  return settings.profiles.find((p) => p.id === gid);
}

function summary(p: LaunchProfile) {
  const parts = [p.preset === "none" && p.fpsCap === 0 ? "Normal graphics" : PRESET_NAMES[p.preset]];
  if (p.fpsCap > 0) parts.push(`${p.fpsCap} FPS cap`);
  parts.push(p.hiddenDesktop ? "hidden desktop" : "on your desktop");
  if (p.trimMemory) parts.push("memory trimmed");
  return parts.join(", ");
}

const blank = (): LaunchProfile => ({ id: crypto.randomUUID(), name: "", preset: "potato", fpsCap: 0, hiddenDesktop: false, trimMemory: true });

export function ProfilesSection({
  settings,
  accounts,
  onSave,
}: {
  settings: Settings;
  accounts: Account[];
  onSave: (s: Settings, ok: string) => Promise<Settings | undefined>;
}) {
  const [editing, setEditing] = useState<LaunchProfile | null>(null);
  const groups = [...new Set(accounts.map((a) => a.group).filter((g): g is string => !!g))].sort();
  const usedBy = (p: LaunchProfile) => accounts.filter((a) => profileFor(settings, a)?.id === p.id);

  async function saveProfile(p: LaunchProfile) {
    const exists = settings.profiles.some((x) => x.id === p.id);
    const profiles = exists ? settings.profiles.map((x) => (x.id === p.id ? p : x)) : [...settings.profiles, p];
    const r = await onSave({ ...settings, profiles }, `Saved the ${p.name.trim() || "new"} profile. It applies from each account's next launch.`);
    if (r) setEditing(null);
  }

  async function remove(p: LaunchProfile) {
    const groupProfiles = Object.fromEntries(Object.entries(settings.groupProfiles).filter(([, id]) => id !== p.id));
    await onSave({ ...settings, profiles: settings.profiles.filter((x) => x.id !== p.id), groupProfiles }, `Deleted the ${p.name} profile`);
  }

  return (
    <Section
      title="Launch profiles"
      description="Give a group or a single account its own graphics, desktop and memory settings. Accounts without a profile use the settings on this page."
      aside={
        !editing && (
          <Button icon={<Plus size={14} />} onClick={() => setEditing(blank())}>
            New profile
          </Button>
        )
      }
    >
      {settings.profiles.length === 0 && !editing && (
        <p className="text-[13px] text-dim">
          No profiles yet. For example, make a &ldquo;Main&rdquo; profile with Roblox default graphics for the account you play on, and a &ldquo;Farm&rdquo;
          profile with Ultra potato on a hidden desktop for the rest.
        </p>
      )}

      <ul className="flex flex-col gap-1">
        {settings.profiles.map((p) =>
          editing?.id === p.id ? (
            <li key={p.id}>
              <Editor value={editing} onChange={setEditing} onCancel={() => setEditing(null)} onSave={saveProfile} />
            </li>
          ) : (
            <li key={p.id} className="flex items-center justify-between gap-3 rounded-[5px] bg-strip px-3 py-2">
              <div className="min-w-0">
                <p className="font-cond text-[16px] font-semibold">{p.name}</p>
                <p className="truncate text-xs text-faint">
                  {summary(p)}.{" "}
                  {(() => {
                    const u = usedBy(p);
                    return u.length ? `Used by ${u.length === 1 ? label(u[0]) : `${u.length} accounts`}.` : "Not used yet.";
                  })()}
                </p>
              </div>
              <div className="flex shrink-0 gap-1">
                <IconButton label={`Edit ${p.name}`} onClick={() => setEditing({ ...p })}>
                  <Pencil size={14} />
                </IconButton>
                <IconButton label={`Delete ${p.name}`} onClick={() => remove(p)}>
                  <Trash2 size={14} />
                </IconButton>
              </div>
            </li>
          ),
        )}
        {editing && !settings.profiles.some((p) => p.id === editing.id) && (
          <li>
            <Editor value={editing} onChange={setEditing} onCancel={() => setEditing(null)} onSave={saveProfile} />
          </li>
        )}
      </ul>

      {groups.length > 0 && settings.profiles.length > 0 && (
        <div className="mt-4">
          <h3 className="mb-1.5 text-[13px] font-medium text-dim">Group profiles</h3>
          <p className="mb-2 text-xs text-faint">Accounts in a group use its profile unless they pick their own in their Details tab.</p>
          <div className="grid grid-cols-[minmax(0,220px)_minmax(0,260px)] items-center gap-x-4 gap-y-1.5">
            {groups.map((g) => (
              <div key={g} className="contents">
                <label htmlFor={`gp-${g}`} className="truncate text-[13px] text-ink">
                  {g}
                </label>
                <select
                  id={`gp-${g}`}
                  className="field"
                  value={settings.groupProfiles[g] ?? ""}
                  onChange={(e) => {
                    const groupProfiles = { ...settings.groupProfiles };
                    if (e.target.value) groupProfiles[g] = e.target.value;
                    else delete groupProfiles[g];
                    const name = settings.profiles.find((p) => p.id === e.target.value)?.name;
                    void onSave({ ...settings, groupProfiles }, name ? `${g} uses the ${name} profile` : `${g} uses the page settings`);
                  }}
                >
                  <option value="">No profile</option>
                  {settings.profiles.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name}
                    </option>
                  ))}
                </select>
              </div>
            ))}
          </div>
        </div>
      )}
    </Section>
  );
}

function Editor({
  value,
  onChange,
  onCancel,
  onSave,
}: {
  value: LaunchProfile;
  onChange: (p: LaunchProfile) => void;
  onCancel: () => void;
  onSave: (p: LaunchProfile) => void;
}) {
  const set = (patch: Partial<LaunchProfile>) => onChange({ ...value, ...patch });
  const normal = value.preset === "none" && value.fpsCap === 0;
  return (
    <div className="rounded-md border border-line bg-strip p-3">
      <div className="grid grid-cols-3 gap-x-4 gap-y-2 max-lg:grid-cols-1">
        <Field label="Name">
          {(id) => <input id={id} className="field" value={value.name} maxLength={40} placeholder="Farm" autoFocus onChange={(e) => set({ name: e.target.value })} />}
        </Field>
        <Field label="Graphics">
          {(id) => (
            <select id={id} className="field" value={value.preset} onChange={(e) => set({ preset: e.target.value as FFlagPreset })}>
              {(Object.keys(PRESET_NAMES) as FFlagPreset[]).map((k) => (
                <option key={k} value={k}>
                  {PRESET_NAMES[k]}
                </option>
              ))}
            </select>
          )}
        </Field>
        <Field label="Frame rate cap" hint="0 keeps the preset's own cap.">
          {(id) => <NumberInput id={id} value={value.fpsCap} min={0} max={360} suffix="FPS" onChange={(v) => set({ fpsCap: v })} />}
        </Field>
      </div>
      <p className="mt-1 text-xs text-faint">
        {normal ? "Normal graphics: none of Mastermind's flags are used." : "Your extra flags and the DirectX setting from the Graphics section apply too."}
      </p>
      <div className="mt-1 grid grid-cols-2 gap-x-6 max-lg:grid-cols-1">
        <Toggle
          checked={value.hiddenDesktop}
          onChange={(v) => set({ hiddenDesktop: v })}
          label="Run on a hidden desktop"
          description="Clients stay out of sight. Turns on multiple clients."
        />
        <Toggle
          checked={value.trimMemory}
          onChange={(v) => set({ trimMemory: v })}
          label="Trim memory in the background"
          description="Hands unused memory back to Windows while the client isn't the window you're using."
        />
      </div>
      <div className="mt-2 flex gap-2">
        <Button variant="primary" disabled={!value.name.trim()} onClick={() => onSave({ ...value, name: value.name.trim() })}>
          Save profile
        </Button>
        <Button variant="quiet" onClick={onCancel}>
          Cancel
        </Button>
      </div>
    </div>
  );
}
