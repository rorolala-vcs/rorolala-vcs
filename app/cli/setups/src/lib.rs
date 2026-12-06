#![doc = include_str!("../README.md")]
#![deny(missing_docs)]
#![deny(warnings)]
#![deny(rust_2018_idioms)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]

// The store warnings this crate prints are keys in the command line's own catalogue, and `t!`
// resolves through a macro this crate has to generate for itself. Loading the same files keeps one
// catalogue rather than a second copy of the wording.
rust_i18n::i18n!("../rola/i18n", fallback = "en");

use mingling::{ProgramCollect, setup::ProgramSetup};

mod colorize;
mod concurrency_flag;
mod default;
mod force_flag;
mod format;
mod global_flag;
mod language;
mod logging;
mod no_pager_flag;
mod offline_flag;
mod progress;
mod storage;
mod vault;
mod vcs;
mod workspace;

pub use colorize::*;
pub use concurrency_flag::*;
pub use default::*;
pub use force_flag::*;
pub use format::*;
pub use global_flag::*;
pub use language::*;
pub use logging::*;
pub use no_pager_flag::*;
pub use offline_flag::*;
pub use progress::*;
pub use storage::*;
pub use vault::*;
pub use vcs::*;
pub use workspace::*;

/// Shared setup for Rorolala's command-line programs.
///
/// Registers the resources, global flags and hooks common to every program.
/// Commands are deliberately not registered here: `gen_program!()` collects
/// commands per crate, so a command must be declared in the crate that binds it.
///
/// The setups that shape the output, the language it is written in, how it is drawn and how
/// it reports what it is doing, come first, so that everything registered after them is
/// spoken, rendered and reported the way the run asked for.
///
/// Logging comes after colour: the theme and `--no-color` are settled by then, so a log line
/// knows whether it is drawn painted before the first line is written.
pub struct RorolalaSetup;

impl<ThisProgram> ProgramSetup<ThisProgram> for RorolalaSetup
where
    ThisProgram: ProgramCollect<Enum = ThisProgram>,
{
    fn setup(self, program: &mut mingling::Program<ThisProgram>) {
        program.with_setup(LanguageSetup);
        program.with_setup(ColorizeSetup);
        program.with_setup(EnvLoggerSetup);
        program.with_setup(ProgressSetup);
        program.with_setup(GlobalFlagSetup);
        program.with_setup(ForceFlagSetup);
        program.with_setup(OfflineFlagSetup);
        program.with_setup(ConcurrencySetup);
        program.with_setup(NoPagerFlagSetup);
        program.with_setup(VaultSetup);
        program.with_setup(WorkspaceSetup);
        program.with_setup(RorolalaStorageSetup);
        program.with_setup(VCSSetup);
    }
}
