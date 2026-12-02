#![doc = include_str!("../README.md")]
#![deny(missing_docs)]
#![deny(warnings)]
#![deny(rust_2018_idioms)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]

//! Writes the preference table the window over the daemon draws.
//!
//! `modules/daemon` generates `src/preference_schema.rs` from its own fields and documentation.
//! This reads that file and writes one C header for each window, so a key is listed, drawn and
//! described in a window by the same sentence the daemon uses. The headers are committed and
//! compiled into the windows, which is why this is a program of its own rather than something the
//! C build works out at run time.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use syn::{Expr, ExprLit, ExprStruct, FieldValue, Item, Lit, Member};

/// The file the daemon generates its schema into, relative to the workspace root.
const SOURCE: &str = "modules/daemon/src/preference_schema.rs";

/// The headers the two windows include, relative to the workspace root.
const OUTPUTS: [&str; 2] = [
    "app/daemon-win/src/preferences.generated.h",
    "app/daemon-linux/src/preferences.generated.h",
];

/// One section of the preference file, as the daemon's schema declares it.
struct Section {
    /// The table's name, as the file writes it.
    key: String,
    /// What the section's own documentation says about it.
    description: String,
}

/// One key of the preference file, as the daemon's schema declares it.
struct Entry {
    /// The table it sits under.
    section: String,
    /// The key as the file writes it.
    key: String,
    /// The name it is written under inside that table.
    name: String,
    /// What the field's own documentation says about it.
    description: String,
    /// What it holds, as the C enum names it.
    kind: &'static str,
    /// The lowest value a number may hold.
    minimum: f64,
    /// The highest value a number may hold.
    maximum: f64,
    /// Whether the value is written without a fractional part.
    integer: bool,
    /// What a text is edited with, as the C enum names it.
    editor: &'static str,
}

/// Writes both windows' headers from the schema `root` holds.
///
/// # Errors
///
/// Returns what stopped it: a schema that cannot be read or parsed, a constant that is not the
/// array of records it is meant to be, a kind with no C value, or a header that cannot be written.
pub fn generate(root: &Path) -> Result<(), String> {
    let path = root.join(SOURCE);
    let source = fs::read_to_string(&path)
        .map_err(|error| format!("reading {}: {error}", path.display()))?;
    let file =
        syn::parse_file(&source).map_err(|error| format!("parsing {}: {error}", path.display()))?;

    let sections = records(&file, "PREFERENCE_SECTIONS", section_of)?;
    let keys = records(&file, "PREFERENCE_SCHEMA", key_of)?;

    let header = render(&sections, &keys);

    for output in OUTPUTS {
        let path = root.join(output);
        fs::write(&path, &header)
            .map_err(|error| format!("writing {}: {error}", path.display()))?;
    }

    Ok(())
}

/// The records of the array constant `name`, each read by `read`.
fn records<T>(
    file: &syn::File,
    name: &str,
    read: fn(&Expr, usize) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    let constant = file
        .items
        .iter()
        .find_map(|item| match item {
            Item::Const(item) if item.ident == name => Some(item),
            _ => None,
        })
        .ok_or_else(|| format!("the schema declares no `{name}`"))?;

    let Expr::Reference(reference) = constant.expr.as_ref() else {
        return Err(format!("`{name}` is not an array"));
    };
    let Expr::Array(array) = reference.expr.as_ref() else {
        return Err(format!("`{name}` is not an array"));
    };

    array
        .elems
        .iter()
        .enumerate()
        .map(|(index, element)| read(element, index))
        .collect()
}

/// One section record.
fn section_of(element: &Expr, index: usize) -> Result<Section, String> {
    Ok(Section {
        key: text(element, "key", index)?,
        description: text(element, "description", index)?,
    })
}

/// One key record.
fn key_of(element: &Expr, index: usize) -> Result<Entry, String> {
    Ok(Entry {
        section: text(element, "section", index)?,
        key: text(element, "key", index)?,
        name: text(element, "name", index)?,
        description: text(element, "description", index)?,
        kind: c_kind(&kind(element, index)?)?,
        minimum: number(element, "minimum", index)?,
        maximum: number(element, "maximum", index)?,
        integer: boolean(element, "integer", index)?,
        editor: c_editor(&editor(element, index)?)?,
    })
}

