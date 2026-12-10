//! `yantrik-render-probe` — the session start's way to ask the probe (#1596).
//!
//!   yantrik-render-probe env [--record FILE] [--labwc-env FILE]
//!       shell lines for `eval`; reads YANTRIK_RENDERER from the environment (session.env).
//!       --labwc-env: the compositor's environment file; one that sets a renderer forces `cpu`.
//!       On any failure it prints the CPU lines, never nothing.
//!   yantrik-render-probe after-exit TIER RAN_SECS STOPPING(0|1)   -> `retry-cpu` | `leave`  (compositor)
//!   yantrik-render-probe shell-exit TIER RAN_SECS EXIT_CODE       -> `retry-cpu` | `leave`  (shell)
//!   yantrik-render-probe record --record FILE WHY                 -> writes the fallback record
use std::path::PathBuf;
use yantrik_render_probe::*;

fn os_version() -> String {
    let marker = std::fs::read_to_string("/opt/yantrik/BUILD").unwrap_or_default();
    let v = marker.lines().find_map(|l| l.strip_prefix("version=")).unwrap_or_default();
    normalise_version(v).to_string()
}

fn path_arg(args: &[String], flag: &str) -> Option<PathBuf> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(PathBuf::from)
}

fn record_arg(args: &[String]) -> Option<PathBuf> {
    path_arg(args, "--record")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("env") => {
            let d = decide_here(&os_version(), record_arg(&args).as_deref(), path_arg(&args, "--labwc-env").as_deref());
            print!("{}", env_lines(&d));
            eprintln!(
                "yantrik-render-probe: tier={} driver={} reason={}",
                d.tier.as_str(), d.driver.as_deref().unwrap_or("none"), d.reason
            );
        }
        Some("after-exit") if args.len() == 4 => {
            let tier = if args[1] == "gpu" { Tier::Gpu } else { Tier::Cpu };
            let ran = args[2].parse().unwrap_or(u64::MAX);
            let r = after_compositor_exit(tier, ran, args[3] == "1");
            println!("{}", if r == AfterExit::RetryOnCpu { "retry-cpu" } else { "leave" });
        }
        Some("shell-exit") if args.len() == 4 => {
            let tier = if args[1] == "gpu" { Tier::Gpu } else { Tier::Cpu };
            let ran = args[2].parse().unwrap_or(u64::MAX);
            let code = args[3].parse().unwrap_or(0);
            let r = after_shell_exit(tier, ran, code);
            println!("{}", if r == AfterShellExit::RetryOnCpu { "retry-cpu" } else { "leave" });
        }
        Some("record") => {
            let (Some(path), Some(why)) = (record_arg(&args), args.last()) else { std::process::exit(2) };
            let rec = FallbackRecord { os_version: os_version(), why: why.clone() };
            if let Err(e) = write_record(&path, &rec) {
                eprintln!("yantrik-render-probe: the record was not written: {e}");
                std::process::exit(1);
            }
        }
        _ => {
            eprintln!("usage: yantrik-render-probe env|after-exit|record");
            std::process::exit(2);
        }
    }
}
