//! Shared output for manual, offline performance checks. The regular test
//! suite checks behaviour without imposing machine-dependent time limits.
use std::time::Duration;

pub(crate) fn report(case: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let n = times.len();
    let micros = |t: Duration| t.as_secs_f64() * 1e6;
    eprintln!(
        "measurement case={case} count={n} mean_us={:.3} median_us={:.3} p95_us={:.3}",
        micros(times.iter().sum()) / n as f64,
        micros(times[n / 2]),
        micros(times[(n * 95).div_ceil(100) - 1])
    );
}
