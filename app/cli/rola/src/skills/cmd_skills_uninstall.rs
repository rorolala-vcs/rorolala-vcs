//! The `rola skills uninstall` command: remove the skills this build carries from the user's own
//! skill directory.
//!
//! Only the directories this build ships are touched, so another skill under the same user
//! directory is left where it is. A skill that is already gone is reported and not treated as a
//! failure, so a run that uninstalls twice ends cleanly.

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
use crate::skills::{ErrorSkillsNoDir, SkillUninstall, target, uninstall_from};

#[help(buffer)]
pub fn help_skills_uninstall(_: EntrySkillsUninstall, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("skills_uninstall.help"),
            "rola skills"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntrySkillsUninstall)]
pub fn desc_skills_uninstall() -> Description {
    t!("skills_uninstall.description").to_string().into()
}

/// Completes what `rola skills uninstall` can be given next.
///
/// The command names nothing, so there is nothing to offer.
#[completion(EntrySkillsUninstall)]
pub fn complete_skills_uninstall() -> Suggest {
    suggest!()
}

/// Removes the user-level skills this program ships
///
/// Every skill this build carries is removed from `~/.agents/skills`. Only the directories this
/// build ships are touched, and a skill that is already gone is reported rather than treated as a
/// failure.
///
/// # Errors
///
/// Renders [`ErrorSkillsNoDir`] when the user's home directory cannot be found, and
/// [`ErrorSkillsFailed`](crate::skills::ErrorSkillsFailed) when a skill cannot be removed.
#[command(node = "skills.uninstall")]
pub fn skills_uninstall() -> StateSkillsUninstall {
    StateSkillsUninstall
}

/// The state an uninstall starts in: nothing to name.
#[derive(Grouped)]
pub struct StateSkillsUninstall;

#[chain]
pub fn handle_skills_uninstall(_: StateSkillsUninstall) -> Next {
    let Some(root) = target() else {
        return ErrorSkillsNoDir.into();
    };

    match uninstall_from(&root) {
        Ok(uninstalled) => ResultSkillsUninstall {
            skills: uninstalled
                .into_iter()
                .map(SkillUninstallRecord::of)
                .collect(),
        }
        .into(),
        Err(error) => error.into(),
    }
}

/// Result: the skills this build carries were looked for and removed.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultSkillsUninstall {
    /// The skills that were looked for.
    pub(crate) skills: Vec<SkillUninstallRecord>,
}

/// One skill that was looked for.
#[derive(StructuralData, Serialize, Grouped)]
pub struct SkillUninstallRecord {
    /// The skill's name.
    pub(crate) name: String,
    /// The directory the skill was looked for in.
    pub(crate) path: String,
    /// Whether the directory was there and was removed.
    pub(crate) removed: bool,
}

impl SkillUninstallRecord {
    /// The record of one skill that was looked for.
    fn of(skill: SkillUninstall) -> Self {
        Self {
            name: skill.name,
            path: skill.path.display().to_string(),
            removed: skill.removed,
        }
    }
}

#[renderer(buffer)]
pub fn render_result_skills_uninstall(result: ResultSkillsUninstall, format: &ResFormat) {
    if format.is_structured() {
        return mingling::RenderResult::default();
    }

    for skill in result.skills {
        if skill.removed {
            r_println!(
                "{}",
                t!(
                    "skills_uninstall.removed",
                    name = skill.name,
                    path = skill.path
                )
            );
        } else {
            r_println!(
                "{}",
                t!("skills_uninstall.not_installed", name = skill.name)
            );
        }
    }
}
