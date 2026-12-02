//! `dotnet-integration-test`: the .NET integration suites under `tests/`.
//!
//! Like the cargo suites beside them, they exercise the Desktop program the way a caller meets it,
//! so what is checked is the program rather than the parts it is made of; unlike them they are run
//! by the .NET test host, since the Desktop program is a .NET program and its suites are written in
//! C#.

use mingling::{
    Grouped,
    macros::{chain, command, empty_result},
    res::ResExitCode,
};
use rola_build::{DEVELOPMENT_USERDATA_NAME, build_programs, dotnet, paths::Workspace};

use super::run_check;
use crate::Next;

/// Runs the .NET integration suites.
#[command(node = "dotnet-integration-test")]
pub fn dotnet_integration_test() -> StateDotnetIntegrationTest {
    StateDotnetIntegrationTest
}

/// The state the check starts in: it names nothing, since every suite under `tests/` is what is run.
#[derive(Grouped)]
pub struct StateDotnetIntegrationTest;

/// Runs each suite on its own, restoring it first and running it with `--no-restore`.
///
/// The programs are built first, since a suite drives plugins that reach the C ABI library: what
/// `ROLA_BIN_DIR` names is where the run finds both.
#[chain]
pub fn handle_dotnet_integration_test(
    _state: StateDotnetIntegrationTest,
    ec: &mut ResExitCode,
) -> Next {
    run_check(
        "dotnet-integration-test",
        "dotnet test tests/*/*.IntegrationTests.csproj -c Release --no-restore",
        ec,
        || {
            let workspace = Workspace::discover()?;
            rola_build::fetch_plinth(&workspace)?;
            rola_build::fetch_fonts(&workspace)?;
            build_programs(DEVELOPMENT_USERDATA_NAME)?;
            let bin_dir = workspace.release_dir()?;

            dotnet::run_integration_suites(&workspace, &bin_dir, DEVELOPMENT_USERDATA_NAME)
        },
    );

    empty_result!()
}
