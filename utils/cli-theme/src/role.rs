//! The roles a value is drawn in.
//!
//! A command says what a value is, an identity, a revision, a path, and this module says
//! how that role looks. The mapping lives here so that a UUID is the same colour in every
//! table and list, and so that a new role is one place rather than one command at a time.
//!
//! A role is drawn only for a terminal that asked for color. [`ThemeChoice::Text`] and
//! [`ThemeChoice::DesktopFriendly`] have no palette to draw in, and a run with color off
//! writes the text as it is.

use colored::Colorize as _;

use crate::{ThemeChoice, is_enabled, theme_choice};

/// What a value is, which is what decides how it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The heading of a table.
    Header,
    /// A `Uuid`, the identity of an entry.
    Identity,
    /// A version, a variant, or a commit hash.
    Revision,
    /// A storage key or a manifest key.
    Content,
    /// A Vault name, an address, or a remote.
    Location,
    /// An account, an owner, or an administrator.
    Person,
    /// A time, a count, or a placeholder.
    Muted,
    /// A file path, drawn in the terminal's ordinary foreground.
    Path,
}

impl Role {
    /// Draws `text` in this role.
    ///
    /// A run with color off, or one drawn for a reader that has no palette, gets `text`
    /// back unchanged. `Header` is bold and underlined in both terminal themes, `Muted`
    /// is the terminal's grey, and `Path` is the ordinary foreground.
    #[must_use]
    pub fn paint(self, text: &str) -> String {
        if !is_enabled() {
            return text.to_owned();
        }

        let theme = theme_choice();
        if matches!(theme, ThemeChoice::Text | ThemeChoice::DesktopFriendly) {
            return text.to_owned();
        }

        let pretty = theme == ThemeChoice::Pretty;
        let painted = match self {
            Self::Header => return text.bold().underline().to_string(),
            Self::Path => return text.to_owned(),
            Self::Identity if pretty => text.bright_magenta(),
            Self::Identity => text.magenta(),
            Self::Revision if pretty => text.bright_white().bold(),
            Self::Revision => text.white().bold(),
            Self::Content if pretty => text.bright_cyan(),
            Self::Content => text.cyan(),
            Self::Location if pretty => text.bright_blue(),
            Self::Location => text.blue(),
            Self::Person if pretty => text.bright_green(),
            Self::Person => text.green(),
            Self::Muted => text.bright_black(),
        };

        painted.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::Role;
    use crate::support::{with_color, without_color};

    #[test]
    fn a_role_without_color_is_the_text() {
        without_color(|| {
            assert_eq!(Role::Identity.paint("3f2a9c1e"), "3f2a9c1e");
            assert_eq!(Role::Revision.paint("7c1d0e2"), "7c1d0e2");
            assert_eq!(Role::Header.paint("NAME"), "NAME");
        });
    }

    #[test]
    fn a_role_with_color_is_drawn() {
        with_color(|| {
            assert!(Role::Identity.paint("3f2a9c1e").contains("\u{1b}["));
            assert!(Role::Revision.paint("7c1d0e2").contains("\u{1b}["));
            assert!(Role::Content.paint("7c1d0e2").contains("\u{1b}["));
            assert!(Role::Location.paint("origin").contains("\u{1b}["));
            assert!(Role::Person.paint("alice").contains("\u{1b}["));
            assert!(Role::Muted.paint("-").contains("\u{1b}["));
            assert!(Role::Header.paint("NAME").contains("\u{1b}[1;4m"));
        });
    }

    #[test]
    fn a_path_keeps_the_ordinary_foreground() {
        with_color(|| assert_eq!(Role::Path.paint("Assets/hero.psd"), "Assets/hero.psd"));
    }
}
