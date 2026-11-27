using Avalonia.Controls;
using Avalonia.Headless;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.LogicalTree;
using Avalonia.Threading;
using RorolalaDesktop.Contract;
using RorolalaDesktop.Hosting;

namespace RorolalaDesktopHost.IntegrationTests;

/// <summary>
/// What the host does when more questions arrive than one window can answer.
/// </summary>
/// <remarks>
/// A question owns the window it is put over, and a question put while another is still to be answered used to
/// be another window over the first. The Wayland backend repeats a key held when a modal window opened for as
/// long as that window is up, so one held key asking one question opened a window for every repeat (Avalonia
/// issues 22060 and 21947). What is checked here is that a repeat put to the same service is one question,
/// that a different question waits its turn, and that nothing is shown while a key is down.
/// </remarks>
public sealed class DialogTests
{
    /// <summary>The same question asked twice is one window, and the second ask is answered nothing.</summary>
    /// <returns>Nothing.</returns>
    [Fact]
    public async Task TheSameQuestionIsAskedOnce()
    {
        var (services, owner) = Open();

        var yes = new DialogChoice("Delete", () => { });

        var question = new Choice("Delete", "hero.psd", [yes, new DialogChoice("Cancel", () => { })]);

        var asked = services.Dialogs.Ask(question);
        var repeated = services.Dialogs.Ask(question);

        Pump();

        Assert.True(repeated.IsCompleted, "a repeat of a question was left waiting");
        Assert.Null(await repeated);

        var shown = Assert.Single(owner.OwnedWindows);

        Click(shown, "Delete");

        Assert.True(asked.IsCompleted, "the question that was shown answered nothing");
        Assert.Same(yes, await asked);

        Assert.Empty(owner.OwnedWindows);

        owner.Close();
    }

    /// <summary>A different question waits for the one on screen rather than standing over it.</summary>
    /// <returns>Nothing.</returns>
    [Fact]
    public async Task ASecondQuestionWaitsForTheOneOnScreen()
    {
        var (services, owner) = Open();

        var first = new DialogChoice("First answer", () => { });
        var second = new DialogChoice("Second answer", () => { });

        var firstAsked = services.Dialogs.Ask(
            new Choice("First", "what the first asks", [first, new DialogChoice("Cancel", () => { })])
        );

        var secondAsked = services.Dialogs.Ask(
            new Choice("Second", "what the second asks", [second, new DialogChoice("Cancel", () => { })])
        );

        Pump();

        var shown = Assert.Single(owner.OwnedWindows);

        Assert.Equal("First", shown.Title);
        Assert.False(secondAsked.IsCompleted, "the second question was asked under the first");

        Click(shown, "First answer");

        Assert.True(firstAsked.IsCompleted);
        Assert.Same(first, await firstAsked);
        Assert.False(secondAsked.IsCompleted, "the second question was answered before it was asked");

        var next = Assert.Single(owner.OwnedWindows);

        Assert.Equal("Second", next.Title);

        Click(next, "Second answer");

        Assert.True(secondAsked.IsCompleted);
        Assert.Same(second, await secondAsked);

        owner.Close();
    }

    /// <summary>A question put from a held key is put once the key is up, and not while it is down.</summary>
    /// <returns>Nothing.</returns>
    [Fact]
    public async Task AQuestionWaitsForTheKeyToComeUp()
    {
        var (services, owner) = Open();

        services.Keys.Down(Key.Delete);

        var asked = services.Dialogs.Ask(
            new Choice("Delete", "hero.psd", [new DialogChoice("Delete", () => { })])
        );

        Pump();

        Assert.Empty(owner.OwnedWindows);
        Assert.False(asked.IsCompleted, "a question was asked while a key was down");

        services.Keys.Up(Key.Delete);

        Pump();

        var shown = Assert.Single(owner.OwnedWindows);

        Click(shown, "Delete");

        Assert.True(asked.IsCompleted);
        Assert.Equal("Delete", (await asked)?.Label);

        owner.Close();
    }

    /// <summary>A window with the services and a window for questions to be put over.</summary>
    /// <returns>The services, and the window the shell names.</returns>
    private static (HostServices Services, Window Owner) Open()
    {
        var services = Host.Services();
        var owner = new Window { Width = 400, Height = 300 };

        owner.Show();
        services.Shell.Window = owner;

        Pump();

        return (services, owner);
    }

    /// <summary>Presses the answer with the words given.</summary>
    /// <param name="dialog">The question window.</param>
    /// <param name="label">What the answer says.</param>
    private static void Click(Window dialog, string label)
    {
        var button = dialog
            .GetLogicalDescendants()
            .OfType<Button>()
            .Single(answer => string.Equals(answer.Content as string, label, StringComparison.Ordinal));

        button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));

        Pump();
    }

    /// <summary>Lets the loop catch up with what a question and an answer started.</summary>
    private static void Pump()
    {
        for (var turn = 0; turn < 8; turn++)
        {
            Dispatcher.UIThread.RunJobs();
            AvaloniaHeadlessPlatform.ForceRenderTimerTick();
            Thread.Sleep(1);
        }
    }
}
