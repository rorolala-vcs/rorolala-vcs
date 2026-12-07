//! The styles Rorolala's messages are drawn in.
//!
//! A message is not written here but somewhere in the program; what is here is the
//! handful of lines that come up again and again, written once so that they come out
//! the same wherever they are used. Each is written in the color language and drawn by
//! [`TextRendering`], so what a line looks like stays the theme's decision rather than
//! the caller's.
//!
//! Every line comes back without the newline that ends it, so that lines are joined by
//! the caller (`format!("{}\n{}", err_line(..), help_line(..))`) rather than arriving
//! with a blank line after each.

use crate::{TextRendering, ThemeChoice, theme_choice};

/// The line an error is reported on.
///
/// `prefix` is what the line is called (`Error`, in Rorolala's own messages) and
/// everything drawn around it is fixed: the `:` after the name, and the colour of both.
/// A theme that carries true color draws the prefix in a brighter version of that colour,
/// but writes the same name in the same place: a reader who knows `Error:` from one theme
/// knows it in the other.
///
/// The content is drawn in italics, and is written in the color language like anything
/// else, so a style or a character it names is drawn too.
///
/// ```rust
/// use rorolala_utils_cli_theme::{ThemeChoice, err_line, set_enabled, set_theme_choice};
///
/// set_enabled(false);
/// set_theme_choice(ThemeChoice::Simple);
/// assert_eq!(err_line("Error", "Fail to load vault!"), "Error: Fail to load vault!");
/// ```
#[must_use]
pub fn err_line(prefix: &str, content: &str) -> String {
    drawn(Level::Error, prefix, content)
}

/// The line a warning is reported on.
///
/// The line [`err_line()`] draws, in the colour a warning is drawn in.
#[must_use]
pub fn warn_line(prefix: &str, content: &str) -> String {
    drawn(Level::Warning, prefix, content)
}

/// The line a debug diagnostic is written on.
///
/// The line [`err_line()`] draws, in the colour a debug diagnostic is drawn in.
#[must_use]
pub fn debug_line(prefix: &str, content: &str) -> String {
    drawn(Level::Debug, prefix, content)
}

/// The line a trace diagnostic is written on.
///
/// The line [`err_line()`] draws, in the colour a trace diagnostic is drawn in.
#[must_use]
pub fn trace_line(prefix: &str, content: &str) -> String {
    drawn(Level::Trace, prefix, content)
}

/// The line a way out is offered on.
///
/// The line [`err_line()`] draws, in the colour help is drawn in.
#[must_use]
pub fn help_line(prefix: &str, content: &str) -> String {
    drawn(Level::Help, prefix, content)
}

/// The line an error is reported on, written out where it is used.
///
/// The message is a [`format!`] string and a color-language one at once, so a value is
/// put into it and a style is written around it. Written without a name for the line,
/// it is reported as an `Error`; the name is given before a `=>` where it is another:
///
/// ```rust
/// use rorolala_utils_cli_theme::{ThemeChoice, err_line, set_enabled, set_theme_choice};
///
/// set_enabled(false);
/// set_theme_choice(ThemeChoice::Simple);
/// assert_eq!(err_line!("Fail to load **{}**!", "vault"), "Error: Fail to load vault!");
///
/// const LOAD: &str = "LOAD";
/// assert_eq!(err_line!(LOAD => "Fail to load {}!", "vault"), "LOAD: Fail to load vault!");
/// ```
#[macro_export]
macro_rules! err_line {
    // The name the line is reported under, and what it says.
    ($prefix:expr => $($message:tt)+) => {
        $crate::err_line(&$prefix, &$crate::__message!($($message)+))
    };
    // What it says, under the name it is usually reported with.
    ($($message:tt)+) => {
        $crate::err_line("Error", &$crate::__message!($($message)+))
    };
}

/// The line a warning is reported on, written out where it is used.
///
/// [`err_line!`](macro@crate::err_line) under the name a warning is usually reported
/// with.
#[macro_export]
macro_rules! warn_line {
    ($prefix:expr => $($message:tt)+) => {
        $crate::warn_line(&$prefix, &$crate::__message!($($message)+))
    };
    ($($message:tt)+) => {
        $crate::warn_line("Warning", &$crate::__message!($($message)+))
    };
}

