using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Input.Platform;
using Avalonia.Layout;
using Avalonia.Media;
using RorolalaDesktop.Fonts;

namespace PlinthHost;

/// <summary>The Avalonia application a crash report is shown in.</summary>
internal sealed class CrashApp : Application
{
    /// <inheritdoc />
    public override void Initialize()
    {
        Styles.Add(new Avalonia.Themes.Simple.SimpleTheme());
        RequestedThemeVariant = Avalonia.Styling.ThemeVariant.Dark;
    }

    /// <inheritdoc />
    public override void OnFrameworkInitializationCompleted()
    {
        if (ApplicationLifetime is Avalonia.Controls.ApplicationLifetimes.IClassicDesktopStyleApplicationLifetime desktop)
        {
            desktop.MainWindow = new CrashWindow();
        }

        base.OnFrameworkInitializationCompleted();
    }
}

/// <summary>The window a crash report is read in.</summary>
internal sealed class CrashWindow : Window
{
    /// <summary>The report shown when this window is made.</summary>
    private static string _report = string.Empty;

    /// <summary>Where the report was written, or nothing.</summary>
    private static string? _log;

    /// <summary>Makes the window a report is shown in.</summary>
    public CrashWindow()
    {
        Title = "PlinthHost stopped";
        Width = 960;
        Height = 680;
        MinWidth = 640;
        MinHeight = 420;
        Background = new SolidColorBrush(Color.Parse("#1A1B20"));
        Foreground = new SolidColorBrush(Color.Parse("#E8E9EC"));
        RequestedThemeVariant = Avalonia.Styling.ThemeVariant.Dark;

        var heading = new TextBlock
        {
            Text = "PlinthHost stopped",
            FontSize = 20,
            FontWeight = FontWeight.SemiBold,
            Foreground = new SolidColorBrush(Color.Parse("#E8E9EC")),
            Margin = new Thickness(0, 0, 0, 6),
        };

        var where = new TextBlock
        {
            Text = _log is { Length: > 0 }
                ? $"The full report is also in {_log}"
                : "The full report could not be written to a file.",
            TextWrapping = TextWrapping.Wrap,
            Foreground = new SolidColorBrush(Color.Parse("#96979B")),
            Margin = new Thickness(0, 0, 0, 12),
        };

        var body = new Border
        {
            Background = new SolidColorBrush(Color.Parse("#121318")),
            BorderBrush = new SolidColorBrush(Color.Parse("#2D2F37")),
            BorderThickness = new Thickness(1),
            Margin = new Thickness(0, 0, 0, 12),
            Child = new ScrollViewer
            {
                HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
                VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
                Padding = new Thickness(8),
                Content = new TextBlock
                {
                    Text = _report,
                    TextWrapping = TextWrapping.NoWrap,
                    FontFamily = new FontFamily(
                        "Cascadia Mono, Consolas, DejaVu Sans Mono, monospace"
                    ),
                    FontSize = 12,
                    Foreground = new SolidColorBrush(Color.Parse("#E8E9EC")),
                    VerticalAlignment = VerticalAlignment.Top,
                },
            },
        };

        var copy = new Button
        {
            Content = "Copy report",
            Foreground = new SolidColorBrush(Color.Parse("#E8E9EC")),
            Background = new SolidColorBrush(Color.Parse("#121318")),
            BorderBrush = new SolidColorBrush(Color.Parse("#2D2F37")),
        };

        copy.Click += async (_, _) =>
        {
            if (Clipboard is { } clipboard)
            {
                await clipboard.SetTextAsync(_report);
            }
        };

        var close = new Button
        {
            Content = "Close",
            Foreground = new SolidColorBrush(Color.Parse("#E8E9EC")),
            Background = new SolidColorBrush(Color.Parse("#121318")),
            BorderBrush = new SolidColorBrush(Color.Parse("#2D2F37")),
        };

        close.Click += (_, _) => Close();

        var buttons = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 8,
            HorizontalAlignment = HorizontalAlignment.Right,
            Children = { copy, close },
        };

        var layout = new Grid
        {
            RowDefinitions = new RowDefinitions("Auto,Auto,*,Auto"),
            Margin = new Thickness(16),
        };

        Grid.SetRow(heading, 0);
        Grid.SetRow(where, 1);
        Grid.SetRow(body, 2);
        Grid.SetRow(buttons, 3);
        layout.Children.Add(heading);
        layout.Children.Add(where);
        layout.Children.Add(body);
        layout.Children.Add(buttons);

        Content = layout;
    }

    /// <summary>Shows a report and waits until it is closed.</summary>
    /// <param name="report">What to show.</param>
    /// <param name="log">Where it was written, or nothing.</param>
    public static void Show(string report, string? log)
    {
        _report = report;
        _log = log;

        AppBuilder
            .Configure<CrashApp>()
            .With(new FontManagerOptions { DefaultFamilyName = NotoSans.Address })
            .UsePlatformDetect()
            .LogToTrace()
            .StartWithClassicDesktopLifetime([]);
    }
}
