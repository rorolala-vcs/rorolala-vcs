using Avalonia.Controls;
using Plinth.Contract;

namespace PlinthHost.IntegrationTests;

/// <summary>
/// A dock view that is never drawn.
/// </summary>
/// <remarks>
/// The view's control is deliberately absent. The dock manager holds it and hands it to the area,
/// and nothing here draws, so a stand-in with no control is honest about what is exercised, the
/// bookkeeping rather than the rendering. A test that has to watch where a control ends up gives it
/// one, which is the one thing that makes this view a control tree rather than a placeholder.
/// </remarks>
internal sealed class FakeDockView : IDockView
{
    /// <summary>The control this view is, or nothing when the test does not draw it.</summary>
    public Control? Control { get; init; }

    /// <inheritdoc />
    public Control View => Control!;

    /// <inheritdoc />
    public IReadOnlyList<DockHeaderItem> Header => [];
}

/// <summary>
/// A dock like a browser: one that may be made again, and that names itself by what it is looking at.
/// </summary>
/// <remarks>
/// What a test of a dock's name needs: a view whose title can be made to say something else, so that what the host
/// draws in a tab, and in the window a dock of its own is shown in, can be read from the outside.
/// </remarks>
internal sealed class TitledDockView : IDockView, IDockTitle
{
    /// <summary>The control this view is.</summary>
    public Control Control { get; } = new Border { Background = Avalonia.Media.Brushes.Gray };

    /// <inheritdoc />
    public Control View => Control;

    /// <inheritdoc />
    public IReadOnlyList<DockHeaderItem> Header => [];

    /// <inheritdoc />
    public string? Title { get; private set; }

    /// <inheritdoc />
    public string? Detail { get; private set; }

    /// <inheritdoc />
    public event Action? TitleChanged;

    /// <summary>Makes the dock say it is looking at something else.</summary>
    /// <param name="title">What it is called now.</param>
    /// <param name="detail">Where that is in full, or nothing for the title itself.</param>
    public void Name(string? title, string? detail = null)
    {
        Title = title;
        Detail = detail;
        TitleChanged?.Invoke();
    }
}

/// <summary>
/// A dock view that keeps what it was asked to show, which is how a test reads what a reveal came to.
/// </summary>
/// <remarks>
/// A dock that a place is shown in is told the same request it is opened with (see <see cref="IDockOpened"/>), so what
/// it was told is the whole answer: a test that asked for a path can read the path the dock was given rather than
/// guess it from a control.
/// </remarks>
internal sealed class RecordingDockView : IDockView, IDockOpened
{
    /// <summary>The control this view is, so that a dock it belongs to can be laid out.</summary>
    public Control Control { get; } = new Border { Background = Avalonia.Media.Brushes.Gray };

    /// <summary>What the dock has been asked to show, in the order it was asked.</summary>
    public List<DockRequest> Requests { get; } = [];

    /// <inheritdoc />
    public Control View => Control;

    /// <inheritdoc />
    public IReadOnlyList<DockHeaderItem> Header => [];

    /// <inheritdoc />
    public void Opened(DockRequest request) => Requests.Add(request);
}

/// <summary>
/// A log that keeps what it was told, for a test that reads why something failed.
/// </summary>
internal sealed class RecordingLog : ILog
{
    /// <summary>What was written at the warning level, in order.</summary>
    public List<string> Warnings { get; } = [];

    /// <inheritdoc />
    public void Trace(string message) { }

    /// <inheritdoc />
    public void Debug(string message) { }

    /// <inheritdoc />
    public void Info(string message) { }

    /// <inheritdoc />
    public void Warn(string message) => Warnings.Add(message);

    /// <inheritdoc />
    public void Error(string message) { }
}

/// <summary>
/// A dialog service that answers each question from a script, so a test can choose a button.
/// </summary>
/// <remarks>
/// The question is kept as it was put, which is how a test reads which dialog was shown and which
/// answers it offered. A question the script has no answer for is closed without an answer.
/// </remarks>
internal sealed class ScriptedDialogs : IDialogs
{
    /// <summary>The answers to give, one per question, in the order the questions come.</summary>
    public Queue<Func<Choice, DialogChoice?>> Answers { get; } = [];

    /// <summary>The questions that were put, in order.</summary>
    public List<Choice> Questions { get; } = [];

    /// <summary>The dialogs that were shown, in order.</summary>
    public List<Dialog> Shown { get; } = [];

    /// <inheritdoc />
    public void Show(Dialog dialog) => Shown.Add(dialog);

    /// <inheritdoc />
    public void Choose(Choice choice) { }

    /// <inheritdoc />
    public void Report(Report report) { }

    /// <inheritdoc />
    public void Notify(Notification notification) { }

    /// <inheritdoc />
    public Task<DialogChoice?> Ask(Choice choice)
    {
        Questions.Add(choice);

        return Task.FromResult(Answers.Count > 0 ? Answers.Dequeue()(choice) : null);
    }
}