/// The string a record writes for `field`.
fn text(element: &Expr, field: &str, index: usize) -> Result<String, String> {
    let expression = value_of(element, field, index)?;

    let Expr::Lit(ExprLit {
        lit: Lit::Str(text),
        ..
    }) = expression
    else {
        return Err(format!("record {index}: `{field}` is not a string"));
    };

    Ok(text.value())
}

/// The kind a record writes.
fn kind(element: &Expr, index: usize) -> Result<String, String> {
    let expression = value_of(element, "kind", index)?;

    let Expr::Path(path) = expression else {
        return Err(format!("record {index}: `kind` is not a kind"));
    };
    let Some(segment) = path.path.segments.last() else {
        return Err(format!("record {index}: `kind` names no kind"));
    };

    Ok(segment.ident.to_string())
}

/// The number a record writes for `field`.
fn number(element: &Expr, field: &str, index: usize) -> Result<f64, String> {
    let expression = value_of(element, field, index)?;

    number_expression(expression)
        .ok_or_else(|| format!("record {index}: `{field}` is not a number"))
}

/// The number a literal, a negated literal or a `f64` constant writes.
fn number_expression(expression: &Expr) -> Option<f64> {
    match expression {
        Expr::Lit(ExprLit {
            lit: Lit::Int(value),
            ..
        }) => value.base10_parse().ok(),
        Expr::Lit(ExprLit {
            lit: Lit::Float(value),
            ..
        }) => value.base10_parse().ok(),
        Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Neg(_)) => {
            number_expression(&unary.expr).map(|value| -value)
        }
        Expr::Path(path) => match path.path.segments.last()?.ident.to_string().as_str() {
            "MIN" => Some(f64::MIN),
            "MAX" => Some(f64::MAX),
            _ => None,
        },
        _ => None,
    }
}

/// The boolean a record writes for `field`.
fn boolean(element: &Expr, field: &str, index: usize) -> Result<bool, String> {
    let expression = value_of(element, field, index)?;

    let Expr::Lit(ExprLit {
        lit: Lit::Bool(value),
        ..
    }) = expression
    else {
        return Err(format!("record {index}: `{field}` is not a boolean"));
    };

    Ok(value.value)
}

/// The editor a record writes.
fn editor(element: &Expr, index: usize) -> Result<String, String> {
    let expression = value_of(element, "editor", index)?;

    let Expr::Path(path) = expression else {
        return Err(format!("record {index}: `editor` is not an editor"));
    };
    let Some(segment) = path.path.segments.last() else {
        return Err(format!("record {index}: `editor` names no editor"));
    };

    Ok(segment.ident.to_string())
}

/// The C name of an editor the schema names.
fn c_editor(editor: &str) -> Result<&'static str, String> {
    match editor {
        "Text" => Ok("PREFERENCE_EDITOR_TEXT"),
        "File" => Ok("PREFERENCE_EDITOR_FILE"),
        "Directory" => Ok("PREFERENCE_EDITOR_DIRECTORY"),
        other => Err(format!("`PreferenceEditor::{other}` has no C value")),
    }
}

/// The expression a record writes for `field`.
fn value_of<'a>(element: &'a Expr, field: &str, index: usize) -> Result<&'a Expr, String> {
    let Expr::Struct(ExprStruct { fields, .. }) = element else {
        return Err(format!("record {index} is not a record"));
    };

    fields
        .iter()
        .find_map(|value| {
            let FieldValue {
                member: Member::Named(name),
                expr,
                ..
            } = value
            else {
                return None;
            };
            (name == field).then_some(expr)
        })
        .ok_or_else(|| format!("record {index} writes no `{field}`"))
}

