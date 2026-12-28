//! `boot-key` — the part of the one-password start that runs in the initramfs (#2065).
//!
//!   boot-key -- <prompt command…>   start the prompt, pass what it printed on unchanged, exit with its
//!                                   code; then leave a child that derives the vault's key from the bytes
//!   boot-key --peer <pid>           for `consume`: is the other end of standard input that process, alive?
//!
//! The disk always opens without it: see `relay` for what is bounded and what the mark says.

mod child;
mod fault;
mod paths;
mod peer;
mod relay;
mod sys;

use std::ffi::OsString;

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let code = match args.first().and_then(|a| a.to_str()) {
        Some("--peer") if args.len() == 2 => peer::run(&args[1]),
        Some("--") if args.len() >= 2 => relay::run(&args[1..]),
        _ => 2,
    };
    std::process::exit(code);
}
