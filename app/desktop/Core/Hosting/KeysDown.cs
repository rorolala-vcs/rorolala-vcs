using Avalonia.Input;

namespace RorolalaDesktop.Hosting;

/// <summary>
/// Which keys are down in the window the user is working in.
/// </summary>
/// <remarks>
/// A question is a window of the toolkit's that disables the window it is put over. The Wayland backend stops
/// reading a disabled window's keyboard, and its key repeat keeps dispatching into that window anyway, so the
/// release that would have stopped the repeat is read by nobody: a key held when a question opens repeats for
/// as long as the question is up, and goes on repeating after it closes. A question put from that repeat is
/// put again, and closing it only starts the next one (Avalonia issues 22060 and 21947).
/// <para>
/// The host asks nothing while a key is down, so what a held key asks for waits for the release, which arrives
/// before any question has taken the keyboard away. The record is the host's rather than a window's because a
/// key belongs to the keyboard rather than to the window that happens to have it, and a window that goes away
/// with a key still down must not keep that key down for the rest of the run.
/// </para>
/// </remarks>
internal sealed class KeysDown
{
    // WORKAROUND: a key held when a modal window opens is repeated by the toolkit for as long as that window
    // is up, because the release is read by a window that is disabled and dropped. What is here and the wait
    // in `Dialogs` are the host's answer: nothing is asked until the keys are up. It can go when the toolkit
    // stops repeating into a disabled window, or delivers the release through it.

    /// <summary>How long a key seen going down with no release after it is taken to be down.</summary>
    /// <remarks>
    /// A release is lost when the toolkit closes a window on the key that closed it: the window behind is read
    /// again with that press, and nothing follows it. Without a bound, one such press would keep every
    /// question waiting for the rest of the run. A key a person is holding on purpose repeats, and a repeat is
    /// a press, so a held key keeps this fresh and is not let go of early.
    /// </remarks>
    private static readonly TimeSpan Longest = TimeSpan.FromMilliseconds(600);

    /// <summary>How long a key is taken to be down, which a test shortens rather than waits out.</summary>
    private readonly TimeSpan _longest;

    /// <summary>When each key was last seen going down, in the milliseconds the process has run.</summary>
    private readonly Dictionary<Key, long> _down = [];

    /// <summary>Makes the record with the hold a key that is not released is taken for.</summary>
    public KeysDown()
        : this(Longest) { }

    /// <summary>Makes the record, taking a key that is not released to be down for the span given.</summary>
    /// <param name="longest">How long such a key is taken to be down for.</param>
    internal KeysDown(TimeSpan longest)
    {
        _longest = longest;
    }

    /// <summary>Raised when the last key held is released.</summary>
    public event EventHandler? Released;

    /// <summary>Whether a key is down.</summary>
    public bool Held =>
        _down.Any(held => held.Value + (long)_longest.TotalMilliseconds > Now());

    /// <summary>Records a key going down, and says the key is down again if it is a repeat.</summary>
    /// <remarks>
    /// A modifier is left out. The toolkit does not repeat one, so it cannot be the key that asks a question
    /// again, and a hand holding one while it clicks is in the middle of a selection rather than about to
    /// let go: waiting for it would delay a question the user asked for.
    /// </remarks>
    /// <param name="key">The key.</param>
    public void Down(Key key)
    {
        if (Repeats(key))
        {
            _down[key] = Now();
        }
    }

    /// <summary>Records a key coming up, and says the keyboard is free once the last one has.</summary>
    /// <param name="key">The key.</param>
    public void Up(Key key)
    {
        if (!_down.Remove(key) || Held)
        {
            return;
        }

        // Everything left has aged out rather than been released, so it is forgotten here: the wait is over,
        // and what is waiting for it is told once.
        _down.Clear();
        Released?.Invoke(this, EventArgs.Empty);
    }

    /// <summary>Forgets every key, which is what a window losing the keyboard comes to.</summary>
    /// <remarks>
    /// The release of a key pressed in a window that has lost the keyboard is delivered to the window that has
    /// it, so a record kept here would never hear it. Losing the keyboard is also what stops the toolkit
    /// reading those keys at all, so nothing is left repeating.
    /// </remarks>
    public void Clear()
    {
        if (_down.Count == 0)
        {
            return;
        }

        _down.Clear();
        Released?.Invoke(this, EventArgs.Empty);
    }

    /// <summary>The milliseconds the process has run, which is what a hold is measured in.</summary>
    private static long Now() => Environment.TickCount64;

    /// <summary>Whether a key is one the toolkit repeats when it is held.</summary>
    /// <remarks>Modifiers are not, which is the list the toolkit itself keeps.</remarks>
    /// <param name="key">The key.</param>
    /// <returns>Whether holding it repeats it.</returns>
    private static bool Repeats(Key key) =>
        key
            is not (
                Key.LeftShift
                or Key.RightShift
                or Key.LeftCtrl
                or Key.RightCtrl
                or Key.LeftAlt
                or Key.RightAlt
                or Key.LWin
                or Key.RWin
            );
}
