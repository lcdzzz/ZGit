#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

include!(concat!(env!("OUT_DIR"), "/messages.rs"));
mod actions;
mod alignment;
mod batch;
mod blocks;
mod diff;
mod git;
mod graph;
mod inspect;
mod ipc;
mod memory;
mod merge;
mod platform;
use platform::panel;
mod rebase;
mod ui;
mod watch;
mod workflow;

fn main() {
    if std::env::var_os("ZGIT_SESSION").is_some() {
        if ipc::helper().is_err() {
            std::process::exit(1)
        }
        return;
    }
    ui::run()
}

#[cfg(test)]
mod tests;
