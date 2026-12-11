//! Process & resource monitor — processes from `/proc`'s listing, resources from sysinfo.
//!
//! Tracks running processes (detects start/stop), CPU, memory, disk.
//! Pure synchronous polling — no async, no D-Bus.

use crossbeam_channel::Sender;
use std::collections::HashMap;
use sysinfo::{Disks, System};
#[cfg(not(target_os = "linux"))]
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate};

use crate::events::SystemEvent;

/// Every process now running, by pid, with its name; `known` supplies the name of one seen before.
///
/// On Linux this lists `/proc` once and reads `comm` only of a pid not seen before (#1615). The
/// monitor used to ask sysinfo to refresh every process, and sysinfo walks every *thread* of every
/// process too (`/proc/<pid>/task/<tid>`), only for the monitor to drop the threads: a shell at rest
/// stat'ed `/proc/<pid>` some 70 times a second for each of three busy programs, and the helper threads
/// sysinfo started carried the monitor's name. `/proc`'s own listing holds processes only, which is
/// what the monitor wants, so no thread is ever looked at.
#[cfg(target_os = "linux")]
fn list_processes(known: &HashMap<u32, String>) -> HashMap<u32, String> {
    let Ok(dir) = std::fs::read_dir("/proc") else { return known.clone() };
    let mut now = HashMap::new();
    for entry in dir.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if let Some(name) = known.get(&pid) {
            now.insert(pid, name.clone());
        } else if let Ok(comm) = std::fs::read_to_string(format!("/proc/{pid}/comm")) {
            // Gone between the listing and the read: not listed this time, and not new either.
            now.insert(pid, comm.trim_end().to_string());
        }
    }
    now
}

/// Off Linux there is no `/proc`: sysinfo, as before (development only).
#[cfg(not(target_os = "linux"))]
fn list_processes(_known: &HashMap<u32, String>) -> HashMap<u32, String> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    sys.processes()
        .iter()
        .filter(|(_, p)| p.thread_kind().is_none())
        .map(|(pid, p)| (pid.as_u32(), p.name().to_string_lossy().to_string()))
        .collect()
}

/// What changed between two looks: the pids that appeared (with their names) and those that went.
fn diff(known: &HashMap<u32, String>, current: &HashMap<u32, String>) -> (Vec<(u32, String)>, Vec<(u32, String)>) {
    let mut started: Vec<(u32, String)> = current.iter().filter(|(p, _)| !known.contains_key(p)).map(|(p, n)| (*p, n.clone())).collect();
    let mut stopped: Vec<(u32, String)> = known.iter().filter(|(p, _)| !current.contains_key(p)).map(|(p, n)| (*p, n.clone())).collect();
    started.sort();
    stopped.sort();
    (started, stopped)
}

/// Main loop for the process/resource monitor thread.
/// Polls every `process_secs` for process changes, every `resource_secs` for CPU/RAM/disk.
pub fn run_process_monitor(tx: Sender<SystemEvent>, process_secs: u64, resource_secs: u64) {
    let mut sys = System::new();
    // Initial snapshot — record all currently running processes.
    let mut known_pids = list_processes(&HashMap::new());
    sys.refresh_cpu_usage();

    let mut tick: u64 = 0;
    let sleep_secs = gcd(process_secs, resource_secs);

    loop {
        std::thread::sleep(std::time::Duration::from_secs(sleep_secs));
        tick += sleep_secs;

        // Process diff
        if tick % process_secs == 0 {
            let current = list_processes(&known_pids);
            let (started, stopped) = diff(&known_pids, &current);
            for (pid, name) in started {
                // A process first seen between two looks has used no CPU the monitor has measured.
                let _ = tx.send(SystemEvent::ProcessStarted { name, pid, cpu_percent: 0.0 });
            }
            for (pid, name) in stopped {
                let _ = tx.send(SystemEvent::ProcessStopped { name, pid, exit_code: None });
            }
            known_pids = current;
        }

        // Resource pressure
        if tick % resource_secs == 0 {
            sys.refresh_cpu_usage();
            sys.refresh_memory();

            // CPU
            let cpu_usage = sys.global_cpu_usage();
            let _ = tx.send(SystemEvent::CpuPressure {
                usage_percent: cpu_usage,
            });

            // Memory
            let total = sys.total_memory();
            let available = sys.available_memory();
            let free = sys.free_memory();
            let used = total.saturating_sub(available);
            // cached/buffers = available - free (pages reclaimable by kernel)
            let cached = available.saturating_sub(free);
            let _ = tx.send(SystemEvent::MemoryPressure {
                used_bytes: used,
                total_bytes: total,
                cached_bytes: cached,
                free_bytes: free,
                swap_used_bytes: sys.used_swap(),
                swap_total_bytes: sys.total_swap(),
            });

            // Disk (root mount)
            let disks = Disks::new_with_refreshed_list();
            for disk in &disks {
                let mount = disk.mount_point().to_string_lossy().to_string();
                if mount == "/" {
                    let _ = tx.send(SystemEvent::DiskPressure {
                        mount_point: mount,
                        available_bytes: disk.available_space(),
                        total_bytes: disk.total_space(),
                    });
                    break;
                }
            }
        }
    }
}

/// Greatest common divisor (for computing the sleep interval).
fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(v: &[(u32, &str)]) -> HashMap<u32, String> {
        v.iter().map(|(p, n)| (*p, n.to_string())).collect()
    }

    #[test]
    fn a_look_that_changed_nothing_says_nothing() {
        let a = m(&[(1, "init"), (7, "pi")]);
        assert_eq!(diff(&a, &a), (vec![], vec![]));
    }

    #[test]
    fn a_new_pid_started_and_a_missing_one_stopped() {
        let (started, stopped) = diff(&m(&[(1, "init"), (7, "pi")]), &m(&[(1, "init"), (9, "notes")]));
        assert_eq!(started, vec![(9, "notes".to_string())]);
        assert_eq!(stopped, vec![(7, "pi".to_string())]);
    }

    /// The look at `/proc` lists processes only: this process is in it, none of its threads is.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_listing_has_processes_not_threads_and_keeps_the_names_it_knew() {
        let me = std::process::id();
        let helper = std::thread::spawn(|| std::thread::sleep(std::time::Duration::from_millis(300)));
        let listed = list_processes(&HashMap::new());
        assert!(listed.contains_key(&me), "this process is listed");
        let tid_only = std::fs::read_dir("/proc/self/task").unwrap().flatten().filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok()).find(|t| *t != me);
        if let Some(t) = tid_only {
            assert!(!listed.contains_key(&t), "a thread of this process is not a process");
        }
        let kept = list_processes(&m(&[(me, "kept-name")]));
        assert_eq!(kept.get(&me).map(String::as_str), Some("kept-name"), "a known pid is not read again");
        let _ = helper.join();
    }
}
