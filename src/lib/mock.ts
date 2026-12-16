// Dev-only stand-in for the Rust side, so the UI can be previewed in a browser.
import type { Live, Settings } from "./api";

let s: Settings = { address: "connext.runkiri.cloud", port: 7781, name: "Han", password: "", host_password: "k7m2q9xw4tpa",
  mic: true, mic_device: null, output_device: null, system: true, bitrate: 128000, theme: "system",
  profile: "han", direct: true, host_on_open: false, relay: "relay.joinworkify.com", relay_key: "k", upnp: true, saved: [
    { address: "studio.workify.connext", password: "x", label: "Studio Mac", auto: true },
    { address: "192.168.1.42:7781", password: "x", label: "Aung Kyaw", auto: false },
  ] };
let login = false;
let live: Live | null = null;
const wave = (k: number) => Math.max(0, 0.5 + 0.45 * Math.sin(Date.now() / (180 + k * 70) + k)) ** 3;

export async function mockInvoke(cmd: string, a: any): Promise<any> {
  switch (cmd) {
    case "settings": return s;
    case "save_settings": s = a.s; return;
    case "devices": return { inputs: ["MacBook Air Microphone", "AirPods Pro"], outputs: ["MacBook Air Speakers", "BlackHole 2ch"] };
    case "start": live = { state: "Connected", connected: true, my_id: 1, hosting: a.host, internet: a.host ? { state: "Your router doesn't offer automatic port forwarding (UPnP)", address: null } : null,
      relay: a.host ? { state: "Online", online: true, url: "wss://relay.joinworkify.com/han" } : null, muted: false, deafened: false, error: null, waiting: false, direct: a.host ? ["192.168.1.20:7781", "100.101.7.12:7781"] : [],
      admin: a.host, peers: [{ id: 1, name: s.name, host: a.host, muted: false }, { id: 2, name: "Aung Kyaw (Windows)", host: false, muted: false }, { id: 3, name: "Studio Mac", host: !a.host, muted: false }], levels: {}, my_level: 0 }; return;
    case "stop": live = null; return;
    case "probe": if (a.address.startsWith("studio")) return { room: "Studio Mac", people: 2 }; throw "offline";
    case "login_item": if (a.on !== null) login = a.on; return login;
    case "kick": if (live) live = { ...live, peers: live.peers.filter((p) => p.id !== a.id) }; return;
    case "host_mute": if (live) live = { ...live, peers: live.peers.map((p) => p.id === a.id ? { ...p, muted: a.muted } : p) }; return;
    case "set_flags": if (live) { live.muted = a.muted; live.deafened = a.deafened; } return;
    case "live": if (live) { live = { ...live, my_level: wave(1), levels: { "2": wave(2), "3": wave(3) * 0.05 } }; } return live;
  }
}
