using Avalonia.Input;
using RorolalaDesktop.Hosting;

namespace RorolalaDesktopHost.IntegrationTests;

/// <summary>
/// What the host takes to be a held key, which is what a question waits for.
/// </summary>
/// <remarks>
/// The record is the host's answer to a key held when a modal window opens being repeated by the toolkit for
/// as long as that window is up (Avalonia issues 22060 and 21947). What is checked here is the bookkeeping: a
/// question waits while any key is down, is let go once the last one is up, and does not wait for ever on a
/// release the host never hears.
/// </remarks>
public sealed class KeysDownTests
{
    /// <summary>The keyboard is free once the last key held comes up, and not before.</summary>
    [Fact]
    public void TheKeyboardIsFreeOnceEveryKeyIsUp()
    {
        var keys = new KeysDown();
        var released = 0;

        keys.Released += (_, _) => released++;

        keys.Down(Key.Delete);
        keys.Down(Key.Enter);

        Assert.True(keys.Held);

        keys.Up(Key.Delete);

        Assert.True(keys.Held);
        Assert.Equal(0, released);

        keys.Up(Key.Enter);

        Assert.False(keys.Held);
        Assert.Equal(1, released);
    }

    /// <summary>A modifier is not a key a question waits for, since the toolkit never repeats one.</summary>
    [Fact]
    public void AModifierIsNotHeld()
    {
        var keys = new KeysDown();

        keys.Down(Key.LeftShift);
        keys.Down(Key.LeftCtrl);

        Assert.False(keys.Held, "a modifier held the keyboard");
    }

    /// <summary>A key whose release was never heard is let go of rather than waited on for ever.</summary>
    [Fact]
    public void AKeyThatNeverComesUpIsLetGoOf()
    {
        var keys = new KeysDown(TimeSpan.FromMilliseconds(30));

        keys.Down(Key.Enter);
        Assert.True(keys.Held);

        Thread.Sleep(80);

        Assert.False(keys.Held, "a key with no release of its own was held for ever");
    }

    /// <summary>A window losing the keyboard frees it, since the release is delivered to the other window.</summary>
    [Fact]
    public void AWindowLosingTheKeyboardLetsTheKeysGo()
    {
        var keys = new KeysDown();
        var released = 0;

        keys.Released += (_, _) => released++;

        keys.Down(Key.Enter);
        keys.Clear();

        Assert.False(keys.Held);
        Assert.Equal(1, released);
    }
}
