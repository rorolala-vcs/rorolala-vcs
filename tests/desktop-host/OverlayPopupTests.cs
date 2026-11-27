using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Headless;
using Avalonia.Threading;
using RorolalaDesktop.Contract;

namespace RorolalaDesktopHost.IntegrationTests;

/// <summary>
/// Whether a popup hosted in a window's overlay layer leaves its content in that window's input context.
/// </summary>
/// <remarks>
/// A flyout's field is a text box in a window of the popup's own, and an input method has no context there.
/// The overlay host is the window's own layer, which is what this checks: the field's top level is the
/// window, not a popup root.
/// </remarks>
public sealed class OverlayPopupTests
{
    /// <summary>An overlay popup's field belongs to the window it was opened over.</summary>
    [Fact]
    public void AnOverlayPopupKeepsItsFieldInTheWindow()
    {
        var anchor = new Border { Width = 80, Height = 24 };
        var field = new TextBox();
        var content = new Panel { Children = { anchor } };
        var window = new Window { Width = 400, Height = 300, Content = content };

        window.Show();

        var popup = new Popup
        {
            PlacementTarget = anchor,
            Placement = PlacementMode.Bottom,
            ShouldUseOverlayLayer = true,
            IsLightDismissEnabled = true,
            Child = new Border { Child = field },
        };

        var layer = OverlayLayer.GetOverlayLayer(anchor);

        Assert.NotNull(layer);
        layer.Children.Add(popup);

        popup.IsOpen = true;

        Pump();

        Assert.True(popup.IsUsingOverlayLayer);
        Assert.Same(window, TopLevel.GetTopLevel(field));

        popup.IsOpen = false;
        window.Close();
    }

    /// <summary>A field bubble keeps its field in the window it is opened over, and takes it down again.</summary>
    [Fact]
    public void AFieldBubbleKeepsItsFieldInTheWindowAndHidesIt()
    {
        var anchor = new Border { Width = 80, Height = 24 };
        var field = new TextBox();
        var window = new Window
        {
            Width = 400,
            Height = 300,
            Content = new Panel { Children = { anchor } },
        };

        window.Show();

        var bubble = new FieldBubble(anchor, field);

        bubble.Show();
        Pump();

        Assert.True(bubble.IsOpen);
        Assert.Same(window, TopLevel.GetTopLevel(field));

        bubble.Hide();

        Assert.False(bubble.IsOpen);

        window.Close();
    }

    /// <summary>Lets the windows run a few turns of their loop, which is what lays popups out.</summary>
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
