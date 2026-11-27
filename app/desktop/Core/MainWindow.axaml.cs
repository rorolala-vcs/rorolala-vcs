using System.Globalization;
using Avalonia;
using Avalonia.Automation;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.Layout;
using Avalonia.Markup.Xaml.MarkupExtensions;
using Avalonia.Media;
using Avalonia.Threading;
using RorolalaDesktop.Docking;
using RorolalaDesktop.Hosting;
using RorolalaDesktop.I18n;
using RorolalaDesktop.Logging;
using RorolalaDesktop.Notifications;
using RorolalaDesktop.Progress;
// Named rather than imported whole, because the contract has a menu item of its own and the toolkit has one
// too: what a window's menu is built from is the toolkit's, and only these two are the contract's.
using DockHeaderCommand = RorolalaDesktop.Contract.DockHeaderCommand;
using DockHeaderView = RorolalaDesktop.Contract.DockHeaderView;
using RorolalaDesktop.Theming;
using ContractMenuItem = RorolalaDesktop.Contract.MenuItem;
using DockOpenMode = RorolalaDesktop.Contract.DockOpenMode;
using DockRegistration = RorolalaDesktop.Contract.DockRegistration;
using Notification = RorolalaDesktop.Contract.Notification;
using NotificationLevel = RorolalaDesktop.Contract.NotificationLevel;
using PluginId = RorolalaDesktop.Contract.PluginId;
using Shape = Avalonia.Controls.Shapes.Shape;
using ShapePath = Avalonia.Controls.Shapes.Path;

namespace RorolalaDesktop;

/// <summary>
/// A window of the program: the row its menu, its shelf and its own buttons share, and the dock area
/// below it.
/// </summary>
/// <remarks>
/// Both are filled from what was registered, the kernel's own entries and the plugins', and a
/// plugin registers during initialization, which is before this window is made, so the menu is built
/// once here and the area is kept in step by the dock manager.
/// <para>
/// There is one window class for the whole program, because the main window and a window a dock was moved
/// into are the same window: the same row, the same frame, the same buttons. What tells them apart is the
/// dock the window is for, and nothing else, a window with no such dock is the main one, and shows
/// everything; a window that is for a dock belongs to that dock's plugin, and shows that plugin's own
/// menus. What follows from that is the dock area, which draws the docks that are in this window whichever
/// window it is.
/// </para>
/// <para>
/// No title bar of the desktop's is drawn: the row above the dock area is the window's whole frame for
/// as much of it as is seen, and what the toolkit takes from it is said in the markup. What is left
/// here is the part of it the host owns, the buttons' words and their pictures, which is why the
/// window is the one that says them.
/// </para>
/// </remarks>
public partial class MainWindow : Window
{
    /// <summary>
    /// The height of the row the menu and the window's own buttons share.
    /// </summary>
    /// <remarks>
    /// One number rather than three that have to agree: the row is this tall, the decorations are told
    /// to reserve this much for a title bar, and the window is told the same, because a title bar the
    /// framework believes is a different height from the one that is drawn leaves a strip at the top
    /// that drags nothing and a strip under it that drags the window. It is a field rather than a
    /// property because the markup reads it with <c>x:Static</c>.
    /// <para>
    /// Every window of the host has this row at this height, the main one and a window that is one dock
    /// alike: a window of one dock has no strip of tabs to stand in for, so there is nothing for its row to
    /// be taller than the menu bar the two share, and two rows of one program that stood at two heights
    /// would step as the eye moved between them.
    /// </para>
    /// </remarks>
    public const double TitleBarHeight = 32.0;

    /// <summary>How large the menu button's picture is, which is the size a toolbar's tools are drawn at.</summary>
    private const double MenuGlyphSize = 18;

    /// <summary>How much of the toolbar size the menu's mark takes.</summary>
    private const double MenuGlyphScale = 0.8;

    /// <summary>How wide and tall one tool of the title row's shelf is, which the slots and the docks share.</summary>
    /// <remarks>
    /// One number rather than two that have to agree: the five layout slots and every dock's window are the
    /// same square, so a reader counts along the row without the cells changing size at the docks.
    /// </remarks>
    private const double ToolSize = 28;

    /// <summary>How wide the line between two dock tools is.</summary>
    private const double ToolGap = 1;

    /// <summary>The label key of the menu the registered docks appear under.</summary>
    private const string WindowMenu = "menu.window";

    /// <summary>Everything the host holds.</summary>
    private readonly HostServices _services;

    /// <summary>
    /// This window's key, or nothing for the main one.
    /// </summary>
    /// <remarks>
    /// Carried on the window itself as well as here, because the one that hears a window closed is the
    /// window: what a closed window has to say about itself is which window it was.
    /// </remarks>
    private readonly string? _key;

    /// <summary>
    /// The plugin whose menus this window shows, or nothing for every one of them.
    /// </summary>
    /// <remarks>
    /// A window that is for a dock belongs to that dock's plugin, and its row is that plugin's own: what a
    /// window of one dock is for is that dock, and a menu about a tree has nothing to say in a window that
    /// holds a browser. The kernel's own menus are shown either way, the Window menu is where the docks and
    /// the way back to the main window are, in every window there is.
    /// </remarks>
    private readonly PluginId? _scope;

    /// <summary>
    /// The dock this window is for, or nothing for the main one.
    /// </summary>
    /// <remarks>
    /// Held because a window of one dock is that dock's window: what the dock says about itself is said in
    /// this window's own row, which is read long after the window was made.
    /// </remarks>
    private readonly Docking.DockInstance? _dock;

    /// <summary>
    /// This window's frame, which is what draws its own buttons.
    /// </summary>
    /// <remarks>
    /// Made by the window rather than named as a resource, because every other window of the program, a
    /// plugin's question, a notice, is a card with a title bar of the desktop's. It is held because the
    /// buttons it builds are the ones this window has to say the words and the pictures of.
    /// </remarks>
    private readonly RorolalaTheme.Frame _frame;

    /// <summary>
    /// The stack notifications are shown in, or nothing for a window that is one dock.
    /// </summary>
    /// <remarks>
    /// Notifications belong to the program's main window rather than to every window the host may open: a
    /// dock torn into a window of its own is a view of one part of the work, and a failure reported while the
    /// user is there is still the program's, not that dock's.
    /// </remarks>
    private readonly NotificationStack? _notifications;

    /// <summary>The docks as they appear in the Window menu, so their checks can be kept in step.</summary>
    private readonly List<(DockRegistration Registration, MenuItem Entry)> _docks = [];

    /// <summary>The menus the title row's button opens.</summary>
    private readonly MenuFlyout _menus = new() { Placement = PlacementMode.BottomEdgeAlignedLeft };

    /// <summary>The five slot buttons the title row carries, by the slot each chooses.</summary>
    private readonly List<(int Slot, Button Button)> _layoutSlots = [];

    /// <summary>The dock buttons the title row carries, by the registration each opens and the cell that holds it.</summary>
    private readonly List<(DockRegistration Registration, Button Button, Control Cell)> _dockTools = [];

    /// <summary>The strip the dock buttons stand in, or nothing for a window of one dock.</summary>
    /// <remarks>
    /// The strip fills the row between the layout slots and the frame's own buttons, and the docks stand in it
    /// as the slots do: one square each, rather than a cell of the row's width. What does not fit is left out
    /// and said with dots, since the <c>Window</c> menu lists every dock the row had to leave out.
    /// </remarks>
    private StackPanel? _dockStrip;

