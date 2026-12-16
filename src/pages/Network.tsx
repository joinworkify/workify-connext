import type { Settings } from "@/lib/api";
import { Card, Field, Input, Page } from "@/components/ui";

/** Your own relay: room names work from anywhere, behind CGNAT included. */
export function Network({ s, update }: { s: Settings; update: (p: Partial<Settings>) => void }) {
  return (
    <Page title="Network">
      <div className="flex max-w-[560px] flex-col gap-6 p-6">
        <Card className="flex flex-col gap-4">
          <Field label="Relay" hint="Your own relay server, like relay.example.com or 203.0.113.7:7780. Leave it empty to use only your network and router">
            <Input value={s.relay} onChange={(e) => update({ relay: e.target.value.trim() })} placeholder="relay.example.com"
              spellCheck={false} autoCapitalize="off" className="font-mono" />
          </Field>
          <p className="text-[13px] text-ink-3">
            With a relay, a hosted room is reachable as its room name from any network, and typing a name finds rooms that aren't nearby.
            Everyone who joins by name needs the same relay here. The relay only passes the connection through; the room still runs on the host.
          </p>
        </Card>
      </div>
    </Page>
  );
}
