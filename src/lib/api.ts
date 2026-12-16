import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { mockInvoke } from "./mock";

const invoke = <T,>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  import.meta.env.DEV && !("__TAURI_INTERNALS__" in window) ? mockInvoke(cmd, args) : tauriInvoke<T>(cmd, args);

export type Settings = {
  address: string; port: number; name: string; password: string; host_password: string;
  mic: boolean; mic_device: string | null; output_device: string | null; system: boolean; bitrate: number; theme: string;
  profile: string; direct: boolean; host_on_open: boolean; saved: SavedRoom[];
  relay: string; relay_key: string; upnp: boolean;
};
export type SavedRoom = { address: string; password: string; label: string; auto: boolean };
export type RoomUp = { room: string; people: number };
export const NAME_SUFFIX = ".workify.connext";
export type Peer = { id: number; name: string; host: boolean; muted: boolean };
export type Live = {
  state: string; connected: boolean; my_id: number; peers: Peer[];
  levels: Record<string, number>; my_level: number; error: string | null; admin: boolean; waiting: boolean;
  hosting: boolean; muted: boolean; deafened: boolean;
  direct: string[];
  internet: { state: string; address: string | null } | null;
  relay: { state: string; online: boolean; url: string } | null;
};

export const api = {
  settings: () => invoke<Settings>("settings"),
  saveSettings: (s: Settings) => invoke<void>("save_settings", { s }),
  devices: () => invoke<{ inputs: string[]; outputs: string[] }>("devices"),
  start: (host: boolean, s: Settings) => invoke<void>("start", { host, s }),
  stop: () => invoke<void>("stop"),
  live: () => invoke<Live | null>("live"),
  setFlags: (muted: boolean, deafened: boolean) => invoke<void>("set_flags", { muted, deafened }),
  kick: (id: number) => invoke<void>("kick", { id }),
  hostMute: (id: number, muted: boolean) => invoke<void>("host_mute", { id, muted }),
  probe: (address: string) => invoke<RoomUp>("probe", { address }),
  loginItem: (on?: boolean) => invoke<boolean>("login_item", { on: on ?? null }),
};
