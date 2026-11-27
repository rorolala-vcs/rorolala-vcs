using RorolalaDesktop.Configuration;
using RorolalaDesktop.Contract;
using RorolalaDesktop.Docking;
using RorolalaDesktop.Logging;
using RorolalaDesktop.Notifications;
using RorolalaDesktop.Previews;
using RorolalaDesktop.Progress;
using RorolalaDesktop.Theming;
// The one Avalonia type named here is aliased rather than taken wholesale: `Avalonia.Controls`
// carries a `MenuItem` of its own, and the menu items this file registers are the contract's.
using WindowIcon = Avalonia.Controls.WindowIcon;

namespace RorolalaDesktop.Hosting;

/// <summary>
/// Everything the host holds, shared by every plugin and handed to each one.
/// </summary>
/// <remarks>
/// The registries are one set with an owner on each entry, rather than one set per plugin: that is
/// what lets items from different plugins be ordered against each other by load order rather than
/// being gathered plugin by plugin.
/// </remarks>
internal sealed class HostServices
{
    /// <summary>The runs every window shows, in the order they began.</summary>
    public required ProgressHub Progress { get; init; }

    /// <summary>The previews a view may ask for, and where a plugin adds its renderer.</summary>
    public required PreviewService Previews { get; init; }

    /// <summary>The host's one log.</summary>
    public required LogService Log { get; init; }

    /// <summary>Notifications the user must act on, shown once there is a window.</summary>
    public required PopupService Popups { get; init; }

    /// <summary>The notifications waiting to be shown in the main window's stack.</summary>
    public required NotificationCenter Notifications { get; init; }

    /// <summary>The host's translations.</summary>
    public required I18nService I18n { get; init; }

    /// <summary>
    /// The picture the program is known by, made once and handed to every window.
    /// </summary>
    /// <remarks>
    /// It is the host's rather than a window's because a plugin's own windows are drawn with it too,
    /// and it is handed over rather than read by each: one file is decoded once, however many windows
    /// come to be drawn with the result.
    /// </remarks>
    public required WindowIcon? ProgramIcon { get; init; }

    /// <summary>
    /// How the program looks, and what the preference panel changes about it.
    /// </summary>
    /// <remarks>
    /// It is the host's rather than the window's because a colour is changed from the preference dock,
    /// which is opened long after the window, and the change has to reach every control rather than the
    /// dock it was made in.
    /// </remarks>
    public required ThemeService Theme { get; init; }

    /// <summary>
    /// The colours in force, which is what a plugin draws itself with.
    /// </summary>
    /// <remarks>
    /// The same palette the theme service answers from, held here rather than reached through the
    /// service so that what a plugin is handed is the interface and never the machinery behind it.
    /// </remarks>
    public required IPalette Palette { get; init; }

    /// <summary>How the program moves, which a plugin draws its own surfaces with.</summary>
    /// <remarks>One instance, because the service is a view over the program's one statement of its motion.</remarks>
    public IMotion Motion { get; } = new MotionService();

    /// <summary>The user's preferences.</summary>
    public required PreferenceConfiguration Preference { get; init; }

    /// <summary>What every owner declared as settable, and what each declaration is worth.</summary>
    /// <remarks>
    /// It is the host's rather than a plugin's: the kernel declares into it before any plugin is started, and
    /// the preference panel reads all of it at once.
    /// </remarks>
    public required SettingRegistry Settings { get; init; }

    /// <summary>The window the shell's own commands act on.</summary>
    public required Shell Shell { get; init; }

    /// <summary>Which keys are down, which is what a question put from a key waits for.</summary>
    public required KeysDown Keys { get; init; }

    /// <summary>The top-level menus and their items.</summary>
    public required MenuRegistry Menu { get; init; }

    /// <summary>The context-menu items.</summary>
    public required ContextMenuRegistry ContextMenus { get; init; }

    /// <summary>The items added to the menus a dock's own chrome opens.</summary>
    public required DockMenuRegistry DockMenus { get; init; }

    /// <summary>
    /// The host's windows: the main one, and the ones docks were moved into.
    /// </summary>
    /// <remarks>
    /// The windows are the host's rather than a control's because they outlive every control that draws
    /// in them, the main window included: it can be closed and opened again while the program goes on.
    /// </remarks>
    public required DockWindows Windows { get; init; }

    /// <summary>The navigation buttons.</summary>
    public required NavigationRegistry Navigation { get; init; }

    /// <summary>The dock registrations and the docks that are open.</summary>
    public required Docking.DockManager Docks { get; init; }

    /// <summary>The five layout slots, and which of them the window is working in.</summary>
    public required UiLayouts Layouts { get; init; }

    /// <summary>The arrangement on screen now, as it is written to the slot in force.</summary>
    /// <remarks>
    /// The docks and the windows of docks' own are one arrangement, even though two services hold them: a
    /// layout restored without its windows is a different arrangement from the one the user left.
    /// </remarks>
    /// <returns>What to save.</returns>
    public DockLayout SnapshotLayout()
    {
        var layout = Docks.Snapshot();
        layout.Windows = [.. Windows.SnapshotWindows()];

        return layout;
    }

