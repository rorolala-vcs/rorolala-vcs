using Avalonia.Controls;

namespace Plinth;

/// <summary>
/// What a program built on Plinth supplies: the product's answers to what the framework cannot know.
/// </summary>
/// <remarks>
/// One implementation is laid beside <c>PlinthHost</c> in an <c>application</c> directory. The host
/// finds it, reads its options, and runs the shell over them. A Plinth with no such assembly runs the
/// same shell with the framework's own defaults and no plugins, which is what an empty desktop is.
/// </remarks>
public interface IPlinthApplication
{
    /// <summary>The values the host runs with.</summary>
    PlinthOptions Options { get; }
}
