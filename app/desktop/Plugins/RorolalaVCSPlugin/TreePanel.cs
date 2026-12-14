using System.Text;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Controls.Templates;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.Layout;
using Avalonia.Markup.Xaml.MarkupExtensions;
using Avalonia.Media;
using Avalonia.Styling;
using Avalonia.Threading;
using Avalonia.VisualTree;
using FileSystemPlugin;
using RolaSharp;
using Plinth.Contract;
using Plinth.I18n;
using Plinth.Menus;

using ShapePath = Avalonia.Controls.Shapes.Path;
using Key = Avalonia.Input.Key;

namespace RorolalaVCSPlugin;

/// <summary>
/// The Tree dock: one tree's title and description, its staging area and the changes beside it.
/// </summary>
/// <remarks>
/// The tree is the unit of work, so what this shows is the tree rather than a listing of its files.
/// The work's own standing is the Overview's; what this panel records is the one tree it shows, through
/// the button under the description, which is the same tree target the Version Graph's row offers.
/// </remarks>
internal sealed class TreePanelDock : IDockView, IDockTitle
{
    /// <summary>The panel, which the header's Refresh reaches.</summary>
    private readonly TreePanelView _view;

    /// <summary>Makes the dock.</summary>
    /// <param name="host">The host, for what the panel runs and where it reveals a path.</param>
    /// <param name="hub">What every run this panel begins reports itself to.</param>
    /// <param name="trees">What each tree stands as, shared with the listing's columns.</param>
    public TreePanelDock(IPluginHost host, IProgressHub hub, TreeReadings trees)
    {
        ArgumentNullException.ThrowIfNull(host);
        ArgumentNullException.ThrowIfNull(hub);
        ArgumentNullException.ThrowIfNull(trees);

        _view = new TreePanelView(host, hub, trees);
    }

    /// <inheritdoc />
    public Control View => _view;

    /// <inheritdoc />
    public IReadOnlyList<DockHeaderItem> Header =>
        [
            new DockHeaderCommand(
                "rorolala_vcs.tree_panel.refresh",
                _view.Reload,
                IconKey: Icons.ArrowClockwise
            ),
        ];

    /// <inheritdoc />
    public string? Title => _view.Title;

    /// <inheritdoc />
    public string? Detail => _view.Detail;

    /// <inheritdoc />
    public event Action? TitleChanged
    {
        add => _view.TitleChanged += value;
        remove => _view.TitleChanged -= value;
    }
}

/// <summary>
/// One tree's title and description, its staged tree and the work beside it.
/// </summary>
/// <remarks>
/// The tree is chosen by the browser rather than by this panel: the file or directory last clicked
/// in a listing or tree names the tree that holds it, and the base's own tree is shown when nothing
/// is chosen. The panel is named by that tree, since the dock's tab and a window of its own should
/// say which tree is being looked at.
/// <para>
/// What is written is the next version's message and its description at once: the first line is
/// the message, which the track button under the description records, and what follows it is the
/// description. The draft is written when the keyboard leaves the editor and on Ctrl+S, rather than
/// on every keystroke: each write is a file of the tree's mark that a listing watching the tree sees
/// change, and a field that writes as it is typed keeps that listing refreshing while nothing is
/// being recorded. A star beside the track button says the editor holds words the draft does not.
/// </para>
/// <para>
/// The staged area is a tree because a tree is what a version records, and the changes beside it are
/// a list because a change is one path: the two are shown at once, one above the other when the dock
/// is narrow and one beside the other when there is room for both.
/// </para>
/// </remarks>
internal sealed class TreePanelView : UserControl
{
    /// <summary>The directory a tree keeps its own data in.</summary>
    private const string Mark = ".rola-tree";

    /// <summary>The width above which the two lists stand beside each other.</summary>
    private const double Wide = 320;

    /// <summary>How tall the title, the description and their padding are.</summary>
    private const double DescriptionHeight = 132;

    /// <summary>How tall the title line is, which is larger than the description's lines.</summary>
    private const double TitleHeight = 30;

    /// <summary>The title's size, a little larger than the body's, so the first line reads as a heading.</summary>
    private const double TitleSize = 16.0;

    /// <summary>
    /// The longest a version's message may be, in bytes.
    /// </summary>
    /// <remarks>
    /// It is the limit the `Message` index object carries in `modules/vcs/src/message.rs`, kept here so the
    /// title turns red at the same length the writer would refuse. The count is of UTF-8 bytes rather than
    /// characters, because that is what the object measures.
    /// </remarks>
    private const int MessageLimit = 256;

    /// <summary>The room the track button keeps under the description's last line.</summary>
    private const double TrackHeight = 26;

    /// <summary>The host, for what a run reaches and what a failure is shown by.</summary>
    private readonly IPluginHost _host;

    /// <summary>What every run this panel begins reports itself to.</summary>
    private readonly IProgressHub _hub;

    /// <summary>What each tree stands as, read once per tree and shared with the listing.</summary>
    private readonly TreeReadings _trees;

    /// <summary>The line under the description, which tells it from the two lists.</summary>
    private readonly Border _split;

    /// <summary>The surface the title and the description are written on, with the track button inside it.</summary>
    private readonly Border _editor;

    /// <summary>The first line of the description, which is the next version's message.</summary>
    private readonly TextBox _titleBox;

    /// <summary>What follows the first line, which is the next version's description.</summary>
    private readonly TextBox _body;

    /// <summary>The button that records the staged work as one version.</summary>
    private readonly Button _trackButton;

    /// <summary>The two lists, arranged one way when narrow and another when wide.</summary>
    private readonly Grid _lists;

    /// <summary>The staged area's pane, holding its heading and its tree.</summary>
    private readonly Border _stagedPane;

    /// <summary>The changes area's pane, holding its heading and its list.</summary>
    private readonly Border _changesPane;

    /// <summary>The staged paths as a tree, drawn as the rows that are open.</summary>
    private readonly ListBox _staged;

    /// <summary>The paths the work holds and the staging area does not, drawn the same way.</summary>
    private readonly ListBox _changes;

    /// <summary>The roots the staged rows are flattened from, kept so opening a step refills them.</summary>
    private readonly List<Node> _stagedRoots = [];

    /// <summary>The roots the change rows are flattened from.</summary>
    private readonly List<Node> _changesRoots = [];

    /// <summary>The checkbox that stages or unstages the whole of the staged tree.</summary>
    private readonly CheckBox _stagedBulk;

    /// <summary>The checkbox that stages every change beside the staged tree.</summary>
    private readonly CheckBox _changesBulk;

    /// <summary>The tree the panel is showing, or nothing when the selection is not in one.</summary>
    private string? _tree;

    /// <summary>What the description field held when it was last read or written.</summary>
    private string _described = string.Empty;

    /// <summary>What the lists were drawn from, so a redraw that changes nothing is not made.</summary>
    private string? _signature;

    /// <summary>The last reading of the tree, kept while a run is going and a new reading is not in yet.</summary>
    private TreeStatus? _reading;

    /// <summary>The directories the staged tree has been collapsed at, so a redraw keeps them closed.</summary>
    private readonly HashSet<string> _collapsed = new(StringComparer.Ordinal);

    /// <summary>Whether the field is being filled from the file rather than typed in.</summary>
    private bool _loading;

    /// <summary>Whether a paste into the title is being moved down into the description.</summary>
    private bool _splitting;

    /// <summary>Whether a run this panel began is going.</summary>
    private bool _busy;

    /// <summary>Whether a description that could not be written has already been said.</summary>
    private bool _warned;

    /// <summary>Whether the description is to be read again even if the field has the keyboard.</summary>
    private bool _reloadDescription;

    /// <summary>Whether the events are subscribed to, which they are only while the panel is on screen.</summary>
    private bool _watching;

    /// <summary>Whether the two lists stand beside each other.</summary>
    private bool _wide = true;

    /// <summary>The name the dock says, which is the tree's name.</summary>
    private string? _title;

    /// <summary>The whole path the name stands for, for a hover.</summary>
    private string? _detail;

