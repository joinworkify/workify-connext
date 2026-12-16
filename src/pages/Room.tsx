import { useEffect, useState } from "react";
import { Check, Copy, Headphones, HeadphoneOff, LogOut, Mic, MicOff, UserX } from "lucide-react";
import { api, NAME_SUFFIX, type Live, type Settings } from "@/lib/api";
import { Button, Card, cx, Meter, Page } from "@/components/ui";

function CopyLine({ label, value }: { label: string; value: string }) {
  const [done, setDone] = useState(false);
  return (
    <div className="flex items-center gap-3">
      <span className="w-20 flex-none text-ink-2">{label}</span>
      <code className="min-w-0 flex-1 truncate rounded-md bg-raised px-2 py-1 font-mono text-[13px]">{value}</code>
      <Button look="quiet" aria-label={`Copy ${label ? label.toLowerCase() : value}`} title="Copy"
        onClick={() => navigator.clipboard.writeText(value).then(() => { setDone(true); setTimeout(() => setDone(false), 1500); })}>
        {done ? <Check aria-hidden /> : <Copy aria-hidden />}
      </Button>
    </div>
  );
}

/** Remove needs a second press, so a misclick never drops someone. */
function RemoveButton({ name, onRemove }: { name: string; onRemove: () => void }) {
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    if (!armed) return;
    const t = setTimeout(() => setArmed(false), 4000);
    return () => clearTimeout(t);
  }, [armed]);
  return armed ? (
    <Button className="text-bad" onClick={onRemove}>Remove {name.split(" ")[0]}</Button>
  ) : (
    <Button look="quiet" aria-label={`Remove ${name}`} title="Remove from the room" onClick={() => setArmed(true)}>
      <UserX aria-hidden />
    </Button>
  );
}

/** Who can reach this room, and how, in one or two sentences. */
function invite(live: Live) {
  const parts: string[] = [];
  if (live.direct.length > 0) parts.push("On the same network, people join with the name or IP.");
  if (live.relay?.online) parts.push("Anywhere else, the name works for people using the same relay, and the Anywhere address works for everyone.");
  else if (live.relay) parts.push(`Relay: ${live.relay.state}`);
  if (live.internet?.address) parts.push("Over the internet, the Internet address works too.");
  else if (live.internet && !live.relay?.online) parts.push(live.internet.state);
  if (!live.relay && !live.internet?.address) parts.push("To be reachable from the internet, set up your relay in Network.");
  return parts.join(" ");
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
        {live.waiting && <p className="text-[13px] text-warn">{live.state}</p>}
        {people.find((p) => p.id === live.my_id)?.muted && (
          <p className="text-[13px] text-warn">The host muted you. Nobody hears you until they unmute you.</p>
        )}
        <section className="rounded-xl border border-line bg-card">
          {people.length === 0 && <p className="px-5 py-4 text-ink-3">{live.waiting ? "Nobody here until the host is back" : live.state}</p>}
          {people.map((p, i) => {
            const me = p.id === live.my_id;
            const level = me ? live.my_level : live.levels[String(p.id)] ?? 0;
            const silenced = p.muted || (me && live.muted);
            return (
              <div key={p.id} className={cx("flex h-14 items-center gap-3 px-5", i > 0 && "border-t border-line")}>
                <span className={cx("size-2 flex-none rounded-full transition-colors duration-150", level > 0.01 && !silenced ? "bg-accent" : "bg-raised")}
                  title={level > 0.01 && !silenced ? "Sending sound" : "Quiet"} aria-hidden />
                <span className="flex w-44 flex-none items-baseline gap-2 truncate">
                  <span className="truncate">{p.name}</span>
                  {me && <span className="font-mono text-xs text-ink-3">you</span>}
                  {p.host && !me && <span className="font-mono text-xs text-ink-3">host</span>}
                  {p.muted && <span className="font-mono text-xs text-warn">muted</span>}
                </span>
                <Meter level={level} muted={silenced} />
                {live.admin && (
                  <div className="flex w-[124px] flex-none justify-end gap-1">
                    {!me && (
                      <>
                        <Button look="quiet" aria-pressed={p.muted} aria-label={p.muted ? `Unmute ${p.name}` : `Mute ${p.name} for everyone`}
                          title={p.muted ? "Unmute for everyone" : "Mute for everyone"} className={cx(p.muted && "text-warn")}
                          onClick={() => api.hostMute(p.id, !p.muted)}>
                          {p.muted ? <MicOff aria-hidden /> : <Mic aria-hidden />}
                        </Button>
                        <RemoveButton name={p.name} onRemove={() => api.kick(p.id)} />
                      </>
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </section>
        {live.hosting && (
          <Card className="flex flex-col gap-3">
            <div>
              <h2 className="font-medium">Invite people</h2>
              <p className="text-[13px] text-ink-3">{invite(live)}</p>
            </div>
            {(live.direct.length > 0 || live.relay) && <CopyLine label="Name" value={`${s.profile}${NAME_SUFFIX}`} />}
            {live.direct.map((a, i) => <CopyLine key={a} label={i === 0 ? "IP" : ""} value={a} />)}
            {live.internet?.address && <CopyLine label="Internet" value={live.internet.address} />}
            {live.relay?.online && <CopyLine label="Anywhere" value={live.relay.url} />}
            <CopyLine label="Password" value={s.host_password} />
          </Card>
        )}
      </div>
    </Page>
  );
}
