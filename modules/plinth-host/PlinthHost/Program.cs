using Avalonia;
using Avalonia.Controls;
using Plinth;
using Plinth.Configuration;
using RorolalaDesktop.I18n;

namespace PlinthHost;

/// <summary>
/// Starts the shell over the implementation beside it, and reports a run that ends badly.
/// </summary>
/// <remarks>
/// The program is what a caller starts when it wants a window: it reads the implementation's answers
/// before it reads a file, acquires the one running copy, loads the configuration and the plugins,
/// and starts Avalonia. A run that ends with anything but zero is written to the error stream, to a
/// file and to a window, because a launcher has no terminal and a terminal is not there after a
/// launcher closes.
/// </remarks>
internal static class Program
{
    /// <summary>The code a start that found the shell already running ends with.</summary>
    /// <remarks>
    /// That ending is not a failure: it says the window was already there and this start asked it to
    /// come forward. The command line reads the number to tell a call from a window, so a report and
    /// a crash window here would be reporting a perfectly ordinary answer as a fault.
    /// </remarks>
    private const int Called = (int)ExitCode.Called;

    /// <summary>The code a run that threw where nobody caught it ends with.</summary>
    private const int Crashed = 70;

    /// <summary>Runs the shell, and reports a run that did not end cleanly.</summary>
    /// <param name="args">What was handed to this program, passed on unchanged.</param>
    /// <returns>The shell's own exit code.</returns>
    [STAThread]
    public static int Main(string[] args)
    {
        // Before anything else: what a window cannot print has to be reported by the program itself,
        // and a crash in the configuration or in the shell is one the program would otherwise leave as
        // an exit code with nothing behind it.
        Crash.Install();

        var application = ApplicationLoader.Load();
        var options = application?.Options ?? new PlinthOptions { ConfigRoot = ConfigPaths.Root };

        // In this order: the options are the run's state, and the root is what the single instance
        // channel, the preference, the look and the layouts are all named against.
        HostState.Options = options;
        ConfigPaths.Root = options.ConfigRoot;

        // The framework's own directory before any plugin's: merging is first-registration-wins, so a
        // plugin cannot overwrite a word the framework says.
        RolaI18N.SetTranslationDirectory(options.TranslationDirectory);

        // Recorded before Avalonia starts: what was handed over is state of the program, and a reader
        // asks for it without asking whether the answer has arrived yet.
        HostState.Record(args);

        // Before anything else that could open a window, because what a second start is may not be a
        // start at all: one program per user means a start that finds one running is a caller rather
        // than a window, and it ends here with the answer that says which of the two it was.
        var start = SingleInstance.Acquire(HostState.CurrentDirectory);

        if (!start.IsFirst)
        {
            return start.Called ? Called : (int)ExitCode.Clean;
        }

        DesktopState state;

        try
        {
            // Configuration and the plugin load order, worked out before Avalonia starts, so that a
            // failure here is a reason on standard error and an exit code while there is still no
            // window to put a dialog in.
            state = DesktopStartup.Load();
        }
        catch (ConfigurationFailure failure)
        {
            // A configuration the host cannot honour is a reason on standard error and an exit code,
            // which is what the shell itself has always answered: there is no window to put it in,
            // and a window that waits to be closed would be a program that never stops for a caller
            // reading the reason.
            return Refuse((int)failure.Code, failure.Message);
        }

        // The command line's choice wins; started on its own, the file's fallback speaks.
        RolaI18N.SetLocale(HostState.Language ?? state.Preference.Language);

        HostState.State = state;

        try
        {
            var code = HostState.BuildAvaloniaApp().StartWithClassicDesktopLifetime(args);

            // A clean run should have said nothing. A run that ended otherwise is reported here, where
            // the shell's own ending is known rather than guessed from a child process.
            return code == (int)ExitCode.Clean ? code : Report(code, string.Empty);
        }
        catch (Exception error) when (error is not OutOfMemoryException)
        {
            return Report(Crashed, error.ToString());
        }
    }

    /// <summary>Writes a reason to the error stream and answers the code to end with.</summary>
    /// <param name="code">What the shell refused to start with.</param>
    /// <param name="said">The reason.</param>
    /// <returns>The code the run ends with.</returns>
    private static int Refuse(int code, string said)
    {
        WriteError(said);

        return code;
    }

    /// <summary>Writes a report where a person will find it, shows it, and answers the code to end with.</summary>
    /// <param name="code">What the shell ended with.</param>
    /// <param name="said">What it said on the error stream, which may be empty.</param>
    /// <returns>The code the run ends with.</returns>
    private static int Report(int code, string said)
    {
        var report = BuildReport(code, said);
        var log = WriteLog(report);

        // The window comes before the stream: a launcher has already let go of this program's error
        // stream by the time a crash happens, and a write to a stream nobody holds must not be what
        // keeps the report from being seen.
        try
        {
            CrashWindow.Show(report, log);
        }
        catch (Exception error) when (error is not OutOfMemoryException)
        {
            WriteError($"The crash report could not be shown: {error.Message}");
        }

        WriteError(report);

        return code;
    }

    /// <summary>The report a run is given, whether it carried a stack or said nothing at all.</summary>
    /// <param name="code">What the shell ended with.</param>
    /// <param name="said">What it wrote where errors go.</param>
    /// <returns>The report.</returns>
    private static string BuildReport(int code, string said)
    {
        var report = new System.Text.StringBuilder();

        report.AppendLine(
            System.Globalization.CultureInfo.InvariantCulture,
            $"PlinthHost ended with code {code}."
        );
        report.AppendLine(
            System.Globalization.CultureInfo.InvariantCulture,
            $"Working directory: {Environment.CurrentDirectory}"
        );
        report.AppendLine();
        report.AppendLine(
            said.Length > 0 ? said : "The shell said nothing on its error stream before it ended."
        );

        return report.ToString();
    }

    /// <summary>Writes the report beside the other crash reports, and answers where.</summary>
    /// <param name="report">What to write.</param>
    /// <returns>The file, or nothing when it could not be written.</returns>
    private static string? WriteLog(string report)
    {
        try
        {
            var directory = Path.Combine(Path.GetTempPath(), "plinth");
            var path = Path.Combine(
                directory,
                $"plinth-crash-{DateTime.Now:yyyyMMdd-HHmmss}-{Environment.ProcessId}.log"
            );

            Directory.CreateDirectory(directory);
            File.WriteAllText(path, report);

            return path;
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            return null;
        }
    }

    /// <summary>Writes to the error stream, which a launcher may have let go of by the time it is written.</summary>
    /// <param name="said">What to write.</param>
    private static void WriteError(string said)
    {
        try
        {
            Console.Error.WriteLine(said);
            Console.Error.Flush();
        }
        catch (Exception error) when (error is IOException or ObjectDisposedException)
        {
            // The report is also in the window and the log, so a closed stream is a reason to stop
            // writing rather than a reason to lose the report.
        }
    }
}