    /// <summary>Makes the panel.</summary>
    /// <param name="host">The host, for what a run reaches and what a failure is shown by.</param>
    /// <param name="hub">What every run this panel begins reports itself to.</param>
    /// <param name="trees">What each tree stands as, shared with the listing's columns.</param>
    public TreePanelView(IPluginHost host, IProgressHub hub, TreeReadings trees)
    {
        ArgumentNullException.ThrowIfNull(host);
        ArgumentNullException.ThrowIfNull(hub);
        ArgumentNullException.ThrowIfNull(trees);

        _host = host;
        _hub = hub;
        _trees = trees;

        _titleBox = new TextBox
        {
            PlaceholderText = PlinthI18N.Get("rorolala_vcs.tree_panel.title.placeholder"),
            AcceptsReturn = false,
            TextWrapping = TextWrapping.NoWrap,
            TextAlignment = TextAlignment.Left,
            VerticalContentAlignment = VerticalAlignment.Center,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Top,
            Height = TitleHeight,
            FontSize = TitleSize,
            FontWeight = FontWeight.Bold,
            Padding = new Thickness(5, 3, 5, 1),
            BorderThickness = new Thickness(0),
            Background = Brushes.Transparent,
            IsEnabled = false,
            Cursor = new Cursor(StandardCursorType.Ibeam),
        };

        _titleBox[!TemplatedControl.ForegroundProperty] = new DynamicResourceExtension(
            PaletteKeys.Front
        );
        _titleBox.FocusAdorner = null;
        Unframed(_titleBox);

        _body = new TextBox
        {
            PlaceholderText = PlinthI18N.Get("rorolala_vcs.tree_panel.description.placeholder"),
            AcceptsReturn = true,
            TextWrapping = TextWrapping.Wrap,
            TextAlignment = TextAlignment.Left,
            VerticalContentAlignment = VerticalAlignment.Top,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Stretch,
            Padding = new Thickness(5, 1, 5, TrackHeight + 4),
            BorderThickness = new Thickness(0),
            Background = Brushes.Transparent,
            IsEnabled = false,
            Cursor = new Cursor(StandardCursorType.Ibeam),
        };

        _body[!TemplatedControl.ForegroundProperty] = new DynamicResourceExtension(
            PaletteKeys.Front
        );
        _body.FocusAdorner = null;
        Unframed(_body);

        ScrollViewer.SetVerticalScrollBarVisibility(_body, ScrollBarVisibility.Hidden);
        ScrollViewer.SetHorizontalScrollBarVisibility(_body, ScrollBarVisibility.Disabled);

        _titleBox.TextChanged += (_, _) => TitleTyped();
        _body.TextChanged += (_, _) => PaintTrack();

        // The editor is one text: the keyboard leaving either field is the keyboard leaving the whole
        // of it, and a move between the two does not change what a write would see. Ctrl+S saves
        // without waiting for the keyboard to leave.
        _titleBox.LostFocus += (_, _) => WriteDescription();
        _body.LostFocus += (_, _) => WriteDescription();

        // The keys are taken in the tunnel phase, before the field's own handling: the title and the
        // description behave as one text, and a key that is pressed at the boundary between them must
        // move the keyboard rather than be consumed by the field it was pressed in.
        _titleBox.AddHandler(
            InputElement.KeyDownEvent,
            (_, pressed) => TitleKey(pressed),
            RoutingStrategies.Tunnel
        );
        _body.AddHandler(
            InputElement.KeyDownEvent,
            (_, pressed) => BodyKey(pressed),
            RoutingStrategies.Tunnel
        );

        _trackButton = new Button
        {
            Content = PlinthI18N.Get("rorolala_vcs.tree_panel.track"),
            HorizontalAlignment = HorizontalAlignment.Right,
            VerticalAlignment = VerticalAlignment.Bottom,
            Margin = new Thickness(0, 0, 4, 4),
            Padding = new Thickness(8, 1),
            FontSize = 12,
            IsEnabled = false,
            Background = Brushes.Transparent,
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(0),
        };

        _trackButton[!TemplatedControl.BorderBrushProperty] = new DynamicResourceExtension(
            PaletteKeys.Splitter
        );
        _trackButton[!TemplatedControl.ForegroundProperty] = new DynamicResourceExtension(
            PaletteKeys.Faint
        );
        _trackButton.Click += (_, _) => Track();

        var editor = new Grid { RowDefinitions = new RowDefinitions("Auto,*") };

        Grid.SetRow(_titleBox, 0);
        Grid.SetRow(_body, 1);
        editor.Children.Add(_titleBox);
        editor.Children.Add(_body);

        // The button sits over the description's lower right, inside the same surface, with the
        // description's own padding keeping its last line above it.
        Grid.SetRow(_trackButton, 1);
        editor.Children.Add(_trackButton);

        _editor = new Border
        {
            Child = editor,
            Height = DescriptionHeight,
            MinHeight = DescriptionHeight,
            MaxHeight = DescriptionHeight,
            BorderThickness = new Thickness(0),
        };

        _editor[!Border.BackgroundProperty] = new DynamicResourceExtension(PaletteKeys.Dark);

        // A press on the room the two fields leave around themselves is a press in the editor: it puts
        // the keyboard in the description, while a press on a field is that field's own.
        _editor.PointerPressed += (_, pressed) => FocusEditor(pressed);

        _staged = TreeList();
        _staged.ItemTemplate = new FuncDataTemplate<Flat>(
            (row, _) => TreeRow(row),
            supportsRecycling: true
        );

        _changes = TreeList();
        _changes.ItemTemplate = new FuncDataTemplate<Flat>(
            (row, _) => TreeRow(row),
            supportsRecycling: true
        );

        _changesPane = Pane(
            "rorolala_vcs.tree_panel.changes",
            _changes,
            out var changesBulk
        );
        _changesBulk = changesBulk;

        _stagedPane = Pane(
            "rorolala_vcs.tree_panel.staged",
            _staged,
            out var stagedBulk
        );
        _stagedBulk = stagedBulk;

        _stagedBulk.Click += (_, _) => BulkUnstage();
        _changesBulk.Click += (_, _) => BulkStage();

        // A list with a scrollbar keeps its rows inside it, so the heading's checkbox has to move
        // in by the bar's width to stand over them. The bar comes and goes with what the list holds,
        // which is why this is read at every layout rather than set once.
        _staged.LayoutUpdated += (_, _) => AlignBulk(_staged, _stagedBulk);
        _changes.LayoutUpdated += (_, _) => AlignBulk(_changes, _changesBulk);

        _lists = new Grid { Margin = new Thickness(5) };

        _lists.Children.Add(_stagedPane);
        _lists.Children.Add(_changesPane);

        _split = new Border { Height = 1 };
        _split[!Border.BackgroundProperty] = new DynamicResourceExtension(PaletteKeys.Splitter);

        var root = new Grid
        {
            RowDefinitions = new RowDefinitions("Auto,1,*"),
            RowSpacing = 0,
        };

        Grid.SetRow(_editor, 0);
        Grid.SetRow(_split, 1);
        Grid.SetRow(_lists, 2);
        root.Children.Add(_editor);
        root.Children.Add(_split);
        root.Children.Add(_lists);

        Content = root;

        SizeChanged += (_, size) => Arrange(size.NewSize.Width);
        Arrange(0);

        AttachedToVisualTree += (_, _) => Watch();
        DetachedFromVisualTree += (_, _) =>
        {
            WriteDescription();
            Unwatch();
        };

        Draw();
    }

    /// <summary>What the dock's tab says, which is the tree the panel is showing.</summary>
    public string? Title => _title;

    /// <summary>Where the title is in full, which is the tree's whole path.</summary>
    public string? Detail => _detail;

    /// <summary>Whether the two lists stand beside each other, which is what a wide dock gets.</summary>
    internal bool IsWide => _wide;

    /// <summary>Raised when the title or the detail says something else.</summary>
    public event Action? TitleChanged;

    /// <summary>Reads the tree again, which is what the dock's own command asks for.</summary>
    public void Reload()
    {
        _trees.Forget();
        _host.Files.Touch();
        Draw();
    }

    /// <summary>Makes one of the two tree lists: virtualized rows over the paths that are open.</summary>
    /// <remarks>
    /// A tree of controls is only worth making for what can be seen. The list holds the rows that are
    /// open, and the panel materializes a row's controls only while it is in the viewport, so a tree
    /// with a directory of ten thousand files costs the rows on screen rather than ten thousand.
    /// </remarks>
    /// <returns>The list.</returns>
    private static ListBox TreeList()
    {
        var list = new ListBox
        {
            Background = Brushes.Transparent,
            BorderThickness = new Thickness(0),
            Padding = new Thickness(0),
            VerticalAlignment = VerticalAlignment.Stretch,
            ItemsPanel = new FuncTemplate<Panel?>(() => new VirtualizingStackPanel()),
        };

        list.Styles.Add(
            new Style(selector => selector.OfType<ListBoxItem>())
            {
                Setters =
                {
                    new Setter(TemplatedControl.PaddingProperty, new Thickness(0)),
                    new Setter(Layoutable.MarginProperty, new Thickness(0)),
                    new Setter(Layoutable.MinHeightProperty, 24.0),
                    new Setter(TemplatedControl.CornerRadiusProperty, new CornerRadius(0)),
                    new Setter(
                        ContentControl.HorizontalContentAlignmentProperty,
                        HorizontalAlignment.Stretch
                    ),
                },
            }
        );

        list.Styles.Add(
            new Style(selector => selector.OfType<ListBoxItem>().Class(":selected"))
            {
                Setters =
                {
                    new Setter(TemplatedControl.BackgroundProperty, Brushes.Transparent),
                },
            }
        );

        ScrollViewer.SetHorizontalScrollBarVisibility(list, ScrollBarVisibility.Disabled);
        ScrollViewer.SetVerticalScrollBarVisibility(list, ScrollBarVisibility.Auto);

        return list;
    }

    /// <summary>Places a heading's checkbox over the row checkboxes, scrollbar and all.</summary>
    /// <param name="list">The list the rows are in.</param>
    /// <param name="bulk">The checkbox at the heading's right.</param>
    private static void AlignBulk(ListBox list, CheckBox bulk)
    {
        var bar = list
            .GetVisualDescendants()
            .OfType<ScrollBar>()
            .FirstOrDefault(bar => bar.Orientation == Orientation.Vertical && bar.IsVisible);
        var inset = bar?.Bounds.Width ?? 0;
        var margin = new Thickness(6, 4, 6 + inset, 0);

        if (!bulk.Margin.Equals(margin))
        {
            bulk.Margin = margin;
        }
    }

