mod alpm;
mod app;
mod aur;
mod bundles;
mod cli;
mod config;
mod desktop;
mod diagnostics;
mod launcher;
mod manifest;
mod omarchy;
mod term;
mod time;
mod txn;
mod ui;
mod which;
mod xdg;

use clap::Parser;

fn main() -> anyhow::Result<std::process::ExitCode> {
    let cli = cli::Cli::parse();
    cli::run(cli)
}
