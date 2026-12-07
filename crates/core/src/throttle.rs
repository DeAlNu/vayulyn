//! Token-bucket bandwidth limiter and Adaptive AIMD Concurrency Controller.
//!
//! Unlike legacy downloaders that blindly open 16-32 connections and trigger HTTP
//! `429 Too Many Requests` bans on modern CDNs, Vayulyn's AIMD controller adjusts
//! active parallelism dynamically based on server backpressure.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use tokio::sync::Mutex;

/// Thread-safe async token-bucket rate limiter (bytes per second).
///
/// A limit of `0` disables throttling completely.
#[derive(Debug)]
pub struct SpeedLimiter {
    limit_bps: AtomicU64,
    state: Mutex<BucketState>,
}

#[derive(Debug)]
struct BucketState {
    tokens: f64,
    last_refill: Instant,
}

impl SpeedLimiter {
    /// Creates a new speed limiter. Pass `None` or `Some(0)` for unlimited speed.
    #[must_use]
    pub fn new(limit_bps: Option<u64>) -> Self {
        let bps = limit_bps.unwrap_or(0);
        #[allow(clippy::cast_precision_loss)]
        let initial_tokens = (bps as f64).min(256.0 * 1024.0);
        Self {
            limit_bps: AtomicU64::new(bps),
            state: Mutex::new(BucketState {
                tokens: initial_tokens,
                last_refill: Instant::now(),
            }),
        }
    }

    /// Updates the speed limit dynamically at runtime (`None` or `Some(0)` = unlimited).
    pub fn set_limit(&self, limit_bps: Option<u64>) {
        self.limit_bps
            .store(limit_bps.unwrap_or(0), Ordering::Relaxed);
    }

    /// Returns the currently configured speed limit in bytes/sec (`None` = unlimited).
    #[must_use]
    pub fn limit_bps(&self) -> Option<u64> {
        let v = self.limit_bps.load(Ordering::Relaxed);
        if v == 0 {
            None
        } else {
            Some(v)
        }
    }

    /// Consumes `bytes` tokens, sleeping asynchronously if the bucket is empty.
    pub async fn acquire(&self, bytes: usize) {
        let bps = self.limit_bps.load(Ordering::Relaxed);
        if bps == 0 || bytes == 0 {
            return;
        }

        loop {
            let sleep_dur = {
                let mut state = self.state.lock().await;
                let now = Instant::now();
                let elapsed = now.duration_since(state.last_refill).as_secs_f64();
                state.last_refill = now;

                let current_bps = self.limit_bps.load(Ordering::Relaxed);
                if current_bps == 0 {
                    return;
                }

                #[allow(clippy::cast_precision_loss)]
                let rate = current_bps as f64;
                let burst_cap = rate.max(64.0 * 1024.0);
                state.tokens = (state.tokens + elapsed * rate).min(burst_cap);

                #[allow(clippy::cast_precision_loss)]
                let needed = bytes as f64;
                if state.tokens >= needed {
                    state.tokens -= needed;
                    return;
                }

                let deficit = needed - state.tokens;
                state.tokens = 0.0;
                Duration::from_secs_f64((deficit / rate).clamp(0.005, 1.0))
            };

            tokio::time::sleep(sleep_dur).await;
        }
    }
}

/// Additive Increase, Multiplicative Decrease (AIMD) concurrency controller.
///
/// Starts politely, scales up when segments complete cleanly, and immediately halves
/// the allowed concurrency when the server signals rate-limiting (`429`/`503`).
#[derive(Debug)]
pub struct AimdController {
    min_connections: usize,
    max_connections: usize,
    current_limit: AtomicUsize,
}

impl AimdController {
    /// Creates a new AIMD controller bounded to `[1, max_connections]`.
    #[must_use]
    pub fn new(initial: usize, max_connections: usize) -> Self {
        let max_c = max_connections.max(1);
        let init = initial.clamp(1, max_c);
        Self {
            min_connections: 1,
            max_connections: max_c,
            current_limit: AtomicUsize::new(init),
        }
    }

    /// Current allowed number of parallel worker connections.
    #[must_use]
    pub fn allowed_connections(&self) -> usize {
        self.current_limit.load(Ordering::Relaxed)
    }

    /// Additive Increase: called when connections make healthy progress.
    pub fn on_success(&self) -> usize {
        loop {
            let cur = self.current_limit.load(Ordering::Relaxed);
            let next = (cur + 1).min(self.max_connections);
            if cur == next
                || self
                    .current_limit
                    .compare_exchange_weak(cur, next, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
            {
                return next;
            }
        }
    }

    /// Multiplicative Decrease: called upon HTTP `429` or `503` backpressure.
    pub fn on_rate_limit(&self) -> usize {
        loop {
            let cur = self.current_limit.load(Ordering::Relaxed);
            let next = (cur / 2).max(self.min_connections);
            if cur == next
                || self
                    .current_limit
                    .compare_exchange_weak(cur, next, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
            {
                return next;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aimd_scales_up_and_backs_off_on_rate_limit() {
        let aimd = AimdController::new(4, 8);
        assert_eq!(aimd.allowed_connections(), 4);
        assert_eq!(aimd.on_success(), 5);
        assert_eq!(aimd.on_rate_limit(), 2);
        assert_eq!(aimd.on_rate_limit(), 1);
        assert_eq!(aimd.on_rate_limit(), 1);
    }

    #[tokio::test]
    async fn speed_limiter_throttles_bytes() {
        let limiter = SpeedLimiter::new(Some(100_000)); // 100 KB/s
        let start = Instant::now();
        // Initial burst + additional acquire should induce measurable delay.
        limiter.acquire(100_000).await;
        limiter.acquire(25_000).await;
        assert!(start.elapsed() >= Duration::from_millis(180));
    }
}