    /// <summary>Makes one of the two panes: its heading, its bulk checkbox and its content.</summary>
    /// <param name="labelKey">What the pane is called.</param>
    /// <param name="content">What it holds.</param>
    /// <param name="bulk">The checkbox at its heading's right.</param>
    /// <returns>The pane.</returns>
    private Border Pane(string labelKey, Control content, out CheckBox bulk)
    {
        var label = new TextBlock
        {
            Text = PlinthI18N.Get(labelKey),
            Classes = { "caption" },
            VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(6, 0, 0, 0),
        };

        bulk = new CheckBox
        {
            IsThreeState = false,
            IsEnabled = false,
            VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(6, 4, 6, 0),
        };

        var head = new Grid
        {
            ColumnDefinitions = new ColumnDefinitions("*,Auto"),
            Height = 24,
        };

        head.Children.Add(label);
        Grid.SetColumn(bulk, 1);
        head.Children.Add(bulk);

        // The whole staging area is reset from the staged heading's own menu rather than from a
        // button: what the panel is for is staging, and a destructive command does not need to be
        // in the way of the paths it would clear. It is the delete category's, because clearing the
        // staging area is removing what it holds.
        head.ContextMenu = Menu(
            [
                new MenuLeaf(
                    ["menu.entry.delete", "menu.entry.staging"],
                    10,
                    () =>
                    {
                        if (_tree is { Length: > 0 } tree)
                        {
                            AskReset(tree);
                        }
                    }
                ),
            ]
        );

        var pane = new Grid { RowDefinitions = new RowDefinitions("Auto,*") };

        pane.Children.Add(head);

        // The bulk checkbox is the heading's, so it sits a heading above the first row rather than
        // a row above it. The tree starts a little lower than the heading so that the gap below
        // that checkbox is the same gap the rows have between them.
        content.Margin = new Thickness(0, 5, 0, 0);
        Grid.SetRow(content, 1);
        pane.Children.Add(content);

        var border = new Border
        {
            Child = pane,
            BorderThickness = new Thickness(1),
        };

        border[!Border.BackgroundProperty] = new DynamicResourceExtension(PaletteKeys.Dark);
        border[!Border.BorderBrushProperty] = new DynamicResourceExtension(PaletteKeys.Splitter);

        return border;
    }

    /// <summary>Places the two panes for the width the dock has, one over the other or side by side.</summary>
    /// <param name="width">The width the dock has.</param>
    private void Arrange(double width)
    {
        var wide = width > Wide;

        if (wide == _wide)
        {
            return;
        }

        _wide = wide;
        _lists.RowDefinitions = wide ? new RowDefinitions("*") : new RowDefinitions("*,*");
        _lists.ColumnDefinitions = wide ? new ColumnDefinitions("*,*") : new ColumnDefinitions("*");
        _lists.RowSpacing = wide ? 0 : 5;
        _lists.ColumnSpacing = wide ? 5 : 0;

        Grid.SetRow(_changesPane, 0);
        Grid.SetColumn(_changesPane, 0);

        Grid.SetRow(_stagedPane, wide ? 0 : 1);
        Grid.SetColumn(_stagedPane, wide ? 1 : 0);
    }

    /// <summary>The tree the browser is pointing at, or nothing when it points outside one.</summary>
    /// <returns>The tree's root, or nothing.</returns>
    private static string? ChosenTree()
    {
        // The directory is the newer answer when one is chosen: a file's click clears it, so a
        // directory still standing is what the last choice was about. Asking the file first leaves a
        // tree picked after a file unseen, and a tree with nothing in it has no file to pick instead.
        if (ChosenDirectory.Current is { } directory)
        {
            return InTree(directory);
        }

        if (ChosenEntry.Current is { } file)
        {
            return InTree(file);
        }

        var at = BaseDirectory.Current;

        return at is { Length: > 0 } && Directory.Exists(Path.Combine(at, Mark))
            ? at
            : null;
    }

    /// <summary>The tree holding an entry, or nothing when no tree does.</summary>
    /// <param name="entry">The entry the browser chose.</param>
    /// <returns>The tree's root, or nothing.</returns>
    private static string? InTree(Entry entry)
    {
        var at = BaseDirectory.Current;

        return at is { Length: > 0 }
            ? RolaTrees.RootOf(entry.Path, at)
            : RolaTrees.RootOf(entry.Path);
    }

    /// <summary>Subscribes to what changes the tree or its reading, while the panel is on screen.</summary>
    private void Watch()
    {
        if (_watching)
        {
            return;
        }

        _watching = true;
        ChosenEntry.Changed += Draw;
        ChosenDirectory.Changed += Draw;
        BaseDirectory.Changed += Draw;
        _host.Files.Changed += Draw;
        _host.Files.Redrawn += Draw;
        Draw();
    }

    /// <summary>Gives up the subscriptions a panel that is not on screen has no use for.</summary>
    private void Unwatch()
    {
        if (!_watching)
        {
            return;
        }

        _watching = false;
        ChosenEntry.Changed -= Draw;
        ChosenDirectory.Changed -= Draw;
        BaseDirectory.Changed -= Draw;
        _host.Files.Changed -= Draw;
        _host.Files.Redrawn -= Draw;
    }

    /// <summary>Draws what the chosen tree holds now, reading it when the reading is not in yet.</summary>
    private void Draw()
    {
        var tree = ChosenTree();

        if (tree is null)
        {
            ShowNoTree();

            return;
        }

        ShowTree(tree);

        if (_trees.Reading(tree) is { } reading)
        {
            ShowReading(tree, reading);
        }
    }

    /// <summary>Shows that nothing is chosen, leaving the panel empty but for its field.</summary>
    private void ShowNoTree()
    {
        WriteDescription();

        _tree = null;
        _reading = null;
        _signature = null;
        _reloadDescription = false;

        _titleBox.IsEnabled = false;
        _body.IsEnabled = false;
        SetDescription(string.Empty);

        _staged.ItemsSource = null;
        _changes.ItemsSource = null;
        _stagedRoots.Clear();
        _changesRoots.Clear();

        _stagedBulk.IsChecked = false;
        _stagedBulk.IsEnabled = false;
        _changesBulk.IsChecked = false;
        _changesBulk.IsEnabled = false;

        SetTitle(null, null);
        PaintTrack();
    }

    /// <summary>Names the tree and fills the editor when it is another tree.</summary>
    /// <param name="tree">The tree's root.</param>
    private void ShowTree(string tree)
    {
        if (!string.Equals(_tree, tree, StringComparison.Ordinal))
        {
            WriteDescription();
            _tree = tree;
            _reading = null;
            _signature = null;
            _reloadDescription = true;
            _warned = false;
        }

        _titleBox.IsEnabled = true;
        _body.IsEnabled = true;

        SetTitle(TreeName(tree), tree);

        if (_reloadDescription || !(_titleBox.IsFocused || _body.IsFocused))
        {
            ReadDescription(tree);
            _reloadDescription = false;
        }

        PaintTrack();
    }

    /// <summary>Draws what a reading of the tree came to.</summary>
    /// <param name="tree">The tree's root.</param>
    /// <param name="reading">What the tree says.</param>
    private void ShowReading(string tree, TreeStatus reading)
    {
        _reading = reading;
        PaintTrack();

        var described = File.Exists(TreePanelCommands.Description.PathOf(tree));
        var signature = SignatureOf(reading, described, _busy);

        if (string.Equals(signature, _signature, StringComparison.Ordinal))
        {
            return;
        }

        _signature = signature;

        BuildStaged(tree, reading.Staged);

        var (adds, removals, conflicts) = Work(reading);

        BuildChanges(tree, reading, conflicts);

        _stagedBulk.IsChecked = reading.Staged.Count > 0;
        _stagedBulk.IsEnabled = !_busy && reading.Staged.Count > 0;
        ToolTip.SetTip(_stagedBulk, PlinthI18N.Get("rorolala_vcs.tree_panel.unstage_all"));

        _changesBulk.IsChecked = false;
        _changesBulk.IsEnabled = !_busy && adds.Length + removals.Length > 0;
        ToolTip.SetTip(_changesBulk, PlinthI18N.Get("rorolala_vcs.tree_panel.stage_all"));
    }

    /// <summary>The parts of the work the two lists are made of.</summary>
    /// <param name="reading">What the tree says.</param>
    /// <returns>The paths to stage, the paths to remove, and the conflicts.</returns>
    private static (string[] Adds, string[] Removals, HashSet<string> Conflicts) Work(
        TreeStatus reading
    )
    {
        var conflicts = reading
            .Conflicts.Select(conflict => conflict.Path)
            .ToHashSet(StringComparer.Ordinal);
        var unstaged = reading
            .Unstaged.Where(change => !conflicts.Contains(change.Path))
            .ToArray();

        var adds = unstaged
            .Where(change => change.Change != "deleted")
            .Select(change => change.Path)
            .Concat(
                reading
                    .Untracked.Where(entry => !conflicts.Contains(entry.Path))
                    .Select(entry => entry.Path)
            )
            .Distinct(StringComparer.Ordinal)
            .ToArray();
        var removals = unstaged
            .Where(change => change.Change == "deleted")
            .Select(change => change.Path)
            .Concat(
                unstaged
                    .Where(change => change.Change == "renamed" && change.OldPath is { Length: > 0 })
                    .Select(change => change.OldPath!)
            )
            .Distinct(StringComparer.Ordinal)
            .ToArray();

        return (adds, removals, conflicts);
    }

