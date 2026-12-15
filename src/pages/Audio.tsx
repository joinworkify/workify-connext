import { useEffect, useState } from "react";
import { api, type Live, type Settings } from "@/lib/api";
import { Card, Page, Segmented } from "@/components/ui";

/** One line under the connect forms, so people know what goes out before they join. */
export function Sending({ s }: { s: Settings }) {
  const parts = [s.mic && "your microphone", s.system && "this computer's sound"].filter(Boolean);
  return (
    <p className="text-[13px] text-ink-3">
      {parts.length ? `You'll send ${parts.join(" and ")}. Change it in Audio.` : "You'll only listen. Turn on a source in Audio to be heard."}
    </p>
  );
}

const check = "size-4 accent-[var(--accent)]";

export function Audio({ s, update, live }: { s: Settings; update: (p: Partial<Settings>) => void; live: Live | null }) {
  const [devices, setDevices] = useState<{ inputs: string[]; outputs: string[] }>({ inputs: [], outputs: [] });
  useEffect(() => { api.devices().then(setDevices).catch(() => {}); }, []);
  const loopback = devices.outputs.find((d) => /blackhole|loopback|cable input/i.test(d));
  return (
    <Page title="Audio">
      <div className="flex max-w-[560px] flex-col gap-6 p-6">
        {live && <p className="text-[13px] text-warn">Changes apply the next time you join or start a room.</p>}
        <Card className="flex flex-col gap-5">
          <div className="flex flex-col gap-2">
            <label className="flex items-center gap-2 font-medium">
              <input type="checkbox" className={check} checked={s.mic} onChange={(e) => update({ mic: e.target.checked })} />
              Microphone
            </label>
            <select aria-label="Microphone" disabled={!s.mic} value={s.mic_device ?? ""}
              onChange={(e) => update({ mic_device: e.target.value || null })}
              className="ml-6 h-9 rounded-lg border border-line bg-card px-2 text-ink disabled:opacity-60">
              <option value="">System default</option>
              {devices.inputs.map((d) => <option key={d} value={d}>{d}</option>)}
            </select>
          </div>
          <div className="flex flex-col gap-1">
            <label className="flex items-center gap-2 font-medium">
              <input type="checkbox" className={check} checked={s.system} onChange={(e) => update({ system: e.target.checked })} />
              Computer sound
            </label>
            <p className="ml-6 text-[13px] text-ink-3">
              Music, videos and apps playing on this computer. The room's own sound is left out, so nobody hears an echo.
              On a Mac, allow Screen &amp; System Audio Recording the first time.
            </p>
          </div>
        </Card>
        <Card className="flex flex-col gap-2">
          <span className="font-medium">Play the room on</span>
          <select aria-label="Play the room on" value={s.output_device ?? ""}
            onChange={(e) => update({ output_device: e.target.value || null })}
            className="h-9 rounded-lg border border-line bg-card px-2 text-ink">
            <option value="">System default</option>
            {devices.outputs.map((d) => <option key={d} value={d}>{d}</option>)}
          </select>
          <p className="text-[13px] text-ink-3">
            To record the room in another app, choose a loopback device here
            {loopback ? <> like <span className="text-ink-2">{loopback}</span></> : " (BlackHole on Mac, VB-Cable on Windows)"}, then pick the same
            device as the microphone in that app. The other people's voices arrive there like a mic.
          </p>
        </Card>
        <Card className="flex flex-col gap-2">
          <span className="font-medium">Quality</span>
          <Segmented label="Quality" value={s.bitrate} onChange={(b) => update({ bitrate: b })}
            options={[[64000, "Voice"], [128000, "Standard"], [192000, "Music"]]} />
          <p className="text-[13px] text-ink-3 tabular-nums">
            {s.bitrate / 1000} kbps stereo per person. Use Voice on a weak connection.
          </p>
        </Card>
      </div>
    </Page>
  );
}
