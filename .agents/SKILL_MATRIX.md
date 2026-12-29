# Vayulyn 3-Tier Skill Classification Matrix

Inspired by `miqdadbadjuber/anti-slop` and `collectivebrain.de/en/skills` categories, architected for **Antigravity progressive disclosure** (minimum idle context tokens, maximum quality per wave).

---

## Tier 1 — Always-On Compact Rules (Loaded Every Turn, < 80 Lines Total)
| Rule File | Source | Purpose |
|---|---|---|
| `.agents/rules/anti-slop.md` | `miqdadbadjuber/anti-slop` | Filters generic AI UI/copy/comment slop and enforces the mandatory delivery gate. |
| `.agents/rules/vayulyn-core-guardrails.md` | Vayulyn Core | Enforces `#![forbid(unsafe_code)]`, `CREATE_NO_WINDOW`, PowerShell 5.1 syntax, `D:\Downloads` preference, no CAPTCHA bypass, and solo author `DeAlNu`. |
| `DESIGN.md` | Anti-Slop Anchor | Defines concrete paper-white / graphite tokens, `tabular-nums`, and structural density rules. |

---

## Tier 2 — On-Demand Lazy Skills (Zero Token Cost Until Explicitly Invoked)
| Skill Path | CollectiveBrain Category | Trigger / When Loaded |
|---|---|---|
| `.agents/skills/antislop-ui/SKILL.md` | Design & UX | Editing `.tsx` / `.css`, layout redesigns, contrast/a11y/motion checks. |
| `.agents/skills/antislop-code/SKILL.md` | Development & Code | Comment hygiene & code clarity audits (no logic changes). |
| `.agents/skills/rust-async-engine/SKILL.md` | Development & Code | Tokio async concurrency, HTTP/1.1 segmented sockets, FIFO gates, SQLite WAL. |
| `.agents/skills/telemetry-charts-ux/SKILL.md` | Visual + Office & Data | Real-time SVG charts, stability metrics, error-message translation, diagnostics. |
| `.agents/skills/idm-parity-product/SKILL.md` | Product | Multi-popup intercept dialogs, multi-select bulk actions, context menus, dual dirs. |
| `.agents/skills/ultra-hardtest-qa/SKILL.md` | AI & Automation | E2E torture test design, FIFO/temp-dir/protocol verification, release gate. |

---

## Tier 3 — Automatic Wave / Milestone Activation Schedule
| Development Wave | Skills Auto-Activated | Target Deliverables |
|---|---|---|
| **Wave 1: Core Engine & FIFO** | `rust-async-engine` + `antislop-code` | Strict FIFO `ConcurrencyGate`, HTTP/1.1 segmented client, rolling speed smoother, dual `temp_download_dir`, per-host connection rules, `update_destination`, `redownload`. |
| **Wave 2: Desktop Backend & Intercepts** | `rust-async-engine` + `idm-parity-product` | `D:\Downloads` defaults, native folder picker (`-Sta`), pre-download intercept commands, bulk pause/resume/delete, deterministic batch ordering. |
| **Wave 3: Anti-Slop UI/UX & IDM Controls** | `antislop-ui` + `idm-parity-product` | Multi-popup `InterceptQueueModal`, checkbox multi-select + bulk bar, right-click context menu, 5-tab `SettingsModal` with per-host exceptions. |
| **Wave 4: Real-Time Charts & Diagnostics** | `telemetry-charts-ux` + `antislop-ui` | Global/Selected dual-line `SpeedSparkline` (no `0 B/s` flat-line), Stability %, Retry counters, `errorDiagnostics.ts` plain-language error translator. |
| **Wave 5: Ultra-Hardtest & Release** | `ultra-hardtest-qa` + `antislop-code` | 5 new E2E torture tests (FIFO, dual dir, mid-flight move, smooth speed, redownload), zero-warning `fmt`/`clippy`/`test`, standalone `vayulyn-desktop.exe`, tag & push. |

> **Why this saves tokens:** Only ~450 tokens of Tier-1 rules stay resident across turns. Full multi-step procedures in Tier-2 `SKILL.md` files stay dormant on disk and load strictly when their wave activates (progressive disclosure).
