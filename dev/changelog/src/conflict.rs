//! Merge and rebase conflict markers in the changelog details.
//!
//! Git writes a conflict as an `ours` side and a `theirs` side separated by marker lines. In the
//! changelog both sides are entries that were added, so the repair keeps both sides in order and
//! lets the document renderer sort and renumber them. The diff3 base section is the common ancestor
//! and is discarded; only the two sides are content.

/// What resolving a text's conflict markers produced.
pub struct Resolved {
    /// The text with every conflict marker gone.
    pub text: String,
    /// How many conflict blocks were found and resolved.
    pub conflicts: usize,
}

/// The part of a conflict the parser is currently reading.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Outside any conflict.
    Text,
    /// Reading the `ours` side.
    Ours,
    /// Reading the diff3 base side, which is discarded.
    Base,
    /// Reading the `theirs` side.
    Theirs,
}

/// Replaces every conflict block in `text` with both of its sides.
///
/// The sides are concatenated in the order they appear, without the marker lines. An optional
/// diff3 base section between `|||||||` and `=======` is dropped, since it is neither side's new
/// content.
///
/// # Errors
///
/// Returns a description of the malformed marker when a conflict is unterminated or a marker
/// appears outside the sequence a conflict can have.
pub fn resolve(text: &str) -> Result<Resolved, String> {
    let mut output: Vec<String> = Vec::new();
    let mut ours: Vec<String> = Vec::new();
    let mut theirs: Vec<String> = Vec::new();
    let mut state = State::Text;
    let mut conflicts = 0;

    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let line = line.strip_suffix('\r').unwrap_or(line);

        match state {
            State::Text => {
                if is_marker(line, "<<<<<<<") {
                    state = State::Ours;
                    ours.clear();
                    theirs.clear();
                    conflicts += 1;
                } else if is_separator(line)
                    || is_marker(line, "|||||||")
                    || is_marker(line, ">>>>>>>")
                {
                    return Err(format!("unexpected conflict marker on line {number}"));
                } else {
                    output.push(line.to_owned());
                }
            }
            State::Ours => {
                if is_marker(line, "|||||||") {
                    state = State::Base;
                } else if is_separator(line) {
                    state = State::Theirs;
                } else if is_marker(line, "<<<<<<<") || is_marker(line, ">>>>>>>") {
                    return Err(format!("malformed conflict around line {number}"));
                } else {
                    ours.push(line.to_owned());
                }
            }
            State::Base => {
                if is_separator(line) {
                    state = State::Theirs;
                } else if is_marker(line, "<<<<<<<")
                    || is_marker(line, "|||||||")
                    || is_marker(line, ">>>>>>>")
                {
                    return Err(format!("malformed conflict around line {number}"));
                }
            }
            State::Theirs => {
                if is_marker(line, ">>>>>>>") {
                    output.extend(ours.iter().cloned());
                    output.extend(theirs.iter().cloned());
                    state = State::Text;
                } else if is_marker(line, "<<<<<<<")
                    || is_marker(line, "|||||||")
                    || is_separator(line)
                {
                    return Err(format!("malformed conflict around line {number}"));
                } else {
                    theirs.push(line.to_owned());
                }
            }
        }
    }

    if state != State::Text {
        return Err("unterminated merge conflict".to_owned());
    }

    let trailing_newline = text.ends_with('\n');
    let mut text = output.join("\n");
    if trailing_newline {
        text.push('\n');
    }

    Ok(Resolved { text, conflicts })
}

/// Whether `line` is the marker `prefix`, with nothing or a label after it.
fn is_marker(line: &str, prefix: &str) -> bool {
    line.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

/// Whether `line` is the separator between the two sides of a conflict.
fn is_separator(line: &str) -> bool {
    line.trim_end() == "======="
}

#[cfg(test)]
mod tests {
    use super::resolve;

    #[test]
    fn a_text_without_conflicts_is_unchanged() {
        let resolved = resolve("# Changelog\n\ntext\n").unwrap();
        assert_eq!(resolved.text, "# Changelog\n\ntext\n");
        assert_eq!(resolved.conflicts, 0);
    }

    #[test]
    fn both_sides_of_a_conflict_are_kept() {
        let text = "\
before
<<<<<<< HEAD
### 1. ours
ours body
=======
### 1. theirs
theirs body
>>>>>>> branch
after
";
        let resolved = resolve(text).unwrap();
        assert_eq!(resolved.conflicts, 1);
        assert_eq!(
            resolved.text,
            "\
before
### 1. ours
ours body
### 1. theirs
theirs body
after
"
        );
    }

    #[test]
    fn the_diff3_base_section_is_discarded() {
        let text = "\
<<<<<<< HEAD
ours
||||||| base
base
=======
theirs
>>>>>>> branch
";
        let resolved = resolve(text).unwrap();
        assert_eq!(resolved.conflicts, 1);
        assert_eq!(resolved.text, "ours\ntheirs\n");
    }

    #[test]
    fn two_conflicts_are_both_resolved_and_counted() {
        let text = "\
<<<<<<< HEAD
a
=======
b
>>>>>>> one
middle
<<<<<<< HEAD
c
=======
d
>>>>>>> two
";
        let resolved = resolve(text).unwrap();
        assert_eq!(resolved.conflicts, 2);
        assert_eq!(resolved.text, "a\nb\nmiddle\nc\nd\n");
    }

    #[test]
    fn a_malformed_conflict_is_reported() {
        assert!(resolve("<<<<<<< HEAD\nours\n").is_err());
        assert!(resolve("ours\n=======\ntheirs\n").is_err());
        assert!(resolve("<<<<<<< HEAD\nours\n>>>>>>> branch\n").is_err());
    }
}
