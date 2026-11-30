using System.Reflection;
using Plinth;

namespace PlinthHost;

/// <summary>
/// Finds the implementation the shell is to run, which is the one answer the framework cannot give.
/// </summary>
/// <remarks>
/// An implementation is one assembly under <c>application/</c> beside this program, and what it
/// carries is a public type implementing <see cref="IPlinthApplication"/>. A program with no such
/// directory runs the same shell with the framework's defaults and no plugins, which is what a
/// Plinth built on its own is. Nothing here names a product: the directory and the interface are the
/// whole of the agreement.
/// </remarks>
internal static class ApplicationLoader
{
    /// <summary>The directory beside the program an implementation is laid in.</summary>
    private const string Directory = "application";

    /// <summary>The implementation's application, or nothing when there is none.</summary>
    /// <returns>The first public implementation found, or nothing.</returns>
    public static IPlinthApplication? Load()
    {
        var at = Path.Combine(AppContext.BaseDirectory, Directory);

        if (!System.IO.Directory.Exists(at))
        {
            return null;
        }

        foreach (var file in System.IO.Directory.EnumerateFiles(at, "*.dll"))
        {
            Assembly assembly;

            try
            {
                assembly = Assembly.LoadFrom(file);
            }
            catch (Exception error)
                when (error is BadImageFormatException or FileLoadException or IOException)
            {
                // A file that is not a loadable assembly is not the implementation, and the next one
                // may be.
                continue;
            }

            foreach (var type in Types(assembly))
            {
                if (
                    type is { IsAbstract: false, IsInterface: false }
                    && typeof(IPlinthApplication).IsAssignableFrom(type)
                )
                {
                    return (IPlinthApplication?)Activator.CreateInstance(type);
                }
            }
        }

        return null;
    }

    /// <summary>The types an assembly holds, or the ones that could be read when some could not.</summary>
    /// <param name="assembly">The assembly.</param>
    /// <returns>The types to look through.</returns>
    private static IEnumerable<Type> Types(Assembly assembly)
    {
        try
        {
            return assembly.GetTypes();
        }
        catch (ReflectionTypeLoadException error)
        {
            return error.Types.Where(type => type is not null).Select(type => type!);
        }
    }
}