    /// <summary>The cell at the strip's end that says more docks exist than the row shows, or nothing.</summary>
    private Control? _overflowCell;

    /// <summary>The line before that cell, which is left out when no dock stands before it.</summary>
    private Border? _overflowLine;

    /// <summary>
    /// The drag the name of the one dock this window holds has begun, if it has begun one.
    /// </summary>
    /// <remarks>
    /// The name in the row is the handle a dock of its own is brought back to the main window by, and what
    /// the pointer did with it is this gesture: held only while a press may still become a drag, which is
    /// what <see cref="DockDrag"/> is.
    /// </remarks>
    private DockDrag? _drag;

    /// <summary>The covering the window was made with, or nothing for a window with nothing to cover.</summary>
    private readonly LoadingOverlay? _loading;


    /// <summary>Makes the window over what was registered.</summary>
    /// <param name="services">Everything the host holds.</param>
    internal MainWindow(HostServices services)
        : this(services, null, null) { }

    /// <summary>Makes the window, either the main one or one a dock of its own is shown in.</summary>
    /// <param name="services">Everything the host holds.</param>
    /// <param name="key">
    /// This window's key, or nothing for the main one. Written on the window, because the window is what is
    /// heard from when it closes and the one thing it has to say is which window it was.
    /// </param>
    /// <param name="dock">The dock this window is for, or nothing for the main one.</param>
    /// <param name="loading">
    /// Whether the window is drawn under a covering until the host says its work is done. True for the main
    /// window made while the host is still assembling, and false for one opened over a host that is assembled:
    /// a covering there would be covering work that has already been done.
    /// </param>
    internal MainWindow(HostServices services, string? key, Docking.DockInstance? dock, bool loading = false)
    {
        InitializeComponent();

        _services = services;
        _key = key;
        _dock = dock;
        _scope = dock?.Registration.Owner;

        // The key travels with the window, since the window outlives the list it is in: what it is closes
        // over nothing, and the set of windows remembers it by what it says about itself.
        Tag = key;

        // The host's own picture, and the one every other window of the program is drawn with; the
        // dialogs this window shows take it from the same place rather than making one of their own.
        Icon = services.ProgramIcon;

        // The window is named where every other word is, so changing what it is called is a change
        // to a translation rather than to this file. A window built with no translations to read,
        // which is what the designer builds, keeps the name the markup gives it.
        if (RolaI18N.TranslationDirectory is not null)
        {
            // The main window is the program; a window that is one dock is that dock, and says which: what a
            // window of a dock's own is for is the dock in it, and a row of them all called the same thing is
            // a row nobody can tell apart. The dock's name is the one its own tab would have carried.
            Title =
                _dock is { } alone
                    ? _services.I18n.Get("window.titled", alone.Title)
                    : _services.I18n.Get("window.title");
        }

        // The height the toolkit reserves for the title bar is the height the row above the dock area is drawn
        // at, and both are one number: the row is a window's own, and every window of the host draws it at the
        // menu bar's height. The frame is told the same number, because what it keeps for that row is where its
        // own buttons are drawn: a frame that kept room for a shorter row than this window draws would draw its
        // buttons where the row is not.
        TitleBar.Height = TitleBarHeight;
        WindowTitleLayer.Height = TitleBarHeight;
        ExtendClientAreaTitleBarHeightHint = TitleBarHeight;
        _frame = RorolalaTheme.DecorationsTheme(Program.WindowStyle, TitleBarHeight);

        // There is no title bar of the desktop's left to move the window, so the row this program draws
        // in its place does it: a press on the row that no menu and no button claimed is a press on the
        // window, and the second click of a double click is what maximizes or restores it, the two
        // gestures a title bar of the desktop's would have answered by itself. A press on a menu's own row
        // is the menu's and is left to it (see `MoveOrMaximize`).
        //
        // One press, one listener, and it is the row's own surface rather than the menu bar over it: the
        // menu is inside the row, so a press on the one passes through the other, and two listeners would
        // answer the same double click twice, maximizing the window and restoring it again. Taken on the
        // way down so that the window is asked to move before the menu reads the press, which is the order
        // the paragraph above is about; the press is left unhandled, so a menu still opens under it.
        //
        // Asked here rather than left to the role, which moves the window only on a display server that
        // draws its own decorations: a desktop that draws none is the one this is written for, and it
        // reads no role. Both are asked, so a press moves the window either way.
        TitleBar.AddHandler(
            InputElement.PointerPressedEvent,
            (_, press) => MoveOrMaximize(press),
            RoutingStrategies.Tunnel
        );

        // Which keys are down is what a question put from one waits for (see `KeysDown`). Read on the way
        // down and whether or not a dock answered the key, since what is being recorded is the keyboard
        // rather than this window's reading of it, and nothing here handles a key: the press goes on to
        // whatever was going to answer it.
        AddHandler(
            InputElement.KeyDownEvent,
            (_, key) => _services.Keys.Down(key.Key),
            RoutingStrategies.Tunnel,
            handledEventsToo: true
        );
        AddHandler(
            InputElement.KeyUpEvent,
            (_, key) => _services.Keys.Up(key.Key),
            RoutingStrategies.Tunnel,
            handledEventsToo: true
        );

        // A release that happens after the keyboard went to another window is delivered to that window, so
        // this one forgets what it still had down rather than keeping a key down for the rest of the run.
        Deactivated += (_, _) => _services.Keys.Clear();

        // What each of the window's buttons says and what it is drawn as. The buttons are the frame's,
        // see the look, which builds them out of the program's own pictures, and what is said here is the
        // part of them the host owns: the words a reader hears them by, which are translated, and the
        // picture that says what the one that maximizes will do next.
        //
        // A frame drawn for a tiling window manager has none of them, which is why each is asked for rather
        // than assumed: what the window says about a button it was not given is nothing.
        Describe(_frame.Minimize, "window.minimize");
        Describe(_frame.Close, "window.close");
        WindowControls.Picture(_frame.Minimize, Glyph(WindowControls.MinimizeKey));
        WindowControls.Picture(_frame.Close, Glyph(WindowControls.CloseKey));
        MaximizePicture();

        // The button that maximizes says what it will do next rather than what it did, so what it carries
        // follows the state the window is in: a press leaves the window maximized, and the same button then
        // has to offer the way back. The state is watched rather than the click answered to, because a
        // window can be maximized without this button at all, a double click on the row, the window
        // manager's own key, and a button still offering to maximize an already maximized window lies.
        PropertyChanged += (_, change) =>
        {
            if (change.Property == WindowStateProperty)
            {
                MaximizePicture();
            }
        };

        // The frame: no title bar of the desktop's, and the row above the dock area to stand in for it. It
        // is put on the window rather than in the look's own resources because a dialog of a plugin's has a
        // title bar of its own, and this would take it away.
        WindowDecorationsTheme = _frame.Theme;

        // The row carries no menu bar: one button opens the top-level menus as a flyout. The button is the row's
        // own, so a press on it is answered by the button before the row asks whether to move the window, and the
        // flyout is drawn over the docks rather than in the row's visual tree.
        MenuButton.Flyout = _menus;
        MenuButton[!TemplatedControl.ForegroundProperty] =
            new DynamicResourceExtension(RorolalaDesktop.Contract.PaletteKeys.Front);
        MenuButton.Content = MenuGlyph();

        // The macOS frame draws its own edge over the last few pixels of the row, so the button is kept clear of
        // it rather than being clipped by the frame it sits in.
        if (Program.WindowStyle == Theming.WindowStyle.Mac)
        {
            MenuButton.Margin = new Thickness(0, 0, 8, 0);
        }

        MenuButton.Click += (_, _) => _menus.ShowAt(MenuButton);
        ToolTip.SetTip(MenuButton, _services.I18n.Get("window.menu"));
        // The row's tools all answer the pointer at once, and the menu is one of them.
        ToolTip.SetShowDelay(MenuButton, 0);
        AutomationProperties.SetName(MenuButton, _services.I18n.Get("window.menu"));

        // Under a macOS frame the three lights are at the left; under a tiling one there are none. Both leave the
        // menu at the right, and a Windows frame, whose three marks are at the right, leaves it at the left.
        var (menuColumn, menuSide) = TitlePlacement(Program.WindowStyle);

        Grid.SetColumn(MenuGroup, menuColumn);
        MenuGroup.HorizontalAlignment = menuSide;

        // The main window's row carries the five layout slots and a button for every registered dock: what
        // the row offers is the arrangement and the windows, and a window of one dock has neither to switch.
        if (_dock is null)
        {
            AddTools();
        }

        BuildMenu();
        Caption();
        // A window of one dock is named by that dock, and a dock that names itself by where it is names the window
        // again whenever it goes somewhere else. Subscribed after the row is drawn, since what it says is the row's.
        if (_dock is not null)
        {
            _services.Docks.Renamed += Renamed;
        }

        DockAreaHost.Content = new DockArea(
            _services.Docks,
            _services.I18n,
            _services.Windows,
            _key
        );

        // Every window shows the same host-wide runs: a command begun from a menu has to reach a window that may
        // not exist yet, and a window opened after it began has to see it.
        ProgressLayer.Children.Add(new ProgressStack(_services.Progress, _services.Icons));

        if (_key is null)
        {
            _notifications = new NotificationStack();
            NotificationLayer.Children.Add(_notifications);

            // A window made while the host is still assembling is drawn under a black covering, so that the
            // first frame is the window rather than what a host with nothing in it looks like. The ground is
            // black as well, because the window's own buttons are the frame's: they are drawn over the client
            // area rather than in it, and the covering is not what paints under them.
            if (loading)
            {
                Background = Brushes.Black;

                _loading = new LoadingOverlay();
                Root.Children.Add(_loading);
            }
        }

        // A dock can be closed, opened, or dragged to another region by hand as well as from the
        // menu, so the checks are refreshed and the layout written whenever the docks change, a
        // dock moved by hand is remembered from then on, not only if the run ends tidily.
        _services.Docks.Changed += DocksChanged;

        Opened += (_, _) =>
        {
            ShowPopups();
            ShowNotifications();
        };

        // What is raised once this window is up is shown as it is raised, rather than waiting for another
        // window to be opened: a failure met while the program is running is one to act on then.
        _services.Popups.Raised += PopupsRaised;

        if (_key is null)
        {
            _services.Notifications.Posted += NotificationsPosted;
        }

        // The layout is what the main window's regions were, so it is written when the main window is the one
        // going: a window of a dock's own has no regions to remember, and writing the layout from it would be
        // writing the main window's arrangement from a window that is not the main one.
        Closing += (_, _) =>
        {
            if (_key is null)
            {
                _services.Layouts.Save(_services.SnapshotLayout());
            }
        };

        // And a window that has gone stops being told about the docks: it has no regions to keep in step, and
        // what is left of it needs no waking, a window that kept listening would be one the dock manager
        // holds for the rest of the run, and one that answered a change by rebuilding a row nobody can see.
        Closed += (_, _) =>
        {
            _services.Docks.Changed -= DocksChanged;
            _services.Docks.Renamed -= Renamed;
            _services.Popups.Raised -= PopupsRaised;

            if (_key is null)
            {
                _services.Notifications.Posted -= NotificationsPosted;
            }
        };
    }

