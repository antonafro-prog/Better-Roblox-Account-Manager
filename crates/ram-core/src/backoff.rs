use rand::Rng;
use std::time::Duration;

/// Exponential backoff for rejoins: base·2^(attempt-1), capped, with ±20 % jitter
/// so a fleet that drops at once doesn't hammer Roblox in lockstep.
pub fn rejoin_delay(attempt: u32, base_secs: u32, max_secs: u32) -> Duration {
    let exp = attempt.saturating_sub(1).min(16);
    let raw = (base_secs as u64).saturating_mul(1u64 << exp).min(max_secs as u64).max(1);
    let jitter = rand::thread_rng().gen_range(0.8..=1.2);
    Duration::from_millis(((raw as f64) * 1000.0 * jitter) as u64)
}

/// Uniform random delay between launches.
pub fn launch_jitter(min_ms: u32, max_ms: u32) -> Duration {
    let (lo, hi) = if min_ms <= max_ms { (min_ms, max_ms) } else { (max_ms, min_ms) };
    Duration::from_millis(rand::thread_rng().gen_range(lo..=hi) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_and_caps() {
        for _ in 0..50 {
            let d1 = rejoin_delay(1, 5, 300).as_secs_f64();
            assert!((4.0..=6.0).contains(&d1), "{d1}");
            let d3 = rejoin_delay(3, 5, 300).as_secs_f64();
            assert!((16.0..=24.0).contains(&d3), "{d3}");
            let d20 = rejoin_delay(20, 5, 300).as_secs_f64();
            assert!(d20 <= 360.0, "{d20}");
        }
    }

    #[test]
    fn jitter_in_range() {
        for _ in 0..50 {
            let d = launch_jitter(3000, 8000).as_millis();
            assert!((3000..=8000).contains(&d));
        }
        assert_eq!(launch_jitter(5000, 5000).as_millis(), 5000);
    }
}
