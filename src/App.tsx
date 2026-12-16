import { useEffect, useRef, useState } from "react";
import { AudioLines, Globe, LogIn, Radio, SlidersHorizontal } from "lucide-react";
import { api, type Live, type RoomUp, type SavedRoom, type Settings } from "@/lib/api";
import { applyTheme, type Theme } from "@/lib/theme";
import { cx, Problem, Segmented } from "@/components/ui";
import { Join } from "@/pages/Join";
import { Host } from "@/pages/Host";
import { Room } from "@/pages/Room";
import { Audio } from "@/pages/Audio";
import { Network } from "@/pages/Network";
import { useUpdate } from "@/lib/update";
import { UpdateBox } from "@/components/UpdateBox";

type View = "room" | "join" | "host" | "audio" | "network";

export function App() {
  const [view, setViewState] = useState<View>("join");
  const [s, setS] = useState<Settings | null>(null);
  const [live, setLive] = useState<Live | null>(null);
  const [problem, setProblem] = useState("");
  const [up, setUp] = useState<Record<string, RoomUp | null>>({}); // saved rooms: up (with info) or offline
  const left = useRef(new Set<string>()); // rooms you left yourself: no auto-join until they go offline once
  const opened = useRef(false);
  const pageRef = useRef<HTMLDivElement>(null);
  const upd = useUpdate();
  const setView = (v: View) => {
    setViewState(v);
    pageRef.current?.classList.remove("page-in");
    void pageRef.current?.offsetWidth;
    pageRef.current?.classList.add("page-in");
  };

  useEffect(() => {
    api.settings().then((x) => { setS(x); applyTheme(x.theme as Theme); }).catch((e) => setProblem(String(e)));
  }, []);

  // "Start this room when the app opens"
  useEffect(() => {
    if (!s || opened.current) return;
    opened.current = true;
    if (s.host_on_open && s.host_password.trim()) void start(true);
  }, [s]);

  // Live status for meters and the room list. Fast while in a room, slow otherwise.
  const inRoom = !!live;
  useEffect(() => {
    let on = true;
    const tick = () => api.live().then((l) => on && setLive(l)).catch(() => {});
    tick();
    const t = setInterval(tick, inRoom ? 80 : 500);
    return () => { on = false; clearInterval(t); };
  }, [inRoom]);

  const update = (patch: Partial<Settings>) => {
    if (!s) return;
    const next = { ...s, ...patch };
    setS(next);
    api.saveSettings(next).catch((e) => setProblem(String(e)));
  };
  /** Join `room` (or the form's address), or host. A joined room is remembered on the Join page. */
  const start = async (host: boolean, room?: SavedRoom) => {
    if (!s) return;
    setProblem("");
    const use = room ? { ...s, address: room.address, password: room.password } : s;
    try {
      await api.start(host, use);
      setLive(await api.live());
      setView("room");
      if (!host && use.address.trim()) {
        const address = use.address.trim();
        const old = s.saved.find((r) => r.address === address);
        const saved = [{ address, password: use.password, label: old?.label || up[address]?.room || address, auto: old?.auto ?? false },
          ...s.saved.filter((r) => r.address !== address)];
        update({ address: use.address, password: use.password, saved });
      }
    } catch (e) {
      setProblem(String(e));
    }
  };
  const leave = async () => {
    if (live && !live.hosting && s) left.current.add(s.address.trim());
    await api.stop();
    setLive(null);
    setView(live?.hosting ? "host" : "join");
  };

  // Check saved rooms every few seconds while you're not in one; join a room set to auto as soon as it's up.
  const savedKey = s ? JSON.stringify(s.saved) : "";
  useEffect(() => {
    if (!s || inRoom || s.saved.length === 0) return;
    let on = true;
    const check = async () => {
      const results = await Promise.all(s.saved.map((r) => api.probe(r.address).then((x) => x, () => null)));
      if (!on) return;
      const next: Record<string, RoomUp | null> = {};
      s.saved.forEach((r, i) => {
        next[r.address] = results[i];
        if (!results[i]) left.current.delete(r.address);
      });
      setUp(next);
      const label = s.saved.map((r, i) => (results[i]?.room && r.label === r.address ? { ...r, label: results[i]!.room } : r));
      if (label.some((r, i) => r !== s.saved[i])) update({ saved: label });
      const auto = s.saved.find((r, i) => r.auto && results[i] && !left.current.has(r.address));
      if (auto) void start(false, auto);
    };
    void check();
    const t = setInterval(check, 5000);
    return () => { on = false; clearInterval(t); };
  }, [inRoom, savedKey]);

  const others = live ? live.peers.length : 0;
  const NAV: [View, string, typeof LogIn][] = [["join", "Join a room", LogIn], ["host", "Host a room", Radio]];

  return (
    <div className="grid h-full grid-cols-[216px_minmax(0,1fr)]">
      <nav className="flex flex-col gap-1 border-r border-line bg-side p-3" aria-label="Main">
        <div className="mb-3 flex h-8 items-center gap-2 px-2">
          <img src="/logo.png" alt="" className="h-5 w-6 object-contain" />
          <span className="text-base font-semibold">Connext</span>
        </div>
        {live && (
          <button type="button" aria-current={view === "room" ? "page" : undefined} onClick={() => setView("room")}
            className={cx("mb-3 flex h-8 items-center gap-2 rounded-lg px-2 text-left transition-colors duration-150", view === "room" ? "bg-raised font-medium text-ink" : "text-ink-2 hover:bg-raised hover:text-ink")}>
            <AudioLines aria-hidden />
            <span className="flex-1">Room</span>
            <span className={cx("size-2 rounded-full", live.connected ? "bg-accent" : "bg-warn")} aria-hidden />
            <span className="font-mono text-xs text-ink-3 tabular-nums">{others}</span>
          </button>
        )}
        {NAV.map(([id, text, Icon]) => (
          <button key={id} type="button" aria-current={view === id ? "page" : undefined} onClick={() => setView(id)}
            className={cx("flex h-8 items-center gap-2 rounded-lg px-2 text-left transition-colors duration-150", view === id ? "bg-raised font-medium text-ink" : "text-ink-2 hover:bg-raised hover:text-ink")}>
            <Icon aria-hidden />
            <span className="flex-1">{text}</span>
          </button>
        ))}
        <p className="mt-6 mb-1 px-2 text-[13px] text-ink-3">Setup</p>
        {([["audio", "Audio", SlidersHorizontal], ["network", "Network", Globe]] as [View, string, typeof LogIn][]).map(([id, text, Icon]) => (
          <button key={id} type="button" aria-current={view === id ? "page" : undefined} onClick={() => setView(id)}
            className={cx("flex h-8 items-center gap-2 rounded-lg px-2 text-left transition-colors duration-150", view === id ? "bg-raised font-medium text-ink" : "text-ink-2 hover:bg-raised hover:text-ink")}>
            <Icon aria-hidden />
            <span className="flex-1">{text}</span>
          </button>
        ))}
        <div className="mt-auto flex flex-col items-center gap-2 pt-3">
          <UpdateBox u={upd} inRoom={!!live} />
          {s && <Segmented label="Theme" value={s.theme as Theme} onChange={(t) => { applyTheme(t); update({ theme: t }); }}
            options={[["system", "Auto"], ["light", "Light"], ["dark", "Dark"]]} />}
        </div>
      </nav>
      <main className="flex min-h-0 min-w-0 flex-col">
        {problem && <div className="border-b border-line px-6 py-2"><Problem>{problem}</Problem></div>}
        <div ref={pageRef} className="min-h-0 flex-1">
          {s && view === "join" && <Join s={s} update={update} live={live} up={up} start={(r) => start(false, r)} goRoom={() => setView("room")} />}
          {s && view === "host" && <Host s={s} update={update} live={live} start={() => start(true)} goRoom={() => setView("room")} />}
          {s && view === "audio" && <Audio s={s} update={update} live={live} />}
          {s && view === "network" && <Network s={s} update={update} />}
          {s && view === "room" && live && <Room s={s} live={live} leave={leave} />}
          {s && view === "room" && !live && <Join s={s} update={update} live={null} up={up} start={(r) => start(false, r)} goRoom={() => {}} />}
        </div>
      </main>
    </div>
  );
}
