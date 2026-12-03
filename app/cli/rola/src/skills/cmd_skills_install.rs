//! The `rola skills install` command: write the skills this build carries into the user's own
//! skill directory.
//!
//! Every skill this program ships is installed, so the run names nothing. A skill directory that is
//! already there is replaced whole, which is what keeps an older version's files from lingering
//! beside this version's.

use mingling::{
    Grouped, StructuralData, Suggest,
    macros::{
        buffer, chain, command, completion, help, metadata, r_eprintln, r_println, renderer,
        suggest,
    },
    metadata::Description,
    res::ResExitCode,
};
use rorolala_utils_cli_theme::trd;
use rust_i18n::t;
use serde::Serialize;

use crate::Next;
use crate::exit_codes::EC_HELP;
use crate::format::ResFormat;
use crate::skills::{ErrorSkillsNoDir, SkillInstall, install_into, target};

#[help(buffer)]
pub fn help_skills_install(_: EntrySkillsInstall, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("skills_install.help"),
            "rola skills"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntrySkillsInstall)]
pub fn desc_skills_install() -> Description {
    t!("skills_install.description").to_string().into()
}

/// Completes what `rola skills install` can be given next.
///
/// The command names nothing, so there is nothing to offer.
#[completion(EntrySkillsInstall)]
pub fn complete_skills_install() -> Suggest {
    suggest!()
}

/// Installs the user-level skills this program ships
///
/// Every skill this build carries is written under `~/.agents/skills`, one directory per skill. A
/// skill directory that is already there is replaced whole.
///
/// # Errors
///
/// Renders [`ErrorSkillsNoDir`] when the user's home directory cannot be found, and
/// [`ErrorSkillsFailed`](crate::skills::ErrorSkillsFailed) when a skill cannot be written.
#[command(node = "skills.install")]
pub fn skills_install() -> StateSkillsInstall {
    StateSkillsInstall
}

/// The state an install starts in: nothing to name.
#[derive(Grouped)]
pub struct StateSkillsInstall;

#[chain]
pub fn handle_skills_install(_: StateSkillsInstall) -> Next {
    let Some(root) = target() else {
        return ErrorSkillsNoDir.into();
    };

    match install_into(&root) {
        Ok(installed) => ResultSkillsInstall {
            skills: installed.into_iter().map(SkillInstallRecord::of).collect(),
        }
        .into(),
        Err(error) => error.into(),
    }
}

/// Result: the skills this build carries were installed.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultSkillsInstall {
    /// The skills that were installed.
    pub(crate) skills: Vec<SkillInstallRecord>,
}

/// One skill that was installed.
#[derive(StructuralData, Serialize, Grouped)]
pub struct SkillInstallRecord {
    /// The skill's name.
    pub(crate) name: String,
    /// The directory the skill was written into.
    pub(crate) path: String,
    /// How many files the skill is made of.
    pub(crate) files: usize,
}

impl SkillInstallRecord {
    /// The record of one skill that was written.
    fn of(skill: SkillInstall) -> Self {
        Self {
            name: skill.name,
            path: skill.path.display().to_string(),
            files: skill.files,
        }
    }
}

#[renderer(buffer)]
pub fn render_result_skills_install(result: ResultSkillsInstall, format: &ResFormat) {
    if format.is_structured() {
        return mingling::RenderResult::default();
    }

    for skill in result.skills {
        r_println!(
            "{}",
            t!(
                "skills_install.installed",
                name = skill.name,
                path = skill.path
            )
        );
    }
}
