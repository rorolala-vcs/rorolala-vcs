using Avalonia;
using Avalonia.Automation;
using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Layout;
using Avalonia.Media;
using Plinth.Hosting;
using Plinth.I18n;
using RorolalaLauncher.Theming;

namespace RorolalaLauncher.Controls;

/// <summary>
/// One Workspace on the list: its mark, what it is called, where it is, and what state it is in.
/// </summary>
/// <remarks>
/// What a card shows is read from the file system each time it is drawn rather than kept beside the path:
/// the list outlives the directories it names, and a Workspace that was moved or taken away says so the
/// next time the list is seen. A row is a place rather than a button, the whole of it is pressed, and the
/// window is opened where the row says; the one thing on it that is not the place is the square at its end,
/// which takes the row off the list and is the only part of it that must not open anything.
/// <para>
/// A Workspace that is missing, or that is a directory holding no Workspace, is drawn in the error state:
/// its mark, its name, its path and the word at its end take the error colour.
/// </para>
/// </remarks>
internal sealed class WorkspaceCard : Border
{
    /// <summary>What the card is about.</summary>
    private readonly string _path;

    /// <summary>What opened it.</summary>
    private readonly Action<string> _opened;

    /// <summary>What takes it off the list.</summary>
    private readonly Action<string> _removed;

    /// <summary>What the card says it is.</summary>
    private readonly TextBlock _state;

    /// <summary>The mark that turns while the window it is about is being opened.</summary>
    private readonly TurningMark _busyMark;

    /// <summary>The line beside the mark that says what is happening.</summary>
    private readonly TextBlock _busyText;

    /// <summary>The row that says the window is being opened.</summary>
    private readonly StackPanel _busyRow;

    /// <summary>What takes the card off the list, which is not offered while the window is being opened.</summary>
    private readonly FlatButton _close;

    /// <summary>The picture the close button carries, which is drawn in the state's colour.</summary>
    private readonly Border _closeGlyph;

    /// <summary>What the card is called.</summary>
    private readonly TextBlock _name;

    /// <summary>Where the card is.</summary>
    private readonly TextBlock _place;

    /// <summary>The Git branch beside the name of a git-rola Workspace.</summary>
    private readonly Border _git;

    /// <summary>Whether the directory is a git-rola project, which is shown even where it is also a Workspace.</summary>
    private readonly bool _isGit;

    /// <summary>The row the name and the Git mark share, which is what keeps the mark against the name.</summary>
    private readonly Grid _nameLine;

    /// <summary>Whether a press is being made.</summary>
    private bool _pressed;

    /// <summary>Whether the window this card is about is being opened, which is not a card to press again.</summary>
    private bool _busy;

    /// <summary>Whether the pointer is over the card.</summary>
    private bool _over;

    /// <summary>The colours the card was last drawn in.</summary>
    private Skin _skin = null!;

    /// <summary>Makes a card for one directory.</summary>
    /// <param name="path">The directory.</param>
    /// <param name="skin">The colours in force.</param>
    /// <param name="opened">What to do when it is pressed.</param>
    /// <param name="removed">What to do when the square at its end is pressed.</param>
    public WorkspaceCard(string path, Skin skin, Action<string> opened, Action<string> removed)
    {
        ArgumentNullException.ThrowIfNull(path);
        ArgumentNullException.ThrowIfNull(skin);
        ArgumentNullException.ThrowIfNull(opened);
        ArgumentNullException.ThrowIfNull(removed);

        _path = path;
        _opened = opened;
        _removed = removed;
        State = Workspaces.Of(path);
        _isGit = Workspaces.IsGit(path);

        _name = new TextBlock
        {
            Text = Workspaces.Named(path),
            FontSize = 13,
            FontWeight = FontWeight.SemiBold,
            TextTrimming = TextTrimming.CharacterEllipsis,
            VerticalAlignment = VerticalAlignment.Center,
        };

        _place = new TextBlock
        {
            Text = path,
            FontFamily = skin.Mono,
            FontSize = 11,
            Margin = new Thickness(0, 2, 0, 0),
            TextTrimming = TextTrimming.CharacterEllipsis,
        };

        _state = new TextBlock
        {
            FontSize = 11,
            VerticalAlignment = VerticalAlignment.Center,
        };

        _busyMark = new TurningMark(new SolidColorBrush(skin.Palette.Primary), 13)
        {
            IsVisible = false,
        };

        _busyText = new TextBlock
        {
            Text = PlinthI18N.Get("launcher.workspace.opening"),
            FontSize = 11,
            VerticalAlignment = VerticalAlignment.Center,
        };

        _busyRow = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 7,
            VerticalAlignment = VerticalAlignment.Center,
            IsVisible = false,
        };

