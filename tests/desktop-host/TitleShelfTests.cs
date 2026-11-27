using Avalonia;
using Avalonia.Automation;
using Avalonia.Controls;
using Avalonia.Headless;
using Avalonia.Interactivity;
using Avalonia.Threading;
using Avalonia.VisualTree;
using System.Globalization;
using RorolalaDesktop;
using RorolalaDesktop.Configuration;
using RorolalaDesktop.Docking;
using RorolalaDesktop.Hosting;
using RorolalaDesktop.Theming;
using ContractMenuItem = RorolalaDesktop.Contract.MenuItem;
using DesktopIcons = RorolalaDesktop.Icons;
using DockRegistration = RorolalaDesktop.Contract.DockRegistration;
using DockOpenMode = RorolalaDesktop.Contract.DockOpenMode;
using PluginId = RorolalaDesktop.Contract.PluginId;
using DockSide = RorolalaDesktop.Contract.DockSide;

namespace RorolalaDesktopHost.IntegrationTests;

/// <summary>
/// The title row's shelf: five layout slots, and a button for every dock the plugins registered.
/// </summary>
/// <remarks>
/// What a reader reaches for in the row is a window or an arrangement rather than a command, and the ground
/// of each tool is its answer: the slot in force, and the dock that is there. These tests check the row's
/// contents, the two states a tool takes, what pressing one does, and that a layout is written and read back
/// with the windows it holds.
/// </remarks>
public sealed class TitleShelfTests
{
    /// <summary>Begins each test from no configuration, so a layout written by one is not read by the next.</summary>
    public TitleShelfTests() => DataHome.Clean();

    /// <summary>The row carries the five slots, the current one on, and a tool for every dock with its name.</summary>
    [Fact]
    public void TheRowCarriesFiveSlotsAndAToolForEveryDock()
    {
        var registration = Toggle("it.shelf.one", "it_shelf_one");
        var (_, main, _) = Open(registration);

        var slots = Enumerable.Range(1, UiLayouts.Slots).Select(slot => Slot(main, slot)).ToArray();

        Assert.Equal(UiLayouts.Slots, slots.Length);
        Assert.True(On(slots[0]), "the first slot is not the one in force");
        Assert.All(slots.Skip(1), slot => Assert.False(On(slot), "a later slot is in force"));

        var tool = DockTool(main, "it_shelf_one");

        Assert.True(On(tool), "the open dock's tool is not on");
        Assert.Equal("it_shelf_one", AutomationProperties.GetName(tool));
        Assert.Equal("it_shelf_one", ToolTip.GetTip(tool));
        Assert.Equal(0, ToolTip.GetShowDelay(tool));
    }

    /// <summary>A dock's tool shows the dock and hides it, and its ground follows what the dock is doing.</summary>
    [Fact]
    public void ADockToolOpensAndClosesItsDock()
    {
        var registration = Toggle("it.shelf.two", "it_shelf_two");
        var (services, main, dock) = Open(registration);
        var tool = DockTool(main, "it_shelf_two");

        Assert.True(On(tool));

        services.Docks.Close(dock);
        Pump();

        Assert.False(On(tool), "a closed dock's tool is on");

        tool.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        Pump();

        Assert.Contains(
            services.Docks.Instances,
            instance =>
                string.Equals(instance.DockNameId, registration.DockNameId, StringComparison.Ordinal)
                && instance.IsOpen
        );
        Assert.True(On(tool), "an opened dock's tool is not on");
    }

    /// <summary>A dock that is made anew is made again by every press, and its tool stays on while one exists.</summary>
    [Fact]
    public void ACreatedDockIsMadeAgainOnEveryPress()
    {
        var registration = new DockRegistration(
            new PluginId("it"),
            "it.shelf.new",
            "it_shelf_new",
            DockOpenMode.New,
            DockSide.Center,
            () => new FakeDockView { Control = new Border() },
            DesktopIcons.PuzzlePiece
        );

        var (services, main, _) = Open(registration);
        var tool = DockTool(main, "it_shelf_new");

        Assert.Equal(1, Count(services, registration.DockNameId));
        Assert.True(On(tool));

        tool.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        Pump();

        Assert.Equal(2, Count(services, registration.DockNameId));
        Assert.True(On(tool), "a tool with an instance is not on");
    }

