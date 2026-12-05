# Vayulyn Architecture

This document defines the modular design of **Vayulyn** so that every subsystem remains clean, testable, memory-safe, and extensible from **Windows Desktop** to **Android**, **Linux**, and **CLI/Daemon** targets.

---

## 1. Core Architectural Principles

1. **Strict Separation of Core and UI:**
   All networking, segmentation, disk I/O, state persistence, and security validation live inside `crates/core` (`vayulyn-core`). Platform shells (`desktop`, `mobile`, `cli`, `native-host`) are thin adapters over the same core.
2. **Memory Safety by Default:**
   `#![forbid(unsafe_code)]` is enabled at the workspace level to eliminate entire classes of buffer-overflow and memory-corruption vulnerabilities historically common in C/C++ downloaders.
3. **Zero-Assembly Disk I/O:**
   Rather than writing separate temporary part-files and stitching them together at 99% (causing freezes and double SSD wear), Vayulyn pre-allocates the destination file and writes each worker's bytes directly to its exact offset.
4. **Adaptive & Polite Concurrency:**
   Instead of blindly opening 16–32 sockets (which triggers HTTP `429` rate limits on modern CDNs), Vayulyn uses Dynamic In-Half Bisection combined with an AIMD (Additive Increase, Multiplicative Decrease) concurrency controller.
5. **No Kernel Drivers:**
   Browser integration uses standardized **Manifest V3 Extensions** + **`stdio` Native Messaging** rather than fragile kernel network drivers (WFP/TDI/LSP), keeping the OS stable and portable across Windows, Linux, and Android.

---

## 2. System Diagram

```mermaid
flowchart LR
    subgraph Shells["Platform Shells"]
        Desktop["Desktop UI (Tauri v2: Windows / Linux)"]
        Android["Android UI (Tauri v2 Mobile)"]
        CLI["vayulyn-cli"]
        Ext["Browser Extension (MV3)"]
    end

    subgraph Core["vayulyn-core (Pure Rust)"]
        Manager["Download Manager & Scheduler"]
        Probe["Capability Prober"]
        Seg["Dynamic Bisection Planner"]
        Sanitizer["Security Filename Sanitizer"]
        Writer["Zero-Assembly Disk Writer"]
        Store["SQLite WAL State Store"]
    end

    Desktop --> Manager
    Android --> Manager
    CLI --> Manager
    Ext -->|"Native Messaging (stdio)"| Manager
    Manager --> Probe
    Manager --> Seg
    Manager --> Sanitizer
    Manager --> Writer
    Manager --> Store
```

---

## 3. Workspace Crate Responsibilities

| Path | Role | Status |
| :--- | :--- | :--- |
| `crates/core` | Pure Rust engine: `segment` (dynamic bisection), `sanitizer` (path traversal & Windows reserved name guard), `probe` (HTTP capability metadata), and upcoming async HTTP/IO/SQLite modules. | Active (Phase 0) |
| `crates/cli` | Lightweight CLI wrapper for inspecting and testing `vayulyn-core` quickly without launching a GUI. | Active (Phase 0) |
| `crates/native-host` | Minimal `stdio` Native Messaging binary bridging browser extensions to the core daemon. | Planned (Phase 2) |
| `apps/desktop` | Tauri v2 + React/TypeScript/TailwindCSS application targeting Windows first, then Android & Linux. | Planned (Phase 1) |
| `apps/browser-extension` | TypeScript Manifest V3 extension for Chrome, Edge, and Firefox with Context-Aware Interception Filter. | Planned (Phase 2) |
