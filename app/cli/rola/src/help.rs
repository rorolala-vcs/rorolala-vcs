//! Drawing a command's help from a usage language document.
//!
//! The document is parsed and laid out by `rorolala-utils-cli-theme`; what this module adds
//! is the words the layout inserts, which are this program's catalogue's rather than the
//! theme's, so the help is written in the language the run asked for.

use rorolala_utils_cli_theme::help::{self, Words};
use rust_i18n::t;

/// Draws `source` as the help of `command_prefix`.
///
/// `command_prefix` is the run of command words in front of the command the document
/// describes, `"rola account"` for the document of `ls`, for instance. It is written before
/// every usage line; an empty prefix is written as nothing, which is what the program's own
/// help asks for.
pub fn render(source: &str, command_prefix: &str) -> String {
    help::render(source, command_prefix, &words())
}

/// The words the fixed parts of a help page are drawn with, in the run's language.
fn words() -> Words {
    Words {
        usage: t!("help.usage").to_string(),
        flags: t!("help.flags").to_string(),
        commands: t!("help.commands").to_string(),
        colon: t!("help.colon").to_string(),
        gap: t!("help.gap").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use mingling::usage_lang::UsageLang;

    #[test]
    fn every_help_document_parses() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("i18n");
        let mut documents = 0;

        for document in rorolala_utils_cli_theme::help::documents_in(&directory)
            .expect("the i18n directory is readable")
        {
            if let Err(error) = UsageLang::try_from(document.source.as_str()) {
                panic!(
                    "{}:{}: {error}\n{}",
                    document.file.display(),
                    document.line,
                    document.source
                );
            }
            documents += 1;
        }

        assert!(
            documents >= 90,
            "only {documents} help documents were found"
        );
    }
}
