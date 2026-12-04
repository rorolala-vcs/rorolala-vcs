//! `integration-test`: the integration suites under `tests/`.
//!
//! What either kind of suite checks is the program a caller meets rather than the parts it is made
//! of: a cargo suite is a program rather than a test crate, because what it does is what a caller
//! does, it is run, and it complains, by ending non-zero, when what came back was not what it
//! expected. That is also what lets one do what a test cannot: serve a Vault, reach it, and stop it
//! again.
//!
//! The cargo suites are a workspace of their own, so they are run from beside it: where a suite is
//! run from is what picks its target directory out of `tests/.cargo/config.toml`, which is how
//! running them leaves nothing inside the workspace they test.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use mingling::{
    Grouped,
    macros::{chain, command, empty_result},
    res::ResExitCode,
};
use rola_build::{Error, paths::Workspace, toolchain::Tool};

use super::run_check;
use crate::Next;

/// Runs the integration suites under `tests/`.
#[command(node = "integration-test")]
pub fn integration_test() -> StateIntegrationTest {
    StateIntegrationTest
}

/// The state the check starts in: it names nothing, since every suite under `tests/` is what is run.
#[derive(Grouped)]
pub struct StateIntegrationTest;

/// The suite that compiles C against the built shared library, and so needs one to exist.
const FFI_SUITE: &str = "ffi-c";

/// The suite that compiles C++ against the generated and hand-written headers, and needs the same
/// library.
const CXX_SUITE: &str = "ffi-cxx";

/// Whether this build is for a musl target, which has no shared library to link against.
pub(super) fn is_musl(workspace: &Workspace) -> bool {
    workspace
        .target_triple()
        .is_some_and(|triple| triple.contains("musl"))
}

/// Why a suite is not run here, when it is not.
///
/// Only the two compiled-against-the-library suites have a reason, and they share it: both link the
/// shared library, which a musl target does not make, and both are POSIX programs, which a platform
/// whose C and C++ toolchains are not is not.
fn skipped(suite: &str, workspace: &Workspace) -> Option<&'static str> {
    if suite != FFI_SUITE && suite != CXX_SUITE {
        return None;
    }

    if is_musl(workspace) {
        return Some("a musl build has no shared C ABI library to link");
    }

    if cfg!(windows) {
        return Some(if suite == FFI_SUITE {
            "the suite is POSIX C, and this platform's C toolchain is not"
        } else {
            "the suite is POSIX C++, and this platform's C++ toolchain is not"
        });
    }

    None
}

/// Runs the cargo suites one at a time, then the .NET ones, and names every suite that failed.
fn run_integration_test() -> Result<(), Error> {
    let workspace = Workspace::discover()?;
    rola_build::build_programs(rola_build::DEVELOPMENT_USERDATA_NAME)?;

    // The programs are named to a suite by where they are, which has to be said before the suites
    // are entered: from here on, everything is relative to `tests/`.
    let tests = workspace.root().join("tests");
    let bin_dir = workspace.release_dir()?;
    let mut failed: Vec<String> = Vec::new();

    for suite in cargo_suites(&tests)? {
        let name = suite
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or_default()
            .to_owned();

        // The C and C++ ABI suites are met by compiling programs against the built shared library
        // and linking it, and that needs two things this run may not have: a shared library, which
        // a musl build does not make (rustc refuses a `cdylib` whose C runtime is static, and the
        // dynamic one needs a musl `libgcc_s` a glibc machine does not carry, see
        // `rola_build::ops::library`), and a POSIX C or C++ toolchain, which the suites are written
        // for: `mkdtemp`, `cc -std=c11`, `c++ -std=c++23`, `-Wl,-rpath,`. A suite is skipped where
        // either is missing and run where both hold.
        if let Some(reason) = skipped(&name, &workspace) {
            println!("==> {name}/ skipped: {reason}");
            continue;
        }

        println!("==> {name}/");

        let manifest = suite.join("Cargo.toml");
        let manifest = manifest.to_string_lossy().into_owned();
        let status = Tool::cargo().status_in(
            &tests,
            &[
                ("ROLA_BIN_DIR", bin_dir.as_os_str()),
                (
                    rola_build::USERDATA_NAME_ENV_VAR,
                    OsStr::new(rola_build::DEVELOPMENT_USERDATA_NAME),
                ),
            ],
            ["run", "--manifest-path", &manifest],
        )?;

        if !status.success() {
            failed.push(format!("{name}/"));
        }
    }

    // The .NET suites are run after them, all together, for the same reason: one run reports every
    // suite that failed. The framework the projects reference and the face the programs are drawn in
    // are fetched before them, since the projects are evaluated by that run and the fonts are fetched
    // into the framework's clone.
    if let Err(error) = rola_build::fetch_plinth(&workspace) {
        eprintln!("{error}");
        failed.push("plinth".to_owned());
    }

    if let Err(error) = rola_build::fetch_fonts(&workspace) {
        eprintln!("{error}");
        failed.push("fonts".to_owned());
    }

    if let Err(error) = rola_build::dotnet::run_integration_suites(
        &workspace,
        &bin_dir,
        rola_build::DEVELOPMENT_USERDATA_NAME,
    ) {
        eprintln!("{error}");
        failed.push(".NET".to_owned());
    }

    if failed.is_empty() {
        return Ok(());
    }

    println!("==> failed: {}", failed.join(" "));

    Err(Error::Status {
        program: "the integration suites".to_owned(),
        code: 1,
    })
}

/// The suites under `tests/` that are cargo packages: a directory with a `Cargo.toml` is one.
fn cargo_suites(tests: &Path) -> Result<Vec<PathBuf>, Error> {
    let entries = std::fs::read_dir(tests).map_err(|error| Error::Io {
        doing: "reading the integration suites",
        detail: format!("{}: {error}", tests.display()),
    })?;

    let mut suites = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| Error::Io {
            doing: "reading the integration suites",
            detail: error.to_string(),
        })?;

        let path = entry.path();
        if path.is_dir() && path.join("Cargo.toml").is_file() {
            suites.push(path);
        }
    }

    suites.sort();

    Ok(suites)
}

/// Runs the cargo suites, then the .NET ones.
#[chain]
pub fn handle_integration_test(_state: StateIntegrationTest, ec: &mut ResExitCode) -> Next {
    run_check(
        "integration-test",
        "cargo run --manifest-path tests/*/Cargo.toml; dotnet test tests/*/*.IntegrationTests.csproj",
        ec,
        run_integration_test,
    );

    empty_result!()
}
