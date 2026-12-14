//! How a position's identity is drawn on a line a person reads.
//!
//! A position has a `Uuid` and a version, and both are long enough that a reading shows only their
//! heads. The structured result keeps the whole values; this module names the roles and the short
//! forms the terminal drawing uses, so `tree status` and `tree diff-stat` say a position the same
//! way.

use librorolala::layout::EntryKind as TargetKind;
use librorolala::storage::Key;
use librorolala::tree::{EntryRecord, EntryUpdate};
use rorolala_utils_cli_theme::Role;
use rust_i18n::t;

use crate::hash::{hash_head, uuid_head};

/// The version a position pins, as the short hex a person reads.
fn version_head(version: &str) -> &str {
    hash_head(version.strip_prefix("blake3:").unwrap_or(version))
}

/// A `Uuid` by its head, in the identity role.
fn identity(uuid: &str) -> String {
    Role::Identity.paint(uuid_head(uuid))
}

/// A version by its head, in the revision role.
fn revision(version: &str) -> String {
    Role::Revision.paint(version_head(version))
}

/// What a position projects to, in the word the run speaks.
fn target(record: &EntryRecord) -> String {
    let word = match record.kind() {
        TargetKind::File => t!("status.entry_target_file"),
        TargetKind::Tree => t!("status.entry_target_tree"),
    };

    Role::Muted.paint(&word)
}

/// The identity of a position, with the move the staging area records when there is one.
///
/// A version update keeps the `Uuid` and writes the version it moved from and to. A `Uuid` update
/// writes the identity it moved from and to, with the version the new one pins. A path that held
/// no position has no identity to show before the arrow, so only the new one is written.
fn body(record: &EntryRecord, update: Option<&EntryUpdate>) -> String {
    let id = record.id().to_string();
    let version = Key::new(record.version()).hex();

    match update {
        Some(EntryUpdate::Version { old, new, .. }) => format!(
            "{}@{} -> {}",
            identity(&id),
            revision(&Key::new(*old).hex()),
            revision(&Key::new(*new).hex())
        ),
        // A path that held no position already reads as an added position: there is no identity
        // to write before the arrow.
        Some(EntryUpdate::Uuid { old, new, .. }) => old.as_ref().map_or_else(
            || format!("{}@{}", identity(&new.to_string()), revision(&version)),
            |old| {
                format!(
                    "{} -> {}@{}",
                    identity(&old.to_string()),
                    identity(&new.to_string()),
                    revision(&version)
                )
            },
        ),
        None => format!("{}@{}", identity(&id), revision(&version)),
    }
}

/// A position's identity alone, as `tree diff-stat` names it: `entry <uuid>@<version>`.
#[must_use]
pub fn position(record: &EntryRecord) -> String {
    format!("{} {}", t!("status.entry"), body(record, None))
}

/// A position's identity and target, with the move the staging area records when there is one.
#[must_use]
pub fn change(record: &EntryRecord, update: Option<&EntryUpdate>) -> String {
    format!(
        "{} {} {}",
        t!("status.entry"),
        body(record, update),
        target(record)
    )
}
