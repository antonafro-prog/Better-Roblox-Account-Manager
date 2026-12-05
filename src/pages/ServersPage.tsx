import { useState } from "react";
import { RefreshCw, Users } from "lucide-react";
import { api } from "../api";
import type { ServerInfo } from "../bindings/ServerInfo";
import { AccountPicker } from "../components/AccountPicker";
import { recentLinks, rememberLink } from "../components/LaunchDialog";
import { Button, Field, PageHeader, Section } from "../components/ui";
import { errorText, label } from "../lib/format";
import { useAction, useFleet } from "../store";

const launchable = (status: string) => status === "valid" || status === "unknown";

export function ServersPage() {
  const { accounts } = useFleet();
  const run = useAction();
  const [placeInput, setPlaceInput] = useState(() => recentLinks().find((l) => /^\d+$/.test(l)) ?? "");
  const [placeId, setPlaceId] = useState<number | null>(null);
  const [servers, setServers] = useState<ServerInfo[]>([]);
  const [cursor, setCursor] = useState<string | null>(null);
  const [desc, setDesc] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [minSlots, setMinSlots] = useState(1);
  const [picked, setPicked] = useState<string[]>([]);
  const [leader, setLeader] = useState("");
  const [followers, setFollowers] = useState<string[]>([]);

  async function load(reset: boolean, order = desc) {
    setError(null);
    let id = placeId;
    if (reset) {
      try {
        const parsed = await api.parseLink(placeInput);
        id = parsed.target && "placeId" in parsed.target ? parsed.target.placeId : null;
      } catch (e) {
        setError(errorText(e));
        return;
      }
      if (!id) {
        setError("That link doesn't point at a public game.");
        return;
      }
      setPlaceId(id);
      rememberLink(String(id));
    }
    if (!id) return;
    setLoading(true);
    try {
      const page = await api.servers(id, reset ? null : cursor, order);
      setServers((s) => (reset ? page.servers : [...s, ...page.servers]));
      setCursor(page.nextCursor);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setLoading(false);
    }
  }

  const shown = servers.filter((s) => s.maxPlayers - s.playing >= minSlots);
  const maxPing = Math.max(1, ...servers.map((s) => s.ping ?? 0));

  return (
    <div className="flex h-full min-h-0 flex-col">
      <PageHeader title="Servers" description="Find a server with room for your group, then send accounts straight into it, or have accounts follow one that's already playing." />
      <div className="grid min-h-0 flex-1 grid-cols-[1fr_340px] max-lg:grid-cols-1">
        <div className="flex min-h-0 flex-col px-6 py-4">
          <form
            className="flex flex-wrap items-end gap-2"
            onSubmit={(e) => {
              e.preventDefault();
              void load(true);
            }}
          >
            <div className="w-72">
              <Field label="Game">{(id) => <input id={id} className="field" placeholder="Place ID or game link" value={placeInput} onChange={(e) => setPlaceInput(e.target.value)} />}</Field>
            </div>
            <Button type="submit" variant="primary" disabled={!placeInput.trim() || loading}>
              Find servers
            </Button>
            <div className="ml-auto flex items-end gap-3">
              <Field label="Free slots at least">
                {(id) => <input id={id} type="number" min={1} max={100} className="field w-20" value={minSlots} onChange={(e) => setMinSlots(Math.max(1, Number(e.target.value)))} />}
              </Field>
              <Field label="Order">
                {(id) => (
                  <select
                    id={id}
                    className="field w-40"
                    value={desc ? "desc" : "asc"}
                    onChange={(e) => {
                      const d = e.target.value === "desc";
                      setDesc(d);
                      if (placeId) void load(true, d);
                    }}
                  >
                    <option value="asc">Emptiest first</option>
                    <option value="desc">Fullest first</option>
                  </select>
                )}
              </Field>
            </div>
          </form>
          {error && <p className="mt-3 text-[13px] text-[#ff8f92]">{error}</p>}

          <div className="mt-4 min-h-0 flex-1 overflow-y-auto">
            {servers.length === 0 && !loading && !error && (
              <p className="py-10 text-center text-[13px] text-faint">Enter a game to see its public servers.</p>
            )}
            {shown.length > 0 && (
              <table className="w-full border-separate border-spacing-y-1 text-[13px]">
                <thead className="text-left text-xs text-faint">
                  <tr>
                    <th className="pb-1 font-normal">Server</th>
                    <th className="pb-1 font-normal">Players</th>
                    <th className="pb-1 font-normal">Ping</th>
                    <th className="pb-1 font-normal">FPS</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {shown.map((s) => (
                    <tr key={s.id} className="bg-strip">
                      <td className="rounded-l-[5px] px-3 py-2 text-dim">{s.id.slice(0, 8)}</td>
                      <td className="w-56 px-3">
                        <div className="flex items-center gap-2">
                          <div className="flex h-2 flex-1 gap-[2px]" title={`${s.playing} of ${s.maxPlayers} players`}>
                            <span className="rounded-[2px] bg-chart-bar" style={{ flexGrow: Math.max(s.playing, 0.0001) }} />
                            <span className="rounded-[2px] bg-line" style={{ flexGrow: Math.max(s.maxPlayers - s.playing, 0.0001) }} />
                          </div>
                          <span className="w-12 text-right text-ink">
                            {s.playing}/{s.maxPlayers}
                          </span>
                        </div>
                      </td>
                      <td className="px-3 text-dim">
                        {s.ping != null ? (
                          <span className="inline-flex items-center gap-2">
                            <span className="h-1.5 w-10 overflow-hidden rounded-full bg-line" aria-hidden>
                              <span className="block h-full rounded-full bg-chart-bar" style={{ width: `${((s.ping ?? 0) / maxPing) * 100}%` }} />
                            </span>
                            {s.ping} ms
                          </span>
                        ) : (
                          "–"
                        )}
                      </td>
                      <td className="px-3 text-dim">{s.fps != null ? Math.round(s.fps) : "–"}</td>
                      <td className="rounded-r-[5px] px-2 text-right">
                        <Button
                          size="sm"
                          variant="primary"
                          disabled={picked.length === 0 || s.maxPlayers - s.playing < picked.length}
                          title={picked.length === 0 ? "Pick accounts on the right first" : undefined}
                          onClick={() =>
                            run(
                              () => api.launch({ accountIds: picked, group: null, link: null, target: { kind: "server", placeId: placeId!, jobId: s.id } }),
                              (r) => `Queued ${r.queued.length} into server ${s.id.slice(0, 8)}`,
                            )
                          }
                        >
                          Join{picked.length > 1 ? ` with ${picked.length}` : ""}
                        </Button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
            {servers.length > 0 && shown.length === 0 && <p className="py-6 text-center text-[13px] text-faint">No loaded server has {minSlots} free slots. Load more or lower the number.</p>}
            {cursor && (
              <div className="py-3 text-center">
                <Button icon={<RefreshCw size={14} />} disabled={loading} onClick={() => load(false)}>
                  Load more servers
                </Button>
              </div>
            )}
          </div>
        </div>

        <aside className="min-h-0 overflow-y-auto border-l border-line bg-bay px-5 py-4 max-lg:border-t max-lg:border-l-0">
          <Section title="Who joins" description="Accounts sent in when you press Join on a server.">
            <AccountPicker value={picked} onChange={setPicked} filter={(a) => launchable(a.status)} height="h-64" />
          </Section>
          <Section title="Follow an account" description="Sends accounts into whatever server this account is playing in right now.">
            <div className="flex flex-col gap-3">
              <Field label="Account to follow">
                {(id) => (
                  <select id={id} className="field" value={leader} onChange={(e) => setLeader(e.target.value)}>
                    <option value="">Choose…</option>
                    {accounts.map((a) => (
                      <option key={a.id} value={a.id}>
                        {label(a)}
                      </option>
                    ))}
                  </select>
                )}
              </Field>
              <AccountPicker value={followers} onChange={setFollowers} filter={(a) => a.id !== leader && launchable(a.status)} height="h-44" />
              <Button
                variant="primary"
                icon={<Users size={14} />}
                disabled={!leader || followers.length === 0}
                onClick={() => run(() => api.follow(leader, followers), (r) => `Queued ${r.queued} to follow`)}
              >
                Send {followers.length || ""} to follow
              </Button>
            </div>
          </Section>
        </aside>
      </div>
    </div>
  );
}
