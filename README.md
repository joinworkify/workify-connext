# Workify Connext

Live two-way audio rooms for Windows and Mac. One computer hosts the room, everyone else joins with an address and a password. Everyone hears everyone, like a SonoBus group, and with your own relay it works through CGNAT and blocked VPNs. No third-party service is involved.

- Send your microphone, the computer's own sound, or both (Opus, 48 kHz stereo)
- Computer sound needs no extra driver. The app leaves its own playback out, so nobody hears an echo
- No VPN, no port forwarding, nothing else to install

## Use it

**Host** (the receiving computer): open **Host a room**, set a password and a room name, press **Start room**. Turn on **Start this room when the app opens** and **Open Workify Connext when you log in** and the room is back by itself whenever the computer is on, like Jump Desktop.

**Join**: open **Join a room**, enter the room name or address and the password, press **Join room**. What to type:
- The room name, like `han.workify.connext` or just `han`. The app looks for it on this network first, then on your relay (set in **Network**), so it keeps working when the host's IP changes.
- Or an address the host's Room page shows: an IP on the same network, the **Internet** address (when the host's router allowed automatic port forwarding), or the **Anywhere** address on your relay, which works even for people without the relay set.

Rooms you join are kept under **Your rooms** with a dot that shows whether each is up. Tick **Join when up** and the app joins as soon as that host is back. If a host goes offline while you're in its room, you drop out within about 8 seconds and rejoin when it returns.

The microphone goes through echo cancellation, so people can use speakers instead of headphones.

**Audio** chooses the microphone, turns computer sound on, and sets quality (Voice, Standard or Music).

## Download

Installers for Windows and Mac are on the [Releases](../../releases) page. They are not signed yet:
- Windows: if SmartScreen warns, choose More info, then Run anyway
- Mac: the first time macOS blocks it, open System Settings → Privacy & Security and choose Open Anyway

## Your relay (for the internet)

Without a relay, rooms are reachable on the same network, and over the internet only if the host's router does UPnP and the connection isn't CGNAT. A relay on any server with a public IP makes room names work from anywhere. It's `relay/`, a small program with no other dependencies; the room still runs on the host, the relay only passes the connection through.

On the server (Linux, any small VPS):

```
cd relay && cargo build --release
./target/release/connext-relay --listen 0.0.0.0:7780 --names /var/lib/connext-relay/names.txt
```

or with Docker: `docker build -t connext-relay relay && docker run -d --restart unless-stopped -p 7780:7780 -v connext-relay:/data connext-relay`.

Then in each app's **Network** page, enter `SERVER-IP:7780`. For encryption, put it behind a TLS proxy, for example Caddy with `relay.example.com { reverse_proxy 127.0.0.1:7780 }`, and enter `relay.example.com` instead. To ship the app with your relay filled in, build it with `CONNEXT_RELAY=relay.example.com`.

A room name belongs to the first computer that hosts it on the relay (each install has its own key), so nobody else can take `han` afterwards.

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

`src-tauri/src/server.rs` is a small WebSocket relay: it checks the password and forwards each person's Opus packets to everyone else. `client.rs` captures, cancels echo (`aec.rs`, WebRTC AEC3), encodes, decodes and mixes, with an adaptive jitter buffer per person. `discovery.rs` announces and finds room names over mDNS, `upnp.rs` asks the router to open the port, and `relay_link.rs` keeps the room reachable through your relay (`relay/`). `syscap.rs` captures computer sound with ScreenCaptureKit on Mac and WASAPI process loopback on Windows. The interface in `src/` is React, styled like Workify Outreach.
