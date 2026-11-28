using FileSystemPlugin;
using RorolalaDesktop.Contract;
using FileSystem = global::FileSystemPlugin.FileSystemPlugin;

namespace RorolalaVCSPlugin;

/// <summary>
/// The Rorolala plugin: it offers Rorolala's own file operations to the File System plugin, and shows
/// the work through docks of its own.
/// </summary>
/// <remarks>
/// What it contributes to the browser is a preset, the <c>rola fs-ops</c> commands, and what it adds
/// beside it is the views of the work: Overview, Workspace, Version Graph and Accounts. Both are reached by
/// depending on the File System plugin: the reference is what lets it name
/// <see cref="FileOperationPresets"/>, and the manifest's dependency is what has the host start this one
/// after it. A plugin of its own rather than a part of the browser, because Rorolala's operations and
/// what Rorolala works on are the version control system's to offer, not the file manager's.
/// </remarks>
public sealed class RorolalaVCSPlugin : IRolaPlugin
{
    /// <inheritdoc />
    public PluginManifest Manifest { get; } =
        new(
            new PluginId("rorolala.vcs"),
            "rorolala_vcs.name",
            typeof(IRolaPlugin).Assembly.GetName().Version ?? new Version(0, 0),
            [new PluginId(FileSystem.Identity)]
        );

