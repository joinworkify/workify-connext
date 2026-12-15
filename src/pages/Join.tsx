import { ArrowRight } from "lucide-react";
import type { Live, Settings } from "@/lib/api";
import { Button, Card, Field, Input, Page } from "@/components/ui";
import { Sending } from "@/pages/Audio";

export function Join({ s, update, live, start, goRoom }: {
  s: Settings; update: (p: Partial<Settings>) => void; live: Live | null; start: () => void; goRoom: () => void;
}) {
  return (
    <Page title="Join a room">
      <form className="flex max-w-[560px] flex-col gap-6 p-6" onSubmit={(e) => { e.preventDefault(); start(); }}>
        <p className="text-ink-2">Connect to a room someone is hosting. Ask them for the address and the password.</p>
        <Card className="flex flex-col gap-4">
          <Field label="Address" hint="Like name.runkiri.cloud or 147.185.221.3:12345">
            <Input value={s.address} onChange={(e) => update({ address: e.target.value })} placeholder="Host address" spellCheck={false} autoCapitalize="off" />
          </Field>
          <Field label="Your name">
            <Input value={s.name} onChange={(e) => update({ name: e.target.value })} maxLength={32} />
          </Field>
          <Field label="Password">
            <Input type="password" value={s.password} onChange={(e) => update({ password: e.target.value })} />
          </Field>
        </Card>
        <Sending s={s} />
        <div className="flex items-center gap-3">
          {live ? (
            <Button look="primary" onClick={goRoom}>You're in a room<ArrowRight aria-hidden /></Button>
          ) : (
            <Button look="primary" type="submit">Join room</Button>
          )}
        </div>
      </form>
    </Page>
  );
}
