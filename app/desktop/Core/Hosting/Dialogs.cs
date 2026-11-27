using Avalonia;
using Avalonia.Controls;
using Avalonia.Layout;
using Avalonia.Markup.Xaml.MarkupExtensions;
using Avalonia.Media;
using Avalonia.Threading;
using RorolalaDesktop.Contract;
using RorolalaDesktop.Logging;
using RorolalaDesktop.Notifications;

namespace RorolalaDesktop.Hosting;

/// <summary>
/// Questions put to the user over the host's windows, drawn the way the rest of the program is.
/// </summary>
/// <remarks>
/// One instance for the whole host rather than one per plugin, because a dialog belongs to a window
/// rather than to whoever asked: the window is the host's, and which plugin wrote the words says nothing
/// about where the question is shown.
/// <para>
/// Shown on the window the shell names, which is the one the user is in: a question put from a dock that
/// has been torn out into a window of its own is asked over that window, and when that window closes the
/// shell moves to one still up, so a question is never put over a window that is gone. A plugin may ask
/// from any thread, so the showing is moved onto the loop's own.
/// </para>
/// <para>
/// One question at a time, in the order they were put. A question owns the window it is shown over, so a
/// second one asked while the first is still to be answered waits rather than opening a second window over a
/// window that is already answering. A question whose words are those of one already waiting or on screen is
/// that question rather than another one: it is dropped, and a caller waiting for its answer is answered
/// nothing rather than left waiting.
/// </para>
/// <para>
/// Nothing is asked while a key is down. A question takes the keyboard from the window it is put over, and
/// the toolkit on Wayland goes on repeating a key it can no longer see released, which is a question asked
/// again for every repeat (see <see cref="KeysDown"/>). What a held key asks for is therefore put once the
/// key is up, which is a moment later for a press and the end of the hold for a key held on purpose.
/// </para>
/// </remarks>
internal sealed class Dialogs : IDialogs
{
    /// <summary>How often a question waiting for a key to come up looks again.</summary>
    /// <remarks>
    /// The release is heard about and does not wait for this. The look is for a key whose release the host
    /// never hears, which <see cref="KeysDown"/> lets go of after a while.
    /// </remarks>
    private static readonly TimeSpan LookAgain = TimeSpan.FromMilliseconds(100);

    /// <summary>The window a question is shown on.</summary>
    private readonly Shell _shell;

    /// <summary>Where the two answers are written in the language the program speaks.</summary>
    private readonly I18nService _i18n;

    /// <summary>The picture the program is known by, or nothing when the platform has none.</summary>
    private readonly WindowIcon? _icon;

    /// <summary>Where a notification is put so that the window shows it.</summary>
    private readonly NotificationCenter _notifications;

    /// <summary>Which keys are down, which is what a question waits on before it is put.</summary>
    private readonly KeysDown _keys;

    /// <summary>Where a question that is dropped rather than asked is said.</summary>
    private readonly ILog _log;

    /// <summary>The questions waiting for the one on screen to be answered, in the order they were put.</summary>
    private readonly Queue<Question> _waiting = [];

    /// <summary>The words of the questions waiting or on screen, so a repeat of one is seen for what it is.</summary>
    private readonly HashSet<string> _known = new(StringComparer.Ordinal);

    /// <summary>Whether a question is on screen.</summary>
    private bool _open;

    /// <summary>The look again for a key whose release was never heard, or nothing when nothing is waiting.</summary>
    private DispatcherTimer? _looking;