/// The line a debug diagnostic is written on, written out where it is used.
///
/// [`err_line!`](macro@crate::err_line) under the name a debug diagnostic is usually
/// written with.
#[macro_export]
macro_rules! debug_line {
    ($prefix:expr => $($message:tt)+) => {
        $crate::debug_line(&$prefix, &$crate::__message!($($message)+))
    };
    ($($message:tt)+) => {
        $crate::debug_line("Debug", &$crate::__message!($($message)+))
    };
}

/// The line a trace diagnostic is written on, written out where it is used.
///
/// [`err_line!`](macro@crate::err_line) under the name a trace diagnostic is usually
/// written with.
#[macro_export]
macro_rules! trace_line {
    ($prefix:expr => $($message:tt)+) => {
        $crate::trace_line(&$prefix, &$crate::__message!($($message)+))
    };
    ($($message:tt)+) => {
        $crate::trace_line("Trace", &$crate::__message!($($message)+))
    };
}

/// The line a way out is offered on, written out where it is used.
///
/// [`err_line!`](macro@crate::err_line) under the name help is usually offered with.
#[macro_export]
macro_rules! help_line {
    ($prefix:expr => $($message:tt)+) => {
        $crate::help_line(&$prefix, &$crate::__message!($($message)+))
    };
    ($($message:tt)+) => {
        $crate::help_line("Help", &$crate::__message!($($message)+))
    };
}

/// What a message written in the source says, given to the lines above.
///
/// Not meant to be called: it is the one place that decides what a written message is,
/// so that the lines do not each carry their own answer. A message written out is read
/// by [`format!`], whether or not it turns out to hold anything to fill in, and one
/// the program already holds is taken as it stands.
#[doc(hidden)]
#[macro_export]
macro_rules! __message {
    // A message written out. This rule comes first because a lone literal matches the
    // one below as well, and it is the one that has to lose: a brace in a message is a
    // value to fill in, not a brace.
    ($format:literal $(, $argument:tt)*) => {
        ::std::format!($format $(, $argument)*)
    };
    // A message the program already holds.
    ($text:expr) => {
        ::std::string::ToString::to_string(&$text)
    };
}

/// Which line is being drawn, which is what decides its colour and its mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    /// Something that has gone wrong.
    Error,
    /// Something that is about to.
    Warning,
    /// Something a developer asked to see.
    Debug,
    /// Something a developer asked to see in full.
    Trace,
    /// Something the reader can do about it.
    Help,
}

impl Level {
    /// The colour the line is written in where the theme carries only the sixteen colours.
    ///
    /// An upper-case name is the bright version of that colour, so `BLACK` is the gray the
    /// terminal shows above black.
    const fn colour(self) -> &'static str {
        match self {
            Self::Error => "RED",
            Self::Warning => "YELLOW",
            Self::Debug => "BLACK",
            Self::Trace => "cyan",
            Self::Help => "green",
        }
    }

    /// The colour the line is written in where the theme carries true color.
    ///
    /// The prefix is the same `Name:` it is everywhere; only the colour is the brighter one a
    /// true-color terminal can show. The levels stay apart in hue rather than all becoming white or
    /// bold, so a line still reads as which of them it is at a glance.
    const fn vivid_colour(self) -> &'static str {
        match self {
            Self::Error => "#ff4d4d",
            Self::Warning => "#ffd93d",
            Self::Debug => "#8c8c8c",
            Self::Trace => "#4dffff",
            Self::Help => "#4dff88",
        }
    }

    /// What the line is called where what reads it is a program rather than a person
    ///
    /// A word rather than the name the line was reported under, because a program that draws a
    /// report says which of them a line is in the shape it draws it with, and the name is for
    /// whoever is looking something up in the source.
    const fn word(self) -> &'static str {
        match self {
            Self::Error => "err",
            Self::Warning => "warn",
            Self::Debug => "debug",
            Self::Trace => "trace",
            Self::Help => "help",
        }
    }
}

