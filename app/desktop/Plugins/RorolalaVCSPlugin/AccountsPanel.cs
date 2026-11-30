using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.Layout;
using Avalonia.Markup.Xaml.MarkupExtensions;
using Avalonia.Media;
using Avalonia.Platform.Storage;
using Avalonia.Styling;
using Avalonia.Threading;
using FileSystemPlugin;
using Plinth.Contract;
using Plinth.I18n;

namespace RorolalaVCSPlugin;

/// <summary>
/// The accounts on this machine: which one the work acts as, and what may be done about them.
/// </summary>
/// <remarks>
/// A pane of the work's own language: a heading naming the accounts and counting them, a plus that
/// makes a new pair, and a row per account. A row is its key, its name, the mark of the account in
/// use, and the square buttons that act on it: use, export its public key and remove it. A new pair
/// is asked for in the plus's own bubble rather than in a field the page keeps open, since making
/// one is the rare thing and reading the accounts is the common one.
/// <para>
/// What each row does is a run of `rola`, so the dock answers what the command line would answer and
/// nothing here is a second account of the same work. The runs are made off the window's thread,
/// because each one asks the command line, which reads the keys and may write a pair; what is drawn
/// when they answer is drawn through the dispatcher, since a control belongs to the thread that made
/// it. The list is drawn again after every run, so what is on screen is what the command line last
/// said rather than what this side guessed it became.
/// </para>
/// </remarks>
internal sealed class AccountsPanel : UserControl
{
    /// <summary>How tall the pane's heading is.</summary>
    private const double Head = 36;

    /// <summary>How tall an account's row is at least.</summary>
    private const double RowHeight = 34;

    /// <summary>The room the pane keeps at its left, which is where a row's mark begins.</summary>
    private const double Edge = 16;

    /// <summary>The room a row keeps at its right.</summary>
    private const double Trail = 12;

    /// <summary>How wide the line said in place of the list is allowed to read.</summary>
    private const double NoticeWidth = 380;

    /// <summary>The host, which is what a button reaches to run and to report, and where the picker is.</summary>
    private readonly IPluginHost _host;

    /// <summary>Where a run that could not be made is said.</summary>
    private readonly ILog _log;

    /// <summary>Where the account rows go, one to an account the command line listed.</summary>
    private readonly StackPanel _rows = new() { Margin = new Thickness(0, 4, 0, 8) };

    /// <summary>The number of accounts beside the heading.</summary>
    private readonly TextBlock _count;

    /// <summary>The plus in the heading, which opens the bubble a name is typed in.</summary>
    private readonly Button _add;

    /// <summary>The name a new pair is made under, which is the bubble's whole content.</summary>
    private readonly TextBox _name;

    /// <summary>The bubble the plus opens, in which the name is typed and entered.</summary>
    private readonly FieldBubble _createBubble;

    /// <summary>The mark of the answer said in place of the list.</summary>
    private readonly ContentControl _noticeMark = new()
    {
        Width = 30,
        Height = 30,
        HorizontalAlignment = HorizontalAlignment.Center,
    };

    /// <summary>The one line the answer says.</summary>
    private readonly TextBlock _noticeTitle = new()
    {
        FontSize = 14,
        FontWeight = FontWeight.SemiBold,
        TextAlignment = TextAlignment.Center,
        TextWrapping = TextWrapping.Wrap,
        HorizontalAlignment = HorizontalAlignment.Center,
        MaxWidth = NoticeWidth,
    };

    /// <summary>What the answer says under its line, when it has more to say.</summary>
    private readonly TextBlock _noticeHint = new()
    {
        FontSize = 12,
        TextAlignment = TextAlignment.Center,
        TextWrapping = TextWrapping.Wrap,
        HorizontalAlignment = HorizontalAlignment.Center,
        MaxWidth = NoticeWidth,
        IsVisible = false,
    };

    /// <summary>The mark, the line and the hint, shown instead of the list when there is none.</summary>
    private readonly StackPanel _notice;

    /// <summary>Every button of the pane, which a run holds while it is going.</summary>
    private readonly List<Button> _buttons = [];

