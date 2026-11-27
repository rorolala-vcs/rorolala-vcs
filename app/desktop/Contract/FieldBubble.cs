using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Threading;
using Avalonia.VisualTree;

namespace RorolalaDesktop.Contract;

/// <summary>A field shown under the control it belongs to, in the window it is opened over.</summary>
/// <remarks>
/// A flyout's content lives in a window of the popup's own on a desktop, and a field there is not in the
/// window the reader is working in: an input method has no context for it, so a Chinese composition cannot
/// begin. The field is put in the window's overlay layer instead, which is the window's own input context.
/// <para>
/// The bubble is a frame and a popup: the frame is the look's flyout presenter, so a field in it reads as
/// the field a flyout would hold, and the popup is light-dismissed and anchored under the control.
/// </para>
/// </remarks>
public sealed class FieldBubble
{
    /// <summary>The control the bubble stands under.</summary>
    private readonly Control _anchor;

    /// <summary>The field the bubble holds.</summary>
    private readonly TextBox _field;

    /// <summary>The frame the field is drawn in, which is the look's flyout presenter.</summary>
    private readonly FlyoutPresenter _presenter;

    /// <summary>The popup that puts the frame in the window's overlay layer.</summary>
    private readonly Popup _popup;

    /// <summary>The layer the popup stands in while it is open, or nothing while it is not.</summary>
    private Panel? _host;

    /// <summary>Makes a bubble under a control, holding a field.</summary>
    /// <param name="anchor">The control the bubble stands under.</param>
    /// <param name="field">The field the bubble holds; the caller owns it and its text.</param>
    /// <param name="placement">Where the bubble stands relative to the anchor.</param>
    /// <exception cref="ArgumentNullException">The anchor or the field is nothing.</exception>
    public FieldBubble(Control anchor, TextBox field, PlacementMode placement = PlacementMode.Bottom)
    {
        ArgumentNullException.ThrowIfNull(anchor);
        ArgumentNullException.ThrowIfNull(field);

        _anchor = anchor;
        _field = field;
        _presenter = new FlyoutPresenter { Content = field };
        _popup = new Popup
        {
            PlacementTarget = anchor,
            Placement = placement,
            IsLightDismissEnabled = true,
            // WORKAROUND: a field in a flyout's own window has no input method context on Windows or Linux,
            // so no Chinese composition can start in it. The overlay host is the window's own layer, and a
            // field hosted there belongs to the window's input context. The workaround can go when a
            // flyout's field takes an input method on both platforms.
            ShouldUseOverlayLayer = true,
            Child = _presenter,
        };
        _popup.Closed += (_, _) => Unhost();
    }

    /// <summary>Whether the bubble is on screen.</summary>
    public bool IsOpen => _popup.IsOpen;

    /// <summary>Shows the bubble under its anchor and gives the field the keyboard.</summary>
    /// <remarks>
    /// The field is focused after the popup is open, because a field focused before its host exists is a
    /// field the keyboard never reaches. A caller that needs a selection sets it after this, since both
    /// are posted at the same priority and the field has the keyboard by then.
    /// </remarks>
    public void Show()
    {
        if (_popup.IsOpen)
        {
            return;
        }

        _host =
            OverlayLayer.GetOverlayLayer(_anchor)
            ?? _anchor.GetVisualAncestors().OfType<Panel>().FirstOrDefault();

        if (_host is null)
        {
            return;
        }

        _host.Children.Add(_popup);
        _popup.IsOpen = true;

        Dispatcher.UIThread.Post(
            () =>
            {
                if (_popup.IsOpen)
                {
                    _field.Focus();
                }
            },
            DispatcherPriority.Loaded
        );
    }

    /// <summary>Takes the bubble down, which a key and a field left both come to.</summary>
    public void Hide()
    {
        if (!_popup.IsOpen)
        {
            Unhost();

            return;
        }

        _popup.IsOpen = false;
        Unhost();
    }

    /// <summary>Takes the popup out of the layer it stood in.</summary>
    private void Unhost()
    {
        _host?.Children.Remove(_popup);
        _host = null;
    }
}
