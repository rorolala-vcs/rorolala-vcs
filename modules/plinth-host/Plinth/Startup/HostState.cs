using Avalonia;
using Avalonia.Media;
using Plinth.Theming;
using RorolalaDesktop.Fonts;

namespace Plinth;

/// <summary>
/// What a run hands the shell, and what the shell reads without being handed it again.
/// </summary>
/// <remarks>
/// Avalonia makes the window itself, so the window's side of the program asks for this state rather
/// than being passed it. The host program records every value here before Avalonia starts, which is
/// also the moment a failure can still be a reason on standard error rather than a window with
/// nothing in it.
/// </remarks>
internal static class HostState
{
    /// <summary>The implementation's answers, which the host program applies before the shell starts.</summary>
    public static PlinthOptions Options { get; set; } = null!;

    /// <summary>The language the command line asked this program to speak, as a locale, `zh-CN`, `en`.</summary>
    /// <remarks>
    /// The command line chooses a language for the run and for itself, and hands the answer over
    /// rather than leaving this program to work it out again: what a run speaks and what the
    /// window it opens speaks are then one choice, made in one place. Null when this program is
    /// started on its own rather than through `rola desktop`.
    /// </remarks>
    public static string? Language { get; private set; }

    /// <summary>The directory the command line was run from.</summary>
    /// <remarks>
    /// A window is opened onto the work the run was being made in, so where that was comes from
    /// the run; looked up here instead it would be this program's own directory, which is wherever
    /// the export put it. Null when this program is started on its own.
    /// </remarks>
    public static string? CurrentDirectory { get; private set; }

    /// <summary>What the run worked out before Avalonia started.</summary>
    /// <remarks>
    /// Recorded the way the language is: Avalonia makes the window itself, so the window's side of
    /// the program asks for what was worked out rather than being handed it.
    /// </remarks>
    public static DesktopState? State { get; set; }

    /// <summary>The style the window's own frame is drawn in.</summary>
    /// <remarks>
    /// What the command line asked for, or (started on its own, where there is nobody to ask) the style
    /// the machine's own desktop is drawn in, which is worked out before Avalonia starts because the window
    /// and its look are both built from it.
    /// </remarks>
    public static WindowStyle WindowStyle { get; private set; } = WindowStyles.Here();

    /// <summary>Whether a caller asked to be told when the window is up.</summary>
    /// <remarks>
    /// What `rola desktop --ready` asks and what `ReadySignal` answers once the window is on the screen.
    /// Recorded with the rest of what the run handed over rather than read where it is answered: what a
    /// caller asked for is state of the run, and the window's side of the program asks for it rather than
    /// being handed it.
    /// </remarks>
    public static bool ReadyAsked { get; private set; }

    /// <summary>Raised when a later start of the program asks this one to come forward.</summary>
    /// <remarks>
    /// A second start of the program does not open a window of its own: what it says is where it was made,
    /// and what that comes to is this run's to work out, a dock opened onto that directory in the main
    /// window, which is not something a channel can decide. Raised on the window's thread.
    /// </remarks>
    public static event Action<string?>? Called;

    /// <summary>Says that a later start asked this one to come forward.</summary>
    /// <remarks>
    /// What a run that was called says is raised through this rather than written to a property, because the
    /// thing that answers a call is the host (a dock opened onto the directory, in a window) and the host
    /// does not exist when the call is received. A run that nobody is listening to yet has nobody to tell,
    /// which cannot happen: listening begins with the host, and the host is what answers.
    /// </remarks>
    /// <param name="directory">Where the run that called was made.</param>
    public static void CalledFrom(string? directory) => Called?.Invoke(directory);

    /// <summary>Avalonia's configuration, shared by the host program and the visual designer.</summary>
    /// <remarks>
    /// The two options below are what make the window's own frame work on a Linux desktop. Neither
    /// backend draws decorations unless it is asked to: X11 hides the window manager's and draws its own
    /// only for a window that extended into them *and* only when this option is on, and Wayland lets the
    /// compositor decide until it is told otherwise, a compositor that would draw a server-side title bar
    /// would then draw one over a window that has its own. Both are experimental in the toolkit and both
    /// are wanted here: a compositor's title bar is the thing this program does not have.
    /// </remarks>
    /// <returns>The builder the shell is started over.</returns>
    public static AppBuilder BuildAvaloniaApp() =>
#pragma warning disable AVALONIA_X11_CSD, AVALONIA_WAYLAND_FORCE_CSD
        AppBuilder
            .Configure<App>()
            .With(
                new FontManagerOptions
                {
                    DefaultFamilyName = NotoSans.Address,
                    // What the Latin face has no glyph for, the machine is otherwise left to answer, and a
                    // Chinese word then comes from whichever face it prefers rather than from one the design
                    // names. The list is what makes that choice the program's.
                    FontFallbacks = Cjk.Fallbacks,
                }
            )
            .With(() => new X11PlatformOptions { EnableDrawnDecorations = true })
            .With(() => new WaylandPlatformOptions { ForceDrawnDecorations = true })
            .UsePlatformDetect()
            .UseWaylandWithFallback()
            .LogToTrace();
#pragma warning restore AVALONIA_X11_CSD, AVALONIA_WAYLAND_FORCE_CSD

    /// <summary>Records what the run handed over: each argument this program answers to, and nothing else.</summary>
    /// <remarks>
    /// An argument that is not one of these is left alone rather than reported, the arguments are
    /// the command line's, and this program is not the only thing that may be reading them.
    /// </remarks>
    /// <param name="args">What the run was started with.</param>
    public static void Record(string[] args)
    {
        foreach (var arg in args)
        {
            if (arg.StartsWith(LanguagePrefix, StringComparison.Ordinal))
            {
                Language = arg[LanguagePrefix.Length..];
            }
            else if (arg.StartsWith(DirectoryPrefix, StringComparison.Ordinal))
            {
                CurrentDirectory = arg[DirectoryPrefix.Length..];
            }
            else if (arg.StartsWith(StylePrefix, StringComparison.Ordinal))
            {
                // A name that is none of the three leaves the machine's own answer standing. The command
                // line refuses a name it does not know before it gets this far, so what is left here is a
                // run started by hand with one written wrong, and a window is a poor place to report it.
                if (WindowStyles.Named(arg[StylePrefix.Length..]) is { } asked)
                {
                    WindowStyle = asked;
                }
            }
            else if (string.Equals(arg, ReadyArg, StringComparison.Ordinal))
            {
                // A flag rather than a name and a value: what it asks for is one thing, and there is nothing
                // to tell it to.
                ReadyAsked = true;
            }
        }
    }

    /// <summary>What the language is handed over as, matching `rola desktop`.</summary>
    private const string LanguagePrefix = "-Lang:";

    /// <summary>What the directory is handed over as, matching `rola desktop`.</summary>
    private const string DirectoryPrefix = "-CurrentDir:";

    /// <summary>What the window style is handed over as, matching `rola desktop`.</summary>
    private const string StylePrefix = "-WindowStyle:";

    /// <summary>What the window's readiness is asked for as, matching `rola desktop`.</summary>
    private const string ReadyArg = "-Ready";
}
