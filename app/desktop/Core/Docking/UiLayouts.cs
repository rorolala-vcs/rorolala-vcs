using System.Text.Json;
using System.Text.Json.Serialization;
using RorolalaDesktop.Configuration;
using RorolalaDesktop.Hosting;
using RorolalaDesktop.Logging;

namespace RorolalaDesktop.Docking;

/// <summary>
/// The five dock layouts the title row offers, and which of them the window is working in.
/// </summary>
/// <remarks>
/// A layout is a file per slot, written when the arrangement changes rather than when a slot is chosen: the
/// slot an arrangement is made in is the one that receives it, so a slot with no file is a slot nobody has
/// arranged yet, and it stays absent until the arrangement it opened with is changed or the program closes.
/// <para>
/// The slot in force is a setting of its own, apart from the five, because it is read before any arrangement
/// is and a missing one has an answer rather than a file: a fresh install works in the first slot.
/// </para>
/// <para>
/// Writes are suspended while a switch is in progress. Closing the windows of the outgoing layout and opening
/// the incoming one pass through the same dock manager a hand does, and a save taken partway through would
/// write half of each arrangement into one of the two files.
/// </para>
/// </remarks>
internal sealed class UiLayouts
{
    /// <summary>How many slots the title row offers.</summary>
    public const int Slots = 5;

    /// <summary>How a layout setting is written.</summary>
    /// <remarks>Indented, because a person may read which slot is in force while working something out.</remarks>
    private static readonly JsonSerializerOptions Writing = new() { WriteIndented = true };

    /// <summary>The host's log.</summary>
    private readonly LogService _log;

    /// <summary>How many callers have asked writes to be held, which a switch is one of.</summary>
    private int _quiet;

    /// <summary>Reads which slot was in force when the last run ended.</summary>
    /// <param name="log">The host's log.</param>
    public UiLayouts(LogService log)
    {
        ArgumentNullException.ThrowIfNull(log);

        _log = log;
        Current = ReadCurrent();
    }

    /// <summary>The slot the window is working in, from one to five.</summary>
    public int Current { get; private set; }

    /// <summary>
    /// Reads a slot's arrangement, or the one a fresh install starts from when the slot has no file.
    /// </summary>
    /// <remarks>
    /// A slot whose file will not read is answered the same way as an absent one: the starting arrangement is
    /// drawn, the failure is in the log, and the next save replaces the file. A file written by a build this
    /// program does not read is left where it is until then.
    /// </remarks>
    /// <param name="slot">Which slot, from one to five.</param>
    /// <returns>The arrangement to draw.</returns>
    /// <exception cref="ArgumentOutOfRangeException">The slot is not one of the five.</exception>
    public DockLayout Load(int slot)
    {
        Require(slot);

        return LayoutStore.Read(ConfigPaths.LayoutSlot(slot), _log) ?? DockLayout.Starting();
    }

    /// <summary>Reads the arrangement of the slot in force.</summary>
    /// <returns>The arrangement to draw.</returns>
    public DockLayout LoadCurrent() => Load(Current);

    /// <summary>Writes an arrangement to the slot in force, unless a switch holds the writes.</summary>
    /// <param name="layout">What to write.</param>
    public void Save(DockLayout layout)
    {
        ArgumentNullException.ThrowIfNull(layout);

        if (_quiet > 0)
        {
            return;
        }

        LayoutStore.Save(_log, ConfigPaths.LayoutSlot(Current), layout);
    }

    /// <summary>Makes a slot the one in force, and writes that down.</summary>
    /// <remarks>
    /// The layout of the slot is not written here: choosing a slot reads one arrangement and leaves another,
    /// and what is written of the arrangement the window is now in is written when it changes. A run that ends
    /// before it changes saves it on the way out.
    /// </remarks>
    /// <param name="slot">Which slot, from one to five.</param>
    /// <exception cref="ArgumentOutOfRangeException">The slot is not one of the five.</exception>
    public void Select(int slot)
    {
        Require(slot);

        if (slot == Current)
        {
            return;
        }

        Current = slot;
        WriteCurrent();
    }

    /// <summary>Holds every save until the returned scope ends, which a switch is.</summary>
    /// <returns>The scope that lets the writes go again.</returns>
    public IDisposable Quiet()
    {
        _quiet++;

        return new QuietScope(this);
    }

    /// <summary>Reads the slot in force, answering the first when nothing says one.</summary>
    /// <returns>The slot, from one to five.</returns>
    private int ReadCurrent()
    {
        var path = ConfigPaths.CurrentLayout;

        if (!File.Exists(path))
        {
            return 1;
        }

        try
        {
            var setting = JsonSerializer.Deserialize<CurrentLayout>(File.ReadAllText(path));
            var slot = setting?.Current ?? 0;

            if (slot is >= 1 and <= Slots)
            {
                return slot;
            }

            _log.Record(
                LogLevel.Warn,
                Core.Source,
                $"the layout in force is `{slot}`, which is not one of the five, so layout 1 is used"
            );

            return 1;
        }
        catch (Exception error)
            when (error is IOException or JsonException or UnauthorizedAccessException)
        {
            _log.Record(
                LogLevel.Warn,
                Core.Source,
                $"the layout in force could not be read, so layout 1 is used: {error.Message}"
            );

            return 1;
        }
    }

    /// <summary>Writes the slot in force.</summary>
    private void WriteCurrent()
    {
        try
        {
            System.IO.Directory.CreateDirectory(ConfigPaths.Layouts);
            File.WriteAllText(
                ConfigPaths.CurrentLayout,
                JsonSerializer.Serialize(new CurrentLayout { Current = Current }, Writing)
            );
        }
        catch (Exception error)
            when (error is IOException or UnauthorizedAccessException)
        {
            _log.Record(
                LogLevel.Warn,
                Core.Source,
                $"the layout in force could not be written: {error.Message}"
            );
        }
    }

    /// <summary>Refuses a number that is not a slot, which is a caller's mistake rather than a setting.</summary>
    /// <param name="slot">The number given.</param>
    /// <exception cref="ArgumentOutOfRangeException">The number is not one of the five.</exception>
    private static void Require(int slot)
    {
        if (slot is < 1 or > Slots)
        {
            throw new ArgumentOutOfRangeException(
                nameof(slot),
                slot,
                $"a layout slot is one of the {Slots}"
            );
        }
    }

    /// <summary>The setting that says which slot is in force.</summary>
    private sealed class CurrentLayout
    {
        /// <summary>The slot, from one to five.</summary>
        [JsonPropertyName("current")]
        public int Current { get; set; } = 1;
    }

    /// <summary>The scope that lets a switch's held writes go.</summary>
    /// <remarks>A scope rather than a pair of calls, so a restore that throws cannot leave every later save held.</remarks>
    private sealed class QuietScope : IDisposable
    {
        /// <summary>The layouts whose writes are held.</summary>
        private readonly UiLayouts _owner;

        /// <summary>Whether the scope has already ended, so a second end is nothing.</summary>
        private bool _ended;

        /// <summary>Holds the writes.</summary>
        /// <param name="owner">The layouts whose writes are held.</param>
        public QuietScope(UiLayouts owner) => _owner = owner;

        /// <inheritdoc />
        public void Dispose()
        {
            if (_ended)
            {
                return;
            }

            _ended = true;
            _owner._quiet = Math.Max(0, _owner._quiet - 1);
        }
    }
}