    /// <summary>Draws the staged paths as the tree a version records.</summary>
    /// <param name="tree">The tree's root.</param>
    /// <param name="changes">The staged changes.</param>
    private void BuildStaged(string tree, IReadOnlyList<TreeChange> changes)
    {
        var leaves = changes
            .Select(change => new Leaf(
                Path: change.Path,
                Change: change.Change,
                Kind: change.Kind,
                OldPath: change.OldPath,
                Staged: true,
                Check: () => Unstage(tree, PathsOf(change)),
                Menu:
                [
                    new MenuLeaf(
                        ["menu.entry.reveal", "menu.entry.in_list"],
                        10,
                        () => Reveal(change.Path),
                        Icons.Eye
                    ),
                ],
                Detail: change.OldPath is { Length: > 0 } previous
                    ? $"{previous} -> {change.Path}"
                    : change.Path
            ))
            .ToArray();

        Build(_staged, _stagedRoots, leaves, staged: true);
    }

    /// <summary>Draws a set of paths as a tree, as the rows that are open.</summary>
    /// <param name="view">The list to fill.</param>
    /// <param name="roots">Where the roots are kept for opening a step.</param>
    /// <param name="leaves">The paths it holds.</param>
    /// <param name="staged">Whether the tree is the staged one.</param>
    private void Build(
        ListBox view,
        List<Node> roots,
        IReadOnlyList<Leaf> leaves,
        bool staged
    )
    {
        var root = new Node { Directory = true };

        foreach (var leaf in leaves)
        {
            var parts = leaf.Path.Split('/', StringSplitOptions.RemoveEmptyEntries);
            var at = root;

            for (var step = 0; step + 1 < parts.Length; step++)
            {
                at = Child(at, parts[step]);
            }

            at.Children.Add(
                new Node
                {
                    Name = parts.Length > 0 ? parts[^1] : leaf.Path,
                    Path = leaf.Path,
                    Leaf = leaf,
                }
            );
        }

        roots.Clear();
        roots.AddRange(Sorted(root));

        var rows = new List<Flat>();
        Fill(rows, roots, 0, staged);
        view.ItemsSource = rows;
    }

    /// <summary>Adds the open rows of a tree, depth first, and no row for a closed step.</summary>
    /// <param name="rows">The rows being collected.</param>
    /// <param name="nodes">The nodes at this depth.</param>
    /// <param name="level">How far in the depth is.</param>
    /// <param name="staged">Whether the tree is the staged one.</param>
    private void Fill(List<Flat> rows, IEnumerable<Node> nodes, int level, bool staged)
    {
        foreach (var node in nodes)
        {
            var expanded = node.Directory && !_collapsed.Contains(node.Path);

            rows.Add(new Flat(node, level, expanded, staged));

            if (expanded)
            {
                Fill(rows, Sorted(node), level + 1, staged);
            }
        }
    }

    /// <summary>Opens or closes one step and draws the rows that are open now.</summary>
    /// <param name="item">The step's row.</param>
    private void Toggle(Flat item)
    {
        if (!item.Directory)
        {
            return;
        }

        if (!_collapsed.Remove(item.Path))
        {
            _collapsed.Add(item.Path);
        }

        var rows = new List<Flat>();
        Fill(rows, item.Staged ? _stagedRoots : _changesRoots, 0, item.Staged);
        (item.Staged ? _staged : _changes).ItemsSource = rows;
    }

    /// <summary>The directory node for `name` under `parent`, made when there is none.</summary>
    /// <param name="parent">The node holding it.</param>
    /// <param name="name">The directory's name.</param>
    /// <returns>The node.</returns>
    private static Node Child(Node parent, string name)
    {
        var path = parent.Path.Length == 0 ? name : parent.Path + "/" + name;
        var child = parent.Children.FirstOrDefault(node => node.Directory && node.Name == name);

        if (child is null)
        {
            child = new Node
            {
                Name = name,
                Path = path,
                Directory = true,
            };
            parent.Children.Add(child);
        }

        return child;
    }

    /// <summary>A node's children, directories before files and each by name.</summary>
    /// <param name="node">The node.</param>
    /// <returns>The children in the order they are drawn.</returns>
    private static IEnumerable<Node> Sorted(Node node) =>
        node.Children
            .OrderBy(child => child.Directory ? 0 : 1)
            .ThenBy(child => child.Name, StringComparer.Ordinal);

    /// <summary>One open row: a step of the tree or one path under it.</summary>
    /// <param name="item">The row.</param>
    /// <returns>The row's controls.</returns>
    private Control TreeRow(Flat item)
    {
        var row = new Grid
        {
            ColumnDefinitions = new ColumnDefinitions("Auto,Auto,*,Auto"),
            Height = 24,
            Margin = new Thickness(item.Level * 16, 0, 0, 0),
            Background = Brushes.Transparent,
        };

        if (item.Leaf is not { } leaf)
        {
            var chevron = Chevron(item);

            Grid.SetColumn(chevron, 0);
            row.Children.Add(chevron);

            var step = new TextBlock
            {
                Text = item.Name,
                VerticalAlignment = VerticalAlignment.Center,
                TextTrimming = TextTrimming.CharacterEllipsis,
            };

            ToolTip.SetTip(step, item.Path);

            Grid.SetColumn(step, 1);
            Grid.SetColumnSpan(step, 2);
            row.Children.Add(step);

            var directory = DirectoryBox(item);

            Grid.SetColumn(directory, 3);
            row.Children.Add(directory);

            return row;
        }

        var lead = new Border
        {
            Width = 16,
            Height = 24,
            Background = Brushes.Transparent,
        };

        Grid.SetColumn(lead, 0);
        row.Children.Add(lead);

        var letter = new TextBlock
        {
            Text = StatusLetter(leaf.Change),
            Width = 16,
            TextAlignment = TextAlignment.Center,
            FontWeight = FontWeight.SemiBold,
            Foreground = new SolidColorBrush(StatusColour(leaf.Change)),
            VerticalAlignment = VerticalAlignment.Center,
        };

        ToolTip.SetTip(letter, ChangeName(leaf.Change));

        Grid.SetColumn(letter, 1);
        row.Children.Add(letter);

        var name = new TextBlock
        {
            // A position is a place a `Uuid` sits rather than a file of its own: it is drawn as a
            // leaf of the tree, with the mark that says what it is.
            Text = string.Equals(leaf.Kind, "entry", StringComparison.Ordinal)
                ? $"{item.Name} · entry"
                : item.Name,
            VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis,
        };

        if (string.Equals(leaf.Change, "deleted", StringComparison.Ordinal))
        {
            name.TextDecorations = TextDecorations.Strikethrough;
        }

        ToolTip.SetTip(name, leaf.Detail);
        name.PointerPressed += (_, press) =>
        {
            press.Handled = true;
            Reveal(leaf.Path);
        };

        Grid.SetColumn(name, 2);
        row.Children.Add(name);

        var box = FileBox(leaf);

        Grid.SetColumn(box, 3);
        row.Children.Add(box);

        if (leaf.Menu.Count > 0)
        {
            row.ContextMenu = Menu(leaf.Menu);
        }

        return row;
    }

    /// <summary>The chevron that opens or closes one step.</summary>
    /// <param name="item">The step's row.</param>
    /// <returns>The control.</returns>
    private Control Chevron(Flat item)
    {
        var mark = new ShapePath
        {
            Data = Geometry.Parse("M 0 0 L 4 4 L 0 8 Z"),
            Fill = new SolidColorBrush(RorolalaColours.Disabled),
            Width = 4,
            Height = 8,
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
        };

        if (item.Expanded)
        {
            mark.RenderTransform = new RotateTransform(90);
            mark.RenderTransformOrigin = new RelativePoint(0.5, 0.5, RelativeUnit.Relative);
        }

        var button = new Button
        {
            Width = 16,
            Height = 24,
            Padding = new Thickness(0),
            Background = Brushes.Transparent,
            BorderThickness = new Thickness(0),
            HorizontalAlignment = HorizontalAlignment.Left,
            Content = mark,
        };

        button.Click += (_, _) => Toggle(item);

        return button;
    }

    /// <summary>The checkbox that acts on everything under one step.</summary>
    /// <param name="item">The step's row.</param>
    /// <returns>The checkbox.</returns>
    private CheckBox DirectoryBox(Flat item)
    {
        var leaves = Subtree(item.Node).ToArray();
        var actionable = item.Staged
            ? leaves
            : leaves.Where(leaf => leaf.Change != "conflict").ToArray();
        var underConflict = _reading?.Conflicts.Any(
            conflict => Under(item.Path, conflict.Path)
        ) == true;
        var crosses = leaves.Any(leaf =>
            leaf.OldPath is { Length: > 0 } old && !Under(item.Path, old)
        );

        var box = new CheckBox
        {
            IsChecked = item.Staged,
            IsEnabled = !_busy && actionable.Length > 0,
            VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(6, 0, 6, 0),
        };

        ToolTip.SetTip(
            box,
            PlinthI18N.Get(
                item.Staged ? "rorolala_vcs.tree_panel.unstage" : "rorolala_vcs.tree_panel.stage"
            )
        );

        box.Click += (_, _) =>
        {
            if (_busy || _tree is not { Length: > 0 } tree)
            {
                return;
            }

            if (item.Staged)
            {
                if (underConflict)
                {
                    Unstage(tree, StagedPaths(leaves));
                }
                else
                {
                    var paths = new List<string> { item.Path };

                    foreach (var leaf in leaves)
                    {
                        if (leaf.OldPath is { Length: > 0 } old && !Under(item.Path, old))
                        {
                            paths.Add(old);
                        }
                    }

                    Unstage(tree, paths);
                }
            }
            else if (actionable.Length == leaves.Length && !crosses)
            {
                Stage(tree, item.Path);
            }
            else
            {
                StageLeaves(tree, actionable);
            }
        };

        return box;
    }

