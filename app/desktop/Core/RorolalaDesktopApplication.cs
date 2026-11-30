using Plinth;
using Rorolala;

namespace RorolalaDesktop;

/// <summary>
/// RorolalaDesktop's answers to what the Plinth framework cannot know.
/// </summary>
/// <remarks>
/// The configuration sits under the product's own user data directory, so the desktop and the
/// command line keep their files beside each other. The window's picture is the product's, and the
/// dock a called run opens is the File System's browser, which is what a directory is looked at in.
/// </remarks>
public sealed class RorolalaDesktopApplication : IPlinthApplication
{
    /// <inheritdoc />
    public PlinthOptions Options { get; } = new()
    {
        ConfigRoot = UserDataPaths.Desktop,
        ProgramIcon = AppIcon.Load,
        CalledDock = "rorolala.file_system.browser",
    };
}
