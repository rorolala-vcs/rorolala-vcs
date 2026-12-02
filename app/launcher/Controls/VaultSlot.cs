using Avalonia;
using Avalonia.Automation;
using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Layout;
using Avalonia.Media;
using Plinth.I18n;
using RorolalaLauncher.Theming;

namespace RorolalaLauncher.Controls;

/// <summary>
/// One address in the Vaults list: what the last handshake came to, what the address is called, and the address.
/// </summary>
/// <remarks>
/// A row is a place in a list rather than a button. Pressing it does nothing, and what can be done with it
/// is the menu the three beads at its end open, which is also the menu the right button opens. The row is
/// focusable so that the menu can be reached from the keyboard with Shift+F10.
/// </remarks>
internal sealed class VaultSlot : Border
{
    /// <summary>What the slot is about.</summary>
    private readonly VaultEntry _entry;

    /// <summary>What opens the menu over the slot.</summary>
    private readonly Action<VaultEntry, Control> _menu;

    /// <summary>What the address is called.</summary>
    private readonly TextBlock _name;

    /// <summary>The address itself.</summary>
    private readonly TextBlock _address;

    /// <summary>The lamp that says what the last handshake came to.</summary>
    private readonly VaultLed _led;

    /// <summary>Makes one slot.</summary>
    /// <param name="entry">The address.</param>
    /// <param name="skin">The colours in force.</param>
    /// <param name="first">Whether it is the first slot of its group, which carries no separator above it.</param>
    /// <param name="menu">What opens the menu over the slot.</param>
    public VaultSlot(VaultEntry entry, Skin skin, bool first, Action<VaultEntry, Control> menu)
    {
        ArgumentNullException.ThrowIfNull(entry);
        ArgumentNullException.ThrowIfNull(skin);
        ArgumentNullException.ThrowIfNull(menu);

        _entry = entry;
        _menu = menu;

        _name = new TextBlock
        {
            Text = entry.Name,
            FontSize = 13,
            FontWeight = FontWeight.SemiBold,
            VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis,
        };

        _address = new TextBlock
        {
            Text = entry.Address,
            FontFamily = skin.Mono,
            FontSize = 11,
            Margin = new Thickness(0, 2, 0, 0),
            TextTrimming = TextTrimming.CharacterEllipsis,
        };

        var words = new StackPanel
        {
            VerticalAlignment = VerticalAlignment.Center,
        };

        words.Children.Add(_name);
        words.Children.Add(_address);

        _led = new VaultLed();

        var lamp = new Border
        {
            VerticalAlignment = VerticalAlignment.Center,
            Child = _led,
        };

        var actions = new FlatButton(
            LauncherIcons.Glyph(
                LauncherIcons.Of(Icons.DotsThreeVertical),
                14,
                skin.Muted
            ),
            skin,
            ButtonKind.Surface
        )
        {
            Width = 24,
            Height = 24,
            Padding = default,
            CornerRadius = new CornerRadius(0),
            VerticalAlignment = VerticalAlignment.Center,
        };

        actions.Clicked += (_, _) => _menu(_entry, actions);

        var named = PlinthI18N.Get("launcher.vaults.actions");

        ToolTip.SetTip(actions, named);
        AutomationProperties.SetName(actions, named);

        var row = new Grid
        {
            ColumnDefinitions = new ColumnDefinitions("16,*,24"),
            ColumnSpacing = 10,
            Height = 44,
        };

        row.Children.Add(lamp);

        Grid.SetColumn(words, 1);
        row.Children.Add(words);

        Grid.SetColumn(actions, 2);
        row.Children.Add(actions);

        Child = row;
        Background = Brushes.Transparent;
        Padding = new Thickness(16, 0, 12, 0);
        BorderBrush = skin.Splitter;
        BorderThickness = new Thickness(0, first ? 0 : 1, 0, 0);
        Focusable = true;
        Cursor = new Cursor(StandardCursorType.Arrow);

        PointerEntered += (_, _) => Background = skin.Hover;

        PointerExited += (_, _) => Background = Brushes.Transparent;

        PointerPressed += (_, e) =>
        {
            ArgumentNullException.ThrowIfNull(e);

            if (e.GetCurrentPoint(this).Properties.IsRightButtonPressed)
            {
                e.Handled = true;
                _menu(_entry, this);
            }
        };

        KeyDown += (_, e) =>
        {
            ArgumentNullException.ThrowIfNull(e);

            if (e.Key == Key.F10 && (e.KeyModifiers & KeyModifiers.Shift) != 0)
            {
                e.Handled = true;
                _menu(_entry, this);
            }
        };

        Repaint(skin);
    }

    /// <summary>What the slot is about.</summary>
    public VaultEntry Entry => _entry;

    /// <summary>Draws the slot in the colours of the variant in force.</summary>
    /// <param name="skin">The colours.</param>
    public void Repaint(Skin skin)
    {
        ArgumentNullException.ThrowIfNull(skin);

        _name.Foreground = skin.Front;
        _address.Foreground = skin.Muted;
        BorderBrush = skin.Splitter;
        _led.Show(_entry.Status, skin);

        var says = VaultSpeech.Tip(_entry);
        var label = VaultSpeech.Label(_entry.Status);

        ToolTip.SetTip(this, says);
        AutomationProperties.SetName(this, $"{_entry.Name}, {label}");
    }
}
