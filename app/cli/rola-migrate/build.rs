//! Build script: the tools a release carries, from the files that declare them.
//!
//! One file under `src/tools` is one tool, and the file is the whole of the declaration: its name
//! is the file's, `tree_bumper.rs` is `tree-bumper`, and what the tool is for is the first line of
//! the doc on its `pub fn migrate_tool_entry`. Adding a tool is adding a file, and nothing else is
//! edited, so a table written down by hand cannot fall behind the files beside it.
//!
//! Two files are written into the source tree rather than into `OUT_DIR`: `src/tools/mod.rs`, which
//! declares the files, and `src/registry.rs`, the table a word is looked up in. They are read by a
//! reader and compared by `cargo ci generated`, which is what keeps a committed table honest; a
//! generated file in `OUT_DIR` would be neither.
//!
//! The table is linear and ordered by name: one row per tool, and a word is found by walking it.
//! A list this short is not worth a map, and the listing a run is shown is the same list.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::exit;

use just_fmt::kebab_case;
use syn::{Attribute, Expr, ExprLit, Item, Lit, Meta, Visibility};

/// Where the tools are read from, relative to the manifest directory.
const TOOLS_DIR: &str = "src/tools";

/// The file that declares every tool file, written from the directory.
const MODULES_OUTPUT: &str = "src/tools/mod.rs";

/// The file the table is written to.
const REGISTRY_OUTPUT: &str = "src/registry.rs";

/// The templates the two generated files are shaped by.
const MODULES_TEMPLATE: &str = "tmpl/mod.tmpl";
const REGISTRY_TEMPLATE: &str = "tmpl/registry.tmpl";

/// The parameter a template is filled in at.
const PARAMETER: &str = "<<<rows>>>";

/// The function a tool is declared by.
const ENTRY: &str = "migrate_tool_entry";

/// The module the tool files are reached through, as the generated table names them.
const TOOLS_MODULE: &str = "crate::tools";

fn main() {
    println!("cargo:rerun-if-changed={TOOLS_DIR}");
    println!("cargo:rerun-if-changed={MODULES_TEMPLATE}");
    println!("cargo:rerun-if-changed={REGISTRY_TEMPLATE}");
    println!("cargo:rerun-if-changed=build.rs");

    // UNWRAP: cargo sets `CARGO_MANIFEST_DIR` for every build script it runs, so the variable is a
    // build-script contract rather than a runtime input.
    let manifest = PathBuf::from(
        env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR for build scripts"),
    );

    let mut tools = tools_in(&manifest).unwrap_or_else(|error| fail(&error));

    // The table is read by a person and walked by a run, so it is written in name order: the
    // listing and the table are then the same list, and two builds of one tree write one file.
    tools.sort_by(|left, right| left.name.cmp(&right.name));

    let mut modules = String::with_capacity(tools.len() * 64);
    let mut rows = Vec::with_capacity(tools.len());
    for tool in &tools {
        // The declaration carries the tool's own first line, so the module and the listing say the
        // same thing and a public module is documented where it is declared.
        modules.push_str("/// ");
        modules.push_str(&tool.about);
        modules.push_str("\npub mod ");
        modules.push_str(&tool.stem);
        modules.push_str(";\n");
        rows.push(row(tool));
    }

    // A table with no row is written `&[]` rather than as two lines holding nothing, which is the
    // form the formatter leaves it in: a generated file is written as the formatter writes one, so
    // a run of `cargo ci fmt` has nothing to change and the next build has nothing to rewrite.
    let table = if rows.is_empty() {
        String::new()
    } else {
        format!("\n{}\n", rows.join("\n"))
    };

    write_if_changed(
        &manifest.join(MODULES_OUTPUT),
        &render(&manifest, MODULES_TEMPLATE, &modules),
    );
    write_if_changed(
        &manifest.join(REGISTRY_OUTPUT),
        &render(&manifest, REGISTRY_TEMPLATE, &table),
    );
}

/// One tool, as its file declares it.
struct Tool {
    /// The file's name, which is the module the entry is reached through.
    stem: String,
    /// The word a run reaches it by: the file's name in kebab case.
    name: String,
    /// What it migrates, from the first line of its entry's doc.
    about: String,
}

