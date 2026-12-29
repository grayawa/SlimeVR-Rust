use clap::Parser;
use std::{error::Error, path::PathBuf};

/// Compare four rotation filters on a journal or the built-in six-tracker motion.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// UDP journal from slimevr-server listen --record with pose solving enabled.
    file: Option<PathBuf>,
    /// Initial pose settings for journals without an embedded configuration.
    #[arg(long, requires = "file")]
    config: Option<PathBuf>,
    /// Common strength in 0..=1 for all four runs.
    #[arg(long, default_value_t = 0.2)]
    amount: f32,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    let report =
        slimevr_benchmark::compare(args.file.as_deref(), args.config.as_deref(), args.amount)?;
    println!("{report}");
    Ok(())
}
