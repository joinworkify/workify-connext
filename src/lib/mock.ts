// Dev-only stand-in for the Rust side, so the UI can be previewed in a browser.
import type { Live, Settings } from "./api";

let s: Settings = { address: "connext.runkiri.cloud", port: 7781, name: "Han", password: "", host_password: "k7m2q9xw4tpa",
  mic: true, mic_device: null, output_device: null, system: true, bitrate: 128000, theme: "system" };
let live: Live | null = null;
const wave = (k: number) => Math.max(0, 0.5 + 0.45 * Math.sin(Date.now() / (180 + k * 70) + k)) ** 3;

export async function mockInvoke(cmd: string, a: any): Promise<any> {
  switch (cmd) {
    case "settings": return s;
    case "save_settings": s = a.s; return;
    case "devices": return { inputs: ["MacBook Air Microphone", "AirPods Pro"], outputs: ["MacBook Air Speakers", "BlackHole 2ch"] };
    case "start": live = { state: "Connected", connected: true, my_id: 1, hosting: a.host, tunnel: a.host ? { state: "Ready", address: "crossing-experts-oldest-diploma.trycloudflare.com" } : null, muted: false, deafened: false, error: null,
      peers: [{ id: 1, name: s.name }, { id: 2, name: "Aung Kyaw (Windows)" }, { id: 3, name: "Studio Mac" }], levels: {}, my_level: 0 }; return;
    case "stop": live = null; return;
    case "set_flags": if (live) { live.muted = a.muted; live.deafened = a.deafened; } return;
    case "live": if (live) { live = { ...live, my_level: wave(1), levels: { "2": wave(2), "3": wave(3) * 0.05 } }; } return live;
  }
}