    /// <summary>Whether one of the runs is going, which is what holds the buttons.</summary>
    private bool _busy;

    /// <summary>Makes the control over the host it runs through.</summary>
    /// <param name="host">The host, for the dialogs, the icons and the reports.</param>
    /// <param name="log">Where a run that could not be made is said.</param>
    public AccountsPanel(IPluginHost host, ILog log)
    {
        ArgumentNullException.ThrowIfNull(host);
        ArgumentNullException.ThrowIfNull(log);

        _host = host;
        _log = log;

        _count = DockFurniture.Count(0);

        _name = new TextBox
        {
            Width = 260,
            MinHeight = RowHeight,
            Padding = new Thickness(12, 0),
            BorderThickness = new Thickness(0),
            CornerRadius = new CornerRadius(0),
            Background = Brushes.Transparent,
            HorizontalContentAlignment = HorizontalAlignment.Left,
            VerticalContentAlignment = VerticalAlignment.Center,
            TextAlignment = TextAlignment.Left,
            PlaceholderText = PlinthI18N.Get("rorolala_vcs.accounts.name_watermark"),
        };

        // The look draws a ring and a border on a focused field. This field is the bubble itself, so
        // both are taken off here: the popup presenter is the one frame, and a second one inside it
        // reads as a field in a field rather than as a name in a bubble.
        _name.Styles.Add(
            new Style(selector => selector.Class(":focus").Template().Name("border"))
            {
                Setters =
                {
                    new Setter(Border.BorderThicknessProperty, new Thickness(0)),
                    new Setter(Border.BoxShadowProperty, default(BoxShadows)),
                },
            }
        );

        // Taken on the way down, before the field reads them: Enter makes the pair and Escape leaves
        // the bubble, and every other key is the field's.
        _name.AddHandler(InputElement.KeyDownEvent, Named, RoutingStrategies.Tunnel);

        _add = DockFurniture.Square(
            host,
            Icons.Plus,
            "rorolala_vcs.accounts.create_tip",
            OpenCreate
        );

        // The bubble stands in the window's own layer rather than a flyout's window, so the window's input
        // method owns the field and a Chinese composition can be typed in it.
        _createBubble = new FieldBubble(_add, _name, PlacementMode.BottomEdgeAlignedRight);
        _name.LostFocus += (_, _) => _createBubble.Hide();

        _noticeTitle[!TextBlock.ForegroundProperty] = new DynamicResourceExtension(
            PaletteKeys.Front
        );
        _noticeHint[!TextBlock.ForegroundProperty] = new DynamicResourceExtension(
            PaletteKeys.Muted
        );
        _notice = new StackPanel
        {
            Spacing = 8,
            MaxWidth = NoticeWidth,
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
            IsVisible = false,
            Children = { _noticeMark, _noticeTitle, _noticeHint },
        };

        var heading = new Grid
        {
            ColumnDefinitions = new ColumnDefinitions("Auto,Auto,*,Auto"),
            ColumnSpacing = 8,
            VerticalAlignment = VerticalAlignment.Center,
        };
        heading.Children.Add(DockFurniture.Label("rorolala_vcs.accounts.title"));
        Grid.SetColumn(_count, 1);
        heading.Children.Add(_count);
        Grid.SetColumn(_add, 3);
        heading.Children.Add(_add);

        var head = new Border
        {
            Height = Head,
            Padding = new Thickness(Edge, 0, Trail, 0),
            Child = heading,
        };

        var body = new Grid
        {
            Children =
            {
                new ScrollViewer
                {
                    Content = _rows,
                    HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
                    VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
                },
                _notice,
            },
        };

        var root = new Grid { RowDefinitions = new RowDefinitions("Auto,*") };
        root.Children.Add(head);
        Grid.SetRow(body, 1);
        root.Children.Add(body);

        Content = root;

        _buttons.Add(_add);

        AttachedToVisualTree += (_, _) => Refresh();
    }

    /// <summary>Reads the accounts again and draws them, which is what the dock's own command asks for.</summary>
    public void Refresh()
    {
        if (_busy)
        {
            return;
        }

        Hold(true);

        _ = Task.Run(() =>
        {
            var (done, accounts, said) = AccountActions.List(Directory());

            On(() =>
            {
                Hold(false);
                Show(done, accounts, said);
            });
        });
    }