    /// <summary>The open hooks.</summary>
    public required OpenHookRegistry OpenHooks { get; init; }

    /// <summary>The pipeline an open passes through, which is what a plugin that opens a file asks.</summary>
    public required IOpenPipeline OpenPipeline { get; init; }

    /// <summary>The icon badge providers.</summary>
    public required IconBadgeRegistry IconBadges { get; init; }

    /// <summary>The other kinds of folder a menu may make, offered by the plugins that know them.</summary>
    public FolderVariants FolderVariants { get; } = new();

    /// <summary>The pictures plugins contribute, which is what an <c>IconKey</c> is answered from.</summary>
    public required IconLibrary Icons { get; init; }

    /// <summary>The places plugins answer for, which is what an address's prefix is answered from.</summary>
    public required LogicalViewRegistry LogicalViews { get; init; }

    /// <summary>What plugins take a place's entry dropped on a directory for.</summary>
    public required DropTargetRegistry Drops { get; init; }

    /// <summary>What a plugin says when the files may have changed.</summary>
    public required FileChanges FileChanges { get; init; }

    /// <summary>Questions put to the user over the host's windows.</summary>
    public required Dialogs Dialogs { get; init; }

    /// <summary>The host as one plugin sees it.</summary>
    /// <param name="id">The plugin's identity.</param>
    /// <param name="position">The plugin's place in the load order.</param>
    /// <returns>A host for that plugin.</returns>
    public PluginHost For(PluginId id, int position) => new(this, id, position);
}

/// <summary>
/// The host as one plugin sees it, and the registries that plugin may add to.
/// </summary>
/// <remarks>
/// One instance per plugin, remembering which plugin that is, so everything registered through it
/// is attributed: menu and dock items sort against other plugins' by load order, and a failure
/// names the plugin it came from rather than the host as a whole.
/// </remarks>
internal sealed class PluginHost
    : IPluginHost,
        IMenuRegistry,
        IContextMenuRegistry,
        IDockMenuRegistry,
        ILogicalViewRegistry,
        IDropTargetRegistry,
        INavigationRegistry,
        IDockRegistry,
        IOpenHookRegistry,
        IIconBadgeRegistry
{
    /// <summary>Everything the host holds.</summary>
    private readonly HostServices _services;

    /// <summary>The plugin this host is for.</summary>
    private readonly PluginId _id;

    /// <summary>The plugin's place in the load order.</summary>
    private readonly int _position;

    /// <summary>Makes the host one plugin sees.</summary>
    /// <param name="services">Everything the host holds.</param>
    /// <param name="id">The plugin's identity.</param>
    /// <param name="position">The plugin's place in the load order.</param>
    public PluginHost(HostServices services, PluginId id, int position)
    {
        _services = services;
        _id = id;
        _position = position;
        Log = services.Log.For(id.Value);
        Config = new PluginConfigView(services.Settings, id);
        Cache = new PluginCache(id);
    }

    /// <inheritdoc />
    public ILog Log { get; }

    /// <inheritdoc />
    public IProgressHub Progress => _services.Progress;

    /// <inheritdoc />
    public IPreviewService Previews => _services.Previews;

    /// <inheritdoc />
    public IPreviewRegistry PreviewSources => _services.Previews;

    /// <inheritdoc />
    public II18n I18n => _services.I18n;

    /// <inheritdoc />
    public IPluginConfig Config { get; }

    /// <inheritdoc />
    public ICache Cache { get; }

    /// <inheritdoc />
    public IMenuRegistry Menu => this;

    /// <inheritdoc />
    public IContextMenuRegistry ContextMenus => this;

    /// <inheritdoc />
    public INavigationRegistry Navigation => this;

    /// <inheritdoc />
    public IDockRegistry Docks => this;

    /// <inheritdoc />
    public IDockFocus Focus => _services.Docks.Focus;

    /// <inheritdoc />
    public IDockMenuRegistry DockMenus => this;

    /// <inheritdoc />
    public IWindows Windows => _services.Windows;

    /// <inheritdoc />
    public IOpenHookRegistry OpenHooks => this;

    /// <inheritdoc />
    public IOpenPipeline OpenPipeline => _services.OpenPipeline;

    /// <inheritdoc />
    public IIconBadgeRegistry IconBadges => this;

    /// <inheritdoc />
    public IFolderVariants FolderVariants => _services.FolderVariants;

    /// <inheritdoc />
    public IIconLibrary Icons => _services.Icons;

    /// <inheritdoc />
    public ILogicalViewRegistry LogicalViews => this;

    /// <inheritdoc />
    public IDropTargetRegistry Drops => this;

    /// <inheritdoc />
    public IDialogs Dialogs => _services.Dialogs;

    /// <inheritdoc />
    public IFileChanges Files => _services.FileChanges;

    /// <inheritdoc />
    public WindowIcon? ProgramIcon => _services.ProgramIcon;

    /// <inheritdoc />
    public IPalette Palette => _services.Palette;

    /// <inheritdoc />
    public IMotion Motion => _services.Motion;

    /// <inheritdoc />
    public event EventHandler? ThemeChanged
    {
        add => _services.Theme.Settled += value;
        remove => _services.Theme.Settled -= value;
    }

    /// <inheritdoc />
    void IMenuRegistry.AddTopLevel(string labelKey, int order, string? iconKey) =>
        _services.Menu.AddTopLevel(_id, _position, labelKey, order, iconKey);

    /// <inheritdoc />
    void IMenuRegistry.AddItem(string menuPath, MenuItem item) =>
        _services.Menu.AddItem(_id, _position, menuPath, item);

    /// <inheritdoc />
    void IContextMenuRegistry.Add(ContextMenuTarget target, ContextMenuItem item) =>
        _services.ContextMenus.Add(_id, _position, target, item);

    /// <inheritdoc />
    IReadOnlyList<ContextMenuItem> IContextMenuRegistry.Items(ContextMenuTarget target) =>
        _services.ContextMenus.Items(target);

    /// <inheritdoc />
    void ILogicalViewRegistry.Register(string scheme, ILogicalViewProvider provider) =>
        _services.LogicalViews.Add(_id, _position, scheme, provider);

    /// <inheritdoc />
    ILogicalViewProvider? ILogicalViewRegistry.Find(string scheme) => _services.LogicalViews.Find(scheme);

    /// <inheritdoc />
    IReadOnlyList<string> ILogicalViewRegistry.Schemes => _services.LogicalViews.Schemes;

    /// <inheritdoc />
    void IDropTargetRegistry.Add(IDropTarget target) =>
        _services.Drops.Add(_id, _position, target);

    /// <inheritdoc />
    IReadOnlyList<IDropTarget> IDropTargetRegistry.Items => _services.Drops.Items;

    /// <inheritdoc />
    void INavigationRegistry.Add(NavigationButton button) =>
        _services.Navigation.Add(_id, _position, button);

    /// <inheritdoc />
    void IDockRegistry.Register(DockRegistration registration) =>
        _services.Docks.Register(registration);

    /// <inheritdoc />
    void IDockMenuRegistry.Add(DockMenuTarget target, DockMenuItem item) =>
        _services.DockMenus.Add(_id, _position, target, item);

    /// <inheritdoc />
    IReadOnlyList<ContextMenuItem> IDockMenuRegistry.Items(
        DockMenuTarget target,
        string dockNameId
    ) => _services.DockMenus.Items(target, dockNameId);

    /// <inheritdoc />
    void IOpenHookRegistry.Add(IOpenHook hook) => _services.OpenHooks.Add(_id, _position, hook);

    /// <inheritdoc />
    void IIconBadgeRegistry.Add(IIconBadgeProvider provider) =>
        _services.IconBadges.Add(_id, _position, provider);
}