/// Draws a line of `level`, for the theme the program is drawn with.
fn drawn(level: Level, prefix: &str, content: &str) -> String {
    TextRendering::render(&source(level, prefix, content, theme_choice()))
}

/// The color language a line of `level` is written in, for `theme`.
///
/// A program reads the level as a word, and a person reads the same `Name:` in either terminal
/// theme, with the colour the theme can carry. So the shape is chosen here, and how it is drawn is
/// left to the engine.
fn source(level: Level, prefix: &str, content: &str, theme: ThemeChoice) -> String {
    // What a program reads: the level as a word, and the message as it was written. Nothing is marked
    // and nothing is trimmed away, because the other end reads the same language, a message trimmed
    // here would lose the blank line that separates it from the next one, and one marked here would be
    // drawn twice.
    if theme == ThemeChoice::DesktopFriendly {
        return format!("{}: {content}", level.word());
    }

    let content = marked(content);
    let colour = if theme == ThemeChoice::Pretty {
        level.vivid_colour()
    } else {
        level.colour()
    };

    format!("[[{colour}]]{prefix}:[[/]] {content}")
}

/// The message, marked so that it reads as what the line says rather than as part of
/// the name it follows.
///
/// The marking is a **single-line** one. The language is read a line at a time, so a
/// pair of markers with a newline between them is not a pair at all: marking a message
/// of several lines would leave a stray `*` at each end of it. A message that is one
/// line is drawn in italics, and a longer one, a translation written as a `|` block,
/// or one that carries an example, is drawn as it is. What a `|` block ends with is
/// trimmed for the same reason it is not marking: it is not part of what was said.
fn marked(content: &str) -> String {
    let content = content.trim();

    if content.contains('\n') {
        content.to_string()
    } else {
        format!("*{content}*")
    }
}

#[cfg(test)]
mod tests {
    use crate::ThemeChoice;
    use crate::support::without_color;

    use super::{Level, err_line, source};

    /// What Rorolala's own messages are called.
    const PREFIX: &str = "Error";

    /// What they say.
    const CONTENT: &str = "Fail to load vault!";

    /// What a line for a window says: which it is, in a word, and then the message as it was written.
    ///
    /// The name the line was reported under is left out, and so are the italics: a window says which line
    /// is what with the shape it draws it in, and a mark around the message would be a mark the window
    /// reads as another thing to draw.
    #[test]
    fn a_line_for_a_window_is_a_word_and_the_message() {
        assert_eq!(
            source(Level::Error, PREFIX, CONTENT, ThemeChoice::DesktopFriendly),
            "err: Fail to load vault!"
        );
        assert_eq!(
            source(
                Level::Warning,
                "WARNING",
                CONTENT,
                ThemeChoice::DesktopFriendly
            ),
            "warn: Fail to load vault!"
        );
        assert_eq!(
            source(Level::Help, "HELP", CONTENT, ThemeChoice::DesktopFriendly),
            "help: Fail to load vault!"
        );
        assert_eq!(
            source(Level::Debug, "DEBUG", CONTENT, ThemeChoice::DesktopFriendly),
            "debug: Fail to load vault!"
        );
        assert_eq!(
            source(Level::Trace, "TRACE", CONTENT, ThemeChoice::DesktopFriendly),
            "trace: Fail to load vault!"
        );

        // A message of several lines comes as it was written, blank line and all: the window reads the
        // lines as it goes, and a line that was joined here would be two things said as one.
        assert_eq!(
            source(
                Level::Error,
                PREFIX,
                "**First** line\n\nSecond line",
                ThemeChoice::DesktopFriendly
            ),
            "err: **First** line\n\nSecond line"
        );
    }