    /// <summary>Draws the accounts a run listed, or why there are none to draw.</summary>
    /// <param name="done">Whether the run ended well.</param>
    /// <param name="accounts">The accounts it listed.</param>
    /// <param name="said">What it said when it did not end well.</param>
    private void Show(bool done, IReadOnlyList<Account> accounts, string said)
    {
        _rows.Children.Clear();
        _buttons.Clear();
        _buttons.Add(_add);

        _count.Text = accounts.Count.ToString(
            System.Globalization.CultureInfo.InvariantCulture
        );

        if (!done)
        {
            ShowNotice(Icons.WarningCircle, Said(said), null);
        }
        else if (accounts.Count == 0)
        {
            ShowNotice(
                Icons.Key,
                PlinthI18N.Get("rorolala_vcs.accounts.none"),
                PlinthI18N.Get("rorolala_vcs.accounts.empty_hint")
            );
        }
        else
        {
            _notice.IsVisible = false;
        }

        foreach (var account in accounts)
        {
            _rows.Children.Add(Row(account));
        }

        Hold(_busy);
    }

    /// <summary>One account's row: what it is, whether it is the one in use, and what may be done about it.</summary>
    /// <param name="account">The account.</param>
    /// <returns>The row.</returns>
    private Control Row(Account account)
    {
        var mark = DockFurniture.Glyph(_host, Icons.Key, PaletteKeys.Faint, 16);

        var name = new TextBlock
        {
            Text = account.Name,
            FontSize = 12.5,
            MaxWidth = 220,
            VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis,
            TextWrapping = TextWrapping.NoWrap,
        };
        name[!TextBlock.ForegroundProperty] = new DynamicResourceExtension(PaletteKeys.Front);

        // The mark of the account in use stands right after its name, where it is read as part of
        // the name rather than as another thing at the row's end.
        var about = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 8,
            VerticalAlignment = VerticalAlignment.Center,
            ClipToBounds = true,
        };
        about.Children.Add(name);

        if (account.Current)
        {
            about.Children.Add(CurrentPill());
        }

