use std::process::ExitCode;

use clap::Parser;
use cmdbox::app;
use cmdbox::cli::Cli;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match app::dispatch(cli) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::from(1)
        }
    }
}
