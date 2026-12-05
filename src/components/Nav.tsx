import { Activity, CalendarClock, Gauge, Server, Settings, Users } from "lucide-react";
import type { ComponentType } from "react";
import { useFleet } from "../store";
import { blockedHelp, blocker } from "./Board";

export type Page = "accounts" | "servers" | "performance" | "schedule" | "stats" | "settings";

const ITEMS: { id: Page; label: string; icon: ComponentType<{ size?: number }> }[] = [
  { id: "accounts", label: "Accounts", icon: Users },
  { id: "servers", label: "Servers", icon: Server },
  { id: "performance", label: "Performance", icon: Gauge },
  { id: "schedule", label: "Schedule", icon: CalendarClock },
  { id: "stats", label: "Stats", icon: Activity },
  { id: "settings", label: "Settings", icon: Settings },
];

export function Nav({ page, onChange }: { page: Page; onChange: (p: Page) => void }) {
  const { summary } = useFleet();
  return (
    <nav className="flex flex-col border-r border-line bg-bay py-3" aria-label="Sections">
      <ul className="flex flex-col gap-0.5 px-2">
        {ITEMS.map(({ id, label, icon: Icon }) => {
          const active = id === page;
          return (
            <li key={id}>
              <button
                type="button"
                onClick={() => onChange(id)}
                aria-current={active ? "page" : undefined}
                title={label}
                className={`relative flex h-9 w-full items-center gap-3 rounded-md px-3 text-[14px] transition-colors max-xl:justify-center max-xl:px-0 ${
                  active ? "bg-strip-hi text-ink" : "text-dim hover:bg-strip hover:text-ink"
                }`}
              >
                {active && <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-r bg-amber" />}
                <Icon size={17} />
                <span className="max-xl:hidden">{label}</span>
              </button>
            </li>
          );
        })}
      </ul>
      <div className="mt-auto px-4 text-xs leading-relaxed text-faint max-xl:hidden">
        <p
          className={summary?.multiInstanceWaiting ? "text-amber" : undefined}
          title={summary?.multiInstanceWaiting ? blockedHelp(summary) : undefined}
        >
          {summary?.multiInstanceWaiting
            ? { window: "Close Roblox for more clients", tray: "Roblox's tray app blocks more", other: "Extra clients blocked" }[blocker(summary)]
            : summary?.multiInstanceActive
              ? summary.hiddenDesktops
                ? "Multiple clients, hidden"
                : "Multiple clients allowed"
              : "One client at a time"}
        </p>
        <p className="truncate" title={summary?.roblox?.exe}>
          {summary?.roblox ? `Roblox ${summary.roblox.version.replace("version-", "").slice(0, 8)}` : "Roblox not found"}
        </p>
        <p>Service v{summary?.version ?? "?"}</p>
      </div>
    </nav>
  );
}
