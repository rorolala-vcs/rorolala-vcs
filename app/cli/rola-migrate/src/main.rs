//! The program: what `rola migrate` starts, and nothing else.
//!
//! A migration is a tool of the library beside this file, so the program names none of them. What it
//! does is read the words and hand them to the tool they name, see [`rola_migrate::main_entry`].

#![deny(missing_docs)]
#![deny(warnings)]
#![deny(rust_2018_idioms)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]

use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    rola_migrate::main_entry(env::args().skip(1).collect())
}
