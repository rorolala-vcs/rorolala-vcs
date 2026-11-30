using System.Globalization;

using Plinth.I18n;

namespace PlinthI18n.Tests;

/// <summary>
/// The translations the Desktop program reads: what a file says, and what the program says when a
/// file says nothing.
/// </summary>
public sealed class PlinthI18NTests : IDisposable
{
    /// <summary>The directory each test writes its translation files into.</summary>
    private readonly string _root = Path.Combine(
        Path.GetTempPath(),
        $"rorolala-i18n-{Guid.NewGuid():N}"
    );

    public PlinthI18NTests() => Directory.CreateDirectory(_root);

    public void Dispose()
    {
        if (Directory.Exists(_root))
        {
            Directory.Delete(_root, recursive: true);
        }
    }

    /// <summary>A file of the shape the command line keeps its own words in.</summary>
    private const string PackFile = """
        _version: 2

        pack:
          result_packed:
            en: Laid the store's objects out afresh
            zh-CN: 已重新整理仓库中的对象

          result_nothing:
            en: The store was already laid out that way
            zh-CN: 仓库已是这样的布局

          err_pack_failed:
            en: "The store would not pack: %{reason}"
            zh-CN: "仓库无法打包：%{reason}"

          help:
            en: |
                Lay a store's objects out in as few packs as its size limit allows

                **Usage**: `rola pack`
            zh-CN: |
                将仓库中的对象整理进尽可能少的 pack
        """;

    /// <summary>
    /// A file stating a node written in both languages and one written in only one of them.
    /// </summary>
    private const string ErrorFile = """
        _version: 2

        error:
          vault:
            err_not_bound:
              en: "`%{name}` is not bound to a Vault"
              zh-CN: "`%{name}` 未绑定到任何保险库"

            err_not_bound_help:
              zh-CN: 运行 `rola vault` 查看已绑定的名字
        """;

    /// <summary>A file whose nodes are only about how a form is filled.</summary>
    private const string FormsFile = """
        _version: 2

        forms:
          order:
            en: "%{late} and %{early}"

          two:
            en: "%{first} then %{second}"

          counted:
            en: "%{count} items"
        """;

    /// <summary>A file written with the other extension a translation may be written with.</summary>
    private const string OtherExtensionFile = """
        _version: 2

        other:
          said:
            en: Said from a `.yaml` file
            zh-CN: 来自 `.yaml` 文件
        """;

    /// <summary>A file that states no node, which is not a mistake.</summary>
    private const string EmptyFile = """
        _version: 2
        """;

    /// <summary>A file no reader can make sense of.</summary>
    private const string BrokenFile = """
        _version: 2

        pack:
          help: "a form that never closes
        """;

    /// <summary>Writes a translation file, making the directories it sits in.</summary>
    private void Given(string relativePath, string content)
    {
        var file = Path.Combine(_root, relativePath);
        var directory = Path.GetDirectoryName(file);

        Directory.CreateDirectory(directory ?? _root);
        File.WriteAllText(file, content);
    }

    /// <summary>Points the subject at the scratch directory and speaks a language.</summary>
    private void Speaking(string locale)
    {
        PlinthI18N.SetTranslationDirectory(_root);
        PlinthI18N.SetLocale(locale);
    }

    [Fact]
    public void WhatWasHandedOverIsReadableBack()
    {
        PlinthI18N.SetTranslationDirectory(_root);
        PlinthI18N.SetLocale("zh-CN");

        Assert.Equal(_root, PlinthI18N.TranslationDirectory);
        Assert.Equal("zh-CN", PlinthI18N.Locale);
    }

    [Fact]
    public void EveryFileUnderTheDirectoryIsReadAndTheirNodesAreReachedByKey()
    {
        Given("pack.yml", PackFile);
        Given("error/vault.yml", ErrorFile);

        Speaking("en");

        Assert.Equal("Laid the store's objects out afresh", PlinthI18N.Get("pack.result_packed"));
        Assert.Equal(
            "`origin` is not bound to a Vault",
            PlinthI18N.Get("error.vault.err_not_bound", "origin")
        );
    }

    [Fact]
    public void WhereAFileSitsSaysNothingAboutTheKeysItStates()
    {
        // The keys this file states are the ones it nests, and the path it sits under states none
        // of them: filing it elsewhere changes nothing about what it says.
        Given("filings/whatever/deep.yml", ErrorFile);

        Speaking("en");

        Assert.Equal(
            "`origin` is not bound to a Vault",
            PlinthI18N.Get("error.vault.err_not_bound", "origin")
        );
    }

    [Fact]
    public void AFormIsSpokenInTheLanguageTheProgramSpeaks()
    {
        Given("pack.yml", PackFile);

        Speaking("zh-CN");
        Assert.Equal("仓库已是这样的布局", PlinthI18N.Get("pack.result_nothing"));

        Speaking("en");
        Assert.Equal("The store was already laid out that way", PlinthI18N.Get("pack.result_nothing"));
    }

    [Fact]
    public void ALanguageNoFormIsWrittenInIsSpokenByTheFallback()
    {
        Given("pack.yml", PackFile);

        Speaking("de");

        Assert.Equal("The store was already laid out that way", PlinthI18N.Get("pack.result_nothing"));
    }

    [Fact]
    public void ANodeWrittenInNoLanguageTheProgramSpeaksReadsAsItsKey()
    {
        Given("error/vault.yml", ErrorFile);

        Speaking("en");
        Assert.Equal(
            "error.vault.err_not_bound_help",
            PlinthI18N.Get("error.vault.err_not_bound_help")
        );

        Speaking("zh-CN");
        Assert.Equal(
            "运行 `rola vault` 查看已绑定的名字",
            PlinthI18N.Get("error.vault.err_not_bound_help")
        );
    }

