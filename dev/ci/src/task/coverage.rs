//! `coverage`: the tests and the integration suites under LLVM source-based coverage.
//!
//! The environment is `cargo llvm-cov show-env`, which names the instrumenting `RUSTC_WRAPPER` and
//! the profraw template. The two phases are the gate's own commands, run as children, so nothing
//! here restates what a test run or a suite run is. The report counts `src/` and `modules/` only.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use mingling::{
    Grouped,
    macros::{chain, command, empty_result},
    res::ResExitCode,
};
use rola_build::{Error, paths::Workspace, toolchain::Tool};

use super::integration_test::is_musl;
use super::run_check;
use crate::Next;
use crate::reporter::Reporter;

/// Where the report is written, under the workspace root.
const COVERAGE: &str = ".cache/reports/coverage";

/// The files that are instrumented but are not what this report measures.
///
/// `cargo-llvm-cov` can only ignore, so the pattern names every directory the workspace holds
/// besides `src/` and `modules/`. `build.rs` and `protocol-macros` run at compile time, and a line
/// about them is not a line about behaviour.
const IGNORE: &str = r"(^|[/\\])(app|dev|tests|utils)([/\\])|(^|[/\\])protocol-macros([/\\])|(^|[/\\])(Cargo|\.cargo)([/\\])registry([/\\])|(^|[/\\])rustc([/\\])|(^|[/\\])build\.rs$";

/// Runs the tests and the integration suites under LLVM coverage.
#[command(node = "coverage")]
pub fn coverage() -> StateCoverage {
    StateCoverage
}

/// The state the coverage run starts in: it names nothing, since every phase is what is run.
#[derive(Grouped)]
pub struct StateCoverage;

/// Runs both phases, then writes the report, and reports a failure of either phase.
#[chain]
pub fn handle_coverage(_state: StateCoverage, ec: &mut ResExitCode) -> Next {
    Reporter::new().clean();

    run_check("coverage", "cargo ci coverage", ec, run_coverage);

    if let Err(error) = Reporter::new().collect() {
        eprintln!("warning: {error}");
    }

    empty_result!()
}

/// Runs the phases under the coverage environment, then writes the report.
///
/// # Errors
///
/// Reports whatever `cargo llvm-cov` or a phase reports, and [`Error::Io`] when the report
/// directory cannot be made.
fn run_coverage() -> Result<(), Error> {
    let workspace = Workspace::discover()?;

    // A report is of this run: profraw files left by another one are not part of it.
    Tool::cargo().run(["llvm-cov", "clean", "--profraw-only"])?;

    let environment = show_env()?;
    let environment: Vec<(&str, &OsStr)> = environment
        .iter()
        .map(|(name, value)| (name.as_str(), OsStr::new(value.as_str())))
        .collect();

    let test_failed = Tool::cargo()
        .run_with_env(&environment, ["ci", "test"])
        .inspect_err(|error| eprintln!("{error}"))
        .is_err();

    let integration_failed = Tool::cargo()
        .run_with_env(&environment, ["ci", "integration-test"])
        .inspect_err(|error| eprintln!("{error}"))
        .is_err();

    // The C suite is what exercises the shared library, and the report adds it only where the suite
    // runs. Building it here under the same environment keeps the object and the profile from the
    // same run, which a stale library from an earlier export does not.
    let library_built = build_release_library(&workspace, &environment);

    write_report(&workspace, &environment, library_built)?;

    if test_failed || integration_failed {
        return Err(Error::Status {
            program: "the coverage run".to_owned(),
            code: 1,
        });
    }

    Ok(())
}

/// Whether the report can include the release C ABI shared library.
///
/// The C suites are the only callers of the standalone copies, and they are skipped on Windows and
/// musl: the platform's C toolchain is not POSIX there, and a musl build makes no cdylib.
fn uses_release_library(workspace: &Workspace) -> bool {
    !cfg!(windows) && !is_musl(workspace)
}