        _busyRow.Children.Add(_busyMark);
        _busyRow.Children.Add(_busyText);

        var state = new Panel
        {
            VerticalAlignment = VerticalAlignment.Center,
        };

        state.Children.Add(_state);
        state.Children.Add(_busyRow);

        _git = LauncherIcons.Glyph(LauncherIcons.Of(Icons.GitBranch), 14, skin.Muted);
        _git.VerticalAlignment = VerticalAlignment.Center;
        _git.IsHitTestVisible = true;
        ToolTip.SetTip(_git, PlinthI18N.Get("launcher.workspace.git_workspace"));
        AutomationProperties.SetName(_git, PlinthI18N.Get("launcher.workspace.git_workspace"));

        _nameLine = new Grid
        {
            // The name takes only the room it needs and the Git mark follows it; the rest of the row is
            // empty. A star on the name would push the mark to the far end of the card, which reads as an
            // action on the card rather than as part of what the Workspace is.
            ColumnDefinitions = new ColumnDefinitions("Auto,Auto,*"),
            ColumnSpacing = 6,
        };

        _nameLine.Children.Add(_name);

        Grid.SetColumn(_git, 1);
        _nameLine.Children.Add(_git);

        _nameLine.SizeChanged += (_, _) => FitName();

        var text = new StackPanel { VerticalAlignment = VerticalAlignment.Center };

        text.Children.Add(_nameLine);
        text.Children.Add(_place);

        _closeGlyph = LauncherIcons.Glyph(LauncherIcons.Close, 14, skin.Muted);

        _close = new FlatButton(_closeGlyph, skin, ButtonKind.Danger)
        {
            Width = 24,
            Height = 24,
            Padding = default,
            CornerRadius = new CornerRadius(0),
            VerticalAlignment = VerticalAlignment.Center,
        };

        ToolTip.SetTip(_close, PlinthI18N.Get("launcher.workspace.remove"));

        _close.Clicked += (_, _) => _removed(_path);