    /// <summary>The checkbox that stages or unstages one path.</summary>
    /// <param name="leaf">The path.</param>
    /// <returns>The checkbox.</returns>
    private CheckBox FileBox(Leaf leaf)
    {
        var box = new CheckBox
        {
            IsChecked = leaf.Staged,
            IsEnabled = !_busy,
            VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(6, 0, 6, 0),
        };

        ToolTip.SetTip(
            box,
            PlinthI18N.Get(
                leaf.Staged ? "rorolala_vcs.tree_panel.unstage" : "rorolala_vcs.tree_panel.stage"
            )
        );

        box.Click += (_, _) =>
        {
            if (!_busy)
            {
                leaf.Check();
            }
        };

        return box;
    }

    /// <summary>The menu one path's row offers.</summary>
    /// <param name="items">What it offers.</param>
    /// <returns>The menu.</returns>
    private ContextMenu Menu(IReadOnlyList<MenuLeaf> items)
    {
        var menu = new ContextMenu();

        new MenuRenderer(PlinthI18N.Get, MenuIcon).Fill(menu, items, force: false);

        return menu;
    }

    /// <summary>What a menu entry's icon key is drawn as, or nothing when the library holds none.</summary>
    /// <remarks>
    /// The categories a tree's menu groups are drawn by the same pictures a file's are: the library is the
    /// host's, and the File System contributes the shared category keys to it, so a restore and a delete read
    /// as they do in the listing beside the tree.
    /// </remarks>
    /// <param name="key">The key naming the picture.</param>
    /// <returns>The picture, or nothing.</returns>
    private Control? MenuIcon(string key) =>
        _host.Icons.Find(key) is { } picture ? Icons.Inked(picture) : null;

    /// <summary>Every path under a directory node.</summary>
    /// <param name="node">The directory.</param>
    /// <returns>Its leaves, in the order the tree shows them.</returns>
    private static IEnumerable<Leaf> Subtree(Node node) =>
        Sorted(node)
            .SelectMany(child =>
            {
                if (child.Leaf is { } leaf)
                {
                    return new[] { leaf };
                }

                return Subtree(child);
            });

    /// <summary>Draws the work beside the staged tree: its conflicts, its changes and its new paths.</summary>
    /// <param name="tree">The tree's root.</param>
    /// <param name="reading">What the tree says.</param>
    /// <param name="conflicts">The paths a merge left in conflict.</param>
    private void BuildChanges(string tree, TreeStatus reading, HashSet<string> conflicts)
    {
        var leaves = new List<Leaf>();

        foreach (var conflict in reading.Conflicts)
        {
            leaves.Add(
                new Leaf(
                    Path: conflict.Path,
                    Change: "conflict",
                    Kind: null,
                    OldPath: null,
                    Staged: false,
                    Check: () => Begin(
                        tree,
                        "rorolala_vcs.progress.tree_stage",
                        () => TreePanelCommands.Stage(tree, conflict.Path)
                    ),
                    Menu:
                    [
                        new MenuLeaf(
                            ["menu.entry.restore", "menu.entry.theirs"],
                            10,
                            () => Reveal(Path.Combine(tree, conflict.Theirs)),
                            Icons.ArrowClockwise
                        ),
                        new MenuLeaf(
                            ["menu.entry.reveal", "menu.entry.in_list"],
                            10,
                            () => Reveal(conflict.Path),
                            Icons.Eye
                        ),
                    ],
                    Detail: conflict.Path
                )
            );
        }

        foreach (var change in reading.Unstaged.Where(change => !conflicts.Contains(change.Path)))
        {
            leaves.Add(ChangedLeaf(tree, change));
        }

        foreach (var entry in reading.Untracked.Where(entry => !conflicts.Contains(entry.Path)))
        {
            leaves.Add(UntrackedLeaf(tree, entry));
        }

        Build(_changes, _changesRoots, leaves, staged: false);
    }

    /// <summary>One path the work changed, with what may be done about it.</summary>
    /// <param name="tree">The tree's root.</param>
    /// <param name="change">The work's change.</param>
    /// <returns>The leaf.</returns>
    private Leaf ChangedLeaf(string tree, TreeChange change)
    {
        Action check = change.Change switch
        {
            "deleted" => () => Begin(
                tree,
                "rorolala_vcs.progress.tree_stage",
                () => TreePanelCommands.StageRemoval(tree, change.Path)
            ),
            "renamed" when change.OldPath is { Length: > 0 } from => () => Begin(
                tree,
                "rorolala_vcs.progress.tree_stage",
                () => TreePanelCommands.StageRename(tree, change.Path, from)
            ),
            _ => () => Begin(
                tree,
                "rorolala_vcs.progress.tree_stage",
                () => TreePanelCommands.Stage(tree, change.Path)
            ),
        };

        var menu = new List<MenuLeaf>();

        if (change.Change is not "added")
        {
            var restore = change switch
            {
                { Change: "deleted", Path: var path } => ("menu.entry.rebuild", path),
                { Change: "renamed", OldPath: { Length: > 0 } was } => (
                    "menu.entry.baseline",
                    was
                ),
                { Path: var path } => ("menu.entry.baseline", path),
            };

            menu.Add(
                new MenuLeaf(
                    ["menu.entry.restore", restore.Item1],
                    10,
                    () => Begin(
                        tree,
                        "rorolala_vcs.progress.tree_restore",
                        () => TreePanelCommands.Restore(tree, restore.Item2)
                    ),
                    Icons.ArrowClockwise
                )
            );
        }

        menu.Add(
            new MenuLeaf(
                ["menu.entry.reveal", "menu.entry.in_list"],
                10,
                () => Reveal(change.Path),
                Icons.Eye
            )
        );

        return new Leaf(
            Path: change.Path,
            Change: change.Change,
            Kind: change.Kind,
            OldPath: change.OldPath,
            Staged: false,
            Check: check,
            Menu: menu,
            Detail: change.OldPath is { Length: > 0 } previous
                ? $"{previous} -> {change.Path}"
                : change.Path
        );
    }

    /// <summary>One path the work holds and the staging area has never held.</summary>
    /// <param name="tree">The tree's root.</param>
    /// <param name="entry">The untracked path.</param>
    /// <returns>The leaf.</returns>
    private Leaf UntrackedLeaf(string tree, TreeUntracked entry) =>
        new(
            Path: entry.Path,
            Change: "added",
            Kind: entry.Kind,
            OldPath: null,
            Staged: false,
            Check: () => Begin(
                tree,
                "rorolala_vcs.progress.tree_stage",
                () => TreePanelCommands.Stage(tree, entry.Path)
            ),
            Menu:
            [
                new MenuLeaf(
                    ["menu.entry.reveal", "menu.entry.in_list"],
                    10,
                    () => Reveal(entry.Path),
                    Icons.Eye
                ),
            ],
            Detail: entry.Path
        );

    /// <summary>Whether a path is a directory or one under it.</summary>
    /// <param name="directory">The directory's path under the tree.</param>
    /// <param name="path">The path to test.</param>
    /// <returns>Whether it is under the directory.</returns>
    private static bool Under(string directory, string path) =>
        string.Equals(path, directory, StringComparison.Ordinal)
        || path.StartsWith(directory + "/", StringComparison.Ordinal);

    /// <summary>Stages one path or one directory.</summary>
    /// <param name="tree">The tree's root.</param>
    /// <param name="path">The path or directory inside it.</param>
    private void Stage(string tree, string path) =>
        Begin(
            tree,
            "rorolala_vcs.progress.tree_stage",
            () => TreePanelCommands.Stage(tree, path)
        );

    /// <summary>Stages every non-conflict path under one directory.</summary>
    /// <param name="tree">The tree's root.</param>
    /// <param name="leaves">The leaves to stage.</param>
    private void StageLeaves(string tree, IReadOnlyList<Leaf> leaves)
    {
        var adds = leaves
            .Where(leaf => leaf.Change != "deleted")
            .Select(leaf => leaf.Path)
            .Distinct(StringComparer.Ordinal)
            .ToArray();
        var removals = leaves
            .Where(leaf => leaf.Change == "deleted")
            .Select(leaf => leaf.Path)
            .Concat(
                leaves
                    .Where(leaf => leaf.Change == "renamed" && leaf.OldPath is { Length: > 0 })
                    .Select(leaf => leaf.OldPath!)
            )
            .Distinct(StringComparer.Ordinal)
            .ToArray();

        if (adds.Length + removals.Length == 0)
        {
            return;
        }

        Begin(
            tree,
            "rorolala_vcs.progress.tree_stage",
            () => TreePanelCommands.StageAll(tree, adds, removals)
        );
    }

    /// <summary>The paths one staged change names, with both ends of a rename.</summary>
    /// <param name="change">The change.</param>
    /// <returns>The paths, once each.</returns>
    private static IReadOnlyList<string> PathsOf(TreeChange change) =>
        change.OldPath is { Length: > 0 } old
            ? [change.Path, old]
            : [change.Path];