    /// <summary>
    /// Says the window's name again where the dock it holds has gone somewhere else.
    /// </summary>
    /// <remarks>
    /// A window of one dock is that dock, and a dock named by where it is says the window's name too: both the name the
    /// desktop is given and the word in the row are the dock's, which is what keeps a row of such windows readable.
    /// </remarks>
    /// <param name="instance">The dock whose name says something else.</param>
    private void Renamed(Docking.DockInstance instance)
    {
        if (!ReferenceEquals(_dock, instance))
        {
            return;
        }

        Title = _services.I18n.Get("window.titled", instance.Title);

        if (_dock is not null)
        {
            WindowCaption.Text = instance.Title;
            ToolTip.SetTip(WindowCaption, instance.Detail);
        }
    }

    /// <summary>
    /// Builds the shelf the main window's row carries: the five layout slots, and the strip of docks.
    /// </summary>
    /// <remarks>
    /// The slots stand at the row's start and the docks fill what is left, because the slots are a fixed five
    /// and the docks are however many the plugins registered: a strip that spread the slots over the whole row
    /// would make the five harder to tell from the windows, and a strip that left the docks to the end would be
    /// a menu rather than a shelf. The row's height is the shelf's, so a tool's ground is the whole of a cell.
    /// </remarks>
    private void AddTools()
    {
        var slots = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 4,
            VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(8, 0, 4, 0),
        };

        for (var slot = 1; slot <= UiLayouts.Slots; slot++)
        {
            var number = slot.ToString(CultureInfo.InvariantCulture);

            var label = new TextBlock
            {
                Text = number,
                FontSize = 11,
                FontWeight = FontWeight.SemiBold,
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center,
            };

            var button = ShelfButton(label, number, tip: null);
            var chosen = slot;

            button.Width = ToolSize;
            button.Height = ToolSize;
            button.VerticalAlignment = VerticalAlignment.Center;
            button.Click += (_, _) => SwitchTo(chosen);

            _layoutSlots.Add((slot, button));
            slots.Children.Add(button);
        }

        var divider = new Border
        {
            Width = 1,
            VerticalAlignment = VerticalAlignment.Stretch,
            Margin = new Thickness(8, 6, 8, 6),
        };
        divider[!Border.BackgroundProperty] = new DynamicResourceExtension(
            RorolalaDesktop.Contract.PaletteKeys.Splitter
        );

