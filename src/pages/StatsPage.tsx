import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api";
import type { AnalyticsSummary } from "../bindings/AnalyticsSummary";
import type { RobuxPoint } from "../bindings/RobuxPoint";
import { PageHeader, Section } from "../components/ui";
import { label, num, span } from "../lib/format";
import { useFleet } from "../store";

export function StatsPage() {
  const { accounts } = useFleet();
  const [data, setData] = useState<AnalyticsSummary | null>(null);
  useEffect(() => {
    const load = () => api.analytics().then(setData).catch(() => {});
    void load();
    const t = window.setInterval(load, 30000);
    return () => window.clearInterval(t);
  }, []);

  const byId = useMemo(() => new Map(accounts.map((a) => [a.id, a])), [accounts]);
  if (!data) return null;
  const totalRobux = accounts.reduce((s, a) => s + (a.robux ?? 0), 0);
  const avg = data.totalSessions ? Math.round(data.totalUptimeSecs / data.totalSessions) : 0;
  const maxCode = Math.max(1, ...data.disconnectCodes.map((c) => c.count));

  return (
    <div className="h-full overflow-y-auto">
      <PageHeader title="Stats" description="Robux across the fleet, how long sessions last, and why they end." />
      <div className="max-w-[1100px] px-6 py-5">
        <dl className="mb-6 grid grid-cols-4 gap-6 max-lg:grid-cols-2">
          {[
            ["Robux now", `R$ ${num(totalRobux)}`],
            ["Time in game", span(data.totalUptimeSecs)],
            ["Sessions", num(data.totalSessions)],
            ["Average session", data.totalSessions ? span(avg) : "–"],
          ].map(([k, v]) => (
            <div key={k}>
              <dt className="text-[13px] text-faint">{k}</dt>
              <dd className="font-cond text-[34px] leading-tight font-semibold">{v}</dd>
            </div>
          ))}
        </dl>

        <div className="grid grid-cols-[3fr_2fr] gap-8 max-lg:grid-cols-1">
          <Section title="Total Robux over time" description="Sampled each time balances refresh.">
            <RobuxChart points={data.robuxHistory} />
          </Section>
          <Section title="Why sessions ended">
            {data.disconnectCodes.length === 0 ? (
              <p className="text-[13px] text-faint">No disconnects or crashes recorded yet.</p>
            ) : (
              <ul className="flex flex-col gap-2.5">
                {data.disconnectCodes.slice(0, 8).map((c) => (
                  <li key={c.code ?? "crash"} className="text-[13px]" title={`${c.count} times`}>
                    <div className="mb-1 flex justify-between gap-3">
                      <span className="truncate text-dim">
                        {c.code ? <span className="text-ink">{c.code} </span> : null}
                        {c.label}
                      </span>
                      <span className="text-ink">{c.count}</span>
                    </div>
                    <div className="h-2 rounded-[3px] bg-line/60">
                      <div className="h-full rounded-[3px] bg-chart-bar" style={{ width: `${(c.count / maxCode) * 100}%` }} />
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </Section>
        </div>

        <Section title="By account">
          <div className="overflow-x-auto">
            <table className="w-full text-[13px]">
              <thead className="text-left text-xs text-faint">
                <tr className="border-b border-line">
                  <th className="py-2 font-normal">Account</th>
                  <th className="py-2 text-right font-normal">Robux</th>
                  <th className="py-2 text-right font-normal">Change, 7 days</th>
                  <th className="py-2 text-right font-normal">Sessions</th>
                  <th className="py-2 text-right font-normal">Time in game</th>
                  <th className="py-2 text-right font-normal">Average</th>
                  <th className="py-2 text-right font-normal">Disconnects</th>
                </tr>
              </thead>
              <tbody>
                {data.accounts.map((r) => {
                  const a = byId.get(r.accountId);
                  return (
                    <tr key={r.accountId} className="border-b border-line/50">
                      <td className="py-2 text-ink">{a ? label(a) : r.accountId.slice(0, 8)}</td>
                      <td className="py-2 text-right text-ink">{r.robux == null ? "–" : num(r.robux)}</td>
                      <td className={`py-2 text-right ${r.robuxChange7d < 0 ? "text-[#ff8f92]" : r.robuxChange7d > 0 ? "text-st-game" : "text-faint"}`}>
                        {r.robuxChange7d > 0 ? "+" : ""}
                        {num(r.robuxChange7d)}
                      </td>
                      <td className="py-2 text-right text-dim">{r.sessions}</td>
                      <td className="py-2 text-right text-dim">{span(r.totalUptimeSecs)}</td>
                      <td className="py-2 text-right text-dim">{r.sessions ? span(r.avgUptimeSecs) : "–"}</td>
                      <td className="py-2 text-right text-dim">{r.disconnects}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </Section>
      </div>
    </div>
  );
}

/** Single-series line with a crosshair tooltip. One series, so the title names it and there's no legend. */
function RobuxChart({ points }: { points: RobuxPoint[] }) {
  const ref = useRef<SVGSVGElement>(null);
  const [hover, setHover] = useState<number | null>(null);
  if (points.length < 2) {
    return <p className="text-[13px] text-faint">The chart appears after balances have been refreshed twice (every 15 minutes by default).</p>;
  }
  const W = 640;
  const H = 220;
  const pad = { l: 56, r: 12, t: 12, b: 26 };
  const xs = points.map((p) => new Date(p.at).getTime());
  const ys = points.map((p) => p.total);
  const [x0, x1] = [Math.min(...xs), Math.max(...xs)];
  let [y0, y1] = [Math.min(...ys), Math.max(...ys)];
  if (y0 === y1) [y0, y1] = [y0 - 1, y1 + 1];
  const yPad = (y1 - y0) * 0.1;
  y0 = Math.max(0, y0 - yPad);
  y1 += yPad;
  const sx = (t: number) => pad.l + ((t - x0) / Math.max(1, x1 - x0)) * (W - pad.l - pad.r);
  const sy = (v: number) => pad.t + (1 - (v - y0) / (y1 - y0)) * (H - pad.t - pad.b);
  const path = points.map((p, i) => `${i ? "L" : "M"}${sx(xs[i]).toFixed(1)},${sy(p.total).toFixed(1)}`).join("");
  const ticks = [y0, (y0 + y1) / 2, y1];
  const fmtDay = (t: number) => new Date(t).toLocaleDateString([], { month: "short", day: "numeric" });

  function onMove(e: React.PointerEvent<SVGSVGElement>) {
    const box = ref.current?.getBoundingClientRect();
    if (!box) return;
    const x = ((e.clientX - box.left) / box.width) * W;
    let best = 0;
    xs.forEach((t, i) => {
      if (Math.abs(sx(t) - x) < Math.abs(sx(xs[best]) - x)) best = i;
    });
    setHover(best);
  }

  const h = hover != null ? points[hover] : null;
  return (
    <div className="relative">
      <svg
        ref={ref}
        viewBox={`0 0 ${W} ${H}`}
        className="w-full touch-none"
        role="img"
        aria-label={`Total Robux from ${num(ys[0])} to ${num(ys[ys.length - 1])}`}
        onPointerMove={onMove}
        onPointerLeave={() => setHover(null)}
      >
        {ticks.map((v) => (
          <g key={v}>
            <line x1={pad.l} x2={W - pad.r} y1={sy(v)} y2={sy(v)} stroke="var(--color-line)" strokeWidth="1" />
            <text x={pad.l - 8} y={sy(v) + 4} textAnchor="end" fontSize="11" fill="var(--color-faint)">
              {num(Math.round(v))}
            </text>
          </g>
        ))}
        <text x={pad.l} y={H - 6} fontSize="11" fill="var(--color-faint)">
          {fmtDay(x0)}
        </text>
        <text x={W - pad.r} y={H - 6} fontSize="11" textAnchor="end" fill="var(--color-faint)">
          {fmtDay(x1)}
        </text>
        <path d={path} fill="none" stroke="var(--color-chart-line)" strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" />
        {h && hover != null && (
          <g>
            <line x1={sx(xs[hover])} x2={sx(xs[hover])} y1={pad.t} y2={H - pad.b} stroke="var(--color-dim)" strokeWidth="1" strokeDasharray="3 3" />
            <circle cx={sx(xs[hover])} cy={sy(h.total)} r="4.5" fill="var(--color-chart-line)" stroke="var(--color-console)" strokeWidth="2" />
          </g>
        )}
      </svg>
      {h && hover != null && (
        <div
          className="pointer-events-none absolute top-1 rounded-md border border-line bg-strip-hi px-2.5 py-1.5 text-[13px] shadow-lg shadow-black/40"
          style={{ left: `${(sx(xs[hover]) / W) * 100}%`, transform: `translateX(${sx(xs[hover]) > W * 0.7 ? "-105%" : "8px"})` }}
        >
          <p className="text-faint">{new Date(h.at).toLocaleString([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" })}</p>
          <p className="font-semibold text-ink">R$ {num(h.total)}</p>
        </div>
      )}
    </div>
  );
}
