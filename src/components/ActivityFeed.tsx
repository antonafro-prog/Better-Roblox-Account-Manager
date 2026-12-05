import type { EventLevel } from "../bindings/EventLevel";
import { useFleet } from "../store";

const dot: Record<EventLevel, string> = {
  info: "bg-st-queued",
  success: "bg-st-game",
  warn: "bg-amber",
  error: "bg-st-flag",
};

export function ActivityFeed({ accountId, limit = 120 }: { accountId?: string; limit?: number }) {
  const { events } = useFleet();
  const list = events
    .filter((e) => !accountId || e.accountId === accountId)
    .slice(-limit)
    .reverse();
  if (list.length === 0) {
    return <p className="text-[13px] text-faint">Nothing has happened yet. Launches, disconnects and alerts show up here.</p>;
  }
  return (
    <ol className="flex flex-col">
      {list.map((e) => (
        <li key={e.id} className="grid grid-cols-[10px_52px_1fr] items-baseline gap-2 border-b border-line/50 py-1.5 text-[13px] last:border-0">
          <span className={`size-1.5 translate-y-[-1px] rounded-full ${dot[e.level]}`} />
          <time className="text-faint" dateTime={e.at}>
            {new Date(e.at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}
          </time>
          <span className="text-dim">{e.message}</span>
        </li>
      ))}
    </ol>
  );
}
