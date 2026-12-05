import type { Account } from "../bindings/Account";
import { label, stripColor, stripState } from "../lib/format";
import { useFleet } from "../store";

/** Compact checklist of accounts, grouped, with each account's state tab. */
export function AccountPicker({
  value,
  onChange,
  filter,
  height = "h-72",
}: {
  value: string[];
  onChange: (ids: string[]) => void;
  filter?: (a: Account) => boolean;
  height?: string;
}) {
  const { accounts, sessions } = useFleet();
  const list = accounts.filter((a) => (filter ? filter(a) : true));
  const groups = [...new Set(list.map((a) => a.group ?? "Ungrouped"))].sort();
  const set = new Set(value);
  const toggle = (ids: string[], on: boolean) => {
    const n = new Set(set);
    ids.forEach((id) => (on ? n.add(id) : n.delete(id)));
    onChange([...n]);
  };

  if (list.length === 0) return <p className="text-[13px] text-faint">No accounts available.</p>;

  return (
    <div className={`${height} overflow-y-auto rounded-md border border-line bg-bay p-2`}>
      {groups.map((g) => {
        const members = list.filter((a) => (a.group ?? "Ungrouped") === g);
        const all = members.every((a) => set.has(a.id));
        return (
          <fieldset key={g} className="mb-2 last:mb-0">
            <legend className="flex w-full items-center gap-2 px-1 py-1 text-xs text-faint">
              <input type="checkbox" className="accent-amber" checked={all} onChange={() => toggle(members.map((a) => a.id), !all)} aria-label={`Select all in ${g}`} />
              {g}
            </legend>
            {members.map((a) => {
              const st = stripState(a, sessions[a.id]);
              return (
                <label key={a.id} className="flex cursor-pointer items-center gap-2 rounded px-1 py-1 text-[13px] hover:bg-strip">
                  <input type="checkbox" className="accent-amber" checked={set.has(a.id)} onChange={(e) => toggle([a.id], e.target.checked)} />
                  <span className="h-3.5 w-1 rounded-sm" style={{ background: stripColor[st.key] }} aria-hidden />
                  <span className="truncate text-ink">{label(a)}</span>
                  <span className="ml-auto shrink-0 text-xs text-faint">{st.text}</span>
                </label>
              );
            })}
          </fieldset>
        );
      })}
    </div>
  );
}
