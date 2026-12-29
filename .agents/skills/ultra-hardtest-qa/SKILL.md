---
name: ultra-hardtest-qa
description: >-
  End-to-end torture testing and release verification skill adapted from CollectiveBrain
  AI & Automation category. Activate during Wave 5 (Ultra-Hardtest & Release) before every tag.
---

# Ultra-Hardtest Verification Matrix

Before releasing any milestone, verify all critical failure axes:
1. **Strict FIFO Ordering:** Queue 8+ items with `max_concurrent=3`; assert exact `1,2,3 -> 4 -> 5 -> 6 -> 7 -> 8` start sequence (zero skips).
2. **Dual Directory Cross-Move:** Stage `.vayulyn.part` in separate `temp_download_dir`, finalize to `save_dir`, confirm `.part` removed and SHA-256 matches.
3. **Mid-Flight Destination Edit:** Pre-download starts, change target directory/filename before completion, confirm exact SHA-256 at new path.
4. **Network & Protocol Torture:** Mid-stream socket drops, `429` AIMD backoff, hung/stalled streams, lying `Accept-Ranges` downgrade, mid-download HTML error page rejection, `ETag` change rejection, `CAPTCHA` circuit-breaker, session cookie sync.
5. **Zero-Warning Build Gate:** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, desktop clippy, `cargo test --workspace`, `npm run build`, and `npx tauri build --no-bundle`.
