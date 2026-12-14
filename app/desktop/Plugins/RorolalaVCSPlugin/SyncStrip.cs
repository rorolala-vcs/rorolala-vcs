using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.Layout;
using Avalonia.Markup.Xaml.MarkupExtensions;
using Avalonia.Media;
using Avalonia.Media.Imaging;
using Plinth.Contract;
using Plinth.I18n;

namespace RorolalaVCSPlugin;

/// <summary>
/// The sync buttons, as one strip in the Overview's header.
/// </summary>
/// <remarks>
/// Three buttons and the thing that says what they are to leave out, drawn as one control rather than as four
/// commands, because a header command is a button and what is wanted here is more than a button: three that
/// belong together, three whose colour answers a key the user is holding, and a dropdown of choices. The host
/// puts the strip in its strip and asks nothing about what is inside it (see <see cref="DockHeaderView"/>).
/// <para>
/// Reading the work again is drawn first, as it was when it was a command of the dock's own: what a reader
/// reaches for about the whole work belongs in one row, and the sync is one of the things they reach for.
/// </para>
/// <para>
/// A key held at the press changes what the three do: the up button publishes a rewind of every held
/// entry below the Vault's, while the other two run as forced syncs. The colour says a key that
/// changes history is held on all three; what each button changes is said on its own tip.
/// </para>
/// </remarks>
internal sealed class SyncStrip : StackPanel
{
    /// <summary>What the marks are drawn in, and what they turn to when a key is held.</summary>
    /// <remarks>
    /// The look's own names rather than colours of this plugin's, so that a strip of marks is drawn in whatever
    /// the look draws every other mark in, and a held key is drawn in the colour the look spends on what must
    /// not be done rather than in a red of this plugin's.
    /// </remarks>
    private const string Ink = PaletteKeys.Front;

    /// <summary>What the three are drawn in while the key that changes what a run does is held.</summary>
    private const string Held = PaletteKeys.Force;

    /// <summary>
    /// How wide and tall a mark is, and how much room a button keeps around it.
    /// </summary>
    /// <remarks>
    /// The same two numbers the host draws a header command with, because this strip stands in the row those
    /// commands are drawn in: a strip whose marks were another size would be a row of two heights.
    /// </remarks>
    private const double Mark = 14;

    /// <summary>How much room a button keeps around its mark.</summary>
    private const double Room = 6;

    /// <summary>The three buttons, with the mark each is drawn as, what it is called, and which way it carries.</summary>
    private readonly List<(Button Button, Border Mark, string Label, SyncWay Way)> _ways = [];

    /// <summary>The boxes of what is carried, so that a change made elsewhere is drawn here too.</summary>
    private readonly List<(CheckBox Box, string Setting)> _boxes = [];

    /// <summary>The host, which is what the buttons reach to ask, run and report.</summary>
    private readonly IPluginHost _host;

    /// <summary>What the strip is drawn from.</summary>
    private readonly SyncWatcher _sync;

    /// <summary>Where the work is rooted, read when a button is pressed rather than when it is drawn.</summary>
    private readonly Func<string?> _at;

    /// <summary>Whether the key that changes what a run does is held.</summary>
    private bool _shifted;

    /// <summary>Makes the strip.</summary>
    /// <param name="host">The host.</param>
    /// <param name="sync">What the strip is drawn from.</param>
    /// <param name="at">Where the work is rooted, read when a button is pressed.</param>
    /// <param name="refresh">What reading the work again is, which the strip's row begins with.</param>
    public SyncStrip(IPluginHost host, SyncWatcher sync, Func<string?> at, Action refresh)
    {
        ArgumentNullException.ThrowIfNull(host);
        ArgumentNullException.ThrowIfNull(sync);
        ArgumentNullException.ThrowIfNull(at);
        ArgumentNullException.ThrowIfNull(refresh);

        _host = host;
        _sync = sync;
        _at = at;

        Orientation = Orientation.Horizontal;
        Spacing = 2;
        VerticalAlignment = VerticalAlignment.Center;

        Children.Add(Button(Glyph(Icons.ArrowClockwise), "rorolala_vcs.status.refresh", refresh));

        Add(SyncWay.Up, Icons.CloudArrowUp, "rorolala_vcs.sync.up");
        Add(SyncWay.Down, Icons.CloudArrowDown, "rorolala_vcs.sync.down");
        Add(SyncWay.Both, Icons.ArrowsClockwise, "rorolala_vcs.sync.both");

        Children.Add(More());

        _sync.Changed += (_, _) => Paint();
        AttachedToVisualTree += (_, _) => Wearing();
        DetachedFromVisualTree += (_, _) => Unwearing();

        Paint();
    }

