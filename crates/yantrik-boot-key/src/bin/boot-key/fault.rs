//! Deaths and stalls at named points, for the tests. Without the feature these are nothing.

/// How long, in milliseconds, what `boot-key` does once the prompt has returned may take.
#[cfg(not(feature = "fault-injection"))]
pub fn budget_ms() -> u32 {
    2000
}

#[cfg(not(feature = "fault-injection"))]
pub fn at(_point: &str) {}

#[cfg(feature = "fault-injection")]
pub fn budget_ms() -> u32 {
    std::env::var("YANTRIK_BOOT_KEY_BUDGET_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(2000)
}

/// `YANTRIK_BOOT_KEY_FAULT=<point>:die` or `<point>:hang`.
#[cfg(feature = "fault-injection")]
pub fn at(point: &str) {
    let Ok(want) = std::env::var("YANTRIK_BOOT_KEY_FAULT") else { return };
    match want.split_once(':') {
        Some((p, "die")) if p == point => unsafe {
            libc::raise(libc::SIGKILL);
        },
        Some((p, "hang")) if p == point => loop {
            unsafe { libc::pause() };
        },
        _ => {}
    }
}
