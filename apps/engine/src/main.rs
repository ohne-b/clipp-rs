#![windows_subsystem = "windows"]

mod capture;
mod discord;
mod ipc;
#[cfg(target_os = "linux")]
mod linux;
mod media_process;
mod runtime;
mod storage;
mod tray;
mod updates;
mod work;

use anyhow::{Result, ensure};
use std::fs;

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(first) = args.first() {
        if first == "--update-public-key" && args.len() == 1 {
            return updates::print_public_key();
        }
        #[cfg(windows)]
        if first == "--update-helper" && args.len() == 3 {
            return updates::run_helper(
                args[1].to_str().unwrap_or_default(),
                args[2].to_str().unwrap_or_default(),
            );
        }
        #[cfg(windows)]
        if first == "--capture-worker" {
            return capture::worker(&args[1..]);
        }
        if first == "--command" || first == "--command-file" {
            return ipc::client(&args);
        }
        ensure!(
            args.len() == 1 && first == "--background",
            "Unknown engine arguments"
        );
    }
    runtime::run()
}

fn main() {
    if let Err(e) = run() {
        let text = format!("{e:#}");
        eprintln!("{text}");
        if !std::env::args_os().skip(1).any(|s| {
            s == "--command"
                || s == "--command-file"
                || s == "--capture-worker"
                || s == "--update-helper"
                || s == "--update-public-key"
        }) && let Ok(root) = storage::data_root()
        {
            let _ = fs::write(root.join("startup-error.txt"), text);
        }
        std::process::exit(1)
    }
}
