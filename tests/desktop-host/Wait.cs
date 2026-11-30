using Avalonia.Headless;
using Avalonia.Threading;

namespace RorolalaDesktopHost.IntegrationTests;

/// <summary>
/// Waits for an answer that is read off the window's thread.
/// </summary>
/// <remarks>
/// A directory is read on a worker and drawn when it lands, so a test that reads what a location holds
/// immediately after making it reads an answer that is not there yet. What is waited for here is the
/// answer itself, and the window's loop is drawn while it is waited for.
/// </remarks>
internal static class Wait
{
    /// <summary>Pumps the window's loop until the answer is there, or fails the test.</summary>
    /// <param name="done">Whether the answer is there.</param>
    /// <param name="because">What the wait is for, said when it never comes.</param>
    public static void For(Func<bool> done, string because)
    {
        var until = DateTime.UtcNow.AddSeconds(10);

        while (!done())
        {
            if (DateTime.UtcNow > until)
            {
                throw new InvalidOperationException(because);
            }

            AvaloniaHeadlessPlatform.ForceRenderTimerTick();
            Dispatcher.UIThread.RunJobs();
            Thread.Sleep(5);
        }
    }
}
