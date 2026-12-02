using Avalonia;
using Avalonia.Automation;
using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Layout;
using Avalonia.Media;
using RorolalaLauncher.Theming;

namespace RorolalaLauncher.Controls;

/// <summary>
/// One address in the create window's picker: a lamp, a name, an address, and the radio that says it is
/// the one chosen.
/// </summary>
/// <remarks>
/// The row is a radio rather than a list item that does something when clicked: choosing an address is
/// choosing which Vault the new Workspace is bound to, and the radio is the mark that says so. The lamp
/// repeats what the Vaults dock says about reachability, so the choice can be made on the same fact twice.
/// </remarks>
internal sealed class VaultPick : Border
{
    /// <summary>What the row is about.</summary>
    private readonly VaultEntry _entry;

    /// <summary>The lamp.</summary>
    private readonly VaultLed _led;

    /// <summary>What the Vault is called.</summary>
    private readonly TextBlock _name;

    /// <summary>The address.</summary>
    private readonly TextBlock _address;

    /// <summary>The picture of the radio, which is the ring or the bead.</summary>
    private readonly Border _radio;

    /// <summary>The colours in force.</summary>
    private Skin _skin;

    /// <summary>Whether this is the row chosen.</summary>
    private bool _chosen;

    /// <summary>Whether the pointer is over it.</summary>
    private bool _over;

    /// <summary>Makes one row.</summary>
    /// <param name="entry">The address.</param>
    /// <param name="chosen">Whether it is the row chosen.</param>
    /// <param name="skin">The colours in force.</param>
    /// <param name="choose">What choosing it does.</param>
    public VaultPick(VaultEntry entry, bool chosen, Skin skin, Action choose)
    {
        ArgumentNullException.ThrowIfNull(entry);
        ArgumentNullException.ThrowIfNull(skin);
        ArgumentNullException.ThrowIfNull(choose);

        _entry = entry;
        _skin = skin;
        _chosen = chosen;

        BorderThickness = new Thickness(0, 0, 0, 1);
        BorderBrush = skin.Splitter;
        Padding = new Thickness(11, 0, 11, 0);
        MinHeight = 36;
        Cursor = new Cursor(StandardCursorType.Hand);
        Focusable = true;

        _led = new VaultLed();

        _name = new TextBlock
        {
            Text = entry.Name,
            FontSize = 12.5,
            FontWeight = FontWeight.SemiBold,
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

        var words = new StackPanel { VerticalAlignment = VerticalAlignment.Center };

        words.Children.Add(_name);
        words.Children.Add(_address);

        _radio = new Border
        {
            Width = 16,
            Height = 16,
            VerticalAlignment = VerticalAlignment.Center,
        };

        var row = new Grid
        {
            ColumnDefinitions = new ColumnDefinitions("16,*,16"),
            ColumnSpacing = 9,
        };

        row.Children.Add(_led);

        Grid.SetColumn(words, 1);
        row.Children.Add(words);

        Grid.SetColumn(_radio, 2);
        row.Children.Add(_radio);

        Child = row;

        PointerEntered += (_, _) =>
        {
            _over = true;
            Paint();
        };

        PointerExited += (_, _) =>
        {
            _over = false;
            Paint();
        };

        PointerReleased += (_, e) =>
        {
            ArgumentNullException.ThrowIfNull(e);

            if (e.InitialPressMouseButton != MouseButton.Left)
            {
                return;
            }

            e.Handled = true;
            choose();
        };

        KeyDown += (_, e) =>
        {
            ArgumentNullException.ThrowIfNull(e);

            if (e.Key is Key.Enter or Key.Space)
            {
                e.Handled = true;
                choose();
            }
        };

        Repaint(skin);
    }

    /// <summary>What the row is about.</summary>
    public VaultEntry Entry => _entry;

    /// <summary>Draws the row as chosen or not chosen.</summary>
    /// <param name="chosen">Whether it is the row chosen.</param>
    /// <param name="skin">The colours in force.</param>
    public void SetChosen(bool chosen, Skin skin)
    {
        ArgumentNullException.ThrowIfNull(skin);

        _chosen = chosen;
        _skin = skin;

        PaintRadio(skin);
        Paint();
    }

    /// <summary>Draws the row as the last of the picker, which carries no line under it.</summary>
    /// <param name="last">Whether it is the last row.</param>
    public void SetLast(bool last) =>
        BorderThickness = new Thickness(0, 0, 0, last ? 0 : 1);

    /// <summary>Draws the row in the colours of the variant in force.</summary>
    /// <param name="skin">The colours.</param>
    public void Repaint(Skin skin)
    {
        ArgumentNullException.ThrowIfNull(skin);

        _skin = skin;

        _name.Foreground = skin.Front;
        _address.Foreground = skin.Muted;
        BorderBrush = skin.Splitter;
        _led.Show(_entry.Status, skin);

        PaintRadio(skin);
        Paint();

        var says = VaultSpeech.Tip(_entry);

        ToolTip.SetTip(this, says);
        AutomationProperties.SetName(this, $"{_entry.Name}, {VaultSpeech.Label(_entry.Status)}");
    }

    /// <summary>Draws the ring or the bead in the colour the row is in.</summary>
    /// <param name="skin">The colours in force.</param>
    private void PaintRadio(Skin skin)
    {
        _radio.Child = LauncherIcons.Glyph(
            LauncherIcons.Of(_chosen ? Icons.RadioButton : Icons.Circle),
            16,
            _chosen ? skin.Primary : skin.Muted
        );
    }

    /// <summary>Draws the row as it stands.</summary>
    private void Paint()
    {
        Background = _chosen
            ? _skin.Selection
            : _over
                ? _skin.Hover
                : Brushes.Transparent;
    }
}