    /// <summary>Draws one of the three, and keeps what pressing it does.</summary>
    /// <param name="way">Which way it carries.</param>
    /// <param name="key">The key of the picture it wears.</param>
    /// <param name="label">The key of what it is called.</param>
    private void Add(SyncWay way, string key, string label)
    {
        var mark = Glyph(key);
        var button = Button(mark, label, () => Pressed(way));

        _ways.Add((button, mark, label, way));
        Children.Add(button);
    }

    /// <summary>
    /// Begins the run one of the three offers, with what the key being held says about it.
    /// </summary>
    /// <remarks>
    /// What the key says is read when the button is pressed rather than after the question that may follow it:
    /// a reader holds the key to mean "change history" and answers the question with the pointer, and the two
    /// are not the same moment. On the up button the key makes the run a rewind of every entry this
    /// account holds below the Vault's, which is asked before it starts; on the other two it keeps the
    /// forced sync the strip has always offered.
    /// </remarks>
    /// <param name="way">Which way it carries.</param>
    private void Pressed(SyncWay way)
    {
        if (_at() is not { Length: > 0 } directory)
        {
            return;
        }

        var (force, rewindAll) = Press(way, _shifted);

        _sync.Start(directory, way, force, rewindAll);
    }

    /// <summary>
    /// What the key being held makes of a press on one of the three.
    /// </summary>
    /// <remarks>
    /// The up button asks for a rewind of every entry this account holds below the Vault's; the
    /// other two keep the forced sync they have always offered. Without the key neither runs
    /// changed.
    /// </remarks>
    /// <param name="way">Which button was pressed.</param>
    /// <param name="shifted">Whether the key that changes a run was held.</param>
    /// <returns>Whether the run is forced, and whether it names every held entry for a rewind.</returns>
    internal static (bool Force, bool RewindAll) Press(SyncWay way, bool shifted) =>
        shifted ? (way != SyncWay.Up, way == SyncWay.Up) : (false, false);

    /// <summary>
    /// The button that opens what a run is to leave out.
    /// </summary>
    /// <remarks>
    /// It stands beside the three rather than among them, and is pressable whatever they are: the three are
    /// about the work and this is about what a run is told, which a reader may want to change while a run is
    /// going, so that the next one carries something else.
    /// </remarks>
    /// <returns>The button.</returns>
    private Button More()
    {
        var boxes = new StackPanel { Spacing = 4 };

        Box(boxes, SyncSettings.Index, "rorolala_vcs.sync.index");
        Box(boxes, SyncSettings.Layout, "rorolala_vcs.sync.layout");
        Box(boxes, SyncSettings.Storage, "rorolala_vcs.sync.storage");

        var more = Button(Glyph(Icons.DotsThreeVertical), "rorolala_vcs.sync.more", command: null);
        more.Flyout = new Flyout { Content = boxes };

        return more;
    }

