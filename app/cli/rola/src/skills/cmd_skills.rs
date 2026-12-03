//! The `rola skills` namespace: the user-level skills this program ships.
//!
//! `skills` is a namespace rather than one thing to do: one command installs the skills into the
//! user's own directory, another removes them. Each is therefore two words deep, `skills install`
//! for one, so that adding a third is adding another word rather than reshaping this one.
//!
//! Reaching `skills` with none of those words is a question about the namespace rather than about
//! one of its commands, so it is answered with what the namespace holds, see [`handle_skills`], and
//! the same words answer `rola skills -h`.

use mingling::{
    Grouped,
    macros::{buffer, chain, dispatcher, help, metadata, r_eprintln, renderer},
    metadata::Description,
    res::ResExitCode,
};
use rorolala_utils_cli_theme::trd;
use rust_i18n::t;

use crate::Next;
use crate::exit_codes::EC_HELP;

dispatcher!("skills", EntrySkills);

#[help(buffer)]
pub fn help_skills(_: EntrySkills, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("skills.help"), "rola")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntrySkills)]
pub fn desc_skills() -> Description {
    t!("skills.description").to_string().into()
}

/// Names what `skills` holds.
///
/// A command the namespace has is matched before this is reached, so what arrives here is a run
/// that named none of them, or one it does not have. Either is a question about the namespace
/// rather than about a command of it, and both are answered the way [`help_skills`] answers.
#[chain]
pub fn handle_skills(_: EntrySkills) -> Next {
    ResultSkillsHelp.into()
}

/// Result: what `skills` holds was named.
///
/// The same answer [`help_skills`] gives, since a run that reached `skills` with nothing and a run
/// that asked it for help are asking the same thing. What it says is written out twice rather than
/// shared, because what puts it on the screen, `r_eprintln!`, is a buffer only the attributes open.
#[derive(Grouped)]
pub struct ResultSkillsHelp;

#[renderer(buffer)]
pub fn render_result_skills_help(_: ResultSkillsHelp, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("skills.help"), "rola")).trim()
    );
    ec.exit_code = EC_HELP;
}
