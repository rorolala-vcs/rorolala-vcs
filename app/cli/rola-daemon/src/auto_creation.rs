//! The run's say about what the daemon may create when it starts.
//!
//! It is a flag for the same reason `--port` is one: whether a missing Vault is made is a property
//! of this run rather than of a command, and it is taken out of the whole argument list before any
//! command sees it. The machine's own preference is what the run overrides, and the flag suppresses
//! every kind of creation the preference allows.

use mingling::{
    ProgramCollect,
    macros::arg,
    picker::{PickerArg, PickerHelper, value::Flag},
    setup::ProgramSetup,
};

/// Global argument that turns every automatic creation off.
///
/// Usage: `--disable-auto-creation`
pub const GLOBAL_ARG_DISABLE_AUTO_CREATION: PickerArg<'static, Flag> =
    arg![disable_auto_creation: Flag];

/// Whether the daemon this run starts may create what it finds missing.
#[derive(Debug, Default, Clone, Copy)]
pub struct ResAutoCreation {
    /// Whether the run turned every automatic creation off.
    disabled: bool,
}

impl ResAutoCreation {
    /// Whether the run allows the daemon to create what it finds missing.
    #[must_use]
    pub const fn enabled(self) -> bool {
        !self.disabled
    }
}

/// A [`ProgramSetup`] that takes `--disable-auto-creation` out of the arguments before any command
/// sees it, and hands the run's answer to whoever asks.
pub struct AutoCreationSetup;

impl<ThisProgram> ProgramSetup<ThisProgram> for AutoCreationSetup
where
    ThisProgram: ProgramCollect<Enum = ThisProgram>,
{
    fn setup(self, program: &mut mingling::Program<ThisProgram>) {
        let picked = program.pick_argument(&GLOBAL_ARG_DISABLE_AUTO_CREATION);

        program.with_resource(ResAutoCreation {
            disabled: matches!(picked, Some(Flag::Active)),
        });
    }
}
