import { ArrowRight, X } from "lucide-react";
import type { Live, RoomUp, SavedRoom, Settings } from "@/lib/api";
import { Button, Card, cx, Field, Input, Page } from "@/components/ui";
import { Sending } from "@/pages/Audio";

function status(r: RoomUp | null | undefined) {
  if (r === undefined) return "Checking…";
  if (r === null) return "Offline";
  return r.room ? `Up · ${r.people} ${r.people === 1 ? "person" : "people"}` : "Up";
}

/** Rooms joined before. The dot shows which are up right now; "Join when up" rejoins by itself. */
function Saved({ s, update, live, up, start }: {
  s: Settings; update: (p: Partial<Settings>) => void; live: Live | null;
  up: Record<string, RoomUp | null>; start: (r: SavedRoom) => void;
}) {
  if (s.saved.length === 0) return null;
  const set = (address: string, patch: Partial<SavedRoom>) =>
    update({ saved: s.saved.map((r) => (r.address === address ? { ...r, ...patch } : r)) });
  return (
    <section className="flex flex-col gap-2">
      <h2 className="font-medium">Your rooms</h2>
      <div className="rounded-xl border border-line bg-card">
        {s.saved.map((r, i) => {
          const u = up[r.address];
          return (
            <div key={r.address} className={cx("flex h-14 items-center gap-3 px-5", i > 0 && "border-t border-line")}>
              <span className={cx("size-2 flex-none rounded-full transition-colors duration-150", u ? "bg-accent" : "bg-raised")} aria-hidden />
              <span className="flex min-w-0 flex-1 flex-col">
                <span className="truncate">{r.label}</span>
                <span className="truncate font-mono text-xs text-ink-3">
                  {r.label !== r.address && <>{r.address} · </>}{status(u)}
                </span>
              </span>
              <label className="flex flex-none items-center gap-2 text-[13px] text-ink-2" title="Join by itself whenever this room is up">
                <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={r.auto}
                  onChange={(e) => set(r.address, { auto: e.target.checked })} />
                Join when up
              </label>
              <Button disabled={!!live} onClick={() => start(r)}>Join</Button>
              <Button look="quiet" aria-label={`Forget ${r.label}`} title="Forget this room"
                onClick={() => update({ saved: s.saved.filter((x) => x.address !== r.address) })}>
                <X aria-hidden />
              </Button>
            </div>
          );
        })}
      </div>
    </section>
  );
}

export function Join({ s, update, live, up, start, goRoom }: {
  s: Settings; update: (p: Partial<Settings>) => void; live: Live | null;
  up: Record<string, RoomUp | null>; start: (r?: SavedRoom) => void; goRoom: () => void;
}) {
  return (
    <Page title="Join a room">
      <div className="flex max-w-[640px] flex-col gap-8 p-6">
        <Saved s={s} update={update} live={live} up={up} start={start} />
        <form className="flex flex-col gap-6" onSubmit={(e) => { e.preventDefault(); start(); }}>
          <p className="text-ink-2">Connect to a room someone is hosting. Ask them for the room name or address, and the password.</p>
          <Card className="flex flex-col gap-4">
            <Field label="Room name or address" hint="Like han.workify.connext on the same network, 192.168.1.20, or a public address">
              <Input value={s.address} onChange={(e) => update({ address: e.target.value })} placeholder="han.workify.connext" spellCheck={false} autoCapitalize="off" />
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
      </div>
    </Page>
  );
}