    /// <summary>Makes the dialogs over the window they are shown on, the words they use and the keys in it.</summary>
    /// <param name="shell">The window a question is shown on.</param>
    /// <param name="i18n">Where the two answers are written.</param>
    /// <param name="icon">The picture the program is known by, for the window a question is put in.</param>
    /// <param name="notifications">Where a notification is put for the window's stack.</param>
    /// <param name="keys">Which keys are down in the window a question would be shown on.</param>
    /// <param name="log">Where a question that is dropped rather than asked is said.</param>
    public Dialogs(
        Shell shell,
        I18nService i18n,
        WindowIcon? icon,
        NotificationCenter notifications,
        KeysDown keys,
        LogService log
    )
    {
        ArgumentNullException.ThrowIfNull(shell);
        ArgumentNullException.ThrowIfNull(i18n);
        ArgumentNullException.ThrowIfNull(notifications);
        ArgumentNullException.ThrowIfNull(keys);
        ArgumentNullException.ThrowIfNull(log);

        _shell = shell;
        _i18n = i18n;
        _icon = icon;
        _notifications = notifications;
        _keys = keys;
        _log = log.For("rorolala.desktop.dialogs");

        // A release is what a waiting question is waiting for, so it is answered here rather than only
        // looked for below. Deferred to the next turn of the loop, because the question takes the keyboard
        // away from the window, and the release being read is not finished with it yet.
        _keys.Released += (_, _) => Dispatcher.UIThread.Post(Pump, DispatcherPriority.Background);
    }

    /// <inheritdoc />
    public void Show(Dialog dialog)
    {
        ArgumentNullException.ThrowIfNull(dialog);

        OnLoop(() => _ = Wait(dialog.Title, dialog.Message, () => Present(dialog)));
    }

    /// <inheritdoc />
    public void Choose(Choice choice)
    {
        ArgumentNullException.ThrowIfNull(choice);

        OnLoop(() => _ = ChooseOnLoop(choice));
    }

    /// <inheritdoc />
    public Task<DialogChoice?> Ask(Choice choice)
    {
        ArgumentNullException.ThrowIfNull(choice);

        if (Dispatcher.UIThread.CheckAccess())
        {
            return Wait(choice.Title, choice.Message, () => Present(choice));
        }

        // The answer is taken on the loop's own thread, and the asking thread waits for it: the
        // controls belong to that thread, and a caller that asked from a worker has nothing to draw
        // them with. The source is completed rather than the task being handed over, because the
        // answer is not known until the window is closed.
        var answer = new TaskCompletionSource<DialogChoice?>(
            TaskCreationOptions.RunContinuationsAsynchronously
        );

        Dispatcher.UIThread.Post(async () =>
        {
            try
            {
                answer.TrySetResult(await Wait(choice.Title, choice.Message, () => Present(choice)));
            }
            catch (Exception error) when (error is not OutOfMemoryException)
            {
                answer.TrySetException(error);
            }
        });

        return answer.Task;
    }

    /// <inheritdoc />
    public void Report(Report report)
    {
        ArgumentNullException.ThrowIfNull(report);

        // A report is one line of what happened, so it is drawn as one: the same card as every other
        // notification, with the failure's red rather than a window that has to be closed before the
        // work can go on.
        var message = report.Message;

        _notifications.Post(
            new Notification(
                NotificationLevel.Error,
                report.Title,
                () =>
                    new TextBlock
                    {
                        Text = message,
                        TextWrapping = TextWrapping.Wrap,
                    }
            )
        );
    }

    /// <inheritdoc />
    public void Notify(Notification notification) => _notifications.Post(notification);

    /// <summary>Shows a question with several answers, and runs the one that is chosen.</summary>
    /// <remarks>
    /// The action is run on the loop's own thread and after the window is gone, which is the same order
    /// <see cref="Show(Dialog)"/> runs its own consequence in: what an answer does may rebuild the view
    /// the question was asked over, and rebuilding it while the dialog still owns the loop would be
    /// doing it under the window that is closing.
    /// </remarks>
    /// <param name="choice">The question and its answers.</param>
    private async Task ChooseOnLoop(Choice choice)
    {
        var picked = await Wait(choice.Title, choice.Message, () => Present(choice));

        picked?.Chosen();
    }

