//! `solve-conflict`: repair merge and rebase conflict markers in the details.
//!
//! A conflict in the changelog is usually both branches adding entries to the same version. The
//! command keeps both sides, folds duplicate version and category headings into one, sorts and
//! renumbers the entries, and regenerates `CHANGELOG.md` from the result. It does not refuse files
//! that already have changes: the conflict markers are what it was asked to repair.

use mingling::{
    Grouped,
    macros::{chain, command, empty_result},
    res::ResExitCode,
};

use super::{read_text, write_changelog};
use crate::document::{self, Document};
use crate::paths::{self, Workspace};
use crate::{Error, Next, conflict, run_step};

/// Resolves conflict markers in the details and re-typesets the changelog.
#[command(node = "solve-conflict")]
pub fn solve_conflict() -> StateSolveConflict {
    StateSolveConflict
}

/// The state the command starts in: it names nothing, since the details file is what is repaired.
#[derive(Grouped)]
pub struct StateSolveConflict;

/// Repairs the details and regenerates the summary.
#[chain]
pub fn handle_solve_conflict(_state: StateSolveConflict, ec: &mut ResExitCode) -> Next {
    run_step(ec, solve);

    empty_result!()
}

/// Resolves conflict markers, normalizes the document, and writes both files.
fn solve() -> Result<(), Error> {
    let workspace = Workspace::discover()?;
    let details_path = workspace.details();

    if !details_path.is_file() {
        return Err(Error::DetailsMissing { path: details_path });
    }

    let original = std::fs::read_to_string(&details_path).map_err(|error| Error::Io {
        doing: "reading the details",
        detail: format!("{}: {error}", details_path.display()),
    })?;
    let resolved = conflict::resolve(&original).map_err(|detail| Error::Conflict {
        path: details_path.clone(),
        detail,
    })?;

    let mut document = Document::parse(&resolved.text);
    document.normalize();
    let details = document.render();
    let summary = document::summary(&details, paths::DETAILS);
    let summary_original = read_text(&workspace.changelog())?;

    write_changelog(&workspace, &original, &details)?;

    if resolved.conflicts > 0 {
        eprintln!(
            "resolved {} conflict{} in {}",
            resolved.conflicts,
            if resolved.conflicts == 1 { "" } else { "s" },
            paths::DETAILS
        );
    } else if original != details {
        eprintln!("reformatted {}", paths::DETAILS);
    }

    if summary_original != summary {
        eprintln!("rendered {} from {}", paths::CHANGELOG, paths::DETAILS);
    }

    if resolved.conflicts == 0 && original == details && summary_original == summary {
        eprintln!("nothing to solve in {}", paths::DETAILS);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::conflict::resolve;
    use crate::document::{self, Document};

    /// A conflict between two entries is merged, sorted, renumbered, and the summary is rendered
    /// from the result.
    #[test]
    fn a_conflict_between_two_entries_keeps_both_in_order() {
        let original = "\
# 0.5.0 (Unreleased)

## Bugfix

### 12. [`modules`] [`rola-plus-plus`] [`layout`] Read a fetched Vault Layout copy again

Body.

<<<<<<< HEAD
### 12. [`modules`] [`rola-plus-plus`] [`layout`] Read a fetched Vault Layout copy again

Body.
=======
### 12. [`modules`] [`storage`] [`fsck`] Read tree nodes in a full fsck check

Body.
>>>>>>> branch
";
        let resolved = resolve(original).unwrap();
        let mut document = Document::parse(&resolved.text);
        document.normalize();
        let details = document.render();

        assert_eq!(
            details,
            "\
# 0.5.0 (Unreleased)

## Bugfix

### 1. [`modules`] [`rola-plus-plus`] [`layout`] Read a fetched Vault Layout copy again

Body.

### 2. [`modules`] [`storage`] [`fsck`] Read tree nodes in a full fsck check

Body.
"
        );

        let summary = document::summary(&details, "dev/CHANGELOG-DETAILS.md");
        assert!(summary.contains("1. [`modules`] [`rola-plus-plus`] [`layout`]"));
        assert!(summary.contains("2. [`modules`] [`storage`] [`fsck`]"));
    }
}