        _dockStrip = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Center,
            // The strip is what the row has room for, so a turn of the window's edge is heard before the
            // docks are let go of: a cell drawn past the strip would be drawn over the frame's own buttons.
            ClipToBounds = true,
        };
        _dockStrip.SizeChanged += (_, _) => FitTools();

        var shelf = new Grid
        {
            ColumnDefinitions = new ColumnDefinitions("Auto,Auto,*"),
            VerticalAlignment = VerticalAlignment.Stretch,
        };

        Grid.SetColumn(slots, 0);
        Grid.SetColumn(divider, 1);
        Grid.SetColumn(_dockStrip, 2);
        shelf.Children.Add(slots);
        shelf.Children.Add(divider);
        shelf.Children.Add(_dockStrip);

        Grid.SetColumn(shelf, 1);
        TitleRow.Children.Add(shelf);

        RefreshTools();
    }

    /// <summary>Fills the shelf's dock strip from the registrations, and puts every tool's state in step.</summary>
    /// <remarks>
    /// A dock that names no picture, or one the library does not hold, is left out rather than drawn as an
    /// empty cell: the shelf is a row of windows, and a cell that opens nothing is worse than one dock that has
    /// to be reached from the <c>Window</c> menu.
    /// <para>
    /// Every dock is built, whether or not the row is wide enough for it: the width is known only once the row
    /// is measured, and rebuilding the strip on every turn of a window's edge would lose the buttons under the
    /// pointer. What the width decides is only which of them are shown, see <see cref="FitTools"/>.
    /// </para>
    /// </remarks>
    private void BuildTools()
    {
        if (_dockStrip is not { } strip)
        {
            return;
        }

        strip.Children.Clear();
        _dockTools.Clear();
        _overflowCell = null;
        _overflowLine = null;

        var at = 0;

        foreach (var registration in _services.Docks.Registrations)
        {
            if (
                registration.IconKey is not { Length: > 0 } key
                || _services.Icons.Find(key) is not { } picture
            )
            {
                continue;
            }

            var cell = new StackPanel
            {
                Orientation = Orientation.Horizontal,
                VerticalAlignment = VerticalAlignment.Center,
            };

            if (at > 0)
            {
                cell.Children.Add(ToolLine());
            }

            var name = _services.Docks.Text(registration.DisplayNameKey);
            var button = ShelfButton(Marks.Tab(picture, "title-shelf-mark"), name, name);
            var dock = registration;

            button.Width = ToolSize;
            button.Height = ToolSize;
            button.VerticalAlignment = VerticalAlignment.Center;
            button.Click += (_, _) =>
            {
                if (_services.Docks.Activate(dock) is { } opened)
                {
                    opened.View.View.Focus();
                }
            };

            cell.Children.Add(button);
            strip.Children.Add(cell);

            _dockTools.Add((registration, button, cell));
            at++;
        }

        var overflowLine = ToolLine();
        var dots = new TextBlock
        {
            Text = "...",
            Width = ToolSize,
            TextAlignment = TextAlignment.Center,
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
            FontSize = 11,
        };
        dots[!TextBlock.ForegroundProperty] = new DynamicResourceExtension(
            RorolalaDesktop.Contract.PaletteKeys.Muted
        );

        var overflow = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            VerticalAlignment = VerticalAlignment.Center,
            IsVisible = false,
            Children = { overflowLine, dots },
        };

        strip.Children.Add(overflow);
        _overflowCell = overflow;
        _overflowLine = overflowLine;

        FitTools();
        RefreshTools();
    }

    /// <summary>Shows the docks the row has room for, and ends the row in dots when it has room for no more.</summary>
    /// <remarks>
    /// A dock is a square and a line, the same as a layout slot, and what is left of the row after the last
    /// cell is simply empty: the row is a shelf of windows, not a strip stretched to the width of the window.
    /// The dots take one square of their own and stand where the first dock the row cannot show would have
    /// been, so a reader sees that the row holds more than it shows and reaches for the <c>Window</c> menu.
    /// </remarks>
    private void FitTools()
    {
        if (_dockStrip is not { } strip || _overflowCell is not { } overflow)
        {
            return;
        }

        var available = strip.Bounds.Width;
        var total = _dockTools.Count;

        if (available <= 0 || total == 0)
        {
            ShowTools(total, overflow, overflowLine: false);

            return;
        }

        var all = ToolSize + ((total - 1) * (ToolSize + ToolGap));

        if (all <= available)
        {
            ShowTools(total, overflow, overflowLine: false);

            return;
        }

        var fit = 0;
        var used = 0.0;

        for (var at = 0; at < total; at++)
        {
            var cell = ToolSize + (at > 0 ? ToolGap : 0);

            // The dots take a line of their own whenever a dock stands before them, and a square when none
            // does: the room they need is what the last dock has to leave.
            if (used + cell + ToolSize + ToolGap > available)
            {
                break;
            }

            used += cell;
            fit++;
        }

        ShowTools(fit, overflow, overflowLine: fit > 0);
    }

    /// <summary>Shows a number of the strip's docks, and the dots where the rest begin.</summary>
    /// <param name="shown">How many docks are shown, from the strip's start.</param>
    /// <param name="overflow">The cell that says more exist.</param>
    /// <param name="overflowLine">Whether a dock stands before the dots.</param>
    private void ShowTools(int shown, Control overflow, bool overflowLine)
    {
        for (var at = 0; at < _dockTools.Count; at++)
        {
            _dockTools[at].Cell.IsVisible = at < shown;
        }

        overflow.IsVisible = shown < _dockTools.Count;

        if (_overflowLine is { } line)
        {
            line.IsVisible = overflowLine;
        }
    }

    /// <summary>The line between two tools of the strip, which is one square tall.</summary>
    /// <returns>The line.</returns>
    private static Border ToolLine()
    {
        var line = new Border
        {
            Width = ToolGap,
            Height = ToolSize,
            VerticalAlignment = VerticalAlignment.Center,
        };
        line[!Border.BackgroundProperty] = new DynamicResourceExtension(
            RorolalaDesktop.Contract.PaletteKeys.Splitter
        );

        return line;
    }

    /// <summary>Puts each tool's ground to the answer it stands for.</summary>
    /// <remarks>
    /// A layout slot is on while it is the slot in force, and a dock is on while it is there: a toggle dock
    /// that is shown, and a dock that is made anew while any instance of it exists. The two are one look and
    /// two questions, which is why the answer is read here rather than kept beside the button.
    /// </remarks>
    private void RefreshTools()
    {
        foreach (var (slot, button) in _layoutSlots)
        {
            button.Classes.Set(RorolalaTheme.TitleShelfOnClass, slot == _services.Layouts.Current);
        }

        foreach (var (registration, button, _) in _dockTools)
        {
            var there =
                registration.OpenMode == DockOpenMode.Toggle
                    ? IsShown(registration.DockNameId)
                    : _services.Docks.Instances.Any(instance =>
                        string.Equals(instance.DockNameId, registration.DockNameId, StringComparison.Ordinal)
                    );

            button.Classes.Set(RorolalaTheme.TitleShelfOnClass, there);
        }
    }

    /// <summary>Replaces the arrangement with the one a slot holds, saving the one being left first.</summary>
    /// <remarks>
    /// The save is taken before anything is closed, because closing the windows of the outgoing arrangement
    /// sends its docks back to the main window, and what would be read back afterwards is no longer what the
    /// user left. The restore itself writes nothing: the docks pass through states that belong to neither
    /// slot, and the arrangement of the slot being entered is written when it changes or the program closes.
    /// </remarks>
    /// <param name="slot">The slot that was chosen.</param>
    private void SwitchTo(int slot)
    {
        if (slot == _services.Layouts.Current)
        {
            return;
        }

        var layout = _services.Layouts.Load(slot);

        _services.Layouts.Save(_services.SnapshotLayout());

        using (_services.Layouts.Quiet())
        {
            _services.Windows.CloseDetached();
            _services.Docks.Unload();
            _services.Docks.Restore(layout);
            _services.Windows.RestoreWindows(layout.Windows);
            _services.Layouts.Select(slot);
        }

        RefreshTools();
    }

    /// <summary>One tool of the row's shelf: a layout's number or a dock's picture, with its ground as its state.</summary>
    /// <param name="content">What it draws.</param>
    /// <param name="name">What it is called, for a reader that cannot see it.</param>
    /// <param name="tip">What the pointer resting on it says, or nothing where the word says all of it.</param>
    /// <returns>The button.</returns>
    private static Button ShelfButton(Control content, string name, string? tip)
    {
        var button = new Button
        {
            Content = content,
            Classes = { RorolalaTheme.TitleShelfClass },
            Padding = new Thickness(0),
            BorderThickness = new Thickness(0),
            CornerRadius = new CornerRadius(0),
            HorizontalContentAlignment = HorizontalAlignment.Center,
            VerticalContentAlignment = VerticalAlignment.Center,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Stretch,
            Cursor = new Cursor(StandardCursorType.Hand),
        };

        AutomationProperties.SetName(button, name);

        if (tip is { Length: > 0 })
        {
            ToolTip.SetTip(button, tip);
            // A tool's name is the row's own word for the window, and a reader who has stopped on the mark
            // has already asked it: waiting before answering would be time spent on a question nobody asked.
            ToolTip.SetShowDelay(button, 0);
        }

        return button;
    }

    /// <summary>
    /// Puts the title of the one dock this window holds over the row, and the handle it is dragged back to
    /// the main window by beside the menu.
    /// </summary>
    /// <remarks>
    /// A window of one dock has no strip of tabs, so the dock's name has nowhere to be but the row the
    /// desktop's title bar would have drawn. The name is a title here rather than a handle: a title says what
    /// the window is, and a title that was also a drag was a word that looked pressable and moved the dock when
    /// a reader meant only to read it. The drag is the hand beside the menu, which is where the row's own
    /// controls are.
    /// <para>
    /// The title is laid over the row rather than in it: the row is inset by the room the frame's buttons take
    /// on one side and the menu on the other, so a title laid out in it would be off the window's centre. Equal
    /// margins keep it clear of both ends.
    /// </para>
    /// </remarks>
    private void Caption()
    {
        if (_dock is not { } instance)
        {
            return;
        }

        WindowTitleLayer.IsVisible = true;
        WindowCaption.Text = instance.Title;
        ToolTip.SetTip(WindowCaption, instance.Detail);
        WindowCaption.Margin = Program.WindowStyle switch
        {
            Theming.WindowStyle.Mac => new Thickness(80, 0, 80, 0),
            Theming.WindowStyle.TilingWm => new Thickness(8, 0, 8, 0),
            _ => new Thickness(150, 0, 150, 0),
        };

        // The title is over the row rather than in it, so a press on its words is the window's to move as
        // well: the row's own handler never sees a press on a sibling drawn above it.
        WindowCaption.PointerPressed += (_, press) => MoveOrMaximize(press);

        var handle = DragHandle(instance);

        // The hand stands beside the menu, on the inside of it: the menu keeps the frame's own edge, and the
        // hand is the next thing inwards under a frame whose controls are at the left or absent.
        if (Program.WindowStyle is Theming.WindowStyle.Mac or Theming.WindowStyle.TilingWm)
        {
            MenuGroup.Children.Insert(0, handle);
        }
        else
        {
            MenuGroup.Children.Add(handle);
        }

        // The drag is followed over the whole window rather than over the button: a button answers a press
        // with a click of its own, and what its class handlers do to a move is not this gesture's business.
        // The window's tunnel handlers see the move first and whether or not the button marks it handled.
        AddHandler(
            InputElement.PointerMovedEvent,
            (_, moved) => _drag?.Follow(moved, this),
            RoutingStrategies.Tunnel,
            handledEventsToo: true
        );
        AddHandler(
            InputElement.PointerReleasedEvent,
            (_, _) => _drag = null,
            RoutingStrategies.Tunnel,
            handledEventsToo: true
        );
    }

    /// <summary>The hand a window of one dock is dragged back to the main window by.</summary>
    /// <remarks>
    /// A press on it begins the dock's drag rather than the window's move, which is what the row's own press
    /// does everywhere else: the button takes the press before the row reads it, the same way the menu does. The
    /// pointer is kept until it is let go of, so a hand that leaves the button before it has moved far enough is
    /// still a drag of the dock.
    /// </remarks>
    /// <param name="instance">The dock this window holds.</param>
    /// <returns>The handle.</returns>
    private Button DragHandle(Docking.DockInstance instance)
    {
        var handle = new Button
        {
            Classes = { "tool" },
            VerticalAlignment = VerticalAlignment.Center,
            Content = HandGlyph(),
        };

        // The picture is a mask over the button's foreground, and the row does not set one for this button
        // the way it does for the menu's: a foreground left to the window is one the macOS frame may answer
        // with nothing, which is a hand drawn in nothing.
        handle[!TemplatedControl.ForegroundProperty] = new DynamicResourceExtension(
            RorolalaDesktop.Contract.PaletteKeys.Front
        );

        ToolTip.SetTip(handle, _services.I18n.Get("window.drag"));
        AutomationProperties.SetName(handle, _services.I18n.Get("window.drag"));

        // Taken on the way down, before the button's own handlers read the press: a button answers a press
        // with a click, and a click is not a drag. The pointer is captured by the window, so a hand that
        // leaves the button before it has moved far enough is still followed.
        handle.AddHandler(
            InputElement.PointerPressedEvent,
            (_, press) =>
            {
                if (!press.GetCurrentPoint(handle).Properties.IsLeftButtonPressed)
                {
                    return;
                }

                press.Handled = true;
                _drag = new DockDrag(_services.Windows, instance, _key);
                _drag.Take(press, this);
                press.Pointer.Capture(handle);
            },
            RoutingStrategies.Tunnel,
            handledEventsToo: true
        );

        handle.PointerCaptureLost += (_, _) => _drag = null;

        return handle;
    }

    /// <summary>The hand a window of one dock is dragged back to the main window by, in the row's own ink.</summary>
    /// <remarks>
    /// Drawn rather than read from the picture library, for the reason the menu's three dots are: the mark is part
    /// of the row, and a picture put through an opacity mask is a second brush the row's ink has to find its way
    /// into. The geometry is the `back_hand` outline the icon manifest names, so the two are the same drawing.
    /// </remarks>
    /// <returns>The hand.</returns>
    private static Control HandGlyph()
    {
        var hand = new ShapePath
        {
            Data = Hand,
            Stretch = Stretch.Uniform,
            Width = WindowControls.GlyphSize,
            Height = WindowControls.GlyphSize,
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
        };

        hand[!Shape.FillProperty] = new DynamicResourceExtension(
            RorolalaDesktop.Contract.PaletteKeys.Front
        );

        return hand;
    }

    /// <summary>The `back_hand` outline, in the twenty-four unit box the set draws in.</summary>
    private static readonly Geometry Hand = Geometry.Parse(
        "M13 24c-3.26 0-6.19-1.99-7.4-5.02l-3.03-7.61a1 1 0 0 1 1.24-1.32l.79.26c.56.18 1.02.61 1.24 1.16L7.25 15H8V3.25a1.25 1.25 0 0 1 2.5 0V12h1V1.25a1.25 1.25 0 0 1 2.5 0V12h1V2.75a1.25 1.25 0 0 1 2.5 0V12h1V5.75a1.25 1.25 0 0 1 2.5 0V16c0 4.42-3.58 8-8 8z"
    );

    /// <summary>
    /// Moves the window for a press on the row, or maximizes it for the second click of a double click.
    /// </summary>
    /// <remarks>
    /// The move is asked of the toolkit rather than done by hand, because on a desktop it is the window
    /// manager's own move and dragging it out by arithmetic would lose the snap to a screen edge and the
    /// bounds a maximized window restores to. A press that landed on a menu, on one of the window's own
    /// buttons, or on the name of the dock this window holds is left alone rather than moved, because each
    /// of the three is a part of the row that answers a press itself, a menu answers the release of one, a
    /// button is the toolkit's, and the name begins a drag of the dock.
    /// <para>
    /// The press is left unhandled, because a menu still has to open under a press that landed on one of
    /// its menus, and what is answered here is the moving of the window rather than the press.
    /// </para>
    /// </remarks>
    /// <param name="press">What was pressed.</param>
    private void MoveOrMaximize(PointerPressedEventArgs press)
    {
        // A press that landed on a menu, on one of the window's own buttons, or on the hand a window of one
        // dock is dragged back by is left alone rather than moved, because each of the three is a part of the
        // row that answers a press itself: a menu answers the release of one, a button is the toolkit's, and
        // the hand begins a drag of the dock.
        if (press.Handled || !press.GetCurrentPoint(this).Properties.IsLeftButtonPressed)
        {
            return;
        }

        if (ButtonUnder(press.Source) is not null)
        {
            return;
        }

        if (press.ClickCount == 2)
        {
            WindowState = WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized;
            return;
        }

        if (press.ClickCount == 1)
        {
            BeginMoveDrag(press);
        }
    }

    /// <summary>The button a press landed in, or nothing when it landed elsewhere on the row.</summary>
    /// <remarks>
    /// The press reaches the row before the button handles it, because the row's handler is on the way down and the
    /// button's is on the way up. What the pointer hit is part of the button's own template rather than the button,
    /// so the parents are walked.
    /// </remarks>
    /// <param name="pressed">What the press landed on.</param>
    /// <returns>The button holding it, or nothing.</returns>
    private static Button? ButtonUnder(object? pressed)
    {
        for (var at = pressed as StyledElement; at is not null; at = at.Parent)
        {
            if (at is Button button)
            {
                return button;
            }
        }

        return null;
    }

    /// <summary>The menu button's picture: the three dots of a vertical more menu, in the ordinary ink.</summary>
    /// <remarks>
    /// Drawn rather than read from the picture library, because this is the one mark in the row that is not a
    /// window's button: a picture masked by a resource binding is a picture that can be present and still draw
    /// nothing, and three dots are the whole of what the mark is.
    /// </remarks>
    /// <returns>The mark.</returns>
    private static Control MenuGlyph()
    {
        var extent = MenuGlyphSize * MenuGlyphScale;
        var dot = extent / 5;
        var glyph = new Canvas { Width = extent, Height = extent };

        for (var at = 0; at < 3; at++)
        {
            var mark = new Border
            {
                Width = dot,
                Height = dot,
                CornerRadius = new CornerRadius(dot / 2),
            };

            mark[!Border.BackgroundProperty] =
                new DynamicResourceExtension(RorolalaDesktop.Contract.PaletteKeys.Front);
            Canvas.SetLeft(mark, (extent - dot) / 2);
            Canvas.SetTop(mark, (extent * (0.2 + (at * 0.3))) - (dot / 2));
            glyph.Children.Add(mark);
        }

        return glyph;
    }

    /// <summary>
    /// Draws the maximize button as what pressing it would do to the window as it stands.
    /// </summary>
    /// <remarks>
    /// The picture follows the window's state rather than the press, because a window can be maximized
    /// without this button (a double click on the row, the window manager's own shortcut) and a button
    /// still offering to maximize a maximized window is a button that lies. The words follow it for the
    /// same reason: what a reader is told the button does has to be what pressing it does.
    /// </remarks>
    private void MaximizePicture()
    {
        // A frame drawn for a tiling window manager has no such button, and a window with none has nothing
        // to say about it.
        if (_frame.Maximize is not { } button)
        {
            return;
        }

        var maximized = WindowState == WindowState.Maximized;

        WindowControls.Picture(
            button,
            Glyph(maximized ? WindowControls.RestoreKey : WindowControls.MaximizeKey)
        );
        AutomationProperties.SetName(
            button,
            _services.I18n.Get(maximized ? "window.restore" : "window.maximize")
        );
    }

    /// <summary>
    /// Gives one of the window's buttons the words it is read and reached by, where it has one.
    /// </summary>
    /// <param name="button">The button, or nothing where the frame has none.</param>
    /// <param name="key">The translated key the name is read from.</param>
    private void Describe(Button? button, string key)
    {
        if (button is not null)
        {
            WindowControls.Describe(button, key, _services.I18n);
        }
    }

    /// <summary>
    /// The picture a button carries, or nothing when the program was not drawn with one.
    /// </summary>
    /// <remarks>
    /// Nothing rather than a failure: a button without a picture is still a button, and the window it
    /// closes or minimizes is the same window. What must not happen is a window that does not open because
    /// a picture it was drawn from was not beside the program.
    /// <para>
    /// Drawn smaller where the frame is the three lights of a macOS one, because a light is smaller than a
    /// button: see <see cref="WindowControls.LightGlyphSize"/>.
    /// </para>
    /// </remarks>
    /// <param name="key">The key the picture is held under.</param>
    /// <param name="extent">How large to draw it, or nothing for the frame's own size.</param>
    /// <returns>What to put in the button, or nothing.</returns>
    private Control? Glyph(string key, double? extent = null) =>
        WindowControls.Find(_services.Icons, key) is { } picture
            ? WindowControls.Glyph(
                picture,
                extent
                    ?? (
                        Program.WindowStyle == Theming.WindowStyle.Mac
                            ? WindowControls.LightGlyphSize
                            : WindowControls.GlyphSize
                    )
            )
            : null;

    /// <summary>
    /// The top-level menus a window shows, given the plugin whose window it is.
    /// </summary>
    /// <remarks>
    /// A window that is for a dock shows that dock's plugin's menus and the kernel's own, and a window that
    /// is for nothing, the main one, shows every menu there is. What a window of one dock is for is that
    /// dock, so a menu about a tree has nothing to say in a window that holds a browser; what the program
    /// itself has to say, which is the Window menu and the way back to the main window, is said everywhere.
    /// <para>
    /// A question about what was registered and nothing about a window, so that what a window's row is made
    /// of can be asked without making one, and answered here rather than in the loop below, so that the
    /// answer and what is drawn cannot come apart.
    /// </para>
    /// </remarks>
    /// <param name="menu">What was registered.</param>
    /// <param name="scope">The plugin whose window this is, or nothing for every one of them.</param>
    /// <returns>The menus to show, in the order they are shown.</returns>
    internal static IReadOnlyList<TopLevelMenu> Visible(MenuRegistry menu, PluginId? scope)
    {
        ArgumentNullException.ThrowIfNull(menu);

        return
        [
            .. menu.TopLevels.Where(top => scope is not { } mine || top.Owner == mine || top.Owner == Core.Id),
        ];
    }

    /// <summary>
    /// Builds the menu bar again from what is registered.
    /// </summary>
    /// <remarks>
    /// The bar was built when the window was made, which is before the plugins have registered the menus they
    /// contribute; this puts theirs in once there are any. It is safe to call again because the bar is built
    /// from the registries rather than added to, see <see cref="BuildMenu"/>, which takes the old one down
    /// first, and it is what a main window made before the plugins were initialized needs.
    /// </remarks>
    internal void RebuildMenu() => BuildMenu();

    /// <summary>The top-level menus this window shows, in order, for the button and for tests.</summary>
    internal IReadOnlyList<MenuItem> MenuItems => [.. _menus.Items.OfType<MenuItem>()];

    /// <summary>Where the menu stands in the title row, by the frame's style.</summary>
    /// <remarks>
    /// A macOS frame draws its three lights at the window's left corner and a tiling one draws none, so in both
    /// the menu keeps the right end and the shelf takes the left. A Windows frame keeps its three marks at the
    /// right, so the menu stands at the left with the shelf beside it. The title is not placed by this: it is
    /// centred over the whole window rather than laid out in the row the frame insets.
    /// </remarks>
    /// <param name="style">The frame's style.</param>
    /// <returns>The menu's column and side, in a row of three columns.</returns>
    internal static (int MenuColumn, HorizontalAlignment MenuSide) TitlePlacement(
        Theming.WindowStyle style
    ) =>
        style == Theming.WindowStyle.Windows
            ? (0, HorizontalAlignment.Left)
            : (2, HorizontalAlignment.Right);

    /// <summary>
    /// Ends the covering this window was made with, once the work behind it is done.
    /// </summary>
    /// <remarks>
    /// A window made without one, a dock's own, or the main window opened again over a host that is already
    /// assembled, has nothing to end. A second call is answered by the covering itself, which goes once.
    /// </remarks>
    internal void CompleteLoading()
    {
        if (_loading is null)
        {
            return;
        }

        // The ground goes back to what the look says, now that the covering is the only thing that was black:
        // what it fades away to reveal is the window the covering stood in for, rather than a black one.
        ClearValue(BackgroundProperty);

        _loading.Finish();
    }

    /// <summary>
    /// The room between the picture of a dock and the dock's word, in the item that opens it.
    /// </summary>
    private const double DockMarkGap = 6.0;

    /// <summary>
    /// The height of the line a menu item's word stands on, in pixels, at the size a menu's words are set at.
    /// </summary>
    /// <remarks>
    /// A dock's picture is sixteen pixels tall, and a menu's line is shorter than that: it is centred on the line and
    /// the pixel it takes past it above and below is drawn into the item's own padding, so that an item with a picture
    /// is the height of an item without one. What the height itself is, is the look's, a menu's word is not set at the
    /// size the program's words are, and this is that size's line.
    /// </remarks>
    private const double MenuLine = 14.0;

    /// <summary>
    /// The header of the item that opens a dock in the Window menu: the dock's word, and the picture of the dock before it.
    /// </summary>
    /// <remarks>
    /// The picture is part of the item's own header rather than its <c>Icon</c>, because the look's base theme draws an
    /// item's check and its icon in one column: the tick of a dock that is open would be drawn over the picture that says
    /// which dock it is. After the check there is a column for the word and room beside it, and the row keeps the height
    /// every other item of a menu has, since the picture is fitted to the line the word stands on.
    /// <para>
    /// The word is an <see cref="AccessText"/>, which is what the base theme draws a menu's own header as: it is set at
    /// the size a menu's words are set at, and a plain text block would be set at the program's size instead, larger
    /// than every other item of a menu, which is what makes a row of those look as if it belonged in another program.
    /// </para>
    /// </remarks>
    /// <param name="registration">The registration the item is made from.</param>
    /// <returns>What the item says.</returns>
    private Control DockHeader(DockRegistration registration)
    {
        var words = new AccessText
        {
            Text = _services.Docks.Text(registration.DisplayNameKey),
            VerticalAlignment = VerticalAlignment.Center,
        };

        if (
            registration.IconKey is not { Length: > 0 } key
            || _services.Icons.Find(key) is not { } picture
        )
        {
            return words;
        }

        var fitted = new Panel
        {
            Width = Marks.MenuSize,
            Height = MenuLine,
            VerticalAlignment = VerticalAlignment.Center,
            Children = { Marks.Menu(picture) },
        };

        return new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = DockMarkGap,
            VerticalAlignment = VerticalAlignment.Center,
            Children = { fitted, words },
        };
    }

    /// <summary>
    /// A menu entry's header: its word, and its picture before it when it names one the library holds.
    /// </summary>
    /// <remarks>
    /// The picture is part of the header rather than the item's <c>Icon</c>, so that an item's mark and its word
    /// are one header wherever it is drawn. An entry that names no picture, or names one the library does not
    /// hold, is its word alone.
    /// </remarks>
    /// <param name="words">What the entry says.</param>
    /// <param name="iconKey">The key naming its picture, or nothing.</param>
    /// <returns>The header.</returns>
    private object Marked(string words, string? iconKey)
    {
        if (iconKey is not { Length: > 0 } key || _services.Icons.Find(key) is not { } picture)
        {
            return words;
        }

        var fitted = new Panel
        {
            Width = Marks.MenuSize,
            Height = MenuLine,
            VerticalAlignment = VerticalAlignment.Center,
            Children = { Marks.Menu(picture) },
        };

        return new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = DockMarkGap,
            VerticalAlignment = VerticalAlignment.Center,
            Children =
            {
                fitted,
                new AccessText { Text = words, VerticalAlignment = VerticalAlignment.Center },
            },
        };
    }

    /// <summary>Builds the menu bar from what was registered, for the window this is.</summary>
    /// <remarks>
    /// The dock's own header commands are added under the Window menu rather than as menus of their own:
    /// they are what the dock says about the thing it is showing, and there is no other place in a window
    /// that is one dock for them to be.
    /// </remarks>
    private void BuildMenu()
    {
        _menus.Items.Clear();

        // The entries the last bar was built with are gone with it, and a bar built again would add the
        // registrations to the ones it no longer shows: what is kept is the entries this bar holds, so it
        // starts with none of them.
        _docks.Clear();

        foreach (var top in Visible(_services.Menu, _scope))
        {
            var menu = new MenuItem { Header = Marked(_services.I18n.Get(top.LabelKey), top.IconKey) };

            foreach (var item in _services.Menu.Items(top.LabelKey))
            {
                menu.Items.Add(Item(item));
            }

            // The registered docks appear under the Window menu, since that is what the dock area
            // holds; that menu's items are therefore not registered as ordinary items.
            if (top.LabelKey == WindowMenu)
            {
                AddDocks(menu);
                AddCommands(menu);
            }

            _menus.Items.Add(menu);
        }

        // The shelf is filled from the same registrations the Window menu is, and built again with it: the
        // window is made before the plugins register, so the first menu has no docks to put on the shelf.
        BuildTools();
    }

    /// <summary>Makes one item, running its command when chosen.</summary>
    private MenuItem Item(ContractMenuItem item)
    {
        var made = new MenuItem { Header = Marked(_services.I18n.Get(item.LabelKey), item.IconKey) };
        made.Click += (_, _) => item.Command();

        return made;
    }

    /// <summary>
    /// Adds what the dock this window is for says about itself.
    /// </summary>
    /// <remarks>
    /// A dock's header commands are the ones its own strip would carry, and a window that is that dock has
    /// no strip but the menu bar: what the dock offers about the thing it is showing belongs there, or a
    /// window of one dock would be a window with less in it than the region it came from.
    /// </remarks>
    /// <param name="menu">The Window menu to add them under.</param>
    private void AddCommands(MenuItem menu)
    {
        if (_dock is not { } instance)
        {
            return;
        }

        // A menu entry is a word and an action, so what a dock's header carries as a strip is represented here by
        // the one command the strip offered in its place (the reading again, for this dock) and by nothing
        // where it offered none: a window of one dock has no strip to put a control in.
        var commands = instance
            .View.Header.Select(item =>
                item switch
                {
                    DockHeaderCommand command => command,
                    DockHeaderView { Command: { } offered } => offered,
                    _ => null,
                }
            )
            .OfType<DockHeaderCommand>()
            .ToArray();

        if (commands.Length == 0)
        {
            return;
        }

        menu.Items.Add(new Separator());

        foreach (var command in commands)
        {
            var entry = new MenuItem { Header = _services.I18n.Get(command.LabelKey) };

            entry.Click += (_, _) => command.Command();
            menu.Items.Add(entry);
        }
    }

    /// <summary>Adds an entry for each registered dock, in the main window.</summary>
    /// <remarks>
    /// A toggle appears as a toggle, checked while its dock is shown; a dock with open mode New
    /// appears as a plain entry, since choosing it makes another instance rather than switching one.
    /// <para>
    /// A window that is for a dock has no list of docks and no regions to put one in: what its Window menu
    /// holds is the way back to the main window, where the docks are, and what the dock it is for says about
    /// itself.
    /// </para>
    /// </remarks>
    private void AddDocks(MenuItem menu)
    {
        if (_key is not null)
        {
            AddReturn(menu);

            return;
        }

        var registrations = _services.Docks.Registrations;

        if (registrations.Count > 0)
        {
            menu.Items.Add(new Separator());
        }

        foreach (var registration in registrations)
        {
            var entry = new MenuItem { Header = DockHeader(registration) };

            if (registration.OpenMode == DockOpenMode.Toggle)
            {
                entry.ToggleType = MenuItemToggleType.CheckBox;
                entry.IsChecked = IsShown(registration.DockNameId);
            }

            var dock = registration;
            entry.Click += (_, _) =>
            {
                // The dock opened is given the keyboard, for the reason choosing one is: a dock answers its own
                // keys inside itself, and what was just asked for from this menu is what a user is about to use.
                if (_services.Docks.Activate(dock) is { } opened)
                {
                    opened.View.View.Focus();
                }
            };

            _docks.Add((registration, entry));
            menu.Items.Add(entry);
        }
    }

    /// <summary>
    /// Adds the item that brings the dock a window of its own holds back to the main window.
    /// </summary>
    /// <remarks>
    /// A window of one dock is not the main window and has no list of docks in its Window menu, so what it
    /// offers there is the one move its dock can make: back where it came from. The move is a move of the
    /// dock rather than a window being opened, which is why it is not beside the kernel's own
    /// <c>Open Main Window</c>: that one asks for a window that may be up already, and this one puts a dock
    /// into it.
    /// <para>
    /// Built here rather than registered, because what it acts on is the dock this window is for and a
    /// registered item is handed nothing that says which window it was chosen from.
    /// </para>
    /// </remarks>
    /// <param name="menu">The Window menu to add it to.</param>
    private void AddReturn(MenuItem menu)
    {
        if (_dock is not { } instance)
        {
            return;
        }

        menu.Items.Add(new Separator());

        var entry = new MenuItem { Header = _services.I18n.Get("menu.window_items.move_to_main") };

        entry.Click += (_, _) => _services.Windows.MoveToMain(instance);
        menu.Items.Add(entry);
    }

    /// <summary>
    /// Keeps the menu and the shelf in step with the docks, and writes the arrangement to the slot in force.
    /// </summary>
    /// <remarks>
    /// The arrangement is written by the main window alone: what it holds is where the main window's regions
    /// are and which docks are in them, and a window of a dock's own has neither to say.
    /// </remarks>
    private void DocksChanged()
    {
        RefreshDocks();
        RefreshTools();

        if (_key is null)
        {
            _services.Layouts.Save(_services.SnapshotLayout());
        }
    }

    /// <summary>Keeps the toggle checks in step with which docks are shown.</summary>
    private void RefreshDocks()
    {
        foreach (var (registration, entry) in _docks)
        {
            if (registration.OpenMode == DockOpenMode.Toggle)
            {
                entry.IsChecked = IsShown(registration.DockNameId);
            }
        }
    }

    /// <summary>Whether a dock name has an instance that is shown.</summary>
    private bool IsShown(string nameId) =>
        _services.Docks.Instances.Any(instance => instance.DockNameId == nameId && instance.IsOpen);

    /// <summary>
    /// Shows what has been raised and not yet shown, in the notification stack.
    /// </summary>
    /// <remarks>
    /// A plugin that was not loaded, or a skin that could not be read, is raised while there is nowhere to
    /// put a notification. It is held and shown here, once, all together. What is raised after the window is
    /// up comes by the same road: the queue announces it, and this takes it when there is a window to show
    /// it in.
    /// </remarks>
    private void ShowPopups()
    {
        // A window that is not shown has nowhere to put a card, so what is waiting is left for the window
        // that is up, this one once it is opened.
        if (_notifications is null || !IsVisible)
        {
            return;
        }

        foreach (var notice in _services.Popups.Take())
        {
            Add(
                new Notification(
                    Level(notice.Level),
                    notice.Source,
                    () =>
                        new TextBlock
                        {
                            Text = notice.Message,
                            TextWrapping = TextWrapping.Wrap,
                        }
                )
            );
        }
    }

    /// <summary>
    /// Shows a notice as it is raised, on the window's own thread.
    /// </summary>
    /// <remarks>
    /// A plugin may raise from any thread, as it may ask a question from any one. What it does here is
    /// only start the showing; whether there is anywhere to show it is <see cref="ShowPopups"/>'s to say.
    /// </remarks>
    /// <param name="sender">The queue.</param>
    /// <param name="e">Not read.</param>
    private void PopupsRaised(object? sender, EventArgs e)
    {
        if (Dispatcher.UIThread.CheckAccess())
        {
            ShowPopups();

            return;
        }

        Dispatcher.UIThread.Post(ShowPopups);
    }

    /// <summary>Shows every notification posted and not yet shown, on the window's own thread.</summary>
    private void ShowNotifications()
    {
        if (_notifications is null || !IsVisible)
        {
            return;
        }

        foreach (var notification in _services.Notifications.Take())
        {
            Add(notification);
        }
    }

    /// <summary>Shows a notification posted since the window was last looked at.</summary>
    /// <param name="sender">The center.</param>
    /// <param name="e">Not read.</param>
    private void NotificationsPosted(object? sender, EventArgs e)
    {
        if (Dispatcher.UIThread.CheckAccess())
        {
            ShowNotifications();

            return;
        }

        Dispatcher.UIThread.Post(ShowNotifications);
    }

    /// <summary>Puts one notification in the stack.</summary>
    /// <param name="notification">What to show.</param>
    private void Add(Notification notification)
    {
        _notifications?.Push(new NotificationCard(notification, _services.I18n, _services.Icons));
    }

    /// <summary>What a log level is marked as in the notification stack.</summary>
    /// <param name="level">How serious it is.</param>
    /// <returns>The level the card is drawn with.</returns>
    private static NotificationLevel Level(LogLevel level) =>
        level switch
        {
            LogLevel.Error => NotificationLevel.Error,
            LogLevel.Warn => NotificationLevel.Warning,
            _ => NotificationLevel.Message,
        };
}
