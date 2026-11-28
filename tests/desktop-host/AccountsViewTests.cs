using System.Diagnostics;

using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Headless;
using Avalonia.Threading;
using Avalonia.Interactivity;
using Avalonia.VisualTree;

using FileSystemPlugin;
using RorolalaDesktop.I18n;
using RorolalaVCSPlugin;
using Vcs = global::RorolalaVCSPlugin.RorolalaVCSPlugin;

namespace RorolalaDesktopHost.IntegrationTests;

/// <summary>
/// The Accounts dock drawn over a real key store: its heading, its marks and the buttons a row offers.
/// </summary>
/// <remarks>
/// The fixture is made by the command line, since what an account is and which one is in use are its
/// answers. What is checked here is the pane's own shape: the heading and its plus, the mark of the
/// account in use, and the square buttons a row wears, which is what the design states rather than
/// what the command line does.
/// </remarks>
public sealed class AccountsViewTests
{
    /// <summary>The pane is a heading, a mark for the account in use, and square row actions.</summary>
    [Fact]
    public void TheAccountsPaneDrawsItsHeadingMarksAndSquareActions()
    {
        Environment.SetEnvironmentVariable("ROLA_EXE", Program());

        var parent = Scratch.New("accounts-view");
        var workspace = Path.Combine(parent, "ws");
        const string name = "alice";

        Given(parent, "create", workspace);
        Given(workspace, "key", "generate", "--install", name);
        Given(workspace, "account", name);

        BaseDirectory.Publish(workspace);

        var services = Host.Services();
        var plugin = new Vcs();

        plugin.Initialize(services.For(plugin.Manifest.Id, 1));

        var registration = services.Docks.Registrations.Single(dock =>
            dock.DockNameId == RorolalaDocks.AccountsNameId
        );
        var view = Assert.IsType<AccountsPanel>(registration.Create().View);
        var window = new Window
        {
            Width = 560,
            Height = 380,
            Content = view,
        };

        window.Show();

        try
        {
            PumpUntil(() =>
                view.GetVisualDescendants()
                    .OfType<TextBlock>()
                    .Any(block => string.Equals(block.Text, name, StringComparison.Ordinal))
            );

            var words = view.GetVisualDescendants()
                .OfType<TextBlock>()
                .Select(block => block.Text)
                .ToHashSet(StringComparer.Ordinal);

            // The heading is the Accounts label, and the plus that asks for a new pair wears a flyout.
            Assert.Contains(
                RolaI18N.Get("rorolala_vcs.accounts.title").ToUpperInvariant(),
                words
            );

            var add = Assert.Single(
                view.GetVisualDescendants().OfType<Button>(),
                button =>
                    string.Equals(
                        ToolTip.GetTip(button) as string,
                        RolaI18N.Get("rorolala_vcs.accounts.create_tip"),
                        StringComparison.Ordinal
                    )
            );

            // The plus opens a name bubble in the window's own layer rather than a flyout, so the
            // field belongs to the window's input context and a Chinese composition can be typed
            // in it. The bubble is the field alone: Enter makes the pair and Escape leaves it, and
            // no button stands beside the field.
            Assert.Null(add.Flyout);

            add.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));

            var watermark = RolaI18N.Get("rorolala_vcs.accounts.name_watermark");
            PumpUntil(() =>
                window.GetVisualDescendants()
                    .OfType<TextBox>()
                    .Any(box =>
                        string.Equals(box.PlaceholderText, watermark, StringComparison.Ordinal)
                    )
            );

            var field = Assert.Single(
                window.GetVisualDescendants().OfType<TextBox>(),
                box => string.Equals(box.PlaceholderText, watermark, StringComparison.Ordinal)
            );
            var presenter = Assert.IsType<FlyoutPresenter>(field.Parent);

            Assert.Same(field, presenter.Content);

            // The account in use is the row with the mark beside its name and the green Use among
            // its actions: the three square buttons are the use, the export and the removal.
            var at = view.GetVisualDescendants()
                .OfType<TextBlock>()
                .Single(block => string.Equals(block.Text, name, StringComparison.Ordinal));
            var about = Assert.IsType<StackPanel>(at.Parent);
            var row = Assert.IsType<Border>(about.Parent?.Parent);

            Assert.Contains(
                about.GetVisualDescendants().OfType<TextBlock>(),
                block =>
                    string.Equals(
                        block.Text,
                        RolaI18N.Get("rorolala_vcs.accounts.current").ToUpperInvariant(),
                        StringComparison.Ordinal
                    )
            );

            var actions = row.GetVisualDescendants().OfType<Button>().ToArray();

            Assert.Equal(3, actions.Length);
            Assert.All(actions, button => Assert.Equal(24, button.Width));

            var tips = actions.Select(button => ToolTip.GetTip(button) as string).ToHashSet();

            Assert.Contains(RolaI18N.Get("rorolala_vcs.accounts.use"), tips);
            Assert.Contains(RolaI18N.Get("rorolala_vcs.accounts.export"), tips);
            Assert.Contains(RolaI18N.Get("rorolala_vcs.accounts.remove"), tips);
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Runs one command in a directory, failing the test when it does not end successfully.</summary>
    /// <param name="directory">Where to run it.</param>
    /// <param name="arguments">What the command is told.</param>
    private static void Given(string directory, params string[] arguments)
    {
        var start = new ProcessStartInfo(Program()) { WorkingDirectory = directory };

        foreach (var argument in arguments)
        {
            start.ArgumentList.Add(argument);
        }

        using var command = Process.Start(start)!;

        command.WaitForExit();

        Assert.Equal(0, command.ExitCode);
    }

    /// <summary>The built command line, whose directory the suites are told.</summary>
    /// <returns>The program to run.</returns>
    private static string Program() =>
        Path.Combine(
            Environment.GetEnvironmentVariable("ROLA_BIN_DIR")
                ?? throw new InvalidOperationException("the suites are run with ROLA_BIN_DIR"),
            OperatingSystem.IsWindows() ? "rola.exe" : "rola"
        );

    /// <summary>Lets the layout run until what is waited for is drawn, or fails after a while.</summary>
    /// <param name="done">Whether what is waited for is there.</param>
    private static void PumpUntil(Func<bool> done)
    {
        var until = DateTime.UtcNow.AddSeconds(10);

        while (DateTime.UtcNow < until)
        {
            Dispatcher.UIThread.RunJobs();
            AvaloniaHeadlessPlatform.ForceRenderTimerTick();

            if (done())
            {
                return;
            }

            Thread.Sleep(20);
        }

        Assert.True(done(), "the accounts were not read");
    }
}