/// Builds the release C ABI library under the coverage environment, answering whether it can be
/// reported.
///
/// The command is the one `tests/ffi-c` runs, so a warm cache makes it a no-op and a changed tree
/// rebuilds the object the report reads. A failure is a warning: the report is still written, just
/// without the object.
fn build_release_library(workspace: &Workspace, environment: &[(&str, &OsStr)]) -> bool {
    if !uses_release_library(workspace) {
        return true;
    }

    match Tool::cargo().status_in(
        workspace.root(),
        environment,
        ["build", "--release", "--all-features", "-p", "rorolala-ffi"],
    ) {
        Ok(status) if status.success() => true,
        Ok(status) => {
            eprintln!("warning: building the release C ABI library ended with {status}");
            false
        }
        Err(error) => {
            eprintln!("warning: {error}");
            false
        }
    }
}

/// The environment `cargo llvm-cov` builds and runs under.
///
/// # Errors
///
/// Reports [`Error::Tool`] when `cargo` cannot be started, and [`Error::Missing`] when
/// `cargo llvm-cov show-env` did not answer.
fn show_env() -> Result<Vec<(String, String)>, Error> {
    let output = Tool::cargo().capture(["llvm-cov", "show-env"])?;

    if !output.status.success() {
        return Err(Error::Missing {
            summary: "`cargo llvm-cov` could not read its environment".to_owned(),
            advice: vec![
                "cargo install cargo-llvm-cov --version 0.9.3 --locked".to_owned(),
                "rustup component add llvm-tools-preview".to_owned(),
            ],
        });
    }

    Ok(parse_show_env(&String::from_utf8_lossy(&output.stdout)))
}

/// Reads `NAME='value'` lines into pairs.
fn parse_show_env(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (name, value) = line.split_once('=')?;
            let name = name.trim();
            if name.is_empty() {
                return None;
            }
            let value = value.trim();
            let value = value
                .strip_prefix('\'')
                .and_then(|value| value.strip_suffix('\''))
                .unwrap_or(value);
            Some((name.to_owned(), value.to_owned()))
        })
        .collect()
}

