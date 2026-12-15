# Workify Connext

Live two-way audio rooms for Windows and Mac. One computer hosts the room, everyone else joins with an address and a password. Everyone hears everyone, like a SonoBus group, but it works through CGNAT and blocked VPNs because the connection goes through a tunnel.

- Send your microphone, the computer's own sound, or both (Opus, 48 kHz stereo)
- Computer sound needs no extra driver. The app leaves its own playback out, so nobody hears an echo
- No VPN, no port forwarding, nothing else to install

## Use it

**Host** (the receiving computer): open **Host a room**, set a password, press **Start room**. If `cloudflared` is installed (`brew install cloudflared` on Mac), the Room page shows a public address after a few seconds; send it and the password to the people joining. Without cloudflared, share the port yourself:

```
kiri share 7781        # or a playit.gg TCP tunnel to 127.0.0.1:7781
```

**Join**: open **Join a room**, enter the address and password, press **Join room**.

**Audio** chooses the microphone, turns computer sound on, and sets quality (Voice, Standard or Music).

## Download

Installers for Windows and Mac are on the [Releases](../../releases) page. They are not signed yet:
- Windows: if SmartScreen warns, choose More info, then Run anyway
- Mac: the first time macOS blocks it, open System Settings → Privacy & Security and choose Open Anyway

## Build

Needs Node 22, Rust and cmake.

```
npm install
npm run tauri dev      # run
npm run tauri build    # installer for this computer
```

Headless use, for testing or a relay without a window:

```
workify-connext host --password P [--port 7781] [--no-mic] [--system]
workify-connext join ADDRESS --password P [--name N]
workify-connext server --password P
```

## How it works

`src-tauri/src/server.rs` is a small WebSocket relay: it checks the password and forwards each person's Opus packets to everyone else. `client.rs` captures, encodes, decodes and mixes, with a jitter buffer per person. `syscap.rs` captures computer sound with ScreenCaptureKit on Mac and WASAPI process loopback on Windows. The interface in `src/` is React, styled like Workify Outreach.

`compose.yaml` and `wc` are an older Mumble + playit setup kept as a fallback.
