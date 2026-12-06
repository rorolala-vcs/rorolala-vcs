#![doc = include_str!("../README.md")]
#![deny(missing_docs)]
#![deny(warnings)]
#![deny(rust_2018_idioms)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]
// mingling's macros expand the program's entries and chain functions, and the expansion does not
// carry the `const` a hand-written item would; `missing_const_for_fn` fires on the generated items,
// which cannot carry an allow of their own. The allow has to be this wide for that reason.
#![allow(clippy::missing_const_for_fn)]

rust_i18n::i18n!("i18n", fallback = "en");

use std::collections::BTreeSet;

use log::{debug, info};
use mingling::{
    hook::ProgramHook,
    macros::{buffer, gen_program, help, r_eprintln, renderer},
    res::ResExitCode,
    setup::ConfirmSetup,
};
use rorolala_cli_setups::{RorolalaDefaultSetup, RorolalaSetup};
use rorolala_utils_cli_theme::{err_line, help_line, trd};
use rust_i18n::t;

mod account;
mod address;
mod cancel;
mod cmd_account;
mod cmd_align;
mod cmd_bind;
mod cmd_bring;
mod cmd_collapse;
mod cmd_create;
mod cmd_cut;
mod cmd_desktop;
mod cmd_docs;
mod cmd_entries;
mod cmd_explain;
mod cmd_fetch;
mod cmd_fs_ops;
mod cmd_fsck;
mod cmd_init;
mod cmd_opslog;
mod cmd_ownership;
mod cmd_pack;
mod cmd_renderer_probe;
mod cmd_retrack;
mod cmd_status;
mod cmd_support;
mod cmd_sync;
mod cmd_track;
mod cmd_tweak;
mod cmd_undo;
mod cmd_version;
mod complete;
mod editor;
mod error;
mod exit_codes;
mod external;
mod failure;
mod fetch;
mod format;
mod graph;
mod hash;
mod help;
mod ignore;
mod inv_idx;
mod key;
mod keys;
mod lastec;
mod layout;
mod pager;
mod progress;
mod rebuild;
mod skills;
mod storage;
mod sync;
mod table;
mod tree;
mod unmatched;
mod user;
mod vault;
mod vcs_index;

use crate::account::CurrentAccountSetup;
use crate::address::AddressHistorySetup;
use crate::cmd_version::VERSION_NODE;
use crate::editor::EditorSetup;
use crate::exit_codes::{EC_HELP, EC_UNKNOWN_COMMAND};
use crate::format::FormatSetup;
use crate::lastec::LastExitCodeRecordSetup;
use crate::pager::PagerSetup;
use crate::rebuild::RebuildSetup;
use crate::vcs_index::cmd_vcs_index_lookback::LookbackSetup;

/// How far a mistyped word may be from a command and still be offered as one it may have
/// meant.
const MAX_EDITS: usize = 2;

/// How many commands a mistyped word is offered at most.
///
/// A guess is only worth making while it is worth reading: past a few, the reader is being
/// shown the program's commands rather than their own mistake.
const MAX_GUESSES: usize = 3;

fn main() {
    restore_default_sigpipe();

    // A console that will not take VT output would show the escape sequences rather than colour, so
    // the colour is dropped instead of the run: the program's output is the contract, not its palette.
    #[cfg(windows)]
    if colored::control::set_virtual_terminal(true).is_err() {
        rorolala_utils_cli_theme::set_enabled(false);
    }

    let mut program = ThisProgram::new();
    program.with_setup(RorolalaDefaultSetup);
    program.with_setup(RorolalaSetup);
    program.with_setup(PagerSetup);
    program.with_setup(RebuildSetup);
    program.with_setup(AddressHistorySetup);
    program.with_setup(CurrentAccountSetup);
    program.with_setup(LastExitCodeRecordSetup);
    program.with_setup(ConfirmSetup);
    program.with_setup(FormatSetup::human_default(
        t!("format.conflict_json").to_string(),
    ));
    program.with_setup(LookbackSetup);
    program.with_setup(EditorSetup);

    info!(target: "rola", "rola {} starting", env!("CARGO_PKG_VERSION"));

    // `-V` and `--version` are not commands, but what they ask for is what a command's result is
    // drawn by: the request is rewritten to the node the version output lives on, and dispatched
    // like any other, so `--json` and every other output setting apply to it as they do to the
    // rest. Only the first word is read, a command that happens to take a `-V` of its own keeps
    // it, and `-v` is left alone: it is the short name of `--vault`.
    program.with_hook(ProgramHook::empty().on_pre_dispatch(|info| {
        debug!(
            target: "rola",
            "dispatching {:?} with {} arguments",
            info.arguments.first(),
            info.arguments.len().saturating_sub(1)
        );
        if info
            .arguments
            .first()
            .is_some_and(|word| asks_for_version(word))
        {
            info.arguments.clear();
            info.arguments.push(VERSION_NODE.to_owned());
        }
    }));

    // A word that names no command of this program may name a program beside it, `rola daemon` is
    // `rola-daemon`, and the run is that program's from there. Registered after the version
    // request is rewritten, so what this reads is the words a run is matched by; it is the last
    // thing asked before the words are matched, which is where a word no command answers to is
    // still the run's to change.
    program.with_hook(external::hook());

    program.exec_and_exit();
}

