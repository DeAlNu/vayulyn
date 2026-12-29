---
name: telemetry-charts-ux
description: >-
  Real-time visualization and human-readable error diagnostics skill adapted from CollectiveBrain
  Visual and Office & Data categories. Activate during Wave 4 (Telemetry & Diagnostics) when
  building SVG speed charts, segment maps, stability metrics, or error translation.
---

# Telemetry Charts & Error Diagnostics

1. **Always-Alive Charting:** Never show an empty flat `0 B/s` chart when global transfers are running. Auto-switch between **Selected Download** (when active) and **Global Aggregate Throughput** (when selected item is idle/queued), starting immediately from the first sample.
2. **Dual-Series Readability:** Plot a crisp smoothed line (solid accent) over a subtle raw sample overlay (dashed/low-opacity), horizontal reference gridlines, live Y-axis max scale, and **Stability %** variance indicator.
3. **Bounded Memory:** Cap per-download and global sample ring buffers (e.g., 120 samples = 60s at 500ms tick) so React stays 60fps under 16 simultaneous transfers.
4. **Plain-Language Error Translation:** Map technical errors (`403`, `cf-turnstile`, `EXDEV`, `OS 32`, `UnexpectedHtmlResponse`, `TruncatedFile`, `ETag mismatch`) to `{ title, explanation, fix, canOpenBrowser, canRetry }`.
