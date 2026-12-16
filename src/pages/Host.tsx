import { useEffect, useState } from "react";
import { ArrowRight, RefreshCw } from "lucide-react";
import { api, NAME_SUFFIX, type Live, type Settings } from "@/lib/api";
import { Button, Card, Field, Input, Page } from "@/components/ui";
import { Sending } from "@/pages/Audio";

const newPassword = () => {
  const abc = "abcdefghjkmnpqrstuvwxyz23456789";
  return Array.from(crypto.getRandomValues(new Uint32Array(12)), (n) => abc[n % abc.length]).join("");
};

export function Host({ s, update, live, start, goRoom }: {
  s: Settings; update: (p: Partial<Settings>) => void; live: Live | null; start: () => void; goRoom: () => void;
}) {
  const [login, setLogin] = useState(false);
  useEffect(() => { api.loginItem().then(setLogin).catch(() => {}); }, []);
  const slug = (v: string) => v.toLowerCase().replace(/[^a-z0-9-]+/g, "-").replace(/^-+/, "").slice(0, 32);
  return (
    <Page title="Host a room">
      <form className="flex max-w-[560px] flex-col gap-6 p-6" onSubmit={(e) => { e.preventDefault(); start(); }}>
        <p className="text-ink-2">This computer runs the room. People join with its address and the password you set here.</p>
        <Card className="flex flex-col gap-4">
          <Field label="Your name">
            <Input value={s.name} onChange={(e) => update({ name: e.target.value })} maxLength={32} />
          </Field>
          <Field label="Room password" hint="Everyone who joins needs it">
            <div className="flex gap-2">
              <Input value={s.host_password} onChange={(e) => update({ host_password: e.target.value })} spellCheck={false} className="font-mono" />
              <Button onClick={() => update({ host_password: newPassword() })} aria-label="Make a new password" title="Make a new password">
                <RefreshCw aria-hidden />
              </Button>
            </div>
          </Field>
          <Field label="Room name" hint={s.direct ? "People on your network type this instead of an address" : "Turn on direct connections below to use it"}>
            <div className="flex items-center gap-2">
              <Input value={s.profile} onChange={(e) => update({ profile: slug(e.target.value) })}
                onBlur={() => update({ profile: s.profile.replace(/-+$/, "") })}
                spellCheck={false} autoCapitalize="off" className="w-44 font-mono" aria-label="Room name" />
              <span className="font-mono text-[13px] text-ink-3">{NAME_SUFFIX}</span>
            </div>
          </Field>
          <Field label="Port" hint="Only change it if 7781 is taken">
            <Input inputMode="numeric" value={s.port} className="w-28 font-mono tabular-nums"
              onChange={(e) => { const n = Number(e.target.value.replace(/\D/g, "")); if (n <= 65535) update({ port: n }); }} />
          </Field>
        </Card>
        <Card className="flex flex-col gap-4">
          <Toggle checked={s.direct} onChange={(v) => update({ direct: v })} label="Allow direct connections"
            hint="People on your network, Tailscale or a forwarded port join by room name or IP" />
          {s.direct && <Toggle checked={s.upnp} onChange={(v) => update({ upnp: v })} label="Open the port on my router"
            hint="Asks your router (UPnP) so people on the internet can join by your public IP. Doesn't work on shared mobile or CGNAT connections" />}
          <Toggle checked={s.host_on_open} onChange={(v) => update({ host_on_open: v })} label="Start this room when the app opens"
            hint="With the next setting, the room comes back by itself after a restart" />
          <Toggle checked={login} onChange={(v) => api.loginItem(v).then(setLogin).catch(() => {})} label="Open Workify Connext when you log in" />
        </Card>
        <Sending s={s} />
        <div className="flex items-center gap-3">
          {live ? (
            <Button look="primary" onClick={goRoom}>You're in a room<ArrowRight aria-hidden /></Button>
          ) : (
            <Button look="primary" type="submit">Start room</Button>
          )}
        </div>
      </form>
    </Page>
  );
}

function Toggle({ checked, onChange, label, hint }: { checked: boolean; onChange: (v: boolean) => void; label: string; hint?: string }) {
  return (
    <div className="flex flex-col gap-1">
      <label className="flex items-center gap-2 font-medium">
        <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={checked} onChange={(e) => onChange(e.target.checked)} />
        {label}
      </label>
      {hint && <p className="ml-6 text-[13px] text-ink-3">{hint}</p>}
    </div>
  );
}
