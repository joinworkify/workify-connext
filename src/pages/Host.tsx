import { ArrowRight, RefreshCw } from "lucide-react";
import type { Live, Settings } from "@/lib/api";
import { Button, Card, Field, Input, Page } from "@/components/ui";
import { Sending } from "@/pages/Audio";

const newPassword = () => {
  const abc = "abcdefghjkmnpqrstuvwxyz23456789";
  return Array.from(crypto.getRandomValues(new Uint32Array(12)), (n) => abc[n % abc.length]).join("");
};

export function Host({ s, update, live, start, goRoom }: {
  s: Settings; update: (p: Partial<Settings>) => void; live: Live | null; start: () => void; goRoom: () => void;
}) {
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
          <Field label="Port" hint="Only change it if 7781 is taken">
            <Input inputMode="numeric" value={s.port} className="w-28 font-mono tabular-nums"
              onChange={(e) => { const n = Number(e.target.value.replace(/\D/g, "")); if (n <= 65535) update({ port: n }); }} />
          </Field>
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