/// The C header both windows include.
fn render(sections: &[Section], keys: &[Entry]) -> String {
    let mut header = String::new();

    header.push_str(
        "/* Generated by `cargo dev daemon-schema` from `modules/daemon/src/preference_schema.rs`.\n",
    );
    header.push_str(
        "   Do not edit: change the field and its documentation, or the generator, and this follows. */\n\n",
    );
    header.push_str("#ifndef PREFERENCES_GENERATED_H\n#define PREFERENCES_GENERATED_H\n\n");

    header.push_str("/* The kind of value a key of the preference file holds. */\n");
    header.push_str("typedef enum PreferenceKind {\n");
    header.push_str("  PREFERENCE_KIND_BOOL = 0,\n");
    header.push_str("  PREFERENCE_KIND_INTEGER = 1,\n");
    header.push_str("  PREFERENCE_KIND_DECIMAL = 2,\n");
    header.push_str("  PREFERENCE_KIND_STRING = 3\n");
    header.push_str("} PreferenceKind;\n\n");

    header.push_str("/* What a string preference is edited with. */\n");
    header.push_str("typedef enum PreferenceEditor {\n");
    header.push_str("  PREFERENCE_EDITOR_TEXT = 0,\n");
    header.push_str("  PREFERENCE_EDITOR_FILE = 1,\n");
    header.push_str("  PREFERENCE_EDITOR_DIRECTORY = 2\n");
    header.push_str("} PreferenceEditor;\n\n");

    header.push_str("/* One section of the preference file. */\n");
    header.push_str("typedef struct PreferenceSection {\n");
    header.push_str("  const char *key;\n");
    header.push_str("  const char *description;\n");
    header.push_str("} PreferenceSection;\n\n");

    header.push_str("/* One key of the preference file. */\n");
    header.push_str("typedef struct PreferenceEntry {\n");
    header.push_str("  const char *section;\n");
    header.push_str("  const char *key;\n");
    header.push_str("  const char *name;\n");
    header.push_str("  const char *description;\n");
    header.push_str("  PreferenceKind kind;\n");
    header.push_str("  double minimum;\n");
    header.push_str("  double maximum;\n");
    header.push_str("  int integer;\n");
    header.push_str("  PreferenceEditor editor;\n");
    header.push_str("} PreferenceEntry;\n\n");

    header.push_str("static const PreferenceSection kPreferenceSections[] = {\n");
    for section in sections {
        // Writing into a `String` cannot fail.
        let _ = writeln!(
            header,
            "    {{{}, {}}},",
            c_string(&section.key),
            c_string(&section.description)
        );
    }
    header.push_str("};\n\n");

    header.push_str("static const PreferenceEntry kPreferenceEntries[] = {\n");
    for key in keys {
        // Writing into a `String` cannot fail.
        let _ = writeln!(
            header,
            "    {{{}, {}, {}, {}, {}, {:?}, {:?}, {}, {}}},",
            c_string(&key.section),
            c_string(&key.key),
            c_string(&key.name),
            c_string(&key.description),
            key.kind,
            key.minimum,
            key.maximum,
            i32::from(key.integer),
            key.editor
        );
    }
    header.push_str("};\n\n");

    header.push_str("#define PREFERENCE_SECTION_COUNT \\\n");
    header.push_str("  (sizeof(kPreferenceSections) / sizeof(kPreferenceSections[0]))\n");
    header.push_str("#define PREFERENCE_ENTRY_COUNT \\\n");
    header.push_str("  (sizeof(kPreferenceEntries) / sizeof(kPreferenceEntries[0]))\n\n");

    header.push_str("#endif\n");

    header
}

/// The C name of a kind the schema names.
fn c_kind(kind: &str) -> Result<&'static str, String> {
    match kind {
        "Bool" => Ok("PREFERENCE_KIND_BOOL"),
        "Integer" => Ok("PREFERENCE_KIND_INTEGER"),
        "Decimal" => Ok("PREFERENCE_KIND_DECIMAL"),
        "String" => Ok("PREFERENCE_KIND_STRING"),
        other => Err(format!("`PreferenceKind::{other}` has no C value")),
    }
}

/// A string as a C literal, escapes and all.
fn c_string(text: &str) -> String {
    let mut quoted = String::from('"');

    for character in text.chars() {
        match character {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            other => quoted.push(other),
        }
    }

    quoted.push('"');
    quoted
}