        var end = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 10,
            VerticalAlignment = VerticalAlignment.Center,
        };

        end.Children.Add(state);
        end.Children.Add(_close);

        var row = new Grid
        {
            ColumnDefinitions = new ColumnDefinitions("*,Auto"),
            ColumnSpacing = 10,
            Margin = new Thickness(16, 5, 12, 5),
        };

        row.Children.Add(text);

        Grid.SetColumn(end, 1);
        row.Children.Add(end);

        Child = row;
        Padding = default;
        MinHeight = 44;
        BorderThickness = new Thickness(0, 0, 0, 1);
        Cursor = new Cursor(StandardCursorType.Hand);

        Repaint(skin);
    }

    /// <summary>What the directory was, as the card was drawn.</summary>
    public WorkspaceState State { get; }

    /// <summary>The directory the card is about.</summary>
    public string Path => _path;

    /// <summary>Whether the Workspace is one the error state is drawn for.</summary>
    private bool Invalid => State is WorkspaceState.Missing or WorkspaceState.NotWorkspace;

    /// <summary>Draws the card in the colours of the variant in force.</summary>
    /// <param name="skin">The colours.</param>
    public void Repaint(Skin skin)
    {
        ArgumentNullException.ThrowIfNull(skin);

        _skin = skin;

        var invalid = Invalid;

        _name.Foreground = invalid ? skin.Alarm : skin.Front;
        _place.Foreground = invalid ? skin.Alarm : skin.Muted;
        _closeGlyph.Background = skin.Muted;
        _git.Background = _over ? skin.Front : skin.Muted;
        _git.IsVisible = !invalid && _isGit;
        _close.IsVisible = !_busy;

        FitName();

        _state.Text = State switch
        {
            WorkspaceState.Missing => PlinthI18N.Get("launcher.workspace.missing"),
            WorkspaceState.NotWorkspace => PlinthI18N.Get("launcher.workspace.not_workspace"),
            _ => string.Empty,
        };

        _state.Foreground = skin.Alarm;
        _state.IsVisible = !_busy && !string.IsNullOrEmpty(_state.Text);
        _busyText.Foreground = skin.Muted;

        BorderBrush = skin.Splitter;
        Background = _over ? skin.Hover : Brushes.Transparent;
    }

    /// <summary>
    /// Says that the window this card is about is being opened, or that it is not any more.
    /// </summary>
    /// <remarks>
    /// Only the card whose window is being opened turns the mark; the rest are put out of reach by the window
    /// rather than by themselves, which is why they are made faint there and this is not asked of them. What
    /// this card does with it is stop being a place to press: the one thing it is for is already happening.
    /// </remarks>
    /// <param name="busy">Whether this is the card whose window is being opened.</param>
    public void SetBusy(bool busy)
    {
        _busy = busy;

        _busyRow.IsVisible = busy;
        _busyMark.IsVisible = busy;
        _state.IsVisible = !busy && !string.IsNullOrEmpty(_state.Text);
        _close.IsVisible = !busy;

        Cursor = new Cursor(busy ? StandardCursorType.Arrow : StandardCursorType.Hand);
    }

    /// <summary>
    /// Makes the card faint while another card's window is being opened, or puts it back.
    /// </summary>
    /// <param name="dimmed">Whether another card is the one being opened.</param>
    public void SetDimmed(bool dimmed)
    {
        Opacity = dimmed ? 0.45 : 1;
        IsHitTestVisible = !dimmed;
    }

    /// <summary>Draws the card as the last of its list, which carries no line under it.</summary>
    /// <param name="last">Whether it is the last card.</param>
    public void SetLast(bool last) =>
        BorderThickness = new Thickness(0, 0, 0, last ? 0 : 1);

    /// <summary>
    /// Gives the name the room left beside the mark and the Git mark, so a long name ends in an ellipsis
    /// before it reaches them rather than under them.
    /// </summary>
    private void FitName()
    {
        var room = _nameLine.Bounds.Width - (_git.IsVisible ? 20 : 0);

        _name.MaxWidth = Math.Max(0, room);
    }

    /// <inheritdoc />
    protected override void OnPointerEntered(PointerEventArgs e)
    {
        _over = true;

        if (_skin is not null && !_busy)
        {
            Repaint(_skin);
        }

        base.OnPointerEntered(e);
    }

    /// <inheritdoc />
    protected override void OnPointerPressed(PointerPressedEventArgs e)
    {
        ArgumentNullException.ThrowIfNull(e);

        if (_busy)
        {
            return;
        }

        _pressed = e.GetCurrentPoint(this).Properties.IsLeftButtonPressed;
        e.Handled = _pressed;

        base.OnPointerPressed(e);
    }

    /// <inheritdoc />
    protected override void OnPointerReleased(PointerReleasedEventArgs e)
    {
        ArgumentNullException.ThrowIfNull(e);

        var pressed = !_busy && _pressed && e.InitialPressMouseButton == MouseButton.Left;

        _pressed = false;

        if (pressed)
        {
            _opened(_path);
        }

        base.OnPointerReleased(e);
    }

    /// <inheritdoc />
    protected override void OnPointerExited(PointerEventArgs e)
    {
        _pressed = false;
        _over = false;

        if (_skin is not null)
        {
            Repaint(_skin);
        }

        base.OnPointerExited(e);
    }
}
