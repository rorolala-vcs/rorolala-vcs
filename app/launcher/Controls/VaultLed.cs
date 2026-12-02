using Avalonia;
using Avalonia.Controls;
using Avalonia.Media;
using RorolalaLauncher.Theming;

namespace RorolalaLauncher.Controls;

/// <summary>
/// The lamp beside an address: what the last handshake with that Vault came to.
/// </summary>
/// <remarks>
/// The lamp is the state and nothing else: a filled green when the daemon answered, a red when it did
/// not, a hollow ring before a handshake has been spoken, and an amber while one is being spoken. It is
/// the Desktop's own eight pixel lamp, not a picture: a state is a colour here, and a picture would say
/// the same thing with more marks.
/// </remarks>
internal sealed class VaultLed : Border
{
    /// <summary>Makes a lamp of one size.</summary>
    /// <param name="extent">How wide and tall it is drawn.</param>
    public VaultLed(double extent = 8)
    {
        Width = extent;
        Height = extent;
        CornerRadius = new CornerRadius(extent / 2);
        HorizontalAlignment = Avalonia.Layout.HorizontalAlignment.Center;
        VerticalAlignment = Avalonia.Layout.VerticalAlignment.Center;
    }

    /// <summary>Draws the lamp for a state.</summary>
    /// <param name="status">What the last handshake came to.</param>
    /// <param name="skin">The colours in force.</param>
    public void Show(VaultStatus status, Skin skin)
    {
        ArgumentNullException.ThrowIfNull(skin);

        BorderThickness = default;
        BorderBrush = null;
        Background = Brushes.Transparent;

        switch (status)
        {
            case VaultStatus.Reachable:
                Background = skin.Success;

                break;

            case VaultStatus.Failed:
                Background = skin.Alarm;

                break;

            case VaultStatus.Checking:
                Background = skin.Warning;

                break;

            default:
                BorderThickness = new Thickness(1);
                BorderBrush = skin.Faint;

                break;
        }
    }
}