        var actions = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 4,
            VerticalAlignment = VerticalAlignment.Center,
        };

        // The account in use wears its Use as the colour of what is settled: the button says which
        // one the work acts as as well as offering to act as it, and choosing it again changes
        // nothing.
        actions.Children.Add(
            Button(
                Icons.CheckCircle,
                "rorolala_vcs.accounts.use",
                () => Use(account.Name),
                chosen: account.Current
            )
        );
        actions.Children.Add(Button(Icons.Export, "rorolala_vcs.accounts.export", () => _ = Export(account.Name)));
        actions.Children.Add(
            Button(Icons.TrashBold, "rorolala_vcs.accounts.remove", () => Ask(account.Name), danger: true)
        );

        var cells = new Grid
        {
            ColumnDefinitions = new ColumnDefinitions("16,*,Auto"),
            ColumnSpacing = 8,
            VerticalAlignment = VerticalAlignment.Center,
        };
        cells.Children.Add(mark);
        Grid.SetColumn(about, 1);
        cells.Children.Add(about);
        Grid.SetColumn(actions, 2);
        cells.Children.Add(actions);

        var row = new Border
        {
            MinHeight = RowHeight,
            Padding = new Thickness(Edge, 3, Trail, 3),
            Background = Brushes.Transparent,
            Child = cells,
        };
        DockFurniture.Hover(row);

        return row;
    }

    /// <summary>The mark of the account the work acts as: a tick and the word, on the colour of what is new.</summary>
    /// <returns>The pill.</returns>
    private Control CurrentPill()
    {
        var words = new TextBlock
        {
            Text = PlinthI18N.Get("rorolala_vcs.accounts.current").ToUpperInvariant(),
            FontSize = 10,
            FontWeight = FontWeight.SemiBold,
            LetterSpacing = 0.5,
            VerticalAlignment = VerticalAlignment.Center,
        };
        words[!TextBlock.ForegroundProperty] = new DynamicResourceExtension(PaletteKeys.Add);

        var pill = new Border
        {
            Height = 20,
            CornerRadius = new CornerRadius(10),
            Padding = new Thickness(6, 0, 8, 0),
            VerticalAlignment = VerticalAlignment.Center,
            Child = new StackPanel
            {
                Orientation = Orientation.Horizontal,
                Spacing = 4,
                VerticalAlignment = VerticalAlignment.Center,
                Children =
                {
                    DockFurniture.Glyph(_host, Icons.CheckCircle, PaletteKeys.Add, 12),
                    words,
                },
            },
        };
        pill[!Border.BackgroundProperty] = new DynamicResourceExtension(PaletteKeys.AddBackground);

        return pill;
    }

    /// <summary>A row's operation as a square button, which the pane holds while any run is going.</summary>
    /// <param name="iconKey">The mark it wears.</param>
    /// <param name="tipKey">What the pointer says.</param>
    /// <param name="command">What pressing it does.</param>
    /// <param name="danger">Whether it is the destructive one.</param>
    /// <param name="chosen">Whether it is the one in force, drawn in the colour of what is settled.</param>
    /// <returns>The button.</returns>
    private Button Button(
        string iconKey,
        string tipKey,
        Action command,
        bool danger = false,
        bool chosen = false
    )
    {
        var button = DockFurniture.Square(_host, iconKey, tipKey, command, danger, chosen);
        _buttons.Add(button);

        return button;
    }

    /// <summary>Opens the bubble a new pair's name is typed in.</summary>
    /// <remarks>
    /// The field is cleared before it is shown, so a name left in it by the last opening is not the one a
    /// reader sees, and the bubble focuses it once its host exists. The selection is set after that focus.
    /// </remarks>
    private void OpenCreate()
    {
        _name.Text = string.Empty;
        _createBubble.Show();

        Dispatcher.UIThread.Post(
            () =>
            {
                _name.SelectionStart = 0;
                _name.SelectionEnd = 0;
            },
            DispatcherPriority.Loaded
        );
    }

    /// <summary>Says the one answer there is in place of the list.</summary>
    /// <param name="iconKey">The mark it wears.</param>
    /// <param name="title">What it says.</param>
    /// <param name="hint">What it says under that, or nothing.</param>
    private void ShowNotice(string iconKey, string title, string? hint)
    {
        _noticeMark.Content = DockFurniture.Glyph(
            _host,
            iconKey,
            PaletteKeys.Muted,
            30
        );
        _noticeTitle.Text = title;
        _noticeHint.Text = hint ?? string.Empty;
        _noticeHint.IsVisible = hint is { Length: > 0 };
        _notice.IsVisible = true;
    }

    /// <summary>Reads the two keys the bubble answers: Enter makes the pair, Escape leaves it.</summary>
    /// <param name="sender">The field.</param>
    /// <param name="pressed">The key.</param>
    private void Named(object? sender, KeyEventArgs pressed)
    {
        // A key the IME is processing belongs to the IME: Enter commits a composition and Escape cancels
        // one, and taking either here would end the bubble instead of the composition.
        if (pressed.Key == Key.ImeProcessed)
        {
            return;
        }

        if (pressed.Key == Key.Enter)
        {
            pressed.Handled = true;

            var name = _name.Text?.Trim() ?? string.Empty;

            _createBubble.Hide();

            if (name.Length > 0)
            {
                Make(name);
            }

            return;
        }

        if (pressed.Key == Key.Escape)
        {
            pressed.Handled = true;
            _createBubble.Hide();
        }
    }

    /// <summary>Makes a pair under the name that was typed, if the name is one an account may have.</summary>
    /// <param name="name">The name typed in the bubble.</param>
    private void Make(string name)
    {
        if (_busy || name.Length == 0)
        {
            return;
        }

        // The two names `rola account` reads as its own words cannot be an account: a pair made under one of
        // them could never be chosen, so it is refused before it is made rather than after.
        if (AccountActions.Forbidden.Contains(name, StringComparer.Ordinal))
        {
            _host.Dialogs.Report(
                new Report(
                    PlinthI18N.Get("rorolala_vcs.accounts.failed_create"),
                    PlinthI18N.Get("rorolala_vcs.accounts.forbidden", name)
                )
            );

            return;
        }

        Hold(true);

        _ = Task.Run(() =>
        {
            var (done, said) = AccountActions.Create(name, Directory());

            On(() =>
            {
                Hold(false);

                if (!done)
                {
                    FailureNotice.Show(
                        _host.Dialogs,
                        _host.Icons,
                        PlinthI18N.Get("rorolala_vcs.accounts.failed_create"),
                        Said(said)
                    );

                    return;
                }

                Refresh();
            });
        });
    }

    /// <summary>Names an account as the one the work acts as.</summary>
    /// <param name="name">The account.</param>
    private void Use(string name)
    {
        if (_busy)
        {
            return;
        }

        Hold(true);

        _ = Task.Run(() =>
        {
            var (done, said) = AccountActions.Use(name, Directory());

            On(() =>
            {
                Hold(false);

                if (!done)
                {
                    FailureNotice.Show(
                        _host.Dialogs,
                        _host.Icons,
                        PlinthI18N.Get("rorolala_vcs.accounts.failed_use"),
                        Said(said)
                    );

                    return;
                }

                Refresh();

                // The account in use is what "mine" means everywhere else: the Ownership column, whether an entry is
                // already here, and which rows the upstream place may name. Choosing another one makes every reading that
                // asked stale, so they are let go of rather than drawn again out of what they hold.
                _host.Files.Touch();
            });
        });
    }

    /// <summary>Asks about taking an account away, and takes it when the answer is yes.</summary>
    /// <remarks>
    /// A pair is the identity the work acts as, and what it proves cannot be got back, a new pair is a new
    /// identity, so it is asked about rather than deleted. The command line has no word for this, so what is
    /// taken away are the two files the pair is: the private key the account is, and the public one beside it.
    /// </remarks>
    /// <param name="name">The account.</param>
    private void Ask(string name) =>
        _host.Dialogs.Show(
            new Dialog(
                PlinthI18N.Get("rorolala_vcs.accounts.remove_title"),
                PlinthI18N.Get("rorolala_vcs.accounts.remove_message", name),
                () => Remove(name)
            )
        );

    // WORKAROUND: `rola` lists and generates keys but removes none, so the pair is deleted here. It can go
    // when the command line owns the removal, which is where the two files and what taking them away means
    // belong.
    /// <summary>Takes an account's pair away, in the place the command line finds it.</summary>
    /// <param name="name">The account.</param>
    private void Remove(string name)
    {
        if (_busy)
        {
            return;
        }

        Hold(true);

        _ = Task.Run(() =>
        {
            var (done, paths, said) = AccountActions.Paths(secret: true, Directory());

            var found = done
                ? paths.FirstOrDefault(path => string.Equals(AccountActions.Named(path), name, StringComparison.Ordinal))
                : null;

            if (!done)
            {
                On(() =>
                {
                    Hold(false);
                    FailureNotice.Show(
                        _host.Dialogs,
                        _host.Icons,
                        PlinthI18N.Get("rorolala_vcs.accounts.failed_remove"),
                        Said(said)
                    );
                });

                return;
            }

            if (found is null)
            {
                On(() =>
                {
                    Hold(false);
                    _host.Dialogs.Report(new Report(PlinthI18N.Get("rorolala_vcs.accounts.failed_remove"), PlinthI18N.Get("rorolala_vcs.accounts.no_key", name)));
                });

                return;
            }

            var public_ = Path.ChangeExtension(found, "pub");

            try
            {
                File.Delete(found);

                if (File.Exists(public_))
                {
                    File.Delete(public_);
                }
            }
            catch (Exception error) when (error is not OutOfMemoryException)
            {
                _log.Warn($"the key of `{name}` could not be removed: {error.Message}");

                On(() =>
                {
                    Hold(false);
                    _host.Dialogs.Report(new Report(PlinthI18N.Get("rorolala_vcs.accounts.failed_remove"), error.Message));
                });

                return;
            }

            On(() =>
            {
                Hold(false);
                Refresh();
            });
        });
    }

    /// <summary>
    /// Saves an account's public key where the user says, through the platform's own picker.
    /// </summary>
    /// <remarks>
    /// The picker is the platform's, reached through the window this dock is in. A platform that offers none,
    /// a headless one, or one with no desktop portal, is answered with a report rather than with a second
    /// picker of this plugin's own: what to save and where is the host's to ask, and a plugin with a window of
    /// its own would be one the reader has to be told about twice.
    /// </remarks>
    /// <param name="name">The account whose public key is saved.</param>
    /// <returns>What the run came to, which nothing reads.</returns>
    private async Task Export(string name)
    {
        if (_busy)
        {
            return;
        }

        if (TopLevel.GetTopLevel(this)?.StorageProvider is not { } picker)
        {
            _host.Dialogs.Report(
                new Report(PlinthI18N.Get("rorolala_vcs.accounts.failed_export"), PlinthI18N.Get("rorolala_vcs.accounts.no_picker"))
            );

            return;
        }

        Hold(true);

        var (done, paths, said) = await Task.Run(() => AccountActions.Paths(secret: false, Directory()));

        var found = done
            ? paths.FirstOrDefault(path => string.Equals(AccountActions.Named(path), name, StringComparison.Ordinal))
            : null;

        if (!done || found is null)
        {
            Hold(false);

            if (!done)
            {
                FailureNotice.Show(
                    _host.Dialogs,
                    _host.Icons,
                    PlinthI18N.Get("rorolala_vcs.accounts.failed_export"),
                    Said(said)
                );
            }
            else
            {
                _host.Dialogs.Report(
                    new Report(
                        PlinthI18N.Get("rorolala_vcs.accounts.failed_export"),
                        PlinthI18N.Get("rorolala_vcs.accounts.no_key", name)
                    )
                );
            }

            return;
        }

        try
        {
            var chosen = await picker.SaveFilePickerAsync(
                new FilePickerSaveOptions
                {
                    Title = PlinthI18N.Get("rorolala_vcs.accounts.export_title"),
                    SuggestedFileName = name + ".pub",
                }
            );

            if (chosen is null)
            {
                Hold(false);
                return;
            }

            await using (var write = await chosen.OpenWriteAsync())
            {
                if (write.CanSeek)
                {
                    write.SetLength(0);
                }

                await using var read = File.OpenRead(found);
                await read.CopyToAsync(write);
            }
        }
        catch (Exception error) when (error is not OutOfMemoryException)
        {
            _log.Warn($"the public key of `{name}` could not be saved: {error.Message}");

            Hold(false);

            _host.Dialogs.Report(
                new Report(PlinthI18N.Get("rorolala_vcs.accounts.failed_export"), error.Message)
            );

            return;
        }

        Hold(false);
    }

    /// <summary>Holds the pane's buttons, or lets them answer again.</summary>
    /// <param name="busy">Whether a run is going.</param>
    private void Hold(bool busy)
    {
        _busy = busy;

        foreach (var button in _buttons)
        {
            button.IsEnabled = !busy;
        }

        _name.IsEnabled = !busy;
    }

    /// <summary>Where the runs are made, which is the base the browser is rooted at.</summary>
    /// <remarks>
    /// The scopes a key is looked for in follow the run's directory, a Workspace's keys and the Vault's come
    /// first, so a run made where the work is lists what a run of the command line there would.
    /// </remarks>
    /// <returns>The directory to run in.</returns>
    private static string Directory() =>
        BaseDirectory.Current is { Length: > 0 } at ? at : Environment.CurrentDirectory;

    /// <summary>What to say when a run failed, which is the command's own words or why there were none.</summary>
    /// <param name="said">What the command said.</param>
    /// <returns>The message to show.</returns>
    private static string Said(string said) =>
        said is { Length: > 0 } ? said : PlinthI18N.Get("rorolala_vcs.accounts.no_program");

    /// <summary>Runs something on the window's thread, wherever it was called from.</summary>
    /// <param name="said">What to do.</param>
    private static void On(Action said) => Dispatcher.UIThread.Post(said);
}
