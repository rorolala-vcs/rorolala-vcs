using Avalonia.Controls;

namespace Plinth;

/// <summary>
/// The product's answers: where its files live, what it draws, and which dock a call opens.
/// </summary>
/// <remarks>
/// Every member is a value the framework cannot decide. A host program reads one of these before it
/// reads any file, so a member that names a directory is in force before the single instance channel,
/// the preference, the look and the layouts are named.
/// </remarks>
public sealed record PlinthOptions
{
    /// <summary>Where the preference, look, layouts and plugin state are kept.</summary>
    public required string ConfigRoot { get; init; }

    /// <summary>Where the plugin assemblies are discovered.</summary>
    public string PluginDirectory { get; init; } =
        Path.Combine(AppContext.BaseDirectory, "plugins");

    /// <summary>Where the framework's own translations are read.</summary>
    public string TranslationDirectory { get; init; } =
        Path.Combine(AppContext.BaseDirectory, "i18n");

    /// <summary>
    /// The picture the program is known by, or nothing for a program with no icon.
    /// </summary>
    /// <remarks>
    /// Called once, after the log exists and before a window is made. A picture that cannot be read is
    /// a window without an icon rather than a reason not to open one, so the framework catches and
    /// records the failure.
    /// </remarks>
    public Func<WindowIcon?>? ProgramIcon { get; init; }

    /// <summary>
    /// The stable name of the dock a called run opens onto the directory it was made in.
    /// </summary>
    /// <remarks>
    /// Nothing for a host whose product names no such dock: a call then brings the window forward and
    /// opens nothing. A name the running program does not hold is met with the same judgement, and is
    /// recorded in the log rather than refusing the call.
    /// </remarks>
    public string? CalledDock { get; init; }
}
