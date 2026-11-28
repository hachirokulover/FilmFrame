mod batch;
mod color;
mod geometry;
mod gpu;
mod input;
mod preview;
mod ui;

use anyhow::Result;
use clap::Parser;

fn main() -> Result<()> {
    let cli = batch::Cli::parse();
    match cli.command {
        Some(batch::Command::Batch(args)) => batch::run_cli(args),
        None => ui::run(),
    }
}