    /// <summary>The paths a set of staged changes names, once each.</summary>
    /// <param name="changes">The changes.</param>
    /// <returns>The paths.</returns>
    private static IReadOnlyList<string> StagedPaths(IEnumerable<TreeChange> changes) =>
        changes
            .SelectMany(PathsOf)
            .Distinct(StringComparer.Ordinal)
            .ToArray();

    /// <summary>The paths one staged leaf names, with both ends of a rename.</summary>
    /// <param name="leaf">The leaf.</param>
    /// <returns>The paths, once each.</returns>
    private static IReadOnlyList<string> PathsOf(Leaf leaf) =>
        leaf.OldPath is { Length: > 0 } old
            ? [leaf.Path, old]
            : [leaf.Path];

    /// <summary>The paths a set of staged leaves names, once each.</summary>
    /// <param name="leaves">The leaves.</param>
    /// <returns>The paths.</returns>
    private static IReadOnlyList<string> StagedPaths(IEnumerable<Leaf> leaves) =>
        leaves
            .SelectMany(PathsOf)
            .Distinct(StringComparer.Ordinal)
            .ToArray();

    /// <summary>The one letter a change is drawn by, as a git status does.</summary>
    /// <param name="change">The change's name.</param>
    /// <returns>The letter.</returns>
    private static string StatusLetter(string change) =>
        change switch
        {
            "added" => "A",
            "modified" => "M",
            "metadata" => "m",
            "deleted" => "D",
            "type_changed" => "T",
            "renamed" => "R",
            "conflict" => "C",
            _ => "?",
        };

    /// <summary>The colour a change's letter is drawn in.</summary>
    /// <param name="change">The change's name.</param>
    /// <returns>The colour.</returns>
    private static Color StatusColour(string change) =>
        change switch
        {
            "added" => RorolalaColours.Success,
            "modified" or "metadata" => RorolalaColours.Modify,
            "deleted" => RorolalaColours.Fail,
            "type_changed" or "conflict" => RorolalaColours.Warning,
            "renamed" => RorolalaColours.Moved,
            _ => RorolalaColours.Disabled,
        };

    /// <summary>What a change is called, for the letter's hover.</summary>
    /// <param name="change">The change's name.</param>
    /// <returns>The words.</returns>
    private static string ChangeName(string change) =>
        change switch
        {
            "added" => PlinthI18N.Get("rorolala_vcs.tree_panel.change.added"),
            "modified" => PlinthI18N.Get("rorolala_vcs.tree_panel.change.modified"),
            "metadata" => PlinthI18N.Get("rorolala_vcs.tree_panel.change.metadata"),
            "deleted" => PlinthI18N.Get("rorolala_vcs.tree_panel.change.deleted"),
            "type_changed" => PlinthI18N.Get("rorolala_vcs.tree_panel.change.type_changed"),
            "renamed" => PlinthI18N.Get("rorolala_vcs.tree_panel.change.renamed"),
            "conflict" => PlinthI18N.Get("rorolala_vcs.tree_panel.conflict"),
            _ => change,
        };

    /// <summary>What the lists were drawn from, so an unchanged reading is not drawn again.</summary>
    /// <param name="reading">What the tree says.</param>
    /// <param name="described">Whether a description is staged.</param>
    /// <param name="busy">Whether a run is going.</param>
    /// <returns>The signature.</returns>
    private static string SignatureOf(TreeStatus reading, bool described, bool busy)
    {
        var signature = new System.Text.StringBuilder();

        signature.Append(described).Append('|').Append(busy);

        foreach (var change in reading.Staged)
        {
            signature
                .Append("|s:")
                .Append(change.Path)
                .Append(':')
                .Append(change.Change)
                .Append(':')
                .Append(change.OldPath);
        }

        foreach (var change in reading.Unstaged)
        {
            signature
                .Append("|u:")
                .Append(change.Path)
                .Append(':')
                .Append(change.Change)
                .Append(':')
                .Append(change.OldPath);
        }

        foreach (var entry in reading.Untracked)
        {
            signature.Append("|n:").Append(entry.Path);
        }

        foreach (var conflict in reading.Conflicts)
        {
            signature.Append("|c:").Append(conflict.Path);
        }

        return signature.ToString();
    }

    /// <summary>Stages the whole of the work beside the staged tree, conflicts excepted.</summary>
    private void BulkStage()
    {
        if (_busy || _tree is not { Length: > 0 } tree || _reading is not { } reading)
        {
            return;
        }

        var (adds, removals, conflicts) = Work(reading);

        if (adds.Length + removals.Length == 0)
        {
            return;
        }

        // Staging the whole tree is one short command. The paths are only named one by one when a
        // conflict is in the tree, since `tree add .` would settle it, and the panel's bulk
        // checkbox deliberately leaves conflicts alone.
        Begin(
            tree,
            "rorolala_vcs.progress.tree_stage",
            conflicts.Count == 0
                ? () => TreePanelCommands.StageAll(tree)
                : () => TreePanelCommands.StageAll(tree, adds, removals)
        );
    }

    /// <summary>Unstages every path the staged tree holds.</summary>
    private void BulkUnstage()
    {
        if (_busy || _tree is not { Length: > 0 } tree || _reading is not { } reading)
        {
            return;
        }

        // Resetting the whole tree is one short command and keeps the description. A conflict is
        // not staged work, so a tree holding one is reset path by path instead, which leaves the
        // conflict where it is.
        IReadOnlyList<string> paths = reading.Conflicts.Count == 0
            ? ["."]
            : StagedPaths(reading.Staged);

        Begin(
            tree,
            "rorolala_vcs.progress.tree_unstage",
            () => TreePanelCommands.Unstage(tree, paths)
        );
    }

    /// <summary>Unstages the paths one row names.</summary>
    /// <param name="tree">The tree's root.</param>
    /// <param name="paths">The paths.</param>
    private void Unstage(string tree, IReadOnlyList<string> paths) =>
        Begin(
            tree,
            "rorolala_vcs.progress.tree_unstage",
            () => TreePanelCommands.Unstage(tree, paths)
        );

    /// <summary>The tree's name, which is its part under the base or its whole path outside it.</summary>
    /// <param name="tree">The tree's root.</param>
    /// <returns>The name.</returns>
    private static string TreeName(string tree)
    {
        var at = BaseDirectory.Current;

        if (at is not { Length: > 0 })
        {
            return tree;
        }

        var relative = Path.GetRelativePath(at, tree);

        // The base itself is the tree when the two are one directory, and its name is the leaf's
        // rather than the dot a relative path gives it.
        return relative.StartsWith("..", StringComparison.Ordinal) || Path.IsPathRooted(relative)
            ? tree
            : relative is "." or ""
                ? Path.GetFileName(Path.TrimEndingDirectorySeparator(tree))
                : relative;
    }

    /// <summary>Reads the description a tree has staged into the editor.</summary>
    /// <param name="tree">The tree's root.</param>
    private void ReadDescription(string tree)
    {
        SetDescription(TreePanelCommands.Description.Read(tree) ?? string.Empty);
    }

    /// <summary>Replaces the editor's text without writing it back to a tree that did not say it.</summary>
    /// <param name="text">What the editor is to say.</param>
    private void SetDescription(string text)
    {
        var (title, body) = Split(text);

        _loading = true;
        _titleBox.Text = title;
        _body.Text = body;
        _loading = false;

        // What the fields hold is what counts as saved, rather than the file's bytes: a draft that
        // ends in a newline or uses CRLF is the same words, and comparing against its bytes would
        // mark the editor as holding a change it does not hold.
        _described = FullText();

        PaintTrack();
    }

    /// <summary>Whether the editor holds words the tree's draft does not.</summary>
    /// <remarks>
    /// The draft is read into the same two fields the reader types in, and the words are compared as
    /// fields rather than as a file, so a description that was read and not touched is not a change.
    /// </remarks>
    private bool Unsaved =>
        !_loading
        && _tree is { Length: > 0 }
        && !string.Equals(FullText(), _described, StringComparison.Ordinal);

    /// <summary>Writes what the editor holds, when it says something else than the tree.</summary>
    /// <remarks>
    /// The whole of the editor is written, the title line with it, because the title is part of the
    /// draft this panel restores when it comes back to a tree. The title is taken off only when the
    /// draft becomes a version, where it is the version's message rather than its description.
    /// <para>
    /// The caller is a keyboard that has left the editor or the key that saves without leaving it,
    /// so this is the one write a batch of typing makes: the words reach the draft as they stand
    /// when the keyboard went, rather than once per keystroke.
    /// </para>
    /// </remarks>
    private void WriteDescription()
    {
        if (_loading || _tree is not { Length: > 0 } tree)
        {
            return;
        }

        var text = FullText();

        if (string.Equals(text, _described, StringComparison.Ordinal))
        {
            return;
        }

        var was = File.Exists(TreePanelCommands.Description.PathOf(tree));

        if (!TreePanelCommands.Description.Write(tree, text, out var said))
        {
            if (!_warned)
            {
                _warned = true;
                FailureNotice.Show(
                    _host.Dialogs,
                    _host.Icons,
                    PlinthI18N.Get("rorolala_vcs.tree_panel.description.failed"),
                    said is { Length: > 0 } ? said : PlinthI18N.Get("rorolala_vcs.tree_panel.no_words")
                );
            }

            return;
        }

        _warned = false;
        _described = text;
        PaintTrack();

        // The graph draws a draft for a staged description, and it reads whether the file is there
        // rather than what it says: a write that left the answer the same is nothing to read again.
        // The event is posted rather than raised here, since a panel that is being given up may be
        // writing on its way out and a redraw made in that write would arrive before the field is.
        if (was != File.Exists(TreePanelCommands.Description.PathOf(tree)))
        {
            Dispatcher.UIThread.Post(() => _host.Files.Touch());
        }
    }