/// Asks the kernel to kill the process on `SIGPIPE`, the way a Unix filter is expected to die.
///
/// Rust starts every process with `SIGPIPE` ignored, so a write to a pipe whose reader has gone,
/// `rola ... | head`, or any program that stops reading early, returns `EPIPE` instead. The
/// output helpers then treat that as a failure and panic, printing a backtrace over the very
/// output the reader was consuming. Dying on the signal is what every other Unix tool does, and
/// it leaves the exit status a pipe expects instead of a panic.
#[cfg(unix)]
fn restore_default_sigpipe() {
    // SAFETY: single-threaded at this point, and the call only resets `SIGPIPE` to the
    // disposition a fresh process already carries; it installs no handler of our own.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

/// Leaves the process as it is: Windows has no `SIGPIPE`, and a broken pipe is reported to the
/// write itself rather than delivered as a signal.
#[cfg(not(unix))]
fn restore_default_sigpipe() {}

/// Whether `word` asks for the version.
fn asks_for_version(word: &str) -> bool {
    matches!(word, "-V" | "--version")
}

/// Prints the help a run asks for.
///
/// `-h` and `--help` are taken out of the arguments before a command is dispatched, and what they
/// ask for is this: the whole of what the program can do.
///
/// A run that named a program beside this one is the exception: `rola daemon --help` is a question
/// about the daemon, which is the only thing that can answer it, so the question is handed over and
/// this program says nothing (see [`external::tell_help`]).
#[help(buffer)]
pub(crate) fn help_rola(args: EntryFallback, ec: &mut ResExitCode) {
    // The program's help is the program's to give, so a run that named one is answered by it and
    // this program's own help is not written over the top of it.
    if !external::tell_help(&args.0, ec) {
        r_eprintln!("{}", trd!(crate::help::render(&t!("rola.help"), "")).trim());
        ec.exit_code = EC_HELP;
    }
}

/// Reports a run whose arguments named no command the program has.
///
/// A run that named nothing asked for nothing in particular, so it is greeted and pointed at the
/// help rather than shown the help itself. One that named something is told there is no such
/// command, and offered the ones it may have meant: a mistyped command costs one word to try
/// again with, so guessing at it is worth more than a list is.
#[renderer(buffer)]
pub(crate) fn render_fallback(args: EntryFallback, ec: &mut ResExitCode) {
    // Naming nothing is not a mistake to report, so it is a greeting and a way onward rather
    // than a command's failure, and nothing else is said after it.
    if args.is_empty() {
        r_eprintln!("{}", trd!(t!("rola.welcome")).trim());
        ec.exit_code = EC_HELP;
    } else {
        // What was typed is reported as it was typed; a command, though, is named by the
        // first word, which is the one that failed to match.
        let typed = args.join(" ");
        let mistyped = args.first().map_or("", String::as_str);

        r_eprintln!(
            "{}",
            err_line!(t!("rola.err_unknown_command", command = typed).trim())
        );

        let guessed = similar_commands(mistyped, &commands());
        if guessed.is_empty() {
            r_eprintln!("{}", help_line!(t!("rola.err_unknown_command_help").trim()));
        } else {
            // The guesses are what could have been typed instead, so they are named the way
            // they would be written: the words themselves are the program's, not English.
            let offered = guessed.join(", ");

            r_eprintln!(
                "{}",
                help_line!(t!("rola.err_unknown_command_similar", commands = offered).trim())
            );
        }

        ec.exit_code = EC_UNKNOWN_COMMAND;
    }
}

/// Each command the program has, by the name it is reached by.
///
/// The names are the program's own, so they are what could have been typed: a node the
/// program keeps to itself is not read at all, and a command with subcommands is reached by
/// the first word of its path, which is the word that has to match.
///
/// Read by what guesses at a mistyped command, and by the handing over of a word to a program
/// beside this one, which is what tells a word that is a mistake from one that is another
/// program's name (see [`external`]).
pub(crate) fn commands() -> Vec<String> {
    ThisProgram::this()
        .get_nodes()
        .into_iter()
        .filter(|(node, _)| !node.is_empty() && !node.starts_with('_'))
        .filter(|(node, _)| {
            cfg!(feature = "develop") || !node.starts_with(cmd_renderer_probe::NODE)
        })
        .filter_map(|(node, _)| node.split(' ').next().map(str::to_string))
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect()
}

/// The commands a mistyped word may have meant, nearest first.
///
/// At most [`MAX_GUESSES`] of them, since a longer list is the program's commands rather than
/// a guess at what was meant.
fn similar_commands(mistyped: &str, commands: &[String]) -> Vec<String> {
    let mut close: Vec<(usize, String)> = commands
        .iter()
        .filter_map(|command| closeness(mistyped, command).map(|edits| (edits, command.clone())))
        .collect();

    // Nearest first, and in name order between the equally near, which is what a reader
    // comparing two guesses wants.
    close.sort();
    close.truncate(MAX_GUESSES);

    close.into_iter().map(|(_, command)| command).collect()
}

/// How many edits separate `mistyped` from naming `command`, when it is close enough to be
/// worth offering.
///
/// A word that spells the start of a command is not a mistake but half of one, so a prefix
/// counts however much longer the command is; anything else has to be within [`MAX_EDITS`]
/// edits of it, which is what a typo is.
fn closeness(mistyped: &str, command: &str) -> Option<usize> {
    if mistyped.is_empty() {
        return None;
    }

    if command.starts_with(mistyped) || mistyped.starts_with(command) {
        return Some(0);
    }

    let edits = edit_distance(mistyped, command);
    (edits <= MAX_EDITS).then_some(edits)
}

/// How many single-character edits turn `left` into `right`.
///
/// The number of edits is what a typo costs to fix: a character added, dropped or changed is
/// one each, so a word one edit away is one keystroke from what was meant.
fn edit_distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();

    for (row, left_char) in left.chars().enumerate() {
        let mut current = Vec::with_capacity(right.len() + 1);
        current.push(row + 1);

        for (column, right_char) in right.iter().enumerate() {
            let changed = previous[column] + usize::from(left_char != *right_char);
            let added = current[column] + 1;
            let dropped = previous[column + 1] + 1;

            current.push(changed.min(added).min(dropped));
        }

        previous = current;
    }

    previous[right.len()]
}