    /// <summary>Adds one of the three boxes, and what ticking it writes.</summary>
    /// <param name="boxes">Where to put it.</param>
    /// <param name="setting">The setting it stands for.</param>
    /// <param name="label">The key of what it is called.</param>
    private void Box(StackPanel boxes, string setting, string label)
    {
        var box = new CheckBox
        {
            Content = PlinthI18N.Get(label),
            IsChecked = SyncSettings.Carries(setting),
        };

        box.IsCheckedChanged += (_, _) =>
        {
            // Written through the config rather than kept here, because the setting is the user's and the file
            // is where it lives: what this strip changed is what the next run reads.
            SyncSettings.Choose(setting, box.IsChecked == true);

            // What there is to carry is asked again, since what a run leaves out is what it would carry: a plan
            // made without the storage is not the answer a plan with it is.
            _sync.Plan(_at());
        };

        _boxes.Add((box, setting));
        boxes.Children.Add(box);
    }

    /// <summary>Draws the strip as the state and the key held say it is.</summary>
    private void Paint()
    {
        foreach (var (button, mark, label, way) in _ways)
        {
            button.IsEnabled = _sync.Pressable && WayPressable(way);
            mark[!Border.BackgroundProperty] = new DynamicResourceExtension(_shifted ? Held : Ink);

            // The up button is the rewind while the key is held; the other two keep the forced run
            // they have always been, so the tip names what the press will do.
            var said = _shifted
                ? PlinthI18N.Get(
                    way == SyncWay.Up
                        ? "rorolala_vcs.sync.rewind"
                        : "rorolala_vcs.sync.forced"
                )
                : null;

            ToolTip.SetTip(button, Sentence(label, said, way));
        }

        // What is carried is read again here, because it is changed in the preference panel as well as in this
        // strip's own dropdown: a box drawing what it last wrote would disagree with the next run.
        foreach (var (box, setting) in _boxes)
        {
            box.IsChecked = SyncSettings.Carries(setting);
        }
    }

    /// <summary>
    /// Whether one of the three may be pressed with what a run is told to carry.
    /// </summary>
    /// <remarks>
    /// A run that leaves the Layout behind reads no Layout, so it has no plan for a direction to narrow: the
    /// command line refuses `--up-only` and `--down-only` beside `--no-layout`, and a button here would offer a
    /// run that ends in an error. Both ways is what such a run does, so that is the one left pressable.
    /// </remarks>
    /// <param name="way">Which way the button carries.</param>
    /// <returns>Whether it is a run the command line will take.</returns>
    private static bool WayPressable(SyncWay way) =>
        way == SyncWay.Both || SyncSettings.Carries(SyncSettings.Layout);

    /// <summary>
    /// What a button says when the pointer rests on it: what it does, and why it is drawn as it is.
    /// </summary>
    /// <remarks>
    /// Three things may be worth saying beyond the button's own name, and they are said in the order a reader
    /// wants them: what a run told to leave the Layout behind cannot do, that a held key changes the run, and
    /// why there is nothing to carry, which is the one thing a reader looking at three grey buttons wants to
    /// know.
    /// </remarks>
    /// <param name="label">The key of what the button is called.</param>
    /// <param name="held">What the key being held means, or nothing while it is not.</param>
    /// <param name="way">Which way the button carries.</param>
    /// <returns>What to say.</returns>
    private string Sentence(string label, string? held, SyncWay way)
    {
        var said = PlinthI18N.Get(label);

        if (!WayPressable(way))
        {
            return $"{said}, {PlinthI18N.Get("rorolala_vcs.sync.direction_needs_layout")}";
        }

        if (held is { Length: > 0 })
        {
            return $"{said}, {held}";
        }

        // A plan that could not be made says why, whether or not that leaves the buttons pressable: an
        // unknown is drawn pressable so that the command can be asked, and the reason is still the one
        // thing a reader wants from it.
        if (!_sync.Running && _sync.Why is { Length: > 0 } why)
        {
            return $"{said}, {why}";
        }

        return said;
    }

    /// <summary>Watches for the key that changes what a run does, wherever the pointer is.</summary>
    /// <remarks>
    /// On the window rather than on the strip, because the key is held while the pointer is anywhere: a strip
    /// that only heard it while one of its own buttons had the keyboard would stop turning red the moment the
    /// reader clicked somewhere else.
    /// </remarks>
    private void Wearing()
    {
        if (TopLevel.GetTopLevel(this) is not { } window)
        {
            return;
        }

        window.AddHandler(InputElement.KeyDownEvent, KeyHeld, RoutingStrategies.Tunnel);
        window.AddHandler(InputElement.KeyUpEvent, KeyLetGo, RoutingStrategies.Tunnel);
    }

