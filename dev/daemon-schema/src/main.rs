//! Command line for the daemon preference table generator.
//!
//! It takes the workspace root, defaulting to the directory it is run in, and writes the two
//! headers the windows over the daemon include. `cargo dev daemon-gui` runs the same library
//! before it builds a window, so the headers a person runs with are the ones the build produced.

#![deny(warnings)]
#![deny(rust_2018_idioms)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]

use std::path::PathBuf;
use std::process::ExitCode;

use rorolala_dev_daemon_schema::generate;

/// Runs the generator over the workspace root it is given.
fn main() -> ExitCode {
    let root = std::env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("."), PathBuf::from);

    match generate(&root) {
        Ok(()) => {
            println!("Wrote the preference tables under {}", root.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