    /// <summary>Puts a question behind the ones already waiting, and answers once it has been put.</summary>
    /// <remarks>
    /// The words are what a repeat of a question is recognized by, because a question is put by whoever wants
    /// the answer and not by the window it is shown on: the same question asked twice is one question, and the
    /// second ask is answered nothing rather than with the first one's answer.
    /// </remarks>
    /// <param name="title">What the question is called.</param>
    /// <param name="message">What it asks.</param>
    /// <param name="present">How to put it, which is the window it is shown in.</param>
    /// <returns>The answer, or nothing when the question was dropped or closed unanswered.</returns>
    private Task<DialogChoice?> Wait(string title, string message, Func<Task<DialogChoice?>> present)
    {
        var words = $"{title}\n{message}";

        if (!_known.Add(words))
        {
            _log.Info($"a question already waiting or on screen is asked again: {title}");

            return Task.FromResult<DialogChoice?>(null);
        }

        var answer = new TaskCompletionSource<DialogChoice?>(
            TaskCreationOptions.RunContinuationsAsynchronously
        );

        _waiting.Enqueue(new Question(words, present, answer));
        Pump();

        return answer.Task;
    }

    /// <summary>Shows the question at the head of the queue once nothing is in its way.</summary>
    private void Pump()
    {
        if (_open || _waiting.Count == 0)
        {
            Look(false);

            return;
        }

        if (_keys.Held)
        {
            // A question now would take the keyboard from the window before the key was let go of, and the
            // release would then be the toolkit's to lose. See `KeysDown` for what that costs.
            Look(true);

            return;
        }

        Look(false);
        _ = Next();
    }

    /// <summary>Shows the question at the head of the queue, and lets what follows it go on.</summary>
    private async Task Next()
    {
        _open = true;

        var asked = _waiting.Dequeue();

        try
        {
            asked.Answer.TrySetResult(await asked.Present());
        }
        catch (Exception error) when (error is not OutOfMemoryException)
        {
            // Said rather than thrown: nothing is waiting on a question that could not be put, and the
            // window it was to be put on may be on its way out, which is not the asker's failure.
            _log.Warn($"a question could not be put: {error.Message}");

            asked.Answer.TrySetResult(null);
        }
        finally
        {
            _known.Remove(asked.Words);
            _open = false;
        }

        // Deferred rather than continued here: the question that follows is shown once this one has finished
        // closing rather than inside the close, where the toolkit is still taking down the window that
        // carried the answer.
        Dispatcher.UIThread.Post(Pump, DispatcherPriority.Background);
    }

    /// <summary>Starts or stops looking again for a key whose release was never heard.</summary>
    /// <param name="look">Whether to look.</param>
    private void Look(bool look)
    {
        if (!look)
        {
            _looking?.Stop();

            return;
        }

        if (_looking is not null)
        {
            return;
        }

        _looking = new DispatcherTimer(
            LookAgain,
            DispatcherPriority.Background,
            Dispatcher.UIThread,
            (_, _) => Pump()
        );
    }

    /// <summary>Runs something on the loop's own thread, which is the one that owns the windows.</summary>
    /// <param name="what">What to run.</param>
    private static void OnLoop(Action what)
    {
        if (Dispatcher.UIThread.CheckAccess())
        {
            what();

            return;
        }

        Dispatcher.UIThread.Post(what);
    }

    /// <summary>Puts one question to the user.</summary>
    /// <remarks>
    /// Shown on the main window and waited for, which is what makes it modal: what it asks is about
    /// something the user is in the middle of, and letting them act on the window behind it would be
    /// acting before the question is answered.
    /// </remarks>
    /// <param name="dialog">The question.</param>
    /// <returns>Nothing, which is what a question with two answers answers.</returns>
    private async Task<DialogChoice?> Present(Dialog dialog)
    {
        // A question with nothing to show it on is left unasked rather than answered by the host: what
        // is handed over is a consequence, and running it without the user having agreed is the one
        // thing a dialog exists to prevent. The window is up by the time a plugin asks, so this is a
        // guard rather than a path.
        if (_shell.Window is not { IsVisible: true } owner)
        {
            return null;
        }

        var message = new TextBlock
        {
            Text = dialog.Message,
            TextWrapping = TextWrapping.Wrap,
            Margin = new Thickness(16, 16, 16, 8),
        };

        var confirm = new Button
        {
            Content = _i18n.Get("window.dialog.confirm"),
            Classes = { "primary" },
            IsDefault = true,
            MinWidth = 88,
        };

        var cancel = new Button
        {
            Content = _i18n.Get("window.dialog.cancel"),
            IsCancel = true,
            MinWidth = 88,
        };

        var buttons = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            HorizontalAlignment = HorizontalAlignment.Right,
            Spacing = 8,
            Margin = new Thickness(16, 8, 16, 16),
            Children = { cancel, confirm },
        };