/// Reads every tool file and returns the tools they declare.
fn tools_in(manifest: &Path) -> Result<Vec<Tool>, String> {
    let directory = manifest.join(TOOLS_DIR);

    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        // A build with no tool yet is a build carrying no migration: the directory is one the
        // build makes rather than one a person has to.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("reading {}: {error}", directory.display())),
    };

    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        // The file this build writes among the tools is not a tool: it declares them.
        .filter(|path| path.file_name().is_some_and(|name| name != "mod.rs"))
        // A draft parks itself under `__`, the way `.gitignore` says.
        .filter(|path| {
            !path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("__"))
        })
        .collect();
    files.sort();

    let mut tools = Vec::with_capacity(files.len());
    let mut seen: HashMap<String, String> = HashMap::new();
    for path in files {
        let tool = tool_in(&path)?;

        if let Some(other) = seen.insert(tool.name.clone(), tool.stem.clone()) {
            return Err(format!(
                "`{other}.rs` and `{}.rs` both name the tool `{}`",
                tool.stem, tool.name
            ));
        }

        tools.push(tool);
    }

    Ok(tools)
}

/// The tool one file declares, or why it declares none.
fn tool_in(path: &Path) -> Result<Tool, String> {
    let source =
        fs::read_to_string(path).map_err(|error| format!("reading {}: {error}", path.display()))?;
    let file =
        syn::parse_file(&source).map_err(|error| format!("parsing {}: {error}", path.display()))?;

    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or_else(|| format!("{}: the file name is not text", path.display()))?
        .to_owned();

    let entry = file
        .items
        .iter()
        .find_map(|item| match item {
            Item::Fn(function)
                if function.sig.ident == ENTRY && matches!(function.vis, Visibility::Public(_)) =>
            {
                Some(function)
            }
            _ => None,
        })
        .ok_or_else(|| {
            format!(
                "{}: the file declares no `pub fn {ENTRY}`, which is what makes it a tool",
                path.display()
            )
        })?;

    let about = first_doc_line(&entry.attrs).ok_or_else(|| {
        format!(
            "{}: `{ENTRY}` says nothing about itself, and its first doc line is what a listing shows",
            path.display()
        )
    })?;

    Ok(Tool {
        name: kebab_case!(&stem),
        stem,
        about,
    })
}

/// The first line of `attributes`' doc comments, when one says anything.
fn first_doc_line(attributes: &[Attribute]) -> Option<String> {
    attributes.iter().find_map(|attribute| {
        if !attribute.path().is_ident("doc") {
            return None;
        }

        let Meta::NameValue(named) = &attribute.meta else {
            return None;
        };
        let Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) = &named.value
        else {
            return None;
        };

        let line = text.value();
        let line = line.trim();

        (!line.is_empty()).then(|| line.to_owned())
    })
}

/// One row of the table, as the template lays a table out.
fn row(tool: &Tool) -> String {
    format!(
        "    Tool {{\n        name: {name},\n        about: {about},\n        run: {TOOLS_MODULE}::{stem}::{ENTRY},\n    }},",
        name = literal(&tool.name),
        about = literal(&tool.about),
        stem = tool.stem,
    )
}

/// `text` as a Rust string literal, so a quote or a backslash in a sentence stays in it.
fn literal(text: &str) -> String {
    format!("{text:?}")
}

/// Renders one generated file from its template.
///
/// What comes back ends with exactly one newline, which is how the formatter leaves a file: a
/// template whose parameter stood for nothing would otherwise leave the blank line it was on, and
/// a run of `cargo ci fmt` would take it away again.
fn render(manifest: &Path, template: &str, rows: &str) -> String {
    let path = manifest.join(template);
    let source = fs::read_to_string(&path)
        .unwrap_or_else(|error| fail(&format!("reading {}: {error}", path.display())));

    let mut rendered = source.replace(PARAMETER, rows).trim_end().to_owned();
    rendered.push('\n');

    rendered
}

/// Writes `text` to `path`, when the file there is not already what it says.
fn write_if_changed(path: &Path, text: &str) {
    if let Ok(current) = fs::read_to_string(path)
        && current == text
    {
        return;
    }

    if let Some(parent) = path.parent()
        && let Err(error) = fs::create_dir_all(parent)
    {
        fail(&format!("making {}: {error}", parent.display()));
    }

    if let Err(error) = fs::write(path, text) {
        fail(&format!("writing {}: {error}", path.display()));
    }
}

/// Stops the build, naming what stopped it.
fn fail(message: &str) -> ! {
    eprintln!("{message}");
    exit(1);
}
