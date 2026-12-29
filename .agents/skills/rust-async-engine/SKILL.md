---
name: rust-async-engine
description: >-
  Rust + Tokio async download engine skill adapted from CollectiveBrain Development & Code
  category. Activate during Wave 1 (Core Engine) when changing concurrency, HTTP clients,
  streaming I/O, speed metering, or SQLite WAL persistence in crates/core.
---

# Rust Async Download Engine Patterns

1. **Strict FIFO Concurrency:** Never use `tokio::sync::Notify` for ordered batch queues (causes spurious ordering skips). Use a synchronous `VecDeque<(seq, oneshot::Sender<()>)>` ticket assigned **before** `tokio::spawn`. Ensure `Drop` cleans cancelled tickets without leaking permits.
2. **Eliminate HTTP/2 Head-of-Line Blocking:** For parallel byte-range segment workers, use a dedicated `.http1_only()` `reqwest::Client` so each worker owns an independent TCP congestion window.
3. **Non-Blocking Disk Allocation:** Always run large `set_len` pre-allocation inside `tokio::task::spawn_blocking`.
4. **Network-Layer Speed Metering:** Count bytes immediately upon chunk receipt from `resp.bytes_stream()`, smoothed with a rolling 1.5s sliding window so graphs never flash false `0 B/s` between disk flushes.
5. **Dual Directories:** Stage `.vayulyn.part` in `temp_download_dir` and finalize atomically (with Defender lock retry + `EXDEV` cross-drive fallback) into `final_path`.