    [Fact]
    public void AKeyNoFileStatesReadsAsTheKey()
    {
        Given("pack.yml", PackFile);

        Speaking("en");

        Assert.Equal("no.such.key", PlinthI18N.Get("no.such.key"));
    }

    [Fact]
    public void AFormWrittenAsABlockIsReadWithoutTheNewlineItEndsWith()
    {
        Given("pack.yml", PackFile);

        Speaking("en");
        var help = PlinthI18N.Get("pack.help");

        Assert.StartsWith("Lay a store's objects out", help, StringComparison.Ordinal);
        Assert.EndsWith("**Usage**: `rola pack`", help, StringComparison.Ordinal);
    }

    [Fact]
    public void ValuesGoIntoThePlacesByOrderAndNotByName()
    {
        Given("forms.yml", FormsFile);

        Speaking("en");

        // The places are called `late` and `early` and the values arrive the other way round: what
        // a place is called is for whoever reads the file, and what it is given is its turn.
        Assert.Equal("first and second", PlinthI18N.Get("forms.order", "first", "second"));
        Assert.Equal("one then two", PlinthI18N.Get("forms.two", "one", "two"));
    }

    [Fact]
    public void APlaceLeftWithoutAValueIsLeftAsItWasWritten()
    {
        Given("pack.yml", PackFile);

        Speaking("en");

        Assert.Contains("%{reason}", PlinthI18N.Get("pack.err_pack_failed"), StringComparison.Ordinal);
    }

    [Fact]
    public void AValueLeftWithoutAPlaceIsDropped()
    {
        Given("pack.yml", PackFile);

        Speaking("en");

        Assert.Equal(
            "The store was already laid out that way",
            PlinthI18N.Get("pack.result_nothing", "one", "two", "three")
        );
    }

    [Fact]
    public void AValueIsWrittenTheSameInEveryLanguage()
    {
        Given("forms.yml", FormsFile);

        Speaking("en");

        // A language that writes a decimal with a comma must not change what a form says, since the
        // command line writes its values without consulting a language at all.
        var before = CultureInfo.CurrentCulture;
        CultureInfo.CurrentCulture = CultureInfo.GetCultureInfo("de-DE");

        try
        {
            Assert.Equal("1.5 items", PlinthI18N.Get("forms.counted", 1.5));
        }
        finally
        {
            CultureInfo.CurrentCulture = before;
        }
    }

    [Fact]
    public void ALanguageIsNamedAsALocale()
    {
        Given("pack.yml", PackFile);

        PlinthI18N.SetTranslationDirectory(_root);
        PlinthI18N.SetLocale("zh_CN.UTF-8");

        Assert.Equal("zh-CN", PlinthI18N.Locale);
        Assert.Equal("仓库已是这样的布局", PlinthI18N.Get("pack.result_nothing"));
    }

    [Fact]
    public void BothExtensionsAreReadAndAFileThatIsNeitherIsLeftAlone()
    {
        Given("other.yaml", OtherExtensionFile);
        Given("notes.txt", "pack:\n  nothing:\n    en: read me not\n");
        Given("nothing.yml", EmptyFile);

        Speaking("en");

        Assert.Equal("Said from a `.yaml` file", PlinthI18N.Get("other.said"));

        // The words are in the directory and would read as a node were the file read at all.
        Assert.Equal("pack.nothing", PlinthI18N.Get("pack.nothing"));
    }

    [Fact]
    public void TheVersionAFileOpensWithIsNotANode()
    {
        Given("pack.yml", PackFile);

        Speaking("en");

        Assert.Equal("_version", PlinthI18N.Get("_version"));
    }

    [Fact]
    public void NamingAnotherDirectoryReadsTheFilesAgain()
    {
        Given("one/pack.yml", PackFile);
        Given("two/other.yaml", OtherExtensionFile);

        PlinthI18N.SetLocale("en");

        PlinthI18N.SetTranslationDirectory(Path.Combine(_root, "one"));
        Assert.Equal("pack.other.said", PlinthI18N.Get("pack.other.said"));
        Assert.Equal("Laid the store's objects out afresh", PlinthI18N.Get("pack.result_packed"));

        PlinthI18N.SetTranslationDirectory(Path.Combine(_root, "two"));
        Assert.Equal("Said from a `.yaml` file", PlinthI18N.Get("other.said"));
        Assert.Equal("pack.result_packed", PlinthI18N.Get("pack.result_packed"));
    }

    [Fact]
    public void ADirectoryThatIsNotThereIsRefused()
    {
        PlinthI18N.SetTranslationDirectory(Path.Combine(_root, "not-there"));

        Assert.Throws<DirectoryNotFoundException>(() => PlinthI18N.Get("pack.help"));
    }

    [Fact]
    public void AFileThatDoesNotReadIsRefusedAndTheFileIsNamed()
    {
        Given("broken.yml", BrokenFile);

        Speaking("en");

        var refused = Assert.Throws<FormatException>(() => PlinthI18N.Get("pack.help"));

        Assert.Contains("broken.yml", refused.Message, StringComparison.Ordinal);
    }

    [Fact]
    public void NothingIsAskedForOrNamedUnderAnEmptyName()
    {
        Given("pack.yml", PackFile);

        Speaking("en");

        Assert.Throws<ArgumentException>(() => PlinthI18N.Get(""));
        Assert.Throws<ArgumentException>(() => PlinthI18N.SetLocale(""));
        Assert.Throws<ArgumentException>(() => PlinthI18N.SetTranslationDirectory(""));
    }
}
