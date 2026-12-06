//! The cells a table of Rorolala values is built from.
//!
//! A command says what a value is, and these helpers name the role and shorten the
//! identifier at the same time. The cells hold the text as it is drawn; the table paints
//! the role after it has worked out the columns, so a colour never changes a width.

use rorolala_utils_cli_theme::{Cell, Role};
use rust_i18n::t;

use crate::hash::{hash_head, uuid_head};

/// A cell holding an entry's `Uuid`, shown by its head.
#[must_use]
pub fn identity(text: &str) -> Cell {
    Cell::role(uuid_head(text), Role::Identity)
}

/// A cell holding a version, variant, or commit hash, shown by its head.
#[must_use]
pub fn revision(text: &str) -> Cell {
    Cell::role(hash_head(text), Role::Revision)
}

/// A cell holding a storage or manifest key, shown by its head.
#[must_use]
pub fn content(text: &str) -> Cell {
    Cell::role(hash_head(text), Role::Content)
}

/// A cell holding a person's name.
#[must_use]
pub fn person(text: &str) -> Cell {
    Cell::role(text, Role::Person)
}

/// A cell holding a Vault name, an address, or a remote.
#[must_use]
pub fn location(text: &str) -> Cell {
    Cell::role(text, Role::Location)
}

/// A cell holding a time, a count, or another value that supports the row.
#[must_use]
pub fn muted(text: &str) -> Cell {
    Cell::role(text, Role::Muted)
}

/// A cell holding a file path.
#[must_use]
pub fn path(text: &str) -> Cell {
    Cell::role(text, Role::Path)
}

/// A cell saying yes or no, in the run's language.
#[must_use]
pub fn yes(flag: bool) -> Cell {
    if flag {
        Cell::role(t!("common.table.yes"), Role::Person)
    } else {
        Cell::role(t!("common.table.no"), Role::Muted)
    }
}

/// A cell holding the placeholder a table uses where there is no value.
#[must_use]
pub fn dash() -> Cell {
    muted("-")
}
