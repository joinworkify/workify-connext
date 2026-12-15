import { useState } from "react";
import { Check, Copy, Headphones, HeadphoneOff, LogOut, Mic, MicOff } from "lucide-react";
import { api, type Live, type Settings } from "@/lib/api";
import { Button, Card, cx, Meter, Page } from "@/components/ui";

function CopyLine({ label, value }: { label: string; value: string }) {
  const [done, setDone] = useState(false);
  return (
    <div className="flex items-center gap-3">
      <span className="w-20 flex-none text-ink-2">{label}</span>
      <code className="min-w-0 flex-1 truncate rounded-md bg-raised px-2 py-1 font-mono text-[13px]">{value}</code>
      <Button look="quiet" aria-label={`Copy ${label.toLowerCase()}`} title="Copy"
        onClick={() => navigator.clipboard.writeText(value).then(() => { setDone(true); setTimeout(() => setDone(false), 1500); })}>
        {done ? <Check aria-hidden /> : <Copy aria-hidden />}
      </Button>
    </div>
  );
}

export function Room({ s, live, leave }: { s: Settings; live: Live; leave: () => void }) {
  const flags = (muted: boolean, deafened: boolean) => api.setFlags(muted, deafened);
  const meta = live.connected
    ? live.hosting ? `Hosting on port ${s.port}` : `Joined ${s.address}`
    : live.state;
  const people = [...live.peers].sort((a, b) => (a.id === live.my_id ? -1 : b.id === live.my_id ? 1 : a.name.localeCompare(b.name)));

  return (
    <Page title="Room" meta={meta} actions={<>
      <Button aria-pressed={live.muted} onClick={() => flags(!live.muted, live.deafened)} className={cx(live.muted && "text-bad")}>
        {live.muted ? <MicOff aria-hidden /> : <Mic aria-hidden />}{live.muted ? "Muted" : "Mute"}
      </Button>
      <Button aria-pressed={live.deafened} onClick={() => flags(live.muted, !live.deafened)} className={cx(live.deafened && "text-bad")}>
        {live.deafened ? <HeadphoneOff aria-hidden /> : <Headphones aria-hidden />}{live.deafened ? "Deafened" : "Deafen"}
      </Button>
      <Button onClick={leave}><LogOut aria-hidden />Leave</Button>
    </>}>
      <div className="flex max-w-[720px] flex-col gap-6 p-6">
        {live.error && <p role="alert" className="text-[13px] text-bad">{live.error}</p>}
        <section className="rounded-xl border border-line bg-card">
          {people.length === 0 && <p className="px-5 py-4 text-ink-3">{live.state}</p>}
          {people.map((p, i) => {
            const me = p.id === live.my_id;
            const level = me ? live.my_level : live.levels[String(p.id)] ?? 0;
            const muted = me && live.muted;
            return (
              <div key={p.id} className={cx("flex h-14 items-center gap-3 px-5", i > 0 && "border-t border-line")}>
                <span className={cx("size-2 flex-none rounded-full transition-colors duration-150", level > 0.01 && !muted ? "bg-accent" : "bg-raised")}
                  title={level > 0.01 ? "Sending sound" : "Quiet"} aria-hidden />
                <span className="w-40 flex-none truncate">
                  {p.name}{me && <span className="ml-2 font-mono text-xs text-ink-3">you</span>}
                </span>
                <Meter level={level} muted={muted} />
              </div>
            );
          })}
        </section>
        {live.hosting && (
          <Card className="flex flex-col gap-3">
            <div>
              <h2 className="font-medium">Invite people</h2>
              <p className="text-[13px] text-ink-3">
                {live.tunnel?.address
                  ? "Send both to the people joining. The address changes each time you start a room."
                  : live.tunnel
                    ? live.tunnel.state
                    : "To get a public address automatically, install cloudflared (brew install cloudflared). Or share the port yourself with kiri share or playit."}
              </p>
            </div>
            {live.tunnel?.address && <CopyLine label="Address" value={live.tunnel.address} />}
            {!live.tunnel && <CopyLine label="Command" value={`kiri share ${s.port}`} />}
            <CopyLine label="Password" value={s.host_password} />
          </Card>
        )}
      </div>
    </Page>
  );
}