#[cfg(test)]
mod tests {
    use super::{closeness, edit_distance, similar_commands};

    /// The commands a run can name, as a program would list them.
    fn commands() -> Vec<String> {
        ["account", "create", "init", "key", "vault"]
            .map(str::to_string)
            .to_vec()
    }

    #[test]
    fn an_edit_is_a_character_added_dropped_or_changed() {
        assert_eq!(edit_distance("vault", "vault"), 0);
        assert_eq!(edit_distance("vnult", "vault"), 1);
        assert_eq!(edit_distance("vaultt", "vault"), 1);
        assert_eq!(edit_distance("vault", ""), 5);
    }

    #[test]
    fn a_half_typed_command_is_offered_and_so_is_a_typo() {
        // Half of a word is not a mistake: it is the command, typed so far.
        assert_eq!(closeness("v", "vault"), Some(0));
        assert_eq!(closeness("acc", "account"), Some(0));

        // A typo is measured by what it costs to fix.
        assert_eq!(closeness("vnult", "vault"), Some(1));
        assert_eq!(closeness("it", "init"), Some(2));

        // A word that resembles none of them is not guessed at, and naming nothing is not
        // offered anything.
        assert_eq!(closeness("bogus", "vault"), None);
        assert_eq!(closeness("", "vault"), None);
    }

    #[test]
    fn a_mistyped_command_is_answered_with_the_ones_nearest_it() {
        assert_eq!(similar_commands("vnult", &commands()), ["vault"]);
        assert_eq!(similar_commands("bogus", &commands()), Vec::<String>::new());

        // Half of one command spells no other, so it is the only guess.
        assert_eq!(similar_commands("v", &commands()), ["vault"]);

        // Equally near guesses are given in name order, and there are only ever a few.
        let many: Vec<String> = ["aac", "aad", "aaa", "aab"].map(str::to_string).to_vec();
        assert_eq!(similar_commands("aax", &many), ["aaa", "aab", "aac"]);
    }
}

gen_program!();
