using RolaSharp;
using RolaSharp.Write;
using Plinth.I18n;

namespace RorolalaVCSPlugin;

/// <summary>
/// Moving a path within one Layout: what a move within a place is, through the writer the command line uses.
/// </summary>
/// <remarks>
/// What a move here changes is the Layout's own record of where its entries are, and nothing else: the content stays
/// where it is, and no file on disk moves. Locating an entry is moving it out of <c>@/new/</c>, and deprecating one is
/// moving it under <c>@/removed/</c>, which is why a place's tree can offer both by dragging.
/// <para>
/// The Layout is named rather than left to be resolved, because what the place shows is the one the address names: a run
/// without the name would move a path of the Layout being worked in, which is a different write to a different file. A
/// Vault's own Layout is named by the Vault it belongs to; one of the Workspace's by its name alone.
/// </para>
/// <para>
/// A Layout of the Workspace's own is moved by <see cref="LayoutWriter.MovePath"/>, over the Workspace and the Layout
/// the caller names. A fetched copy of a Vault's Layout is not a place to work: the Vault itself makes the move, and the
/// copy follows what it agreed to, which is <see cref="LayoutWriter.MoveFetched"/>.
/// </para>
/// </remarks>
internal static class LayoutPathMoveCommand
{
    /// <summary>Moves a path through the writer, answering whether it ended well and what it said.</summary>
    /// <remarks>
    /// The writer opens the Workspace itself, so a move of the Layout being worked in needs nothing of the command line
    /// and nothing of the program the window was opened by. Run off the window's thread: the Layout is read and written,
    /// which is disk work.
    /// </remarks>
    /// <param name="directory">Where the work is rooted, and where the run is made.</param>
    /// <param name="layout">
    /// The Layout of the Workspace's own to move in, as the command line names it, or nothing for the one being worked
    /// in or for a Vault's copy.
    /// </param>
    /// <param name="vault">
    /// The Vault whose own Layout is changed, or nothing for a Layout of the Workspace's.
    /// </param>
    /// <param name="from">The path it is at.</param>
    /// <param name="to">The path it is to be at.</param>
    /// <returns>Whether it ended well, and what to say when it did not.</returns>
    public static (bool Done, string Said) Move(
        string directory,
        string? layout,
        string? vault,
        string from,
        string to
    )
    {
        ArgumentNullException.ThrowIfNull(directory);
        ArgumentNullException.ThrowIfNull(from);
        ArgumentNullException.ThrowIfNull(to);

        try
        {
            using var workspace = WorkspaceScope.Open(directory);
            workspace.Read();

            // A Layout the caller names is opened by that name; one it does not is the one being worked in, which is
            // what the writer reads from the Workspace's own scope.
            var target = vault is { Length: > 0 }
                ? new LayoutScope(workspace.Root.FullName, vault: vault)
                : layout is { Length: > 0 }
                    ? new LayoutScope(workspace.Root.FullName, layout)
                    : (LayoutScope)workspace.Layout;

            // A Vault's copy is changed by the Vault it belongs to; every other Layout is changed in place.
            if (vault is { Length: > 0 })
            {
                new LayoutWriter(target).MoveFetched(vault, from, to);
            }
            else
            {
                new LayoutWriter(target).MovePath(from, to);
            }

            return (true, string.Empty);
        }
        catch (RolaWriteError error)
        {
            return (false, Sync.Told(error));
        }
        catch (RolaReadError error)
            when (error.Kind is RolaReadErrorKind.NoWorkspace or RolaReadErrorKind.Unavailable)
        {
            return (false, PlinthI18N.Get("rorolala_vcs.not_a_workspace"));
        }
        catch (Exception error) when (error is not OutOfMemoryException)
        {
            return (false, error.Message);
        }
    }
}