    /// <summary>Stops watching, since a strip taken out of a tree is not drawn by the key any more.</summary>
    private void Unwearing()
    {
        if (TopLevel.GetTopLevel(this) is not { } window)
        {
            return;
        }

        window.RemoveHandler(InputElement.KeyDownEvent, KeyHeld);
        window.RemoveHandler(InputElement.KeyUpEvent, KeyLetGo);
    }

    /// <summary>Draws the strip red while the key that changes what a run does is down.</summary>
    /// <param name="source">What raised it.</param>
    /// <param name="pressed">The event.</param>
    private void KeyHeld(object? source, KeyEventArgs pressed)
    {
        _ = source;
        Shift(pressed.KeyModifiers);
    }

    /// <summary>Draws it as it was once the key is up.</summary>
    /// <param name="source">What raised it.</param>
    /// <param name="released">The event.</param>
    private void KeyLetGo(object? source, KeyEventArgs released)
    {
        _ = source;
        Shift(released.KeyModifiers);
    }

    /// <summary>Redraws the three in the colour the modifiers say.</summary>
    /// <param name="modifiers">What is being held.</param>
    private void Shift(KeyModifiers modifiers)
    {
        var shifted = modifiers.HasFlag(KeyModifiers.Shift);

        if (shifted == _shifted)
        {
            return;
        }

        _shifted = shifted;
        Paint();
    }

    /// <summary>
    /// A button drawn as its picture, which is what a strip is made of.
    /// </summary>
    /// <remarks>
    /// The same shape the host draws a header command in, a ghost button whose content is a mark, because this
    /// strip stands in the row those commands are drawn in, and a strip that did not match the button beside it
    /// would read as something that arrived from another program.
    /// </remarks>
    /// <param name="mark">What it is drawn as.</param>
    /// <param name="label">The key of what it is called.</param>
    /// <param name="command">What pressing it does, or nothing for one that opens something instead.</param>
    /// <returns>The button.</returns>
    private Button Button(Border mark, string label, Action? command)
    {
        var button = new Button
        {
            Content = mark,
            Padding = new Thickness(Room),
            VerticalAlignment = VerticalAlignment.Center,
            Classes = { "ghost" },
        };

        ToolTip.SetTip(button, PlinthI18N.Get(label));

        // What is being held is read again at the press, since a key pressed between the last key event and the
        // press is a key the strip has not been told about yet: what the press says wins.
        button.AddHandler(
            InputElement.PointerPressedEvent,
            (_, pressed) =>
            {
                if (pressed is PointerPressedEventArgs at)
                {
                    Shift(at.KeyModifiers);
                }
            },
            RoutingStrategies.Tunnel
        );

        if (command is not null)
        {
            button.Click += (_, _) => command();
        }

        return button;
    }

    /// <summary>The mark a picture is drawn as: a mask over the ink the strip is drawn in.</summary>
    /// <param name="key">The key of the picture.</param>
    /// <returns>What to draw, which is an empty mark where the library does not hold the picture.</returns>
    private Border Glyph(string key)
    {
        var mark = new Border
        {
            Width = Mark,
            Height = Mark,
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
        };

        if (_host.Icons.Find(key) is { } picture)
        {
            mark.OpacityMask = new ImageBrush(picture) { Stretch = Stretch.Uniform };

            // What is drawn is much larger than the mark it is shown as, so it is reduced here: the high filter
            // is what keeps a thin stroke whole on the way down.
            Avalonia.Media.RenderOptions.SetBitmapInterpolationMode(
                mark,
                BitmapInterpolationMode.HighQuality
            );
        }

        mark[!Border.BackgroundProperty] = new DynamicResourceExtension(Ink);

        return mark;
    }
}
