# Vayulyn Browser Extension (Manifest V3)

Integrates **Chrome**, **Microsoft Edge**, **Brave**, and **Firefox** directly with **Vayulyn Desktop**:

- **Context-Aware Download Interception:** Captures file downloads automatically while ignoring OS/browser auto-updaters and tiny notification assets.
- **Full Session Cookie & Header Bridge:** Passes active session cookies, `Referer`, and `User-Agent` directly to Vayulyn so authenticated downloads work seamlessly.
- **HLS (`.m3u8`) & DASH (`.mpd`) Media Sniffer:** Detects adaptive media playlists on the active tab and lets you send them to Vayulyn in one click.
- **Right-Click Context Menu:** Right-click any link, video, or audio element → **Download with Vayulyn**.

## Quick Install (Developer Mode / Unpacked)

1. Launch **Vayulyn Desktop** (listens locally on `127.0.0.1:47892`).
2. Open `chrome://extensions` (Chrome/Brave) or `edge://extensions` (Edge).
3. Enable **Developer mode** (top-right toggle).
4. Click **Load unpacked** and select this `apps/browser-extension` folder.