        var panel = new DockPanel { LastChildFill = true };
        DockPanel.SetDock(buttons, Dock.Bottom);
        panel.Children.Add(buttons);
        panel.Children.Add(message);

        var window = new Window
        {
            Title = dialog.Title,
            Icon = _icon,
            Width = 480,
            SizeToContent = SizeToContent.Height,
            CanResize = false,
            WindowStartupLocation = WindowStartupLocation.CenterOwner,
            Content = panel,
        };

        // A card of its own, so it takes the elevated ground the design puts a card on rather than the
        // ground the window behind it is drawn on, the same division as the host's notice.
        window[!Window.BackgroundProperty] = new DynamicResourceExtension("rorolala.bg.elevated");

        var confirmed = false;

        confirm.Click += (_, _) =>
        {
            confirmed = true;
            window.Close();
        };
        cancel.Click += (_, _) => window.Close();

        await window.ShowDialog(owner);

        // Run only once it is off the screen: what it does rebuilds views, and rebuilding the view that
        // has just answered would be doing it while the dialog still owns the loop.
        if (confirmed)
        {
            dialog.Confirmed();
        }

        return null;
    }

    /// <summary>Shows a question with several answers, and answers which one was chosen.</summary>
    /// <remarks>
    /// One button per answer, in the order they were given, and closing the window answers nothing: a
    /// question whose answers are all things to do has nothing to do by default, and the last answer is
    /// the one the asker placed there for that. Nothing is run here, not even the answer's action.
    /// </remarks>
    /// <param name="choice">The question and its answers.</param>
    /// <returns>The answer that was chosen, or nothing when the window was closed.</returns>
    private async Task<DialogChoice?> Present(Choice choice)
    {
        if (_shell.Window is not { IsVisible: true } owner || choice.Choices.Count == 0)
        {
            return null;
        }

        var message = new TextBlock
        {
            Text = choice.Message,
            TextWrapping = TextWrapping.Wrap,
            Margin = new Thickness(16, 16, 16, 8),
        };

        var buttons = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            HorizontalAlignment = HorizontalAlignment.Right,
            Spacing = 8,
            Margin = new Thickness(16, 8, 16, 16),
        };

        var panel = new DockPanel { LastChildFill = true };
        DockPanel.SetDock(buttons, Dock.Bottom);
        panel.Children.Add(buttons);
        panel.Children.Add(message);

        var window = new Window
        {
            Title = choice.Title,
            Icon = _icon,
            Width = 640,
            SizeToContent = SizeToContent.Height,
            CanResize = false,
            WindowStartupLocation = WindowStartupLocation.CenterOwner,
            Content = panel,
        };

        window[!Window.BackgroundProperty] = new DynamicResourceExtension("rorolala.bg.elevated");

        var last = choice.Choices.Count;
        DialogChoice? picked = null;

        for (var at = 0; at < last; at++)
        {
            var answer = choice.Choices[at];

            var button = new Button
            {
                Content = answer.Label,
                MinWidth = 96,
                MaxWidth = 240,
                IsDefault = at == 0,
                IsCancel = at + 1 == last,
            };

            button.Click += (_, _) =>
            {
                picked = answer;
                window.Close();
            };

            buttons.Children.Add(button);
        }

        await window.ShowDialog(owner);

        return picked;
    }

    /// <summary>One question put, waiting to be shown or on screen, and where its answer is written.</summary>
    /// <param name="Words">What it says, which is what a repeat of it is recognized by.</param>
    /// <param name="Present">How it is put, which is the window it is shown in.</param>
    /// <param name="Answer">Where the answer is written for whoever asked.</param>
    private sealed record Question(
        string Words,
        Func<Task<DialogChoice?>> Present,
        TaskCompletionSource<DialogChoice?> Answer
    );
}