/// The file name `tests/ffi-c` looks for beside the programs.
fn library_file_name() -> String {
    format!(
        "{}rorolala{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    )
}

/// The release shared library, when this platform builds one and the build left it.
fn release_library(workspace: &Workspace) -> Option<PathBuf> {
    if !uses_release_library(workspace) {
        return None;
    }

    let library = workspace.release_dir().ok()?.join(library_file_name());
    library.is_file().then_some(library)
}

/// Whether `cargo llvm-cov report` knows `--object`.
fn help_mentions_object(help: &str) -> bool {
    help.contains("--object")
}

/// Whether the installed `cargo llvm-cov` accepts the report's `--object`.
///
/// The skill pins 0.9.3, which has it; the probe keeps a run on an older install working instead of
/// failing on an unknown option.
fn supports_object() -> bool {
    Tool::cargo()
        .capture(["llvm-cov", "report", "--help"])
        .is_ok_and(|output| {
            help_mentions_object(&String::from_utf8_lossy(&output.stdout))
                || help_mentions_object(&String::from_utf8_lossy(&output.stderr))
        })
}

/// The `--object` value, relative to the workspace root.
///
/// The flag parses its value by splitting on spaces or commas, so an absolute path under a checkout
/// with either would become several paths. The report runs from the root, where the returned path is
/// one argument.
fn object_argument(root: &Path, library: &Path) -> Option<OsString> {
    let relative = library.strip_prefix(root).ok()?;
    let text = relative.to_str()?;
    if text.contains(' ') || text.contains(',') {
        return None;
    }

    Some(relative.as_os_str().to_owned())
}

/// The `--object` arguments for the report, empty when it cannot use them.
fn report_objects(workspace: &Workspace, library_built: bool) -> Vec<OsString> {
    if !library_built || !uses_release_library(workspace) || !supports_object() {
        return Vec::new();
    }

    let Some(library) = release_library(workspace) else {
        return Vec::new();
    };
    let Some(relative) = object_argument(workspace.root(), &library) else {
        eprintln!(
            "warning: the release C ABI library path cannot be passed as one object; the report \
             omits it"
        );
        return Vec::new();
    };

    vec![OsString::from("--object"), relative]
}

/// Writes the summary, the lcov file and the html pages.
///
/// # Errors
///
/// Reports [`Error::Io`] when the directory cannot be made, and whatever `cargo llvm-cov report`
/// reports after that.
fn write_report(
    workspace: &Workspace,
    environment: &[(&str, &OsStr)],
    library_built: bool,
) -> Result<(), Error> {
    let directory = workspace.root().join(COVERAGE);
    std::fs::create_dir_all(&directory).map_err(|error| Error::Io {
        doing: "creating the coverage report directory",
        detail: format!("{}: {error}", directory.display()),
    })?;

    let objects = report_objects(workspace, library_built);
    let lcov = directory.join("lcov.info");
    let html = directory.join("html");

    report(workspace, environment, &objects, &[])?;
    report(
        workspace,
        environment,
        &objects,
        &[
            OsStr::new("--lcov"),
            OsStr::new("--output-path"),
            lcov.as_os_str(),
        ],
    )?;
    report(
        workspace,
        environment,
        &objects,
        &[
            OsStr::new("--html"),
            OsStr::new("--output-dir"),
            html.as_os_str(),
        ],
    )
}

/// Runs `cargo llvm-cov report` from the workspace root, with the report environment, the extra
/// objects and `extra`.
fn report(
    workspace: &Workspace,
    environment: &[(&str, &OsStr)],
    objects: &[OsString],
    extra: &[&OsStr],
) -> Result<(), Error> {
    // `report` already collects every workspace member the manifest names, so `--workspace` would restate it.
    let mut arguments: Vec<OsString> = vec![
        OsString::from("llvm-cov"),
        OsString::from("report"),
        OsString::from("--manifest-path"),
        workspace.manifest_path().as_os_str().to_owned(),
        OsString::from("--ignore-filename-regex"),
        OsString::from(IGNORE),
    ];
    arguments.extend(objects.iter().cloned());
    arguments.extend(extra.iter().map(|argument| (*argument).to_owned()));

    let status = Tool::cargo().status_in(workspace.root(), environment, arguments)?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::Status {
            program: "cargo llvm-cov report".to_owned(),
            code: status.code().unwrap_or(1),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{help_mentions_object, library_file_name, object_argument, parse_show_env};

    #[test]
    fn the_environment_is_read_as_names_and_values() {
        let parsed =
            parse_show_env("LLVM_PROFILE_FILE='a b-%p.profraw'\nRUSTC_WRAPPER=cargo-llvm-cov\n\n");

        assert_eq!(
            parsed,
            vec![
                ("LLVM_PROFILE_FILE".to_owned(), "a b-%p.profraw".to_owned()),
                ("RUSTC_WRAPPER".to_owned(), "cargo-llvm-cov".to_owned()),
            ]
        );
    }

    #[test]
    fn help_names_the_object_flag_only_when_present() {
        assert!(help_mentions_object("  --object <PATH>\n"));
        assert!(!help_mentions_object("  --output-path <PATH>\n"));
    }

    #[test]
    fn library_is_named_the_way_the_c_suite_looks_for_it() {
        assert_eq!(
            library_file_name(),
            format!(
                "{}rorolala{}",
                std::env::consts::DLL_PREFIX,
                std::env::consts::DLL_SUFFIX
            )
        );
    }

    #[test]
    fn object_is_relative_to_the_workspace_root() {
        let root = Path::new("workspace");
        let library = root
            .join(".cache")
            .join("rs-target")
            .join("release")
            .join("librororala.so");
        let relative = Path::new(".cache")
            .join("rs-target")
            .join("release")
            .join("librororala.so");

        assert_eq!(
            object_argument(root, &library),
            Some(relative.into_os_string())
        );
    }

    #[test]
    fn object_with_a_space_or_comma_is_refused() {
        let root = Path::new("workspace");
        let with_space = root
            .join(".cache")
            .join("with space")
            .join("librororala.so");
        let with_comma = root
            .join(".cache")
            .join("with,comma")
            .join("librororala.so");

        assert_eq!(object_argument(root, &with_space), None);
        assert_eq!(object_argument(root, &with_comma), None);
    }

    #[test]
    fn object_outside_the_root_is_refused() {
        let root = Path::new("workspace");
        let library = Path::new("elsewhere").join("librororala.so");

        assert_eq!(object_argument(root, &library), None);
    }
}
