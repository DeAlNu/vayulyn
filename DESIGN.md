# Vayulyn — Design Direction (`DESIGN.md`)

> Aesthetic authority paired with `miqdadbadjuber/anti-slop` (`.agents/rules/anti-slop.md`).
> Anti-slop filters out generic AI output; this file supplies intentional direction.

## Identity
**Vayulyn** is a **Native Precision Desktop Download Utility** for Windows 11 — combining the raw operational power of Internet Download Manager (IDM) with calm, hairline-crisp modern desktop craft.

## Visual Tokens
| Token | Light Mode (Default) | Dark Mode (Graphite) | Role |
|---|---|---|---|
| `--bg-canvas` | `#FFFFFF` | `#121315` | Main transfer table viewport |
| `--bg-chrome` | `#F8F9FA` | `#18191C` | Sidebar, table headers, inspector drawer |
| `--bg-surface` | `#FFFFFF` | `#1D1F23` | Inputs, modals, metric cards, charts |
| `--bg-subtle` | `#F1F3F5` | `#25282E` | Hover fills, segmented control tracks |
| `--bg-selected` | `#EEF4FF` | `#1B2538` | Active / checked transfer rows |
| `--border` | `#E4E6EA` | `#2A2D34` | `1px` structural hairlines |
| `--border-strong` | `#CFD4DC` | `#3B3F48` | Interactive control borders |
| `--text-primary` | `#111318` | `#F2F3F5` | Primary filenames & headings |
| `--text-secondary` | `#4B5260` | `#A6ACB8` | Labels, metadata, table controls |
| `--text-muted` | `#7A8291` | `#727886` | Timestamps, secondary units |
| `--accent` | `#2563EB` | `#3B82F6` | Single functional active-transfer accent |
| `--btn-primary-bg` | `#18181B` | `#F4F4F5` | Primary solid action buttons (ink) |

## Typography & Alignment
- System UI stack: `"Segoe UI Variable", "Segoe UI", system-ui, sans-serif`.
- **Mandatory `tabular-nums`** on every speed, byte count, percentage, ETA, duration, port, and part number so live values never jitter horizontally.
- Monospace (`font-mono`) strictly for URLs, hashes, file paths, HTTP codes, and log streams.

## Structural Rules
1. **Zero decorative fluff:** No glowing gradients, no floating blobs, no pulsing status dots on idle elements, no unmotivated hero banners inside a desktop utility.
2. **Dense, scannable precision:** Hairline-divided rows (`1px solid var(--border)`), crisp sticky headers, checkbox multi-select, right-click context menus, and collapsible bottom telemetry drawer.
3. **Calm functional color:** Reserve `#2563EB` for active progress/links/selection; green (`--success`) for verified/completed; amber (`--warn`) for paused/CAPTCHA/offline; red (`--danger`) for errors/destructive confirmation.
4. **Actionable errors:** Every failure translates into plain language (what happened, why, and the exact 1-click next step).
5. **Motion discipline:** Transitions `<= 150ms` ease-out only on interactive hover/focus states; respect `prefers-reduced-motion: reduce`.
