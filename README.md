# Workify Connext

Live two-way audio rooms for Windows and Mac. One computer hosts the room, everyone else joins with an address and a password. Everyone hears everyone, like a SonoBus group, but it works through CGNAT and blocked VPNs because the connection goes through a tunnel.

- Send your microphone, the computer's own sound, or both (Opus, 48 kHz stereo)
- Computer sound needs no extra driver. The app leaves its own playback out, so nobody hears an echo
- No VPN, no port forwarding, nothing else to install

## Use it

**Host** (the receiving computer): open **Host a room**, set a password and a room name, press **Start room**. Turn on **Start this room when the app opens** and **Open Workify Connext when you log in** and the room is back by itself whenever the computer is on, like Jump Desktop.

**Join**: open **Join a room**, enter the room name or address and the password, press **Join room**. What to type:
- Same network (or the host's Tailscale/forwarded IP): the room name, like `han.workify.connext` or just `han`, or the IP shown on the host's Room page. The app looks the name up on the network, so it keeps working when the host's IP changes.
- Over the internet: the public address the host's Room page shows. It comes from `cloudflared` (`brew install cloudflared` on Mac) and changes each time the room starts. Without cloudflared, share the port yourself (`kiri share 7781`, or a playit.gg TCP tunnel to 127.0.0.1:7781).

Rooms you join are kept under **Your rooms** with a dot that shows whether each is up. Tick **Join when up** and the app joins as soon as that host is back. If a host goes offline while you're in its room, you drop out within about 8 seconds and rejoin when it returns.

The microphone goes through echo cancellation, so people can use speakers instead of headphones.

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
workify-connext host --password P [--port 7781] [--profile NAME] [--no-mic] [--system]
workify-connext join ADDRESS|NAME --password P [--name N]
workify-connext server --password P
```

## How it works

`src-tauri/src/server.rs` is a small WebSocket relay: it checks the password and forwards each person's Opus packets to everyone else. `client.rs` captures, cancels echo (`aec.rs`, WebRTC AEC3), encodes, decodes and mixes, with an adaptive jitter buffer per person. `discovery.rs` announces and finds room names over mDNS. `syscap.rs` captures computer sound with ScreenCaptureKit on Mac and WASAPI process loopback on Windows. The interface in `src/` is React, styled like Workify Outreach.