    /// <inheritdoc />
    public void Initialize(IPluginHost host)
    {
        ArgumentNullException.ThrowIfNull(host);

        host.I18n.RegisterDirectory(Translations());
        FileOperationPresets.Add(new RorolalaOperations());

        // What a tree is marked with: its own hue, read from the id it keeps in its mark. The File System
        // plugin lays the mark on the tree's row and everything under it, and this plugin is where the rule
        // belongs, since what a tree is is Rorolala's to say. The park on its folder icon is the same answer,
        // read from the same id.
        var treeColours = new RolaTreeColours();

        EntryColourProviders.Register(treeColours);
        EntryMarkProviders.Register(new RolaTreeIcon(treeColours));

        // What a state is coloured is the look's semantic answer rather than this plugin's four settings: the
        // set is stated apart for the light and dark variants in the Core theme, so a colour is read from the
        // look in force as the marks are drawn.
        RorolalaColours.Bind(host.Palette);

        // The folder a listing makes can be made a tree instead, which is this plugin's answer rather than
        // the file system's: the mark and the rules that make one are Rorolala's, and the file system only
        // offers the kind.
        RorolalaTreeCreate.Declare(host);

        // A badge and a state dot are built from a colour value, so replacing the look's resources does not
        // recolour them on its own. The file system redraw is what asks the views for their marks again without
        // reading a directory: what changed is the answer a mark is drawn from, not the work on disk.
        host.ThemeChanged += (_, _) => host.Files.Redraw();

        // And what a sync carries, which is the same kind of answer: the command line takes a sync apart into
        // the index, the Layout and the storage, and which of the three a run is to carry is the user's, so the
        // strip beside the Overview reads what these settings say and the warning before a run is read from it.
        SyncSettings.Declare(host.Config);

        // And what the work holds: the Ownership column of a directory listing, and the badge a
        // locked tile wears. It is this plugin's to answer rather than the File System plugin's,
        // because who holds an entry is Rorolala's question and the answer comes through the C ABI.
        // The same set of status readings is handed on to the docks: the Version Graph reads a file's
        // edit from it, and a reading shared is a reading not made twice.
        var statuses = new StatusReadings(host.Log, host.Files);

        // What each tree stands as, for the columns and badges a path inside one has, read once per tree
        // rather than once per row and refreshed with the rest when the files may have changed.
        var trees = new TreeReadings(host.Log, host.Files);

        // What the Vault's copy says about the entries of a directory, read once for everything that asks: the Ownership
        // column, the badges, and what an entry's menu offers. One set rather than each asking for itself, and every
        // answer read off the window's thread (see OwnershipReadings).
        var ownership = new OwnershipReadings(host.Log, host.Files);

        // A change another program makes is said per directory, and each reading is kept per directory too, so only
        // what the change can sour is let go of: a reading of another directory is not made wrong by it, and asking
        // every directory on screen to be read again would cost what watching one was meant to save.
        host.Files.ChangedIn += statuses.Forget;
        host.Files.ChangedIn += trees.Forget;
        host.Files.ChangedIn += ownership.Forget;

        // This plugin's own runs say that the files may have changed without naming a directory, because a
        // Layout write moves a version pointer anywhere in the work: what a retrack, a track or an align
        // settles is a path the run was not asked about, so every reading is let go of rather than the one
        // under the run's own directory. A drawing that kept a reading from before the run would show the
        // work as it stood, which is a version that seems not to have moved.
        host.Files.Changed += statuses.Forget;
        host.Files.Changed += trees.Forget;
        host.Files.Changed += ownership.Forget;

        RorolalaLocks.Declare(host, statuses, ownership, trees);
        RorolalaTreeColumns.Declare(trees);

        // And what the browser leaves out: the entries a Workspace's ignore rules govern. The rules are
        // Rorolala's, kept in its data directory, fetched from the Vaults, matched by the native
        // loader, so the provider is this plugin's contribution to the File System plugin's hiding
        // rules rather than something that plugin decides by itself.
        HideRegistry.Register(new RolaIgnored());

        // What every command this plugin runs reports itself to: a card per command down the Overview, drawn by
        // whoever reached for the command (the strip, an entry's menu) and read by the Overview's panel.
        // What every command this plugin runs reports itself to: the host's own stack, drawn by whichever window
        // is open. The same one is handed to the docks, so a run begun from a menu reaches the window that started
        // it and every other window as well.
        var hub = host.Progress;

        // One sync and one fetch between the two views of the work: a fetch brings the copy both read, and a
        // sync carries it, so two docks each holding their own would be two runs of the same thing. The graph
        // asks for a fetch when its own Refresh is pressed, and a carried sync is followed by one.
        var fetch = new VaultFetch(host, hub);
        fetch.Start();
        var watch = new SyncWatcher(host, host.Log, hub, fetch);

        // And what the work is looked at through: the docks, which are this plugin's own windows
        // rather than anything the File System plugin is asked for. What they will hold is Rorolala's,
        // while the base directory they are read against is that plugin's, which is why the two are one
        // plugin depending on another (see RorolalaDocks). The reading of each tree is shared with the
        // columns, so a listing and the Tree dock read the same answer.
        RorolalaDocks.Declare(host, Manifest.Id, hub, statuses, trees, watch, fetch);

        // What an entry's menu offers about who holds it: the two ownership commands, plain and forced, each of
        // which reports itself to the hub while it goes.
        OwnershipActions.Declare(host, hub, ownership, fetch);

        // And what a single file asks before the Desktop opens it: whether another account holds it, or
        // whether nobody does, and the hold that would make it the reader's to edit. The question is put
        // through the host's dialogs and the hold through the writer, so this registers the one check that
        // knows when to ask, not a second answer to what holding means.
        host.OpenHooks.Add(
            new OwnershipOpenHook(
                new RolaOwnershipLookup(host.Log),
                new WriterOwnershipHold(host, hub, fetch),
                host.Dialogs,
                host.Log
            )
        );

        // What a file inside a tree offers: the tree's recorded version and its staging area, which are
        // the two structures a tree's file can be put back to.
        TreeRestoreActions.Declare(host, hub);

        // And the work's upstream, which is not a dock of its own: it is a place the browser opens by address, read by
        // the very same listing a directory is. Declaring it is registering the prefix it answers for, the way into it
        // from the work's own menus, and what a drag of its entries means when it is let go on a directory.
        UpstreamPlace.Declare(host, hub, fetch);
    }

    /// <summary>
    /// The directory this plugin's translations sit in, beside its assembly.
    /// </summary>
    /// <remarks>
    /// Namespaced by the plugin's identity, as the File System plugin's are: every plugin's files are
    /// laid out under one <c>plugins/</c> directory, and a directory two plugins named would be one set
    /// of nodes, read once.
    /// </remarks>
    private static string Translations() =>
        Path.Combine(
            Path.GetDirectoryName(typeof(RorolalaVCSPlugin).Assembly.Location)!,
            "i18n",
            "rorolala_vcs"
        );
}