    #[test]
    fn a_line_without_the_glyphs_is_letters() {
        assert_eq!(
            source(Level::Error, PREFIX, CONTENT, ThemeChoice::Simple),
            "[[RED]]Error:[[/]] *Fail to load vault!*"
        );
        assert_eq!(
            source(Level::Error, PREFIX, CONTENT, ThemeChoice::Text),
            "[[RED]]Error:[[/]] *Fail to load vault!*"
        );
        assert_eq!(
            source(Level::Warning, "Warning", CONTENT, ThemeChoice::Simple),
            "[[YELLOW]]Warning:[[/]] *Fail to load vault!*"
        );
        assert_eq!(
            source(Level::Help, "Help", CONTENT, ThemeChoice::Simple),
            "[[green]]Help:[[/]] *Fail to load vault!*"
        );
        assert_eq!(
            source(Level::Debug, "Debug", CONTENT, ThemeChoice::Simple),
            "[[BLACK]]Debug:[[/]] *Fail to load vault!*"
        );
        assert_eq!(
            source(Level::Trace, "Trace", CONTENT, ThemeChoice::Simple),
            "[[cyan]]Trace:[[/]] *Fail to load vault!*"
        );
    }

    #[test]
    fn a_line_with_the_glyphs_is_the_same_prefix_in_a_brighter_colour() {
        assert_eq!(
            source(Level::Error, PREFIX, CONTENT, ThemeChoice::Pretty),
            "[[#ff4d4d]]Error:[[/]] *Fail to load vault!*"
        );
        assert_eq!(
            source(Level::Warning, "Warning", CONTENT, ThemeChoice::Pretty),
            "[[#ffd93d]]Warning:[[/]] *Fail to load vault!*"
        );
        assert_eq!(
            source(Level::Help, "Help", CONTENT, ThemeChoice::Pretty),
            "[[#4dff88]]Help:[[/]] *Fail to load vault!*"
        );
        assert_eq!(
            source(Level::Debug, "Debug", CONTENT, ThemeChoice::Pretty),
            "[[#8c8c8c]]Debug:[[/]] *Fail to load vault!*"
        );
        assert_eq!(
            source(Level::Trace, "Trace", CONTENT, ThemeChoice::Pretty),
            "[[#4dffff]]Trace:[[/]] *Fail to load vault!*"
        );
    }

    #[test]
    fn a_line_is_drawn_and_keeps_none_of_its_markings() {
        without_color(|| {
            for line in [
                err_line(PREFIX, CONTENT),
                super::warn_line("Warning", CONTENT),
                super::debug_line("Debug", CONTENT),
                super::trace_line("Trace", CONTENT),
                super::help_line("Help", CONTENT),
            ] {
                assert!(line.contains(CONTENT), "{line:?}");
                assert!(!line.contains("[[") && !line.contains('*'), "{line:?}");
            }
        });
    }

    #[test]
    fn a_written_line_says_what_a_call_says() {
        const LOAD: &str = "LOAD";

        without_color(|| {
            assert_eq!(
                crate::err_line!("Fail to load **{}**!", "vault"),
                err_line("Error", "Fail to load **vault**!")
            );
            assert_eq!(
                crate::err_line!(LOAD => "Fail to load {}!", "vault"),
                err_line("LOAD", "Fail to load vault!")
            );
            assert_eq!(
                crate::warn_line!("Fail to load vault!"),
                super::warn_line("Warning", "Fail to load vault!")
            );
            assert_eq!(
                crate::debug_line!("Fail to load vault!"),
                super::debug_line("Debug", "Fail to load vault!")
            );
            assert_eq!(
                crate::trace_line!("Fail to load vault!"),
                super::trace_line("Trace", "Fail to load vault!")
            );
            assert_eq!(
                crate::help_line!("Fail to load vault!"),
                super::help_line("Help", "Fail to load vault!")
            );
        });
    }

    #[test]
    fn a_written_line_takes_a_message_the_program_holds() {
        let held = String::from("Fail to load **vault**!");

        without_color(|| assert_eq!(crate::err_line!(held), err_line("Error", &held)));
    }

    #[test]
    fn a_message_a_block_scalar_ends_with_is_still_drawn() {
        // Every translation written as a `|` block in the locale files ends with a
        // newline, and the markers around it are on the far side of that newline.
        without_color(|| {
            assert_eq!(
                super::help_line("Help", "Please try again\n"),
                "Help: Please try again"
            );
        });
    }

    #[test]
    fn the_content_is_written_in_the_color_language_too() {
        without_color(|| {
            let line = err_line(PREFIX, "the `vault.json` is missing");
            assert_eq!(line, "Error: the `vault.json` is missing");
        });
    }
}