    /// <summary>The first line, which is the next version's message.</summary>
    private string TitleText => _titleBox.Text ?? string.Empty;

    /// <summary>What follows the first line, which is the next version's description.</summary>
    private string BodyText => _body.Text ?? string.Empty;

    /// <summary>The editor as one text, the title line and a newline and the description.</summary>
    /// <returns>What the tree's draft file holds.</returns>
    private string FullText()
    {
        var body = BodyText;

        return body.Length == 0 ? TitleText : TitleText + "\n" + body;
    }

    /// <summary>Cuts a description into the title line and the rest.</summary>
    /// <param name="text">The text to cut.</param>
    /// <returns>The first line and what follows it.</returns>
    private static (string Title, string Body) Split(string text)
    {
        var lineFeed = text.IndexOf('\n', StringComparison.Ordinal);
        var carriage = text.IndexOf('\r', StringComparison.Ordinal);
        var at = lineFeed < 0 ? carriage : carriage < 0 ? lineFeed : Math.Min(lineFeed, carriage);

        if (at < 0)
        {
            return (text, string.Empty);
        }

        var next = at + 1;

        if (text[at] == '\r' && next < text.Length && text[next] == '\n')
        {
            next++;
        }

        return (text[..at], text[next..]);
    }

    /// <summary>Handles a title as it is typed, moving what follows a pasted newline into the description.</summary>
    private void TitleTyped()
    {
        if (_splitting)
        {
            return;
        }

        var text = TitleText;
        var (title, rest) = Split(text);

        // A newline pasted into the title is the boundary the two fields stand for: the first line is
        // kept as the title and what follows is put at the head of the description, so the two fields
        // read as one text that was pasted into.
        if (title.Length != text.Length)
        {
            _splitting = true;
            try
            {
                _titleBox.Text = title;
                _titleBox.CaretIndex = title.Length;

                var held = BodyText;
                _body.Text = rest.Length == 0
                    ? held
                    : held.Length == 0
                        ? rest
                        : rest + "\n" + held;
                _body.CaretIndex = 0;
            }
            finally
            {
                _splitting = false;
            }
        }

        PaintTrack();
    }

    /// <summary>Draws the track button as the title and the tree's staging area say it is.</summary>
    private void PaintTrack()
    {
        var message = TitleText.Trim();
        var tooLong = Encoding.UTF8.GetByteCount(message) > MessageLimit;

        _titleBox[!TemplatedControl.ForegroundProperty] = new DynamicResourceExtension(
            tooLong ? PaletteKeys.Error : PaletteKeys.Front
        );

        var staged = _reading is { } reading && reading.Staged.Count > 0;
        var unsaved = Unsaved;
        var ready =
            !_busy
            && _tree is { Length: > 0 }
            && message.Length > 0
            && !tooLong
            && staged;

        _trackButton.IsEnabled = ready;
        _trackButton[!TemplatedControl.ForegroundProperty] = new DynamicResourceExtension(
            ready ? PaletteKeys.Front : PaletteKeys.Faint
        );

        // The star is the draft's own state rather than the recording's: a description typed and not
        // saved is what the reader has to know before leaving the panel, whether or not there is
        // staged work to record.
        var track = PlinthI18N.Get("rorolala_vcs.tree_panel.track");
        _trackButton.Content = unsaved ? track + "*" : track;

        // A tree with nothing staged has nothing a version would record, and recording the description
        // alone would take the editor's words into that version and clear them from the draft. The
        // button is held until there is staged work, so the description stays as it was written.
        var tip = tooLong
            ? PlinthI18N.Get("rorolala_vcs.tree_panel.message_too_long", MessageLimit)
            : staged
                ? PlinthI18N.Get("rorolala_vcs.tree_panel.track_tip")
                : PlinthI18N.Get("rorolala_vcs.tree_panel.track_needs_staged");

        ToolTip.SetTip(
            _trackButton,
            unsaved
                ? PlinthI18N.Get("rorolala_vcs.tree_panel.description.unsaved") + "\n" + tip
                : tip
        );
    }

    /// <summary>Whether the key was pressed with nothing held that shapes it.</summary>
    /// <param name="pressed">The key event.</param>
    /// <returns>Whether no modifier is down.</returns>
    private static bool Plain(KeyEventArgs pressed) => pressed.KeyModifiers == KeyModifiers.None;

    /// <summary>Whether the key event carries the modifier that shapes a shortcut on this system.</summary>
    /// <param name="pressed">The key event.</param>
    /// <returns>Whether Ctrl or Cmd is held.</returns>
    private static bool ControlHeld(KeyEventArgs pressed) =>
        pressed.KeyModifiers.HasFlag(KeyModifiers.Control)
        || pressed.KeyModifiers.HasFlag(KeyModifiers.Meta);

    /// <summary>Whether the field's caret is a point rather than a selection.</summary>
    /// <param name="field">The field.</param>
    /// <returns>Whether nothing is selected.</returns>
    private static bool Unselected(TextBox field) => field.SelectionStart == field.SelectionEnd;

    /// <summary>
    /// Handles the title's keys: the save, and moving the keyboard into the description at its end.
    /// </summary>
    /// <param name="pressed">The key event.</param>
    private void TitleKey(KeyEventArgs pressed)
    {
        // The save is the editor's, so it is taken here before the field makes the key its text.
        if (pressed.Key == Key.S && ControlHeld(pressed))
        {
            WriteDescription();
            pressed.Handled = true;
            return;
        }

        switch (pressed.Key)
        {
            case Key.Enter:
                MoveToBody(0);
                pressed.Handled = true;
                return;

            case Key.Down:
                if (Plain(pressed))
                {
                    MoveToBody(Math.Min(_titleBox.CaretIndex, FirstLineLength(BodyText)));
                    pressed.Handled = true;
                }

                return;

            case Key.Right:
                if (Plain(pressed) && Unselected(_titleBox) && _titleBox.CaretIndex >= TitleText.Length)
                {
                    MoveToBody(0);
                    pressed.Handled = true;
                }

                return;

            case Key.Delete:
                if (Plain(pressed) && Unselected(_titleBox) && _titleBox.CaretIndex >= TitleText.Length)
                {
                    var body = BodyText;

                    if (body.Length > 0)
                    {
                        _body.Text = body[FirstLength(body)..];
                        _body.CaretIndex = 0;
                    }

                    pressed.Handled = true;
                }

                return;
        }
    }

    /// <summary>
    /// Handles the description's keys: the save, and moving the keyboard back into the title at its start.
    /// </summary>
    /// <param name="pressed">The key event.</param>
    private void BodyKey(KeyEventArgs pressed)
    {
        if (pressed.Key == Key.S && ControlHeld(pressed))
        {
            WriteDescription();
            pressed.Handled = true;
            return;
        }

        switch (pressed.Key)
        {
            case Key.Left:
                if (Plain(pressed) && Unselected(_body) && _body.CaretIndex == 0)
                {
                    MoveToTitle(TitleText.Length);
                    pressed.Handled = true;
                }

                return;

            case Key.Back:
                if (Plain(pressed) && Unselected(_body) && _body.CaretIndex == 0)
                {
                    MoveToTitle(TitleText.Length);
                    pressed.Handled = true;
                }

                return;

            case Key.Up:
                if (Plain(pressed) && Unselected(_body) && _body.CaretIndex <= FirstLineLength(BodyText))
                {
                    MoveToTitle(Math.Min(_body.CaretIndex, TitleText.Length));
                    pressed.Handled = true;
                }

                return;
        }
    }

    /// <summary>Puts the keyboard in the description at a caret position.</summary>
    /// <param name="caret">Where the caret is to be.</param>
    private void MoveToBody(int caret)
    {
        var at = Math.Clamp(caret, 0, BodyText.Length);

        _body.Focus();
        _body.SelectionStart = at;
        _body.SelectionEnd = at;
        _body.CaretIndex = at;
    }

    /// <summary>Puts the keyboard in the title at a caret position.</summary>
    /// <param name="caret">Where the caret is to be.</param>
    private void MoveToTitle(int caret)
    {
        var at = Math.Clamp(caret, 0, TitleText.Length);

        _titleBox.Focus();
        _titleBox.SelectionStart = at;
        _titleBox.SelectionEnd = at;
        _titleBox.CaretIndex = at;
    }

    /// <summary>The length of the first code point, which is two when it is a surrogate pair.</summary>
    /// <param name="text">The text.</param>
    /// <returns>How many chars the first code point takes.</returns>
    private static int FirstLength(string text) =>
        text.Length >= 2 && char.IsSurrogatePair(text[0], text[1]) ? 2 : 1;

    /// <summary>How long the first line of a text is, which is where that line ends.</summary>
    /// <param name="text">The text.</param>
    /// <returns>The index of the first newline, or the whole length when there is none.</returns>
    private static int FirstLineLength(string text)
    {
        for (var at = 0; at < text.Length; at++)
        {
            if (text[at] is '\r' or '\n')
            {
                return at;
            }
        }

        return text.Length;
    }