    /// <summary>Choosing another slot saves the arrangement being left, and an empty slot is left empty.</summary>
    [Fact]
    public void ChoosingASlotSavesTheOneBeingLeftAndLeavesTheEmptySlotEmpty()
    {
        var registration = Toggle("it.shelf.three", "it_shelf_three");
        var (services, main, _) = Open(registration);

        Slot(main, 2).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        Pump();

        Assert.Equal(2, services.Layouts.Current);
        Assert.True(File.Exists(ConfigPaths.LayoutSlot(1)), "the arrangement being left was not saved");
        Assert.False(File.Exists(ConfigPaths.LayoutSlot(2)), "the empty slot was written");
        Assert.True(File.Exists(ConfigPaths.CurrentLayout), "the slot in force was not written");

        Assert.True(On(Slot(main, 2)), "the chosen slot is not on");
        Assert.False(On(Slot(main, 1)), "the slot being left is still on");
    }

    /// <summary>A slot is written when it is left, and what it holds comes back when it is chosen again.</summary>
    [Fact]
    public void ALeftSlotIsWrittenAndReadBackWhenItIsChosenAgain()
    {
        var registration = Toggle("it.shelf.four", "it_shelf_four");
        var (services, main, _) = Open(registration);

        Slot(main, 2).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        Pump();

        Assert.DoesNotContain(
            services.Docks.Instances,
            instance => string.Equals(instance.DockNameId, registration.DockNameId, StringComparison.Ordinal)
        );

        Slot(main, 1).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        Pump();

        Assert.Contains(
            services.Docks.Instances,
            instance => string.Equals(instance.DockNameId, registration.DockNameId, StringComparison.Ordinal)
        );
        Assert.True(File.Exists(ConfigPaths.LayoutSlot(2)), "the slot being left was not written");
    }

    /// <summary>A slot carries the windows of docks' own, so switching restores what was in them.</summary>
    [Fact]
    public void AChosenSlotRestoresTheWindowsOfDocksOwn()
    {
        var registration = Toggle("it.shelf.five", "it_shelf_five");
        var (services, main, dock) = Open(registration);

        services.Windows.ToOwnWindow(dock);
        Pump();

        Assert.Equal(2, services.Windows.Count);

        Slot(main, 2).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        Pump();

        Assert.Equal(1, services.Windows.Count);

        Slot(main, 1).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        Pump();

        Assert.Equal(2, services.Windows.Count);
        Assert.NotNull(services.Docks.InstanceOf(registration.DockNameId)?.Window);
    }

    /// <summary>The shelf stands between the menu and the frame, with the slots before the docks.</summary>
    /// <remarks>
    /// What the row is for is a glance and a press, so the tools are laid out as one line: the five slots at
    /// the row's start, then the docks filling what is left. A shelf that wrapped, or one whose slots stood
    /// after the docks, would read as a second menu rather than as the row's own furniture.
    /// </remarks>
    [Fact]
    public void TheShelfStandsInOneLineWithTheSlotsBeforeTheDocks()
    {
        var registration = Toggle("it.shelf.six", "it_shelf_six");
        var (_, main, _) = Open(registration);

        var first = Slot(main, 1);
        var last = Slot(main, UiLayouts.Slots);
        var tool = DockTool(main, "it_shelf_six");

        var firstAt = first.TranslatePoint(default, main);
        var lastAt = last.TranslatePoint(default, main);
        var toolAt = tool.TranslatePoint(default, main);

        Assert.NotNull(firstAt);
        Assert.NotNull(lastAt);
        Assert.NotNull(toolAt);

        Assert.True(first.Bounds.Width > 0, "a slot was laid out with no width");
        Assert.Equal(first.Bounds.Width, last.Bounds.Width);
        Assert.True(firstAt.Value.X < lastAt.Value.X, "the slots are not in order");
        Assert.True(lastAt.Value.X < toolAt.Value.X, "a dock stands before the slots");
        Assert.True(
            toolAt.Value.X + tool.Bounds.Width <= main.Bounds.Width,
            "the last dock reaches past the window"
        );
    }

