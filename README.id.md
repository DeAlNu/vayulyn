<div align="center">

# Vayulyn

**Secepat angin, semulus aliran air.**

*Download manager generasi baru yang aman secara memori (*memory-safe*) dan lintas platform, dibangun dengan Rust + Tauri v2 — dirancang untuk menutup seluruh celah teknis, keamanan, dan keterbatasan platform dari download manager lawas.*

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rilis Terbaru](https://img.shields.io/github/v/release/DeAlNu/vayulyn?color=06b6d4&label=Rilis)](https://github.com/DeAlNu/vayulyn/releases/latest)
[![Core: Rust](https://img.shields.io/badge/Core-Rust-orange.svg)](https://www.rust-lang.org/)
[![UI: Tauri v2 + React](https://img.shields.io/badge/App-Tauri%20v2-24C8DB.svg)](https://v2.tauri.app/)
[![CI](https://github.com/DeAlNu/vayulyn/actions/workflows/ci.yml/badge.svg)](https://github.com/DeAlNu/vayulyn/actions/workflows/ci.yml)

[English 🇬🇧](README.md) | **Bahasa Indonesia**

[⬇️ Unduh Rilis Terbaru (Installer Windows & CLI)](https://github.com/DeAlNu/vayulyn/releases/latest)

</div>

---

## Mengapa Vayulyn?

Nama **Vayulyn** memadukan **Vayu** (*Sanskerta: angin cepat yang tak terbendung*) dan **Lyn** (*Celtic kuno: aliran air yang dalam dan jernih*).

*Download manager* desktop klasik seperti Internet Download Manager (IDM) memelopori **Dynamic File Segmentation** dan *media sniffing* browser. Namun, warisan arsitektur C++ tertutup khusus Windows selama puluhan tahun menyisakan banyak celah: *freeze* di tahap "Assembling the file" 99%, penulisan ganda yang membebani SSD, celah keamanan memori (CVE), hambatan WAF/Cloudflare, keterbatasan protokol modern, serta maraknya *crack* ilegal yang disisipi malware.

**Vayulyn** dibangun dari awal untuk menyamai kecepatan IDM sekaligus **melampauinya**:

| Kendala di Download Manager Lawas | Solusi Arsitektur Vayulyn |
| :--- | :--- |
| **Freeze di 99% ("Assembling the file") & boros SSD** | **Zero-Assembly Random-Access Disk I/O** — setiap worker menulis langsung ke *byte offset* file tujuan (`0 detik` waktu penggabungan). |
| **Terkunci di Windows saja** | **1 Shared Rust Core** untuk **Windows**, **Android**, **Linux**, dan **CLI/Daemon** (melalui Tauri v2). |
| **Risiko korupsi memori C/C++ & malware crack** | **100% Open-Source & Memory-Safe Rust** (`#![forbid(unsafe_code)]` di core) — transparan, gratis selamanya, bebas risiko *crack*. |
| **Kena rate-limit `429` akibat koneksi paralel membabi-buta** | **Adaptive AIMD Concurrency** — menaikkan/menurunkan jumlah koneksi secara cerdas mengikuti respons server & *throughput* nyata. |
| **Repot saat "Expired Link" di tengah unduhan besar** | **One-Click Smart Link Refresh** — menyimpan halaman sumber dan otomatis menukar URL baru tanpa kehilangan progres unduhan. |
| **Protokol terbatas & tidak terhubung antar perangkat** | **Arsitektur Plugin Modular** — rencana dukungan HLS/DASH + FFmpeg muxing, adapter `yt-dlp`, BitTorrent/Magnet, verifikasi otomatis SHA-256/BLAKE3, dan sinkronisasi LAN Desktop ↔ Android. |

---

## Ringkasan Arsitektur

Vayulyn memisahkan secara tegas antara **Core Engine (Otak)** dan **UI Shell (Antarmuka)** agar seluruh platform berbagi mesin pengunduhan yang sama persis:

```text
vayulyn/
├── crates/
│   ├── core/                # Engine Rust bersama: dynamic bisection, zero-assembly I/O, sanitizer, state
│   ├── cli/                 # Klien terminal cepat untuk pengujian engine & lingkungan headless
│   └── native-host/         # (Direncanakan) Jembatan Native Messaging stdio untuk ekstensi browser
├── apps/
│   ├── desktop/             # (Direncanakan) Aplikasi Tauri v2 (Windows -> Android -> Linux) + UI React/TS
│   └── browser-extension/   # (Direncanakan) Ekstensi Manifest V3 (Chrome, Edge, Firefox)
├── docs/
│   └── architecture/        # Desain arsitektur teknis
└── .github/                 # Alur CI/CD & rilis otomatis, template Issue
```

Detail desain teknis lengkap tersedia di [ARCHITECTURE.md](ARCHITECTURE.md).

---

## Peta Jalan (Roadmap)

- [x] **M0 — Fondasi:** Monorepo workspace, *security-first filename sanitizer*, dokumentasi dwibahasa (EN/ID), dan pipeline CI.
- [x] **M1 — Production Core Engine (`v0.1.0`):** Engine asinkron HTTP/1.1–2 (`tokio` + `reqwest`), *Dynamic Bisection* bebas *race-condition*, *Zero-Assembly `.vayulyn.part` writer*, *crash-safe resume* SQLite WAL, *Adaptive AIMD*, verifikasi SHA-256/BLAKE3, CLI produksi, serta 9 skenario *E2E torture test*.
- [x] **M2 & M3 — Aplikasi Desktop Windows & Rilis Pertama (`v0.1.0`):** UI Tauri v2 + React/TS/Tailwind (Gelap/Terang, EN/ID, visualisasi segmen *real-time*, grafik kecepatan, *System Tray*, Pembaruan Link 1-Klik) + rilis GitHub otomatis (`.msi`, NSIS `.exe`, CLI `.zip`/`.tar.gz`, `SHA256SUMS`).
- [x] **M4 — Setara IDM (`v0.2.0`):** Ekstensi Browser Manifest V3 (Chrome/Edge/Firefox) + `stdio` Native Messaging Host + *loopback companion bridge* + engine & *sniffer* aliran paralel HLS (`.m3u8`).
- [x] **M5 — Melampaui IDM (`v0.3.0`):** Engine *Multi-Mirror failover*, sortir kategori otomatis & adapter *sidecar* `FFmpeg`/`yt-dlp` (*remux lossless* `.ts -> .mp4`), manifest Scoop, serta matriks rilis otomatis **Linux Desktop (`.AppImage` / `.deb`)**.
- [x] **M5.5 — Paket Power User Desktop Windows (`v0.4.0` – `v0.7.0`):** *Video/Playlist/Clip Grabber* `yt-dlp` (1.000+ situs, eksekusi senyap `CREATE_NO_WINDOW` tanpa popup CMD, *auto-install* 1-klik), *Batch LinkGrabber* HTML/JSON ala JDownloader Pro + Verifikator Link Live, Inspektor Telemetri Teknis & Tabel Segmen, Pengaturan Engine Penuh + Default Optimal, Ekstensi MV3 (*slider* Sensitivitas Auto-Detect `0%–100%`, Mode Konfirmasi/Senyap, Tombol Melayang Video), HLS **AES-128** & **DASH (`.mpd`)**, *auto-extract* `.zip` aman anti *Zip-Slip*, *Auto-Sort*, *Queue Scheduler*, *Auto-Shutdown*, *Custom Headers* & Proxy SOCKS5.
- [ ] **M6 — Ekspansi Lintas Platform (`v1.0.0`):** Aplikasi Android (`.apk`, *Scoped Storage*, *Share-Sheet*, *Foreground Service*), BitTorrent/Magnet, HTTP/3 (QUIC), dan sinkronisasi LAN Desktop ↔ Android.

---

## Mulai Cepat (Pengembangan)

### Prasyarat
- [Rust](https://www.rust-lang.org/tools/install) (stable, edisi 2021+)
- Git

### Build & Uji Lokal

```bash
git clone https://github.com/DeAlNu/vayulyn.git
cd vayulyn

# Jalankan seluruh 15 unit test + 9 E2E torture test
cargo test --workspace

# Unduh berkas langsung dari terminal
cargo run -p vayulyn-cli -- download https://example.com/file.zip -c 8

# Jalankan Aplikasi Desktop Windows (Tauri v2)
cd apps/desktop
npm ci
npm run tauri dev
```

---

## Keamanan & Lisensi

- **Keamanan:** Menemukan celah keamanan? Silakan baca [SECURITY.md](SECURITY.md) sebelum membuka *issue* publik.
- **Lisensi:** Dirilis di bawah [Lisensi MIT](LICENSE). Hak Cipta © 2026 [DeAlNu](https://github.com/DeAlNu).