    /// <summary>Puts the keyboard in the description when the editor's own room is pressed.</summary>
    /// <param name="pressed">The press.</param>
    private void FocusEditor(PointerPressedEventArgs pressed)
    {
        _ = pressed;

        if (_titleBox.IsFocused || _body.IsFocused)
        {
            return;
        }

        _body.Focus();
    }

    /// <summary>Gives a field's template the nothing it is to draw as its frame.</summary>
    /// <remarks>
    /// The look draws a field's focus as a border and a ring on the border part of the template,
    /// which a local border of nothing on the part is the only way to take off: the selectors that
    /// draw it are the look's, and this field is a surface rather than a control to be pointed at.
    /// The values are set on the part so that the focus style, written on that part, cannot bring
    /// them back.
    /// </remarks>
    /// <param name="field">The field.</param>
    private static void Unframed(TextBox field)
    {
        field.TemplateApplied += (_, _) =>
        {
            foreach (var border in field.GetVisualDescendants().OfType<Border>())
            {
                if (string.Equals(border.Name, "border", StringComparison.Ordinal))
                {
                    border.BorderThickness = new Thickness(0);
                    border.BoxShadow = default;
                }
            }
        };
    }

    /// <summary>Begins one run, and draws the tree again when it ends.</summary>
    /// <param name="tree">The tree the run acts on.</param>
    /// <param name="titleKey">What the run is called on the progress stack.</param>
    /// <param name="run">What it runs.</param>
    /// <param name="cleared">Whether the run clears the description with the staging area.</param>
    private void Begin(
        string tree,
        string titleKey,
        Func<(bool Done, string Said)> run,
        bool cleared = false
    )
    {
        if (_busy)
        {
            return;
        }

        _busy = true;
        _signature = null;
        PaintTrack();

        if (_reading is { } reading)
        {
            ShowReading(tree, reading);
        }

        var card = _hub.Begin(titleKey);

        _ = Task.Run(() =>
        {
            (bool Done, string Said) answer;

            try
            {
                answer = run();
            }
            catch (Exception error) when (error is not OutOfMemoryException)
            {
                answer = (false, error.Message);
            }

            Dispatcher.UIThread.Post(() =>
            {
                _hub.End(card);
                _busy = false;
                _signature = null;
                _trees.Forget();
                PaintTrack();

                if (_reading is { } held)
                {
                    ShowReading(tree, held);
                }

                if (cleared && answer.Done)
                {
                    SetDescription(string.Empty);
                }

                _host.Files.Touch();

                if (!answer.Done)
                {
                    FailureNotice.Show(
                        _host.Dialogs,
                        _host.Icons,
                        PlinthI18N.Get("rorolala_vcs.tree_panel.failed"),
                        answer.Said is { Length: > 0 }
                            ? answer.Said
                            : PlinthI18N.Get("rorolala_vcs.tree_panel.no_words")
                    );
                }

                Draw();
            });
        });
    }

    /// <summary>Records the staged work as one version, with the title as its message.</summary>
    /// <remarks>
    /// The first line of the editor is the version's message and what follows the first line is its
    /// description. The writer reads a tree's description from the tree's own draft file rather than
    /// from a request, so the description is written there first, with the title left out; a run that
    /// fails puts the whole editor back, since the draft is what the panel shows and the graph draws.
    /// <para>
    /// The run is over the tree rather than over the paths the panel lists: a tree is one subject, and
    /// its staged structure together with its description is what its version records.
    /// </para>
    /// </remarks>
    private void Track()
    {
        if (_busy || _tree is not { Length: > 0 } tree)
        {
            return;
        }

        var message = TitleText.Trim();
        var body = BodyText;

        if (message.Length == 0 || Encoding.UTF8.GetByteCount(message) > MessageLimit)
        {
            return;
        }

        _busy = true;
        _signature = null;
        PaintTrack();

        if (_reading is { } reading)
        {
            ShowReading(tree, reading);
        }

        var card = _hub.Begin("rorolala_vcs.progress.track");

        _ = Task.Run(() =>
        {
            (bool Done, string Said) answer;

            try
            {
                answer = TreePanelCommands.Description.Write(tree, body, out var said)
                    ? TrackCommand.Run(tree, [tree], message)
                    : (false, said);
            }
            catch (Exception error) when (error is not OutOfMemoryException)
            {
                answer = (false, error.Message);
            }

            Dispatcher.UIThread.Post(() =>
            {
                _hub.End(card);
                _busy = false;
                _signature = null;
                _trees.Forget();

                if (answer.Done)
                {
                    // The writer clears the staging area and the draft description with it.
                    SetDescription(string.Empty);
                }
                else
                {
                    // Put what the editor holds back, so the draft says what the panel shows again.
                    // The words are read now rather than taken from the run's start: the editor is not
                    // held while the run goes, and what it holds at the end is what the panel draws.
                    var shown = FullText();

                    if (TreePanelCommands.Description.Write(tree, shown, out _))
                    {
                        _described = shown;
                    }
                }

                if (_reading is { } held)
                {
                    ShowReading(tree, held);
                }

                _host.Files.Touch();
                PaintTrack();

                if (!answer.Done)
                {
                    FailureNotice.Show(
                        _host.Dialogs,
                        _host.Icons,
                        PlinthI18N.Get("rorolala_vcs.tree_panel.track_failed"),
                        answer.Said is { Length: > 0 }
                            ? answer.Said
                            : PlinthI18N.Get("rorolala_vcs.tree_panel.no_words")
                    );
                }

                Draw();
            });
        });
    }

    /// <summary>Asks before the staging area, description and conflicts are cleared.</summary>
    /// <param name="tree">The tree the run acts on.</param>
    private void AskReset(string tree) =>
        _host.Dialogs.Show(
            new Dialog(
                PlinthI18N.Get("rorolala_vcs.tree_panel.reset_title"),
                PlinthI18N.Get("rorolala_vcs.tree_panel.reset_message"),
                () => Begin(
                    tree,
                    "rorolala_vcs.progress.tree_reset",
                    () => TreePanelCommands.Reset(tree),
                    cleared: true
                )
            )
        );

    /// <summary>Shows a path in the listing, or the place it would be in.</summary>
    /// <param name="path">The path to show.</param>
    private void Reveal(string path)
    {
        _host.Windows.Reveal(
            new DockRequest(
                global::FileSystemPlugin.FileSystemPlugin.DirectoryDockNameId,
                Path.IsPathRooted(path) || _tree is null ? path : Path.Combine(_tree, path),
                Select: true
            )
        );
    }

    /// <summary>Sets what the dock's tab says, and says that it changed.</summary>
    /// <param name="title">The tree's name, or nothing for the registered name.</param>
    /// <param name="detail">The tree's whole path.</param>
    private void SetTitle(string? title, string? detail)
    {
        if (
            string.Equals(_title, title, StringComparison.Ordinal)
            && string.Equals(_detail, detail, StringComparison.Ordinal)
        )
        {
            return;
        }

        _title = title;
        _detail = detail;
        TitleChanged?.Invoke();
    }

    /// <summary>One path in a tree: what it is, and what its row does.</summary>
    /// <param name="Path">The path under the tree, with forward slashes.</param>
    /// <param name="Change">What happened to it.</param>
    /// <param name="Kind">What the path is: `file`, `directory`, `symlink` or `entry`.</param>
    /// <param name="OldPath">Where it was, for a rename.</param>
    /// <param name="Staged">Whether its checkbox is checked.</param>
    /// <param name="Check">What checking or unchecking it does.</param>
    /// <param name="Menu">What its context menu offers.</param>
    /// <param name="Detail">What its row says on hover, which names both ends of a rename.</param>
    private sealed record Leaf(
        string Path,
        string Change,
        string? Kind,
        string? OldPath,
        bool Staged,
        Action Check,
        IReadOnlyList<MenuLeaf> Menu,
        string Detail
    );

    /// <summary>One row of a tree that is open: a step, or a path under one.</summary>
    /// <param name="Node">The node the row stands for.</param>
    /// <param name="Level">How far in the tree it is.</param>
    /// <param name="Expanded">Whether the step's children are open.</param>
    /// <param name="Staged">Whether the row is in the staged tree.</param>
    private sealed record Flat(Node Node, int Level, bool Expanded, bool Staged)
    {
        /// <summary>Whether the row is a step.</summary>
        public bool Directory => Node.Directory;

        /// <summary>The path, for a leaf.</summary>
        public Leaf? Leaf => Node.Leaf;

        /// <summary>The row's name.</summary>
        public string Name => Node.Name;

        /// <summary>The row's path under the tree.</summary>
        public string Path => Node.Path;
    }

    /// <summary>One node of a tree: a directory or one path.</summary>
    private sealed class Node
    {
        /// <summary>The leaf's name, or the directory's.</summary>
        public string Name { get; init; } = string.Empty;

        /// <summary>The path under the tree, with forward slashes.</summary>
        public string Path { get; init; } = string.Empty;

        /// <summary>Whether the node is a directory holding other paths.</summary>
        public bool Directory { get; init; }

        /// <summary>The path, for a leaf.</summary>
        public Leaf? Leaf { get; init; }

        /// <summary>What the node holds.</summary>
        public List<Node> Children { get; } = [];
    }
}