    /// <summary>A dock is one square, and the row ends in dots when it cannot show every one.</summary>
    /// <remarks>
    /// The docks are the slots' size rather than cells of the row's width: what a reader counts along the row
    /// is the same square, and the empty room after the last dock is the row's own rather than a cell nobody
    /// can read. When more docks are registered than the row can hold, the ones that do not fit are left out
    /// and the row ends in dots, which is what sends the reader to the <c>Window</c> menu for the rest.
    /// </remarks>
    [Fact]
    public void ATooLongShelfEndsInDotsAndTheDocksAreSlotSized()
    {
        var first = Toggle("it.shelf.overflow.0", "it_shelf_overflow_0");
        var (services, main, _) = Open(first);

        for (var at = 1; at < 40; at++)
        {
            services.Docks.Register(Toggle($"it.shelf.overflow.{at}", $"it_shelf_overflow_{at}"));
        }

        main.RebuildMenu();
        Pump();

        var slot = Slot(main, 1);
        var tools = Shelf(main).Where(button => button.Content is Border).ToArray();
        var shown = tools.Where(button => button.IsEffectivelyVisible).ToArray();

        Assert.NotEmpty(shown);
        Assert.All(shown, button => Assert.Equal(slot.Bounds.Width, button.Bounds.Width));
        Assert.Contains(tools, button => !button.IsEffectivelyVisible);

        var dots = main.GetVisualDescendants()
            .OfType<TextBlock>()
            .Single(block => string.Equals(block.Text, "...", StringComparison.Ordinal));

        Assert.True(dots.IsEffectivelyVisible, "the row hid docks without saying so");
    }

    /// <summary>Registers a dock that is one window, and opens it.</summary>
    /// <param name="nameId">The dock's stable name id.</param>
    /// <param name="title">What it is called.</param>
    /// <returns>The registration.</returns>
    private static DockRegistration Toggle(string nameId, string title) =>
        new(
            new PluginId("it"),
            nameId,
            title,
            DockOpenMode.Toggle,
            DockSide.Center,
            () => new FakeDockView { Control = new Border() },
            DesktopIcons.PuzzlePiece
        );

    /// <summary>Opens the main window over one registered dock.</summary>
    /// <param name="registration">The dock the window is to hold.</param>
    /// <returns>Everything the host holds, the window, and the dock.</returns>
    private static (HostServices Services, MainWindow Main, DockInstance Dock) Open(
        DockRegistration registration
    )
    {
        var services = Host.Services();

        DesktopIcons.Declare(services.Icons);
        services.Menu.AddTopLevel(new PluginId("it"), 0, "menu.window", 100);
        services.Menu.AddItem(
            new PluginId("it"),
            0,
            "menu.window",
            new ContractMenuItem("it.open_main", 0, () => { })
        );
        services.Windows.Make = (key, dock) => new MainWindow(services, key, dock);

        services.Docks.Register(registration);

        var dock = services.Docks.Activate(registration)!;

        services.Windows.OpenMain();

        var main = (MainWindow)services.Shell.Window!;

        Pump();

        return (services, main, dock);
    }

    /// <summary>The shelf buttons the window draws, in the order the row holds them.</summary>
    /// <param name="main">The main window.</param>
    /// <returns>The buttons.</returns>
    private static Button[] Shelf(MainWindow main) =>
        [
            .. main.GetVisualDescendants()
                .OfType<Button>()
                .Where(button => button.Classes.Contains(RorolalaTheme.TitleShelfClass)),
        ];

    /// <summary>The tool of one layout slot.</summary>
    /// <param name="main">The main window.</param>
    /// <param name="slot">Which slot.</param>
    /// <returns>The button.</returns>
    private static Button Slot(MainWindow main, int slot) =>
        Shelf(main)
            .Single(button =>
                button.Content is TextBlock text
                && string.Equals(
                    text.Text,
                    slot.ToString(CultureInfo.InvariantCulture),
                    StringComparison.Ordinal
                )
            );

    /// <summary>The tool of one dock, which the pointer names.</summary>
    /// <param name="main">The main window.</param>
    /// <param name="name">What the dock is called.</param>
    /// <returns>The button.</returns>
    private static Button DockTool(MainWindow main, string name) =>
        Shelf(main).Single(button => (ToolTip.GetTip(button) as string) == name);

    /// <summary>Whether a tool's state is on.</summary>
    /// <param name="button">The tool.</param>
    /// <returns>Whether it is on.</returns>
    private static bool On(Button button) =>
        button.Classes.Contains(RorolalaTheme.TitleShelfOnClass);

    /// <summary>How many instances of a dock there are.</summary>
    /// <param name="services">Everything the host holds.</param>
    /// <param name="nameId">The dock's stable name id.</param>
    /// <returns>The count.</returns>
    private static int Count(HostServices services, string nameId) =>
        services.Docks.Instances.Count(instance =>
            string.Equals(instance.DockNameId, nameId, StringComparison.Ordinal)
        );

    /// <summary>Lets the windows run a few turns of their loop, which is what lays a dock area out.</summary>
    private static void Pump()
    {
        for (var turn = 0; turn < 30; turn++)
        {
            Dispatcher.UIThread.RunJobs();
            AvaloniaHeadlessPlatform.ForceRenderTimerTick();
        }

        Dispatcher.UIThread.RunJobs();
    }
}