/// <summary>The other kinds of folder a menu may make.</summary>
/// <remarks>
/// Registration is by plugin load order, which is what makes the plain folder the file system draws itself
/// come before anything a plugin adds: the reader sees the ordinary answer first and the specialised one
/// beside it.
/// </remarks>
internal sealed class FolderVariants : IFolderVariants
{
    /// <summary>The kinds registered, in the order they are offered.</summary>
    private readonly List<FolderVariant> _variants = [];

    /// <inheritdoc />
    public void Add(FolderVariant variant)
    {
        ArgumentNullException.ThrowIfNull(variant);

        _variants.Add(variant);
    }

    /// <inheritdoc />
    public IReadOnlyList<FolderVariant> All() => _variants;
}
/// <summary>
/// One plugin's cache directory, made when it is first asked for.
/// </summary>
/// <remarks>
/// The directory is made lazily because a plugin that keeps nothing should leave nothing behind, and it
/// is made on the thread that asks: a plugin asks while it is being initialized or while a view is drawn,
/// and a directory made on either is a directory the next run finds.
/// </remarks>
internal sealed class PluginCache : ICache
{
    /// <summary>Where this plugin's files stand.</summary>
    private readonly string _directory;

    /// <summary>Makes the directory of one plugin.</summary>
    /// <param name="id">The plugin's identity, which names its directory.</param>
    public PluginCache(PluginId id)
    {
        // No null check: an identity is a value, so there is no null to check for, and the analyzer
        // says so (CA2264) rather than leaving a check that cannot fail in the way it looks like it
        // might.
        _directory = Path.Combine(ConfigPaths.Cache, id.Value);
    }

    /// <inheritdoc />
    public string Directory
    {
        get
        {
            _ = System.IO.Directory.CreateDirectory(_directory);

            return _directory;
        }
    }
}
