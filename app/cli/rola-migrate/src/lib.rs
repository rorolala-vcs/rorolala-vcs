#![doc = include_str!("../README.md")]
#![deny(missing_docs)]
#![deny(warnings)]
#![deny(rust_2018_idioms)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]

rust_i18n::i18n!("i18n", fallback = "en");

mod registry;

use std::env;
use std::process::ExitCode;

use arg_picker::consts::UNMATCHED;
use arg_picker::value::Flag;
use arg_picker::{Picker, PickerArg};
use rust_i18n::{set_locale, t};

/// The tools this build carries, one file each.
///
/// Which files there are is written down by `build.rs`, in the generated `registry`, so adding a
/// tool is adding a file and nothing else.
pub mod tools;

pub use registry::TOOLS;

/// The flag that asks what this program carries.
///
/// It is this program's only word of its own. Built through the constructor rather than with `arg!`,
/// because the macro resolves its paths through whichever crate `arg-picker` was compiled for, and
/// in a whole-workspace build that is mingling, which this program does not depend on.
const HELP_ARG: PickerArg<'static, Flag> = PickerArg::new(&["help"], Some('h'), false);

/// What a run ends with when the tool did what it was asked.
pub const SUCCESS: u8 = 0;

/// What a run ends with when the tool ran and did not finish.
pub const FAILURE: u8 = 1;

/// What a run ends with when the words named no tool this build carries.
pub const USAGE: u8 = 2;

/// The environment variables consulted, in order, when a run names no language.
///
/// The first one set wins. `ROLA_LANG` is the project's own; `APP_LANG` and `LANG` are the
/// conventions a container and a shell already carry.
const LANGUAGE_ENV_VARS: &[&str] = &["ROLA_LANG", "APP_LANG", "LANG"];

/// The language a run speaks when nothing names one.
const FALLBACK_LANGUAGE: &str = "en";

/// One migration tool of this build.
///
/// A tool is a file under `src/tools` that declares [`Tool::run`]'s function, and the three things
/// here are what the build reads off it: the file's name, the first line of its doc, and the entry
/// itself.
pub struct Tool {
    /// The word a run reaches it by: its file's name in kebab case, `tree_bumper` is
    /// `tree-bumper`.
    pub name: &'static str,

    /// What it migrates, one line, from the first line of its entry's doc.
    pub about: &'static str,

    /// What it does with the words written after its name.
    pub run: fn(&[String]) -> ExitCode,
}

/// Runs the program on the words written after its name.
///
/// The program understands one word itself, the flag that asks what it carries; every other word
/// belongs to a tool. The first word left names a tool, and what follows it is handed over as it was
/// written, so a flag is the tool's to read rather than this program's to know.
#[must_use = "the exit code is what the program ends with"]
pub fn main_entry(args: Vec<String>) -> ExitCode {
    set_locale(&language());

    let (help, rest) = Picker::<'_, ()>::from(args)
        .pick_or_default(HELP_ARG)
        .pick(&UNMATCHED)
        // UNWRAP: neither pick can fail: one has a default for a run that left it out, and the other
        // takes whatever is left, so the pair is answered for every run.
        .unwrap();

    let mut words: Vec<String> = rest.into_iter().map(|entry| entry.raw).collect();

    let Some(name) = words.first().cloned() else {
        return listing();
    };

    let Some(tool) = find(&name) else {
        return unknown(&name);
    };

    let mut own = words.split_off(1);

    // The flag was taken out of the words this program parsed, so it is put back where the tool
    // reads its own: a tool answers the help asked of it, not this program.
    if matches!(help, Flag::Active) {
        own.insert(0, "--help".to_owned());
    }

    (tool.run)(&own)
}

/// The tool `name` names, when this build carries it.
fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.name == name)
}

/// What this build carries, and how a tool is reached.
fn listing() -> ExitCode {
    println!("{}", t!("migrate.usage").trim_end());
    println!();
    println!("{}", t!("migrate.tools").trim());

    if TOOLS.is_empty() {
        println!("  {}", t!("migrate.none").trim());
    } else {
        let width = TOOLS
            .iter()
            .map(|tool| tool.name.len())
            .max()
            .unwrap_or_default();

        for tool in TOOLS {
            println!("  {:width$}  {}", tool.name, tool.about);
        }
    }

    ExitCode::from(SUCCESS)
}

/// The answer to a word that names no tool of this build.
fn unknown(name: &str) -> ExitCode {
    eprintln!("{}", t!("migrate.unknown", name = name).trim());
    eprintln!("{}", t!("migrate.unknown_help").trim());

    ExitCode::from(USAGE)
}

/// The language a run speaks: the environment's, or the fallback.
fn language() -> String {
    LANGUAGE_ENV_VARS
        .iter()
        .find_map(|name| env::var(name).ok())
        .filter(|language| !language.is_empty())
        .map_or_else(
            || FALLBACK_LANGUAGE.to_owned(),
            |language| locale_of(&language),
        )
}

/// An environment value as a locale rust-i18n knows.
///
/// `LANG` and friends carry an encoding suffix and spell the territory with an underscore,
/// `zh_CN.UTF-8`, and neither belongs in a locale name, so they become `zh-CN`. A value already in
/// that shape passes through unchanged.
fn locale_of(value: &str) -> String {
    value.split('.').next().unwrap_or(value).replace('_', "-")
}

#[cfg(test)]
mod tests {
    use super::{FALLBACK_LANGUAGE, find, locale_of};

    #[test]
    fn a_locale_drops_the_encoding_and_speaks_with_a_hyphen() {
        assert_eq!(locale_of("zh_CN.UTF-8"), "zh-CN");
        assert_eq!(locale_of("en_US.utf8"), "en-US");
        assert_eq!(locale_of("en-GB"), "en-GB");
        assert_eq!(locale_of(FALLBACK_LANGUAGE), FALLBACK_LANGUAGE);
    }

    #[test]
    fn a_word_that_names_no_tool_is_found_to_name_none() {
        assert!(find("no-tool-of-this-build").is_none());
        assert!(find("").is_none());
    }
}
