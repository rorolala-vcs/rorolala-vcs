using Avalonia;
using Avalonia.Animation;
using Avalonia.Automation;
using Avalonia.Collections;
using Avalonia.Controls;
using Avalonia.Controls.Chrome;
using Avalonia.Controls.Presenters;
using Avalonia.Controls.Primitives;
using Avalonia.Controls.Shapes;
using Avalonia.Controls.Templates;
using Avalonia.Data;
using Avalonia.Input;
using Avalonia.Layout;
using Avalonia.Markup.Xaml.MarkupExtensions;
using Avalonia.Media;
using Avalonia.Media.Transformation;
using Avalonia.Styling;
// Aliased because the contract carries a MenuItem of its own, and this file styles Avalonia's.
using RorolalaDesktop.CoreDocks;
using Contract = RorolalaDesktop.Contract;
using RorolalaDesktop.Docking;
using RorolalaDesktop.Fonts;
using RorolalaDesktop.Hosting;
using Path = Avalonia.Controls.Shapes.Path;

namespace RorolalaDesktop.Theming;

/// <summary>
/// The look: three grounds, rounded surfaces, one vivid primary, and soft shadows.
/// </summary>
/// <remarks>
/// It is the program's own and there is only one of it. What a run chooses is the variant it is drawn
/// in and the colours, read before the window is made. Everything else here is stated
/// rather than configured, which is what makes the program look like one thing.
/// <para>
/// The design is the one the sibling project <c>gattipage</c> uses, and the tokens below are that
/// project's own: three grounds (<c>bg</c>, <c>bg-elevated</c>, <c>bg-sunken</c>), a neutral ramp in
/// three steps rather than by opacity (<c>fg</c>, <c>fg-muted</c>, <c>fg-faint</c>), two border
/// weights, 8/5-pixel radii, a soft two-layer shadow, and one vivid primary filled into the things
/// that are chosen. Surfaces are raised rather than flat, so a dock reads as a card on the ground
/// beneath it.
/// </para>
/// <para>
/// The colours are spent by role. <b>Primary</b> fills what is chosen, a chosen row is a wash of it,
/// a chosen tab and the one action of a dialog are filled with it, and it is written into the base
/// theme's own accent resources, so a selected row, a checked box and a selection of text are the
/// primary from one definition. <b>Accent</b> is the second colour, and it is spent on the marks that
/// must not be mistaken for a selection: the band a drag draws, the zone a dragged dock is aimed at,
/// and the hairline a splitter shows under the pointer. The design it comes from needs no such
/// colour, which is why it is the one thing here that is not that design's own.
/// </para>
/// <para>
/// Everything the look paints is drawn from a resource rather than baked into the setter that names
/// it, and that is what makes the colours editable while the program runs: a resource replaced in
/// place reaches every control that took it, where a colour written into a setter would be fixed for
/// the life of the window.
/// </para>
/// <para>
/// The shell marks the surfaces it owns with classes, which is how a rule here addresses a dock without
/// knowing what one is: <see cref="MenuBarClass"/> on the menu bar, <see cref="TitleBarClass"/> on the row a
/// window draws for itself, <see cref="TitleShelfClass"/> on a tool in that row, with
/// <see cref="TitleShelfOnClass"/> on the one whose answer is on, <see cref="DockArea.HeadersClass"/> on a
/// region's header strip,
/// <see cref="DockArea.TitleClass"/> on a dock's own tab, with <see cref="DockArea.SelectedClass"/> on
/// the one being shown and <see cref="DockArea.LeadingClass"/> on the first of them, and
/// <see cref="DockArea.CloseClass"/> on the close it carries, with
/// <see cref="DockArea.SplitterClass"/> on the grab between groups, and
/// <see cref="DockArea.DockPointClass"/> on each point of the cluster a drop is aimed with,
/// <see cref="DockArea.DockPointCenterClass"/> and the four sides, with
/// <see cref="DockArea.DockPointOverClass"/> on the one the pointer is on.
/// </para>
/// </remarks>
internal sealed class RorolalaTheme
{
    /// <summary>
    /// The look, in the colours the user chooses.
    /// </summary>
    /// <remarks>
    /// Two colours are configured, and a third may be named rather than derived: the ink written on a
    /// filled surface is worked out by contrast unless the file names one, because the design this
    /// comes from names its own (a dark green on a lime rather than a black) and a named value is a
    /// choice the program should keep.
    /// </remarks>
    /// <param name="palette">The colours the user chose, both variants of them.</param>
    /// <param name="primaryText">What is written on the primary, or nothing to work it out.</param>
    /// <param name="style">Which of the three ways a window's own frame is drawn this window is drawn in.</param>
    public RorolalaTheme(Contract.ThemePalette palette, Color? primaryText, WindowStyle style)
    {
        _primary = palette.Primary;
        _accent = palette.Accent;
        _primaryText = primaryText ?? InkOn(_primary);
        _style = style;

        // What the design hovers a filled action with: its own colour mixed a little of the way towards
        // white, which lifts a lime without washing it out. It is derived before the palette is written
        // because the palette states it as a resource like every other colour.
        _primaryBright = Mix(_primary, Colors.White, 0.15);

        // The wash a chosen row is filled with. It is stated by the design as two alphas rather than
        // derived, because a wash has to stay a wash on both grounds and a factor would not. The alphas
        // are low enough that the row's ink still reads at 4.5:1 and high enough that the row is told
        // from a hover: a selection is a statement about an entry, not a surface of its own.
        _selectionLight = WithAlpha(_primary, 0x24);
        _selectionDark = WithAlpha(_primary, 0x30);

        // The ring a focused field wears. The design draws it as an outline two pixels out, which is
        // this: a shadow with a spread and no blur, drawn outside the border box.
        _ring = new BoxShadows(
            new BoxShadow
            {
                OffsetX = 0,
                OffsetY = 0,
                Blur = 0,
                Spread = 2,
                Color = WithAlpha(_primary, 0x8C),
            }
        );

        // The accent at two alphas, made here rather than where the two things that take it are drawn,
        // because a rule holds a brush rather than a colour and the two are one answer.
        _accentWash = WithAlpha(_accent, 0x2E);
        _accentBrightWash = WithAlpha(Mix(_accent, Colors.White, 0.18), 0x59);
        _dropZone = WithAlpha(_accent, 0x40);

        _light = Variant(Grounds.Light(palette), selection: _selectionLight);
        _dark = Variant(Grounds.Dark(palette), selection: _selectionDark);

        _palette = new ResourceDictionary
        {
            // A scrollbar is a hairline of chrome rather than a control.
            ["ScrollBarThickness"] = 12.0,
            ["ScrollBarThumbThickness"] = 7.0,

            ThemeDictionaries =
            {
                [ThemeVariant.Light] = _light,
                [ThemeVariant.Dark] = _dark,
            },
        };

        var window = new Style(selector => selector.OfType<Window>()) { Resources = _palette };

        Styles = [window, .. Type(), .. Roles(), .. Content(), .. Parts(), .. Chrome(), .. Cards()];
    }

    /// <summary>
    /// The class a window's own button wears: minimize, maximize and close.
    /// </summary>
    /// <remarks>
    /// A window's buttons are chrome, not a thing to press, so they are drawn by their own rules rather
    /// than by the rule every button in the program shares, and being excluded from that rule is also
    /// what keeps a press on them from being styled as though it were an ordinary action.
    /// </remarks>
    public const string CaptionClass = "caption";

    /// <summary>
    /// The class the button that closes a window wears, beside <see cref="CaptionClass"/>.
    /// </summary>
    /// <remarks>
    /// Closing is the one of the three that takes work away rather than changing how it is shown, so it
    /// is the one drawn as the design draws a thing that removes something: the failure's red, as a wash
    /// under the pointer rather than as a fill, the way the button that closes a dock is drawn.
    /// </remarks>
    public const string CaptionCloseClass = "close";

    /// <summary>
    /// The class a window button's picture wears.
    /// </summary>
    /// <remarks>
    /// Nothing draws a picture through this class: a picture is read out of the icon library while the
    /// window's decorations are built, and what the look gives it is the ink of the button it was put in
    /// rather than a rule of its own. It is here so that a rule for it can be written where the buttons'
    /// own rules are, which is where anyone looking for one would look.
    /// </remarks>
    public const string CaptionGlyphClass = "caption-glyph";

    /// <summary>How wide one of a window's buttons is.</summary>
    /// <remarks>
    /// Wide enough to be hit without aiming and no wider, since three of them share a row with the menu
    /// and every pixel they take is a menu item's. It is stated as a width rather than left to the glyph
    /// so that the menu bar can reserve exactly this much on its own right, which is what keeps a long
    /// menu from being drawn under the buttons.
    /// </remarks>
    private const double CaptionButtonWidth = 44.0;

    /// <summary>How many of them there are, which is what the menu bar reserves room for.</summary>
    private const int CaptionButtonCount = 3;

    /// <summary>
    /// How wide one of the three lights of a macOS frame is.
    /// </summary>
    /// <remarks>
    /// A light is a mark rather than a button: it is as wide as it is tall, it is round, and the pointer is
    /// on it within a few pixels. This is macOS' own size for them, which is what makes the three read as
    /// one row of beads rather than as three buttons that happen to be small.
    /// </remarks>
    private const double MacLight = 12.0;

    /// <summary>How far one light stands from the next.</summary>
    private const double MacGap = 8.0;

    /// <summary>How far the first light stands from the window's own edge.</summary>
    private const double MacEdge = 12.0;

    /// <summary>What the three lights and their room take on the left of the row.</summary>
    private const double MacRoom =
        MacEdge + (MacLight * CaptionButtonCount) + (MacGap * (CaptionButtonCount - 1)) + 8;

    /// <summary>
    /// The class the menu bar carries, for a theme to address it by.
    /// </summary>
    /// <remarks>
    /// The shell marks the surfaces it owns so that a theme can style them without knowing what is in
    /// them. The name is fixed, since a plugin's theme writes it as a literal.
    /// </remarks>
    public const string MenuBarClass = "menu-bar";

    /// <summary>What the menu bar leaves free for the window's own buttons.</summary>
    /// <remarks>
    /// A menu bar that reached the buttons would draw its last menu under them: the row is shared by laying
    /// it out, and this is the part of it the menu may not have. Which side they are on is the style's, the
    /// three marks are on the right and the three lights on the left, and a window under a tiling window
    /// manager has none of them, so its menu bar has the whole of the row.
    /// </remarks>
    private Thickness MenuBarPadding =>
        _style switch
        {
            WindowStyle.Mac => new Thickness(MacRoom, 0, 8, 0),
            WindowStyle.TilingWm => new Thickness(8, 0, 8, 0),
            _ => new Thickness(8, 0, (CaptionButtonWidth * CaptionButtonCount) + 8, 0),
        };

    /// <summary>
    /// The class the row a window's menu and its own buttons share wears.
    /// </summary>
    /// <remarks>
    /// Marked rather than matched by the name the markup gives it, for the reason the menu bar is: the
    /// name a theme addresses a surface by is fixed, and a plugin's theme writes it as a
    /// literal.
    /// </remarks>
    public const string TitleBarClass = "title-bar";

    /// <summary>
    /// The class a tool of the title row's shelf wears.
    /// </summary>
    /// <remarks>
    /// A tool is a layout's slot or a dock's window, and what tells them apart is not the shape but what they
    /// open: a layout replaces the arrangement, and a dock is one window in it. Both are one ground and one
    /// ink, which is what makes the row read as one shelf rather than as two strips.
    /// </remarks>
    public const string TitleShelfClass = "title-shelf";

    /// <summary>The class a tool of the shelf wears while the answer it stands for is on.</summary>
    /// <remarks>
    /// The fill is the whole of the state: a layout slot is on while it is in force, and a dock while it is
    /// there. The ink stays the front ink either way, so the mark or the number neither changes size nor moves
    /// as the ground changes under it.
    /// </remarks>
    public const string TitleShelfOnClass = "title-shelf-on";

    /// <summary>
    /// The class the title of a window that holds one dock wears, centred over that window's row.
    /// </summary>
    /// <remarks>
    /// Marked for the same reason the row and the menu bar are: the title is laid over the row rather than in
    /// it, since the row is inset by the frame's buttons on one side and the menu on the other, and a class is
    /// what the look and a reader of the title both name it by.
    /// </remarks>
    public const string WindowTitleClass = "window-title";

    /// <summary>The size every word is set at.</summary>
    private const double BodySize = 14.0;

    /// <summary>The height of a row of a list, a table, or a field.</summary>
    /// <remarks>
    /// Twenty-eight rather than thirty: a table of changes is read down a column, and the two pixels a
    /// row gives back are two more rows in the window. A tree keeps its own smaller row below.
    /// </remarks>
    private const double RowHeight = 28.0;

    /// <summary>
    /// The height a step of a tree is held at, and the room left under the line it draws.
    /// </summary>
    /// <remarks>
    /// A step draws a band of twenty-one pixels, an icon and a line of text with the row's own padding, and
    /// these two put three more under it: the row is twenty-four, and the three are left below the presenter
    /// rather than being the difference between the row and what it draws. That difference is what the base
    /// theme leaves, and it is dead: a row of thirty draws twenty-one and keeps nine, all of them under the
    /// band, so two steps of one directory stand nine pixels apart and a step and the first of its children
    /// stand nine too, except that the nine under a parent is *inside* the parent's own row, which puts its
    /// children three pixels closer to it than they are to each other. Stating the room below the line makes
    /// every pair of consecutive steps the same distance apart, whichever of them is the other's parent.
    /// </remarks>
    private const double TreeRowHeight = 26.0;

    /// <inheritdoc cref="TreeRowHeight" />
    private const double TreeRowRoom = 3.0;

    /// <summary>
    /// The name the base theme gives the arrow of a step.
    /// </summary>
    /// <remarks>
    /// A template part is found by the name its own theme gave it, so this is read off the theme rather than
    /// chosen here: the value it is given has to reach the control the theme builds, and a name this program
    /// made up would be a style that applies to nothing at all.
    /// </remarks>
    private const string Chevron = "PART_ExpandCollapseChevron";

    /// <summary>
    /// The height of the menu bar, which is the height of every other band.
    /// </summary>
    /// <remarks>
    /// The menu bar, a dock strip and a toolbar are one row of chrome at 32, so the top of the window
    /// reads as one band rather than as a stack of three heights. A strip was 36 and the menu bar 29
    /// before this, which put a seam under the menu that did not line up with anything.
    /// </remarks>
    private const double MenuBarHeight = 32.0;

    /// <summary>How rounded a card is.</summary>
    private static readonly CornerRadius Radius = new(8);

    /// <summary>How rounded a control is.</summary>
    private static readonly CornerRadius Small = new(5);

    /// <summary>How rounded a pill is: enough that nothing narrower can be.</summary>
    private static readonly CornerRadius Pill = new(999);

    /// <summary>The one edge a surface wears.</summary>
    private static readonly Thickness Edge = new(1);

    /// <summary>
    /// The typeface the program is set in.
    /// </summary>
    /// <remarks>
    /// Noto Sans, which travels with the program rather than being asked of the machine: two machines
    /// showing the same two colours are then the same program in the same face. The files are laid beside
    /// the program as well, under `THIRD_PARTY/Fonts/NotoSans`, with the license they are distributed under.
    /// </remarks>
    private static readonly FontFamily Face = NotoSans.Family;

    /// <summary>
    /// The typeface a column of data is set in.
    /// </summary>
    /// <remarks>
    /// A fallback list rather than one name, because no monospace is shipped and which one a system has
    /// is the system's business: the log is a table of aligned columns, and any monospace is better at
    /// that than the proportional face every other surface is set in.
    /// </remarks>
    private static readonly FontFamily Monospace = new(
        "JetBrains Mono, Cascadia Mono, Consolas, DejaVu Sans Mono, Liberation Mono, monospace"
    );

    // The look's own resources, the peers of the base theme's own names below. They are named rather
    // than written into setters so that a colour changed at runtime reaches what took it.
    private const string Bg = "rorolala.bg";
    private const string Elevated = "rorolala.bg.elevated";
    private const string Sunken = "rorolala.bg.sunken";

    /// <summary>
    /// The sunken ground at no alpha: what a fill that hides until the pointer is on it fades in from.
    /// </summary>
    /// <remarks>
    /// A fade is between two colours, and "no colour" is <em>white</em> at no alpha: fading from it into a
    /// dark fill passes through a light grey (at the middle of the fade, a grey lighter than either end)
    /// which reads as a flash of light on the way in. Avalonia interpolates a colour' channels one by one and
    /// leaves the alpha to its own, so what it fades is the <em>colour</em> whether or not either end can be
    /// seen. A clear fill is therefore the colour it fades to at no alpha, and the only thing that changes
    /// over the fade is the alpha. See [`Variant`], where the two are made.
    /// </remarks>
    private const string SunkenClear = "rorolala.bg.sunken.clear";

    /// <inheritdoc cref="SunkenClear" />
    private const string BorderClear = "rorolala.border.clear";
    private const string Foreground = "rorolala.fg";
    private const string Muted = "rorolala.fg.muted";
    private const string Faint = "rorolala.fg.faint";
    private const string BorderLine = "rorolala.border";
    private const string Strong = "rorolala.border.strong";

    /// <summary>What a tab the pointer is on, and that is not the one being read, is filled with.</summary>
    private const string TabHover = "rorolala.tab.hover";

    /// <summary>The same fill at no alpha, which is what a tab that is not pointed at is filled with.</summary>
    /// <inheritdoc cref="SunkenClear" />
    private const string TabClear = "rorolala.tab.clear";
    private const string Primary = "rorolala.primary";
    private const string PrimaryBright = "rorolala.primary.bright";
    private const string PrimaryText = "rorolala.primary.text";
    private const string Accent = "rorolala.accent";
    private const string Selection = "rorolala.selection";

    /// <summary>
    /// The line between two docks, down a column splitter and across a row one.
    /// </summary>
    /// <remarks>
    /// Two names rather than one because the line is a gradient with hard stops and its axis is the
    /// splitter's: a brush drawn down a column splitter and the same brush drawn across a row one are two
    /// brushes. They are the border's own colour, so a divider and the edge of the surface it divides
    /// read as one drawing rather than two greys.
    /// </remarks>
    private const string SplitterDown = "rorolala.splitter";
    private const string SplitterAcross = "rorolala.splitter.across";

    /// <inheritdoc cref="SplitterDown" />
    private const string SplitterDownHover = "rorolala.splitter.hover";
    private const string SplitterAcrossHover = "rorolala.splitter.across.hover";

    private const string Warn = "rorolala.warn";

    /// <summary>
    /// The three lights of a macOS frame, in the order they are drawn from the window's edge.
    /// </summary>
    /// <remarks>
    /// Fixed rather than chosen, like the amber above, and for the reason that makes them worth having: a
    /// window asking to be drawn the way macOS draws one is asking for these three colours, and a red, a
    /// yellow and a green of the program's own choosing would be three beads that mean nothing.
    /// </remarks>
    private static readonly Color MacClose = Color.FromRgb(0xFF, 0x5F, 0x57);
    private static readonly Color MacMinimize = Color.FromRgb(0xFE, 0xBC, 0x2E);
    private static readonly Color MacMaximize = Color.FromRgb(0x28, 0xC8, 0x40);

    /// <summary>
    /// What the mark on a light is drawn in.
    /// </summary>
    /// <remarks>
    /// A dark ink laid thin, which is what macOS draws on all three of its lights: the fill is the colour
    /// that says which of them it is, and a mark in the window's own ink would be white on two of the three
    /// on the dark ground, where a mark that cannot be read is a bead with nothing to say.
    /// </remarks>
    private static readonly Color MacInk = Color.FromArgb(0x66, 0x00, 0x00, 0x00);

    private const string Shadow = "rorolala.shadow";
    private const string Ring = "rorolala.ring";

    /// <summary>The colour a failure is drawn in.</summary>
    internal const string DelInk = "rorolala.del";

    /// <summary>The wash a failure is drawn on.</summary>
    internal const string DelBackground = "rorolala.del.bg";

    /// <summary>The wash a plugin card takes when the pointer is on it, or a drag is over it.</summary>
    internal const string AccentWash = "rorolala.accent.wash";

    /// <summary>The wash a plugin card takes while it is the one being dragged: the accent, lifted.</summary>
    internal const string AccentBrightWash = "rorolala.accent.bright.wash";

    /// <summary>The wash a plugin card takes when what it depends on leaves it unloadable.</summary>
    internal const string DelWash = "rorolala.del.wash";

    /// <summary>
    /// The class the words for a fault wear, which the tip on a card's mark shows.
    /// </summary>
    /// <remarks>
    /// A class rather than a colour written where the text is made, so that the red is the look's and
    /// follows a variant or a recolour like every other colour the program paints.
    /// </remarks>
    private const string FaultText = "plugin-fault";

    /// <summary>
    /// The class the one action a surface exists for wears.
    /// </summary>
    /// <remarks>
    /// The design does not single out one action, but a dialog has one and the shell has to be able to
    /// say which: a class rather than a property the toolkit owns, so which button is the action is the
    /// shell's to say and the look's to draw.
    /// </remarks>
    private const string PrimaryAction = "primary";

    /// <summary>
    /// The class a tool wears while it is on.
    /// </summary>
    /// <remarks>
    /// A tool's state is the program's rather than the toolkit's, a toolbar's switch says whether the program
    /// is showing what the rules hide, which is no control's own fact, so it is a class the program puts on
    /// rather than the toolkit's checked state: the look draws it, and what it means stays where the meaning is
    /// kept.
    /// </remarks>
    private const string OnClass = "on";

    /// <summary>
    /// The class a menu item wears when it is one of the forced actions.
    /// </summary>
    /// <remarks>
    /// What an action does past the checks it would otherwise make is worth saying twice, in its words and in
    /// its colour, because it is the one kind of item a user should reach on purpose rather than by pointing
    /// at whatever is under the pointer.
    /// </remarks>
    private const string Forced = "force";

    /// <summary>The colour what is chosen is drawn in.</summary>
    private readonly Color _primary;

    /// <summary>The primary lifted towards white, which the design hovers a filled action with.</summary>
    private readonly Color _primaryBright;

    private readonly Color _accent;

    /// <summary>The accent laid thin, which is what a drag-marked surface is washed with.</summary>
    private readonly Color _accentWash;

    /// <summary>The accent lifted and laid thin, which is what a held one is washed with.</summary>
    private readonly Color _accentBrightWash;

    /// <summary>
    /// The accent at the alpha a dock point is filled with when it is the one being aimed at.
    /// </summary>
    /// <remarks>
    /// Read from a field rather than mixed where the rule is written, because the rules are built once
    /// when the look is and are not built again: a colour worked out inside one of them would keep the
    /// accent the look first had, where an entry of the palette is replaced when the accent changes.
    /// </remarks>
    private readonly Color _dropZone;

    /// <summary>What is written on a surface filled with the primary.</summary>
    private readonly Color _primaryText;

    /// <summary>Which of the three ways a window's own frame is drawn this look draws.</summary>
    private readonly WindowStyle _style;

    /// <summary>The wash a chosen row is filled with, on the light ground.</summary>
    private readonly Color _selectionLight;

    /// <summary>The wash a chosen row is filled with, on the dark ground.</summary>
    private readonly Color _selectionDark;

    /// <summary>The ring a focused field wears.</summary>
    private readonly BoxShadows _ring;

    /// <summary>The whole palette, which is what a recolor replaces in place.</summary>
    private readonly ResourceDictionary _palette;

    /// <summary>The palette of the light variant.</summary>
    private readonly ResourceDictionary _light;

    /// <summary>The palette of the dark variant.</summary>
    private readonly ResourceDictionary _dark;

    /// <summary>The styles the look is made of, built once when the look is.</summary>
    public IReadOnlyList<IStyle> Styles { get; }

    /// <summary>The whole palette, which is what a recolor replaces in place.</summary>
    internal ResourceDictionary Palette => _palette;

    /// <summary>The palette of the light variant, which is what a recolor replaces in place.</summary>
    internal ResourceDictionary LightPalette => _light;

    /// <summary>The palette of the dark variant, which is what a recolor replaces in place.</summary>
    internal ResourceDictionary DarkPalette => _dark;

    /// <summary>
    /// One variant's tokens, as the look paints them.
    /// </summary>
    /// <remarks>
    /// Three grounds rather than one: content sits on the ground, chrome and a control sit on the
    /// elevated one, and what is held or welled sits in the sunken one. A surface under the pointer is the
    /// one that steps the other way, away from its own face, because which way a hover reads is which way
    /// the ground lets it (see <see cref="Grounds.Hover"/>). The ramp of ink is
    /// three steps rather than an opacity, so that text is legible by construction rather than by
    /// arithmetic - and the two semantic pairs are the look's own, not the user's to choose, because
    /// what a failure is coloured is not a preference.
    /// <para>
    /// The five the user chooses are taken from <see cref="Contract.ThemePalette"/> and named here for what this
    /// file paints them as. The rest are worked out: the second and third steps of the ink and the
    /// second weight of the border are shades of the two that were chosen, since a palette that asked
    /// for nine neutrals would be a panel nobody finishes, and a ramp derived from the chosen ink keeps
    /// its steps apart whatever ink is chosen. The two shadows are the one thing that does not follow a
    /// colour at all: a shadow is the absence of light, not a colour the user has an opinion about.
    /// </para>
    /// </remarks>
    /// <param name="palette">The five the user chose, for the variant this is.</param>
    private readonly record struct Grounds(Contract.ThemePalette palette)
    {
        /// <summary>The ground itself: what the program is drawn on where nothing stands on anything.</summary>
        public Color Bg => palette.Mid;

        /// <summary>The face: what a surface that stands out from the ground is filled with.</summary>
        public Color Elevated => palette.Bright;

        /// <summary>The hollow: what a surface that sits in the ground is filled with.</summary>
        public Color Sunken => palette.Dark;

        /// <summary>The ink.</summary>
        public Color Fg => palette.Front;

        /// <summary>
        /// The second step of the ink, which is what a line that is read rather than looked at is set in.
        /// </summary>
        /// <remarks>
        /// A little over a third of the way from the ink to the ground, which is the design's own
        /// relationship: stated as a mix rather than as a colour so that it holds for a light ink on a
        /// dark ground and a dark one on a light ground alike, which one written-out grey would not.
        /// </remarks>
        public Color Muted => Mix(Fg, Bg, 0.38);

        /// <summary>The third step of the ink, for what is beside what is read rather than in it.</summary>
        /// <remarks>
        /// Halfway to the ground: past this the ink stops being read at all, and short of it the step is
        /// not told from <see cref="Muted"/>.
        /// </remarks>
        public Color Faint => Mix(Fg, Bg, 0.62);

        /// <summary>The line: what tells a surface from the ground, and one region from the next.</summary>
        public Color Border => palette.Splitter;

        /// <summary>The firmer line a control takes under the pointer, and a border of the second weight.</summary>
        /// <remarks>
        /// A quarter of the way from the line to the ink, so that the two weights are told apart on
        /// either ground and neither is a different colour.
        /// </remarks>
        public Color Strong => Mix(Border, Fg, 0.25);

        /// <summary>
        /// The colour a surface takes under the pointer.
        /// </summary>
        /// <remarks>
        /// A wash of black on the light look and of white on the dark one, rather than a colour of its own, so that
        /// the step is taken from whatever surface the pointer is on: a row that carries a colour is deepened in
        /// that colour on the light look and lifted in it on the dark one, where a mixed neutral would grey the
        /// row it is meant to mark. How far the step goes is small enough to be told at a glance and short of what
        /// reads as a chosen surface, which is the primary's wash's to say.
        /// </remarks>
        public Color Hover =>
            IsLight
                ? Color.FromArgb(0x14, 0x00, 0x00, 0x00)
                : Color.FromArgb(0x14, 0xFF, 0xFF, 0xFF);

        /// <summary>The semantics the look states, which do not follow the five the user chooses.</summary>
        public Contract.SemanticPalette Semantic => palette.Semantic;

        /// <summary>What was added, which is the semantic success on either ground.</summary>
        public Color Add => Semantic.Success;

        /// <summary>What was removed or failed, which is the semantic error.</summary>
        public Color Del => Semantic.Error;

        /// <summary>The light ground: the one the design ships, in the colours the user chose for it.</summary>
        public static Grounds Light(Contract.ThemePalette palette) => new(palette);

        /// <summary>The dark ground.</summary>
        public static Grounds Dark(Contract.ThemePalette palette) => new(palette);

        /// <summary>The soft shadow the design raises a surface with.</summary>
        /// <remarks>
        /// Two shadows rather than one, as the design writes it: a hairline of contact and a wide soft
        /// one under it. The constructor takes the first and the rest, so the second is given as a list
        /// of one.
        /// </remarks>
        public BoxShadows Raised => new(
            new BoxShadow
            {
                OffsetX = 0,
                OffsetY = 1,
                Blur = 2,
                Spread = 0,
                Color = Shadow,
            },
            [
                new BoxShadow
                {
                    OffsetX = 0,
                    OffsetY = 8,
                    Blur = 24,
                    Spread = 0,
                    Color = ShadowSoft,
                },
            ]
        );

        /// <summary>The shadow a raised surface sits in, which is the light's own on the light ground.</summary>
        private Color Shadow =>
            IsLight ? Color.FromArgb(0x0F, 0x00, 0x00, 0x00) : Color.FromArgb(0x66, 0x00, 0x00, 0x00);

        /// <summary>The wide part of it, which is a little thinner on the light ground.</summary>
        private Color ShadowSoft =>
            IsLight ? Color.FromArgb(0x0F, 0x00, 0x00, 0x00) : Color.FromArgb(0x59, 0x00, 0x00, 0x00);

        /// <summary>
        /// Whether this is the light one, which is what the two shadows are decided by.
        /// </summary>
        /// <remarks>
        /// Read from the ground rather than carried as a flag: a shadow is drawn against what is
        /// underneath it, and what is underneath it is the ground, so the ground is what says which of
        /// the two it is. A flag would be a second statement of the same thing, and the one that could
        /// be wrong.
        /// </remarks>
        private bool IsLight => Bg.R + Bg.G + Bg.B > (3 * 0x80);
    }

    /// <summary>
    /// Writes this look's colours over an older look's palette, in place.
    /// </summary>
    /// <remarks>
    /// It replaces the entries of the dictionaries that are already attached rather than swapping the
    /// dictionaries for new ones, because a resource replaced in place is what raises the change that
    /// reaches every control that took it.
    /// </remarks>
    /// <param name="palette">The attached palette.</param>
    /// <param name="light">The attached light-variant palette.</param>
    /// <param name="dark">The attached dark-variant palette.</param>
    internal void Recolour(
        ResourceDictionary palette,
        ResourceDictionary light,
        ResourceDictionary dark
    )
    {
        Copy(_palette, palette);
        Copy(_light, light);
        Copy(_dark, dark);
    }

    /// <summary>Replaces every entry of one dictionary with those of another, in one change.</summary>
    /// <param name="from">What to copy.</param>
    /// <param name="to">What to copy it into.</param>
    private static void Copy(ResourceDictionary from, ResourceDictionary to) =>
        to.SetItems(from.Keys.OfType<object>().Select(key => new KeyValuePair<object, object?>(key, from[key])));

    /// <summary>
    /// What one variant's palette is.
    /// </summary>
    /// <remarks>
    /// The look's own names and <em>the base theme's</em> are both written, because the base theme
    /// draws most of what a control does from its own resources: naming those is what turns a whole
    /// program's selection, hover, border and ink with two colours rather than a rule per control. The
    /// mapping is the design's: a control's surface is the elevated ground, what is held is the sunken
    /// one, what the pointer is on steps away from that surface (see <see cref="Grounds.Hover"/>), the two
    /// border weights are two of the three, and a chosen row is the primary
    /// wash the base theme's accent family is filled with.
    /// </remarks>
    /// <param name="grounds">The variant's own neutrals.</param>
    /// <param name="selection">The wash a chosen row is filled with.</param>
    private ResourceDictionary Variant(Grounds grounds, Color selection) =>
        new()
        {
            // --- the base theme's own names, pointed at the design's colours ---------------------- //
            ["ThemeBackgroundColor"] = grounds.Elevated,
            ["ThemeBackgroundBrush"] = Fill(grounds.Elevated),
            ["ThemeBorderLowColor"] = grounds.Border,
            ["ThemeBorderLowBrush"] = Fill(grounds.Border),
            ["ThemeBorderMidColor"] = grounds.Border,
            ["ThemeBorderMidBrush"] = Fill(grounds.Border),
            ["ThemeBorderHighColor"] = grounds.Strong,
            ["ThemeBorderHighBrush"] = Fill(grounds.Strong),
            ["ThemeControlLowColor"] = grounds.Sunken,
            ["ThemeControlLowBrush"] = Fill(grounds.Sunken),
            ["ThemeControlMidColor"] = grounds.Elevated,
            ["ThemeControlMidBrush"] = Fill(grounds.Elevated),
            ["ThemeControlMidHighColor"] = grounds.Border,
            ["ThemeControlMidHighBrush"] = Fill(grounds.Border),
            ["ThemeControlHighColor"] = grounds.Sunken,
            ["ThemeControlHighBrush"] = Fill(grounds.Sunken),
            ["ThemeControlVeryHighColor"] = grounds.Strong,
            ["ThemeControlVeryHighBrush"] = Fill(grounds.Strong),
            ["ThemeControlHighlightLowColor"] = grounds.Sunken,
            ["ThemeControlHighlightLowBrush"] = Fill(grounds.Sunken),
            // A row under the pointer steps away from its own face rather than sinking into the hollow the
            // ground has: the hollow is the wrong way on a dark look, where a hover has to brighten to be
            // seen, and a hover the eye does not catch is read as lag. See `Grounds.Hover` for which way the
            // step goes and why.
            ["ThemeControlHighlightMidColor"] = grounds.Hover,
            ["ThemeControlHighlightMidBrush"] = Fill(grounds.Hover),
            ["ThemeControlHighlightHighColor"] = grounds.Strong,
            ["ThemeControlHighlightHighBrush"] = Fill(grounds.Strong),
            ["ThemeForegroundColor"] = grounds.Fg,
            ["ThemeForegroundBrush"] = Fill(grounds.Fg),
            ["ThemeForegroundLowColor"] = grounds.Faint,
            ["ThemeForegroundLowBrush"] = Fill(grounds.Faint),
            ["ErrorColor"] = grounds.Del,
            ["ErrorBrush"] = Fill(grounds.Del),
            ["ErrorLowColor"] = WithAlpha(grounds.Del, 0x10),
            ["ErrorLowBrush"] = Fill(WithAlpha(grounds.Del, 0x10)),
            ["HyperlinkVisitedColor"] = grounds.Faint,
            ["HyperlinkVisitedBrush"] = Fill(grounds.Faint),
            ["CaptionButtonForeground"] = grounds.Fg,
            ["CaptionButtonBackground"] = grounds.Elevated,
            ["CaptionButtonBorderBrush"] = grounds.Border,

            // A selection of text is the same wash a chosen row is: one idea, one colour.
            ["HighlightColor"] = selection,
            ["HighlightBrush"] = Fill(selection),
            ["HighlightColor2"] = selection,
            ["HighlightBrush2"] = Fill(selection),
            ["HighlightForegroundColor"] = grounds.Fg,
            ["HighlightForegroundBrush"] = Fill(grounds.Fg),

            // The primary family. The alphas are the base theme's own shape, and the fourth is the wash
            // the design fills a chosen row with rather than the base theme's own fifth.
            ["ThemeAccentColor"] = _primary,
            ["ThemeAccentColor2"] = WithAlpha(_primary, 0x99),
            ["ThemeAccentColor3"] = WithAlpha(_primary, 0x66),
            ["ThemeAccentColor4"] = selection,
            ["ThemeAccentBrush"] = Fill(_primary),
            ["ThemeAccentBrush2"] = Fill(WithAlpha(_primary, 0x99)),
            ["ThemeAccentBrush3"] = Fill(WithAlpha(_primary, 0x66)),
            ["ThemeAccentBrush4"] = Fill(selection),

            // --- the look's own names ------------------------------------------------------------- //
            [Bg] = Fill(grounds.Bg),
            [Elevated] = Fill(grounds.Elevated),
            [Sunken] = Fill(grounds.Sunken),
            [SunkenClear] = Fill(WithAlpha(grounds.Sunken, 0)),
            [BorderClear] = Fill(WithAlpha(grounds.Border, 0)),
            [Foreground] = Fill(grounds.Fg),
            [Muted] = Fill(grounds.Muted),
            [Faint] = Fill(grounds.Faint),
            [BorderLine] = Fill(grounds.Border),
            [Strong] = Fill(grounds.Strong),

            // What a tab that is not the one being read is filled with when the pointer is on it, and the same
            // colour at no alpha for the rest of the time. The two are one pair rather than a fill and
            // "nothing", because a tab at rest is not filled with nothing, it is filled with the strip's own
            // ground, which is what a clear fill has to be if the fade is to change the alpha alone
            // (see `SunkenClear`).
            [TabHover] = Fill(TabFill(grounds)),
            [TabClear] = Fill(WithAlpha(TabFill(grounds), 0)),

            [Primary] = Fill(_primary),
            [PrimaryBright] = Fill(_primaryBright),
            [PrimaryText] = Fill(_primaryText),
            [Accent] = Fill(_accent),
            [AccentWash] = Fill(_accentWash),
            [AccentBrightWash] = Fill(_accentBrightWash),

            // The line between two docks, and the same line under the pointer. Both are made here rather
            // than where the splitter is styled, because a hairline is a gradient with hard stops and a
            // gradient cannot be told to take a colour from a resource: made in the look they are entries
            // of it, so a variant switched or a colour recoloured draws the line it names now.
            [SplitterDown] = Hairline(vertical: true, grounds.Border),
            [SplitterAcross] = Hairline(vertical: false, grounds.Border),
            [SplitterDownHover] = Hairline(vertical: true, _accent),
            [SplitterAcrossHover] = Hairline(vertical: false, _accent),

            [Selection] = Fill(selection),
            // A tile is a cell of a grid, and its wash is the ink rather than the primary: it covers the
            // whole cell, and the primary over part of one would read as a chosen surface laid on the
            // grid rather than as the cell the entry stands in. The pointer's wash is the stronger of the
            // two, because what the pointer is on is the live answer and a choice is the quiet one.
            [Contract.PaletteKeys.TileHover] = Fill(WithAlpha(grounds.Fg, 0x33)),
            [Contract.PaletteKeys.TileSelection] = Fill(WithAlpha(grounds.Fg, 0x1A)),
            [Shadow] = grounds.Raised,
            [Ring] = _ring,
            // The semantic states, in the set the look states. What a state is coloured is not a preference, and
            // both variants ship the same bright set: a filled mark's picture is the light ink, and those are the
            // colours it reads on. A user who wants the two looks apart states them apart in the file. The older
            // pairs point at the same answers so a mark that names one of them is drawn in the semantic colour
            // too.
            [Contract.PaletteKeys.Add] = Fill(grounds.Semantic.Success),
            [Contract.PaletteKeys.AddBackground] = Fill(WithAlpha(grounds.Semantic.Success, 0x24)),
            [Warn] = Fill(grounds.Semantic.Warning),
            [Contract.PaletteKeys.WarnBackground] = Fill(WithAlpha(grounds.Semantic.Warning, 30)),
            [DelInk] = Fill(grounds.Semantic.Error),
            [DelBackground] = Fill(WithAlpha(grounds.Semantic.Error, 0x24)),
            [DelWash] = Fill(WithAlpha(grounds.Semantic.Error, 0x2E)),
            [Contract.PaletteKeys.Disabled] = Fill(grounds.Semantic.Disabled),
            [Contract.PaletteKeys.Modify] = Fill(grounds.Semantic.Modify),
            [Contract.PaletteKeys.Warning] = Fill(grounds.Semantic.Warning),
            [Contract.PaletteKeys.Error] = Fill(grounds.Semantic.Error),
            [Contract.PaletteKeys.Fail] = Fill(grounds.Semantic.Fail),
            [Contract.PaletteKeys.Success] = Fill(grounds.Semantic.Success),
            [Contract.PaletteKeys.Allow] = Fill(grounds.Semantic.Allow),
            [Contract.PaletteKeys.Disallow] = Fill(grounds.Semantic.Disallow),
            [Contract.PaletteKeys.Force] = Fill(grounds.Semantic.Force),
            [Contract.PaletteKeys.ForceWash] = Fill(WithAlpha(grounds.Semantic.Force, 0x2E)),
            [Contract.PaletteKeys.StatusAlpha] = Fill(grounds.Semantic.StatusAlpha),
            [Contract.PaletteKeys.StatusBeta] = Fill(grounds.Semantic.StatusBeta),
            [Contract.PaletteKeys.StatusDelta] = Fill(grounds.Semantic.StatusDelta),
        };

    /// <summary>
    /// What a tab the pointer is on is filled with, which is also what a tab at rest is filled with at no
    /// alpha.
    /// </summary>
    /// <remarks>
    /// Halfway back to the ground the lit tab is drawn on, because a tab that is already the sunken ground
    /// has no sunken state left to take.
    /// </remarks>
    /// <param name="grounds">The variant's own neutrals.</param>
    /// <returns>The colour.</returns>
    private static Color TabFill(Grounds grounds) => Mix(grounds.Sunken, grounds.Elevated, 0.5);

    /// <summary>
    /// One pixel of line through the middle of a splitter, in the colour it is given.
    /// </summary>
    /// <remarks>
    /// A gradient with hard stops rather than a colour, because there is nothing to put a line in: a
    /// splitter is one surface with no template part a theme may address, so painting the grip clear and
    /// the middle of it not is the only way to draw one pixel of line inside the grip's own width. The
    /// stops are placed from that width rather than from the pixel, so the line is a line whatever the
    /// grip is widened to.
    /// <para>
    /// The colour is a parameter rather than the accent the two hover brushes happen to use, because the
    /// line drawn at rest is the border's own and that one differs by variant, which is also why these
    /// are made here, where the variant's neutrals are, rather than where a splitter is styled.
    /// </para>
    /// </remarks>
    /// <param name="vertical">Whether the line runs down the splitter rather than across it.</param>
    /// <param name="colour">What the line is drawn in.</param>
    private static IBrush Hairline(bool vertical, Color colour)
    {
        var half = 0.5 / DockArea.SplitterSize;
        var clear = Colors.Transparent;

        return new LinearGradientBrush
        {
            StartPoint = vertical
                ? new RelativePoint(0, 0.5, RelativeUnit.Relative)
                : new RelativePoint(0.5, 0, RelativeUnit.Relative),
            EndPoint = vertical
                ? new RelativePoint(1, 0.5, RelativeUnit.Relative)
                : new RelativePoint(0.5, 1, RelativeUnit.Relative),
            GradientStops =
            {
                new GradientStop(clear, 0),
                new GradientStop(clear, 0.5 - half),
                new GradientStop(colour, 0.5 - half),
                new GradientStop(colour, 0.5 + half),
                new GradientStop(clear, 0.5 + half),
                new GradientStop(clear, 1),
            },
        };
    }

    /// <summary>What the whole program is set in.</summary>
    private static Style[] Type() =>
        [
            // Text is not a control, so it does not take the rule below; both are needed.
            On(
                selector => selector.OfType<TextBlock>(),
                new Setter(TextBlock.FontFamilyProperty, Face),
                new Setter(TextBlock.FontSizeProperty, BodySize)
            ),
            On(
                selector => selector.OfType<TemplatedControl>(),
                new Setter(TemplatedControl.FontFamilyProperty, Face),
                new Setter(TemplatedControl.FontSizeProperty, BodySize)
            ),
        ];

    /// <summary>
    /// What a piece of text is, said as a class rather than as a number written where the text is.
    /// </summary>
    /// <remarks>
    /// The design has one size for a heading, one for a body, one for a secondary line, and one
    /// <b>label</b>: eleven pixels, bold, letter-spaced, and set by the caller in capitals, which is
    /// the design's loudest small thing and the reason a section or a column of a table reads as a
    /// header rather than as more text.
    /// <para>
    /// They are classes on <see cref="TextBlock"/> rather than a rule per control because text is not a
    /// control: what is being said about it belongs to the text, and travels with it wherever it is put.
    /// </para>
    /// </remarks>
    private static Style[] Roles() =>
        [
            On(
                selector => selector.OfType<TextBlock>().Class("title"),
                new Setter(TextBlock.FontSizeProperty, 16.0),
                new Setter(TextBlock.FontWeightProperty, FontWeight.SemiBold)
            ),
            On(
                selector => selector.OfType<TextBlock>().Class("label"),
                new Setter(TextBlock.FontSizeProperty, 11.0),
                new Setter(TextBlock.FontWeightProperty, FontWeight.Bold),
                new Setter(TextBlock.LetterSpacingProperty, 0.8),
                // Muted rather than faint: a label is small and set in capitals, so it needs the
                // contrast a step of ink gives rather than the step kept for what is read past.
                Brushed(TextBlock.ForegroundProperty, Muted)
            ),
            On(
                selector => selector.OfType<TextBlock>().Class("pill"),
                new Setter(TextBlock.FontSizeProperty, 11.0),
                new Setter(TextBlock.FontWeightProperty, FontWeight.Bold)
            ),
            On(
                selector => selector.OfType<TextBlock>().Class("section"),
                new Setter(TextBlock.FontSizeProperty, 13.0),
                new Setter(TextBlock.FontWeightProperty, FontWeight.SemiBold)
            ),
            On(
                selector => selector.OfType<TextBlock>().Class("empty"),
                new Setter(TextBlock.FontSizeProperty, 20.0),
                Brushed(TextBlock.ForegroundProperty, Muted)
            ),
            On(
                selector => selector.OfType<TextBlock>().Class("caption"),
                new Setter(TextBlock.FontSizeProperty, 12.5)
            ),
            On(
                selector => selector.OfType<TextBlock>().Class("muted"),
                Brushed(TextBlock.ForegroundProperty, Muted)
            ),
            On(
                selector => selector.OfType<TextBlock>().Class("faint"),
                Brushed(TextBlock.ForegroundProperty, Faint)
            ),
            On(
                selector => selector.OfType<TextBlock>().Class("mono"),
                new Setter(TextBlock.FontFamilyProperty, Monospace),
                new Setter(TextBlock.FontSizeProperty, 12.5)
            ),
        ];

    /// <summary>
    /// Every control the kernel and the plugins build their content out of.
    /// </summary>
    /// <remarks>
    /// A control sits on the elevated ground with one border; under the pointer it drops to the sunken
    /// one and its border firms up, which is the whole of the interaction a control has beyond being
    /// chosen. Everything is rounded (a card at eight, a control at five) because the design is a
    /// raised one rather than a flat one.
    /// </remarks>
    private static Style[] Content() =>
        [
            // The window is the ground the cards sit on, where the base theme would have it be the same
            // colour as a card: the design is a stack of surfaces, and that only reads if there is a
            // ground beneath them.
            On(selector => selector.OfType<Window>(), Brushed(TemplatedControl.BackgroundProperty, Bg)),

            On(
                selector => Pressable(selector),
                Brushed(TemplatedControl.BackgroundProperty, Elevated),
                new Setter(TemplatedControl.BorderThicknessProperty, Edge),
                Brushed(TemplatedControl.BorderBrushProperty, BorderLine),
                new Setter(TemplatedControl.CornerRadiusProperty, Small),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(11, 5)),
                new Setter(TemplatedControl.TransitionsProperty, Fading())
            ),
            On(
                selector => Pressable(selector).Class(":pointerover"),
                Brushed(TemplatedControl.BackgroundProperty, Sunken),
                Brushed(TemplatedControl.BorderBrushProperty, Strong)
            ),

            // The one action a surface exists for: filled with the primary, in the ink the design names
            // for it, and set a weight heavier so that it reads as the thing to do.
            On(
                selector => Pressable(selector).Class(PrimaryAction),
                Brushed(TemplatedControl.BackgroundProperty, Primary),
                Brushed(TemplatedControl.ForegroundProperty, PrimaryText),
                new Setter(TemplatedControl.FontWeightProperty, FontWeight.SemiBold)
            ),
            On(
                selector => Pressable(selector).Class(PrimaryAction).Class(":pointerover"),
                Brushed(TemplatedControl.BackgroundProperty, PrimaryBright)
            ),

            // A tool is a square hit area and a ghost is the same idea with a word in it: both draw
            // nothing of their own until the pointer is on them. They are what the chrome is made of,
            // where a row of raised cards would read as a row of things to do rather than to press.
            On(
                selector => Pressable(selector).Class("tool"),
                Brushed(TemplatedControl.BackgroundProperty, SunkenClear),
                Brushed(TemplatedControl.BorderBrushProperty, BorderClear),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(0)),
                new Setter(ContentControl.HorizontalContentAlignmentProperty, HorizontalAlignment.Center),
                new Setter(ContentControl.VerticalContentAlignmentProperty, VerticalAlignment.Center),
                new Setter(Layoutable.WidthProperty, 28.0),
                new Setter(Layoutable.HeightProperty, 28.0)
            ),
            On(
                selector => Pressable(selector).Class("ghost"),
                Brushed(TemplatedControl.BackgroundProperty, SunkenClear),
                Brushed(TemplatedControl.BorderBrushProperty, BorderClear)
            ),
            On(
                selector => Pressable(selector).Class("tool").Class(":pointerover"),
                Brushed(TemplatedControl.BackgroundProperty, Sunken),
                Brushed(TemplatedControl.BorderBrushProperty, BorderLine)
            ),
            On(
                selector => Pressable(selector).Class("ghost").Class(":pointerover"),
                Brushed(TemplatedControl.BackgroundProperty, Sunken),
                Brushed(TemplatedControl.BorderBrushProperty, BorderLine)
            ),

            // A tool that is on is filled with the primary, the way the one action a surface exists for is:
            // what a toolbar's tool shows is a state, and a state takes the colour the program says a thing
            // chosen is. Its own hover is named as well, because a fill and a hover are two answers to one
            // property and the later rule is the one that is read: without it, a tool that is on would go back
            // to the sunken hover whenever the pointer found it.
            On(
                selector => Pressable(selector).Class("tool").Class(OnClass),
                Brushed(TemplatedControl.BackgroundProperty, Primary),
                Brushed(TemplatedControl.ForegroundProperty, PrimaryText)
            ),
            On(
                selector => Pressable(selector).Class("tool").Class(OnClass).Class(":pointerover"),
                Brushed(TemplatedControl.BackgroundProperty, PrimaryBright)
            ),

            On(
                selector => selector.OfType<TextBox>(),
                // A field is a well in the panel rather than a second panel: the same fill as the
                // strip would make the two read as one surface, and a field has to be told from what
                // holds it.
                Brushed(TemplatedControl.BackgroundProperty, Sunken),
                new Setter(TemplatedControl.BorderThicknessProperty, Edge),
                Brushed(TemplatedControl.BorderBrushProperty, BorderLine),
                new Setter(TemplatedControl.CornerRadiusProperty, Small),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(8, 4)),
                new Setter(Layoutable.MinHeightProperty, RowHeight),
                // A field is a row tall and the ink in it is one line, so the two are not the same
                // height, and the base theme aligns the whole of a field's content by this: left as it
                // comes, the line stands at the top of the box. Left alone across, since that same
                // alignment sizes the field's content where it is set.
                new Setter(TextBox.VerticalContentAlignmentProperty, VerticalAlignment.Center),
                new Setter(TemplatedControl.TransitionsProperty, Fading())
            ),
            On(
                selector => selector.OfType<ComboBox>(),
                Brushed(TemplatedControl.BackgroundProperty, Sunken),
                new Setter(TemplatedControl.BorderThicknessProperty, Edge),
                Brushed(TemplatedControl.BorderBrushProperty, BorderLine),
                new Setter(TemplatedControl.CornerRadiusProperty, Small),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(8, 2)),
                new Setter(Layoutable.MinHeightProperty, RowHeight),
                new Setter(TemplatedControl.TransitionsProperty, Fading())
            ),
            On(
                selector => selector.OfType<ComboBoxItem>(),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(8, 4)),
                new Setter(Layoutable.MinHeightProperty, RowHeight),
                new Setter(TemplatedControl.CornerRadiusProperty, Small)
            ),
            // A list is a pane rather than a card, for the reason a tree is: what it is drawn in is the
            // ground of whatever holds it, and a card of its own inside a dock, with an edge and a corner
            // of its own, boxed in by the dock's own edges, reads as a surface laid on the dock rather than
            // as the part of the window the entries are read in. Nothing is drawn around it here, which is
            // said because the base theme does draw something: its border would be that card.
            On(
                selector => selector.OfType<ListBox>(),
                new Setter(TemplatedControl.BorderThicknessProperty, new Thickness(0)),
                // No room around the rows: a padding at the list's own edge would leave a strip of the ground
                // beside every row, and rows that carry a colour or a hover wash are read as one surface.
                new Setter(TemplatedControl.PaddingProperty, new Thickness(0))
            ),
            On(
                selector => selector.OfType<ListBoxItem>(),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(8, 4)),
                new Setter(Layoutable.MinHeightProperty, RowHeight),
                new Setter(TemplatedControl.CornerRadiusProperty, Small),
                // A row is a part of the list's surface rather than a card of its own: the base theme leaves a
                // border and a margin that read as a one-pixel gap between two rows, which a colour or a hover
                // wash then stops at.
                new Setter(TemplatedControl.BorderThicknessProperty, new Thickness(0)),
                new Setter(Layoutable.MarginProperty, new Thickness(0))
            ),
            // One wash for every chosen row, named against the part the base theme paints rather than
            // the item: the item's own background is what the template binds, and a style on the item
            // would be a value the presenter could ignore. The base theme reaches for the accent itself
            // here, which is a solid fill in some of its templates and a wash in others, so the wash is
            // stated once for a listing and once for a tree.
            On(
                selector =>
                    selector
                        .OfType<ListBoxItem>()
                        .Class(":selected")
                        .Template()
                        .Name("PART_ContentPresenter"),
                Brushed(ContentPresenter.BackgroundProperty, Selection)
            ),
            // A tree is a pane rather than a card: the one edge it is read by is the ground the dock that
            // holds it draws, and no corner is rounded off. It used to be drawn with a radius, which read as a
            // surface laid on the dock rather than as the part of the window the steps are read in.
            //
            // Nothing is drawn around it here, which is stated only because the base theme draws something: its
            // border would draw that one edge a second time, beside the ground's own and twice as thick, and
            // would box in the three sides that are the window's edge and belong to no surface of this program.
            On(
                selector => selector.OfType<TreeView>(),
                new Setter(TemplatedControl.BorderThicknessProperty, new Thickness(0)),
                // No room across the pane: a step's wash and its hover reach both edges of the dock, and
                // padding at the tree's own edge would leave a strip of the ground beside every row.
                new Setter(TemplatedControl.PaddingProperty, new Thickness(0, 4))
            ),
            On(
                selector => selector.OfType<TreeViewItem>(),
                // No room across: a row's wash and its hover are the panel's width, and a padding at the
                // item's own edge leaves a strip of the ground beside both.
                new Setter(TemplatedControl.PaddingProperty, new Thickness(0, 1)),
                // A step of a tree is a row of its own height rather than a listing's, and the room between two
                // steps is stated below rather than being the difference between that height and what a step
                // draws. See the two constants named here for why each is what it is.
                new Setter(Layoutable.MinHeightProperty, TreeRowHeight),
                // A tree is a list of places rather than a stack of cards: its wash reaches every edge of the
                // row, so a corner on it would be a corner cut out of the panel.
                new Setter(TemplatedControl.CornerRadiusProperty, new CornerRadius(0))
            ),
            // The room under a step, which is also the room between a step and whatever it holds: the presenter
            // is what the row's own line is drawn in, and the steps under it are laid out directly below it, so
            // the room left here is what the first of them stands off by. Left to the difference between the
            // row's height and the band it draws, that room lands under the row's cell instead of under the
            // line, which is where nothing is ever drawn, and a step reads as being further from the line of
            // its parent than from the step beside it.
            On(
                selector => selector.OfType<TreeViewItem>().Template().Name("PART_HeaderPresenter"),
                new Setter(Layoutable.MarginProperty, new Thickness(0, 0, 0, TreeRowRoom))
            ),
            // The chosen row is painted once, by the base theme, on the SelectionBorder. A wash on the header
            // presenter as well would be a second fill inside the first, and the row would read as two boxes.
            // The arrow says what the step is, and it says it from the step's own state: the base theme's
            // chevron is a toggle button bound to the step, so the state is already there to select on. The
            // two states are two style values rather than one binding, because a value a style hands a
            // control is applied when the control is dressed and is not asked again, a binding put there
            // reads the state once and goes on saying what it read. The turn is a transition on the same
            // property, which is what makes it animated without becoming a second state to keep in step.
            // The part is named as the base theme names it, since that is what a template part is found by:
            // a name of this program's own would be a style that applies to nothing at all.
            On(
                selector => selector.OfType<TreeViewItem>().Template().Name(Chevron),
                new Setter(Layoutable.MarginProperty, new Thickness(6, 0, 6, 0)),
                new Setter(
                    Layoutable.HorizontalAlignmentProperty,
                    HorizontalAlignment.Left
                ),
                new Setter(Visual.RenderTransformProperty, TransformOperations.Parse("rotate(0deg)")),
                new Setter(
                    Visual.TransitionsProperty,
                    new Transitions
                    {
                        Motion.Transform(Visual.RenderTransformProperty, Motion.State),
                    }
                )
            ),
            On(
                selector => selector.OfType<TreeViewItem>().Template().Name(Chevron).Class(":checked"),
                new Setter(Visual.RenderTransformProperty, TransformOperations.Parse("rotate(45deg)"))
            ),
            // A vertical bar is a mark over what it scrolls rather than a column of its own: it is
            // overlaid by the ScrollViewer template below, has no arrow at either end, and is two
            // thirds of the panel's edge wide. It is drawn only while the pointer is in the pane, and
            // the thumb is a pill so both of its ends are round.
            On(
                selector => selector.OfType<ScrollBar>().Class(":vertical"),
                new Setter(Layoutable.WidthProperty, 10.0),
                new Setter(Layoutable.MinWidthProperty, 10.0),
                new Setter(TemplatedControl.BackgroundProperty, Brushes.Transparent),
                new Setter(Visual.OpacityProperty, 0.0),
                new Setter(TemplatedControl.TemplateProperty, VerticalBar()),
                new Setter(
                    Visual.TransitionsProperty,
                    new Transitions
                    {
                        Motion.Fade(Visual.OpacityProperty, Motion.State),
                    }
                )
            ),
            On(
                selector => selector.OfType<ScrollBar>().Class(":vertical").Class(":pointerover"),
                new Setter(Visual.OpacityProperty, 0.9)
            ),
            On(
                selector => selector.OfType<ScrollViewer>().Class(":pointerover").Template().Name("PART_VerticalScrollBar"),
                new Setter(Visual.OpacityProperty, 0.55)
            ),
            On(
                selector => selector.OfType<ScrollBar>().Template().Name("thumb"),
                new Setter(TemplatedControl.TemplateProperty, RoundedThumb())
            ),
            // The scrollbars are children of the same cell as the content rather than columns beside
            // it, so a bar is drawn over the rows and never takes room from them.
            On(
                selector => selector.OfType<ScrollViewer>(),
                new Setter(TemplatedControl.TemplateProperty, OverlayScrolling())
            ),
            On(
                selector => selector.OfType<MenuItem>(),
                new Setter(TemplatedControl.CornerRadiusProperty, Small),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(8, 4)),
                // Centred, because the menu bar is taller than a menu item: left stretched, an item's
                // word sits at its top and the bar reads as if it were two rows high.
                new Setter(Layoutable.VerticalAlignmentProperty, VerticalAlignment.Center),
                new Setter(ContentControl.VerticalContentAlignmentProperty, VerticalAlignment.Center),
                new Setter(TemplatedControl.TransitionsProperty, Fading())
            ),
            // A forced action is drawn as what it is: the red the program draws a failure in, because what it
            // does is past the checks every other action makes. Its picture is the mark of an item's picture
            // read from the item's own ink, so it is drawn in the same red without being told.
            On(
                selector => selector.OfType<MenuItem>().Class(Forced),
                Brushed(TemplatedControl.ForegroundProperty, DelInk)
            ),
            On(
                selector => selector.OfType<ContextMenu>(),
                Brushed(TemplatedControl.BackgroundProperty, Elevated),
                new Setter(TemplatedControl.BorderThicknessProperty, Edge),
                Brushed(TemplatedControl.BorderBrushProperty, BorderLine),
                new Setter(TemplatedControl.CornerRadiusProperty, Radius),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(4))
            ),
            // The menus a menu button opens are square, as the menus below them are: the item template draws a
            // submenu's panel itself and leaves it square, and a rounded first level over square submenus reads
            // as two menus of two designs. A card is the shape for a dialog, not for a list of commands.
            On(
                selector => selector.OfType<MenuFlyoutPresenter>(),
                Brushed(TemplatedControl.BackgroundProperty, Elevated),
                new Setter(TemplatedControl.BorderThicknessProperty, Edge),
                Brushed(TemplatedControl.BorderBrushProperty, BorderLine),
                new Setter(TemplatedControl.CornerRadiusProperty, new CornerRadius(0))
            ),
            On(
                selector => selector.OfType<FlyoutPresenter>(),
                Brushed(TemplatedControl.BackgroundProperty, Elevated),
                new Setter(TemplatedControl.BorderThicknessProperty, Edge),
                Brushed(TemplatedControl.BorderBrushProperty, BorderLine),
                new Setter(TemplatedControl.CornerRadiusProperty, Radius)
            ),
            On(
                selector => selector.OfType<TabItem>(),
                new Setter(TemplatedControl.CornerRadiusProperty, Small),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(12, 6))
            ),
            On(
                selector => selector.OfType<CheckBox>(),
                new Setter(Layoutable.MinHeightProperty, RowHeight),
                new Setter(TemplatedControl.TransitionsProperty, Fading())
            ),
            On(
                selector => selector.OfType<RadioButton>(),
                new Setter(Layoutable.MinHeightProperty, RowHeight),
                new Setter(TemplatedControl.TransitionsProperty, Fading())
            ),
            On(
                selector => selector.OfType<NumericUpDown>(),
                new Setter(Layoutable.MinHeightProperty, RowHeight),
                new Setter(TemplatedControl.CornerRadiusProperty, Small)
            ),
            On(
                selector => selector.OfType<ButtonSpinner>(),
                new Setter(TemplatedControl.CornerRadiusProperty, Small)
            ),
            // A bar is a plain rectangle rather than a pill, drawn as one surface: the whole of it is outlined in
            // the primary, the part that is done is the primary itself, and the part that is not is a wash of that
            // same primary, the `selection` the design already spends on what is chosen. Which of the two the
            // fill is comes from the base theme's own template, which paints `PART_Indicator` with the bar's
            // `Foreground` and the track behind it with its `Background`.
            On(
                selector => selector.OfType<ProgressBar>(),
                new Setter(Layoutable.HeightProperty, 10.0),
                new Setter(TemplatedControl.CornerRadiusProperty, new CornerRadius(0)),
                Brushed(TemplatedControl.BackgroundProperty, Selection),
                Brushed(TemplatedControl.BorderBrushProperty, Primary),
                new Setter(TemplatedControl.BorderThicknessProperty, Edge),
                Brushed(TemplatedControl.ForegroundProperty, Primary)
            ),
            On(
                selector => selector.OfType<Slider>(),
                new Setter(Layoutable.MinHeightProperty, RowHeight)
            ),
            On(
                selector => selector.OfType<Expander>(),
                new Setter(TemplatedControl.CornerRadiusProperty, Radius)
            ),
            On(
                selector => selector.OfType<GroupBox>(),
                new Setter(TemplatedControl.BorderThicknessProperty, Edge),
                Brushed(TemplatedControl.BorderBrushProperty, BorderLine),
                new Setter(TemplatedControl.CornerRadiusProperty, Radius)
            ),
            On(
                selector => selector.OfType<SplitButton>(),
                new Setter(TemplatedControl.CornerRadiusProperty, Small),
                new Setter(TemplatedControl.BorderThicknessProperty, Edge),
                Brushed(TemplatedControl.BorderBrushProperty, BorderLine)
            ),
            On(
                selector => selector.OfType<DropDownButton>(),
                new Setter(TemplatedControl.CornerRadiusProperty, Small),
                new Setter(TemplatedControl.BorderThicknessProperty, Edge),
                Brushed(TemplatedControl.BorderBrushProperty, BorderLine)
            ),
            On(
                selector => selector.OfType<Separator>(),
                new Setter(Layoutable.HeightProperty, 1.0),
                Brushed(TemplatedControl.BackgroundProperty, BorderLine)
            ),
            On(
                selector => selector.OfType<ToolTip>(),
                Brushed(TemplatedControl.BackgroundProperty, Elevated),
                new Setter(TemplatedControl.BorderThicknessProperty, Edge),
                Brushed(TemplatedControl.BorderBrushProperty, BorderLine),
                new Setter(TemplatedControl.CornerRadiusProperty, Small),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(8, 4))
            ),
        ];

    /// <summary>
    /// The template parts the base theme colours itself.
    /// </summary>
    /// <remarks>
    /// The base theme draws most states on a control's template rather than on the control, a hovered
    /// row's fill, a focused field's edge, the tick in a box, so a rule for the control cannot reach
    /// them and the part has to be named. Every rule here carries an activator as well as the part
    /// name: Avalonia ranks an activated setter above a template binding and above a plain setter,
    /// which is what it takes to be heard over the base theme's styling of the same place.
    /// </remarks>
    private static Style[] Parts() =>
        [
            // The base theme paints a hovered or held button's own part, and firmed up its border to a
            // weight the design does not have; both are said again here.
            On(
                selector => Pressable(selector).Template().Name("PART_ContentPresenter"),
                new Setter(ContentPresenter.TransitionsProperty, Fading())
            ),
            On(
                selector =>
                    Pressable(selector).Class(":pointerover").Template().Name("PART_ContentPresenter"),
                Brushed(ContentPresenter.BorderBrushProperty, Strong)
            ),
            On(
                selector =>
                    Pressable(selector).Class(PrimaryAction).Class(":pointerover").Template().Name("PART_ContentPresenter"),
                Brushed(ContentPresenter.BorderBrushProperty, Primary)
            ),

            // A tab and the cross it carries are buttons this look draws itself, so the rule above leaves
            // them out, and what it leaves out is exactly what has to be said for them, since a hover there
            // would otherwise firm the part's border with the base theme's brush, at once, while the fill
            // behind it fades: the two arriving at different times is what a flicker is. Both are said again
            // here, against the part, because a button's template is what paints its own background, border
            // and the fill a held one is given.
            //
            // What is deliberately *not* said for them is the part's own transition. The look gives one to
            // every other button; here it is left out, because a button that is already fading its own
            // background hands the part a new brush on each frame of that fade, so a transition on the part
            // has nothing to animate but a value that is itself moving, is begun again by every frame of the
            // first, and arrives nowhere. A fade that never arrives is a highlight that flickers.
            On(
                selector =>
                    selector
                        .OfType<Button>()
                        .Class(DockArea.TitleClass)
                        .Class(":pointerover")
                        .Template()
                        .Name("PART_ContentPresenter"),
                Brushed(ContentPresenter.BorderBrushProperty, BorderLine)
            ),
            On(
                selector => selector.OfType<Button>().Class(DockArea.TitleClass).Class(":pressed").Template().Name("PART_ContentPresenter"),
                Brushed(ContentPresenter.BackgroundProperty, Strong)
            ),
            On(
                selector =>
                    selector.OfType<Button>().Class(DockArea.CloseClass).Class(":pressed").Template().Name("PART_ContentPresenter"),
                new Setter(ContentPresenter.BackgroundProperty, Brushes.Transparent)
            ),

            // A chosen box and a chosen radio are filled with the primary and marked in the ink the
            // design names for it.
            On(
                selector => selector.OfType<CheckBox>().Class(":checked").Template().Name("border"),
                Brushed(Border.BackgroundProperty, Primary),
                Brushed(Border.BorderBrushProperty, Primary)
            ),
            On(
                selector => selector.OfType<CheckBox>().Class(":checked").Template().Name("checkMark"),
                Brushed(Shape.FillProperty, PrimaryText)
            ),
            On(
                selector => selector.OfType<CheckBox>().Class(":indeterminate").Template().Name("border"),
                Brushed(Border.BackgroundProperty, Primary),
                Brushed(Border.BorderBrushProperty, Primary)
            ),
            On(
                selector =>
                    selector.OfType<CheckBox>().Class(":indeterminate").Template().Name("indeterminateMark"),
                Brushed(Shape.FillProperty, PrimaryText)
            ),
            On(
                selector => selector.OfType<RadioButton>().Class(":checked").Template().Name("border"),
                Brushed(Shape.FillProperty, Primary),
                Brushed(Shape.StrokeProperty, Primary)
            ),
            On(
                selector => selector.OfType<RadioButton>().Class(":checked").Template().Name("checkMark"),
                Brushed(Shape.FillProperty, PrimaryText)
            ),

            // A field that has focus keeps its one border and grows the ring the design draws: a shadow
            // with a spread and no blur, which is an outline two pixels out from the border box. The
            // border itself does not move, because a focus is a thing beside the field rather than a
            // change to it.
            On(
                selector => selector.OfType<TextBox>().Class(":focus").Template().Name("border"),
                new Setter(Border.BorderThicknessProperty, Edge),
                Brushed(Border.BorderBrushProperty, BorderLine),
                Brushed(Border.BoxShadowProperty, Ring)
            ),

            On(
                selector => selector.OfType<Slider>().Template().Name("TrackBackground"),
                new Setter(Border.BorderThicknessProperty, new Thickness(2)),
                Brushed(Border.BorderBrushProperty, BorderLine)
            ),

            // A menu and a tooltip are raised surfaces, and the shadow belongs to the part that draws
            // them rather than to the control, which has none of its own to set.
            On(
                selector => selector.OfType<MenuFlyoutPresenter>().Template().Name("LayoutRoot"),
                Brushed(Border.BoxShadowProperty, Shadow)
            ),
            On(
                selector => selector.OfType<FlyoutPresenter>().Template().Name("LayoutRoot"),
                Brushed(Border.BoxShadowProperty, Shadow)
            ),
            On(
                selector => selector.OfType<ToolTip>().Template().Name("PART_ContentPresenter"),
                Brushed(ContentPresenter.BoxShadowProperty, Shadow)
            ),

            // Every part that changes colour on a state fades into it.
            On(
                selector => selector.OfType<TemplatedControl>().Template().Name("PART_ContentPresenter"),
                new Setter(ContentPresenter.TransitionsProperty, Fading())
            ),

            // A step of a list or a grid is the one place the rule above is not wanted as it stands. A row or
            // a tile the pointer is merely over takes its mark at once, a highlight that trailed the cursor
            // would read as the program being slow, and a highlight is the last thing that may feel lagged,
            // while what is *chosen* is a statement about the entry rather than a report of where the pointer
            // is, so its wash is allowed to arrive as a fade. The two states are therefore told apart here: the
            // unchosen one is given a set with nothing in it, which cancels the fade the rule above hands every
            // presenter, and the chosen one keeps it. The chosen rule is the one that animates, because the
            // transition is in place before the background it fades, the chosen ground comes from the base
            // theme's own rule, which ranks below this one and so is applied after it.
            //
            // Both name the part, because the ground a step changes is the presenter's and not the step's: a
            // rule on the item would set a property the template only binds from, not the one the base theme
            // paints. Both are activated (by being unchosen, and by being chosen) and an activated setter
            // outranks the plain rule above, which is what lets them be heard over it at all.
            On(
                selector => selector
                    .OfType<ListBoxItem>()
                    .Not(previous => previous.Class(":selected"))
                    .Template()
                    .Name("PART_ContentPresenter"),
                new Setter(ContentPresenter.TransitionsProperty, Steady())
            ),
            On(
                selector => selector
                    .OfType<ListBoxItem>()
                    .Class(":selected")
                    .Template()
                    .Name("PART_ContentPresenter"),
                new Setter(ContentPresenter.TransitionsProperty, Fading())
            ),
            On(
                selector => selector.OfType<TemplatedControl>().Template().Name("PART_HeaderPresenter"),
                new Setter(ContentPresenter.TransitionsProperty, Fading())
            ),
            On(
                selector => selector.OfType<TemplatedControl>().Template().Name("border"),
                new Setter(Border.TransitionsProperty, Fading())
            ),
            On(
                selector => selector.OfType<TemplatedControl>().Template().Name("checkMark"),
                new Setter(Shape.TransitionsProperty, Fading())
            ),

            // The fill of a bar is sized by the control rather than by the look: the width of `PART_Indicator`
            // is written on every step, and this is what turns one written number into a movement. Read off the
            // part rather than the bar, because it is the part the width is written on.
            On(
                selector => selector.OfType<ProgressBar>().Template().Name("PART_Indicator"),
                new Setter(Border.TransitionsProperty, Tweening())
            ),
        ];

    /// <summary>
    /// The surfaces the shell owns: the row the menu and the window's buttons share, the dock strips, and
    /// the grabs between regions.
    /// </summary>
    /// <remarks>
    /// Chrome is the elevated ground with one border under it, so the window reads as a stack of cards:
    /// the row at the top, each strip, and the content between them. A dock's tabs are a segmented
    /// control (one bordered rounded container, the tab being shown filled with the primary) which is
    /// the design's own answer to a tab strip and the reason there is no underline anywhere.
    /// </remarks>
    private Style[] Chrome() =>
        [
            // The row a window's menu and its own buttons share: the elevated ground with the one line along
            // its foot that separates it from the dock area, which stands on the window's own ground. The menu
            // bar inside the row is transparent on purpose: a bar painted with its own fill would take every
            // pixel of itself out of the toolkit's hands, and the press that moves a window would then work
            // everywhere in the row except the empty space of the bar, which is where it is aimed. What is set
            // here is what a press cannot do without, the room a menu needs and the room on the right the
            // buttons are in.
            // The row a window's menu and its own buttons share is the header step: a band across the
            // top of the window, a step into the panels under it rather than at their face. It used to
            // be the panel's own fill, which left the top row and the docks as one surface.
            On(
                selector => selector.OfType<Border>().Class(TitleBarClass),
                Brushed(Border.BackgroundProperty, Sunken),
                new Setter(Border.BorderThicknessProperty, new Thickness(0, 0, 0, 1)),
                Brushed(Border.BorderBrushProperty, BorderLine),
                // The room the window's own buttons take is kept by the row itself rather than by a menu
                // inside it: the menu is a button now, and a row that left the room to a menu would draw
                // its first word under the three lights on macOS or under the three marks on Windows.
                new Setter(Border.PaddingProperty, MenuBarPadding),
                new Setter(Layoutable.MinHeightProperty, MenuBarHeight)
            ),
            On(
                selector => selector.OfType<Menu>().Class(MenuBarClass),
                new Setter(TemplatedControl.PaddingProperty, MenuBarPadding)
            ),

            // The title of a window that is one dock, drawn over the row and centred on the window. It is a
            // title rather than a surface: the row's own ink, and no hover, because it is not a handle any
            // more. The hand beside the menu is what the dock is dragged back by.
            On(
                selector => selector.OfType<TextBlock>().Class(WindowTitleClass),
                Brushed(TextBlock.ForegroundProperty, Foreground),
                new Setter(TextBlock.FontSizeProperty, 13.0),
                new Setter(TextBlock.FontWeightProperty, FontWeight.SemiBold),
                new Setter(TextBlock.PaddingProperty, new Thickness(8, 0)),
                new Setter(Layoutable.VerticalAlignmentProperty, VerticalAlignment.Center)
            ),

            // A window's own buttons, which are the one thing about this row the three styles disagree on.
            .. Captions(),

            // The strip a region's headers sit in: the sunken ground, so that the tab being read, which is
            // drawn on the elevated one, is the one thing in the row that lifts out of it.
            //
            // The line along its foot is what separates the row from the dock below, and it is the row's own
            // rather than each tab's: one line under everything is one line, where a foot drawn by each tab
            // would be a line broken wherever two tabs meet. The tab being read covers it, see the rule for
            // one that is chosen, so the line stops where that tab starts and the two surfaces join there.
            On(
                selector => selector.OfType<Border>().Class(DockArea.HeadersClass),
                Brushed(Border.BackgroundProperty, Sunken),
                Brushed(Border.BorderBrushProperty, BorderLine),
                new Setter(Border.BorderThicknessProperty, new Thickness(0, 0, 0, 1))
            ),

            // A tab is a piece of the strip rather than a control laid in it: no margin, as tall as the
            // strip, and square, because the tabs *are* the strip. What a tab is, is its fill, the one
            // being read is drawn on the elevated ground and lifts out of the sunken one the strip is, which
            // is what makes a row of them read as one strip with the current one lit. A tab that is not the
            // one being read draws nothing of its own, so that the strip it is part of shows through and the
            // divider beside it is what marks where it ends.
            //
            // The one edge drawn is the one between two tabs: each tab carries it on its left, so a shared
            // edge is drawn once rather than twice. What ends the row carries one on its right as well,
            // because that is the edge between the tabs and the room the strip keeps beside them, and the
            // tab that is both ends of a strip of one is closed on its right and open on its left, where the
            // strip's own edge already is. Nothing is drawn on the top or the bottom, which are the strip's.
            //
            // A tab's name is set at the weight the program's words are set at, and the tab being read is no
            // heavier than the rest: a strip of names is a strip of labels rather than of actions, and the one
            // being read is told apart by the ground it is drawn on. A lighter weight was tried and reads thinner
            // than a label of the program's should at this size, the thin strokes go first at the size a tab is.
            On(
                selector => selector.OfType<Button>().Class(DockArea.TitleClass),
                Brushed(TemplatedControl.BackgroundProperty, TabClear),
                new Setter(TemplatedControl.BorderThicknessProperty, new Thickness(1, 0, 0, 0)),
                Brushed(TemplatedControl.BorderBrushProperty, BorderLine),
                new Setter(TemplatedControl.CornerRadiusProperty, new CornerRadius(0)),
                Brushed(TemplatedControl.ForegroundProperty, Muted),
                new Setter(TemplatedControl.FontWeightProperty, FontWeight.Normal),
                new Setter(TemplatedControl.TransitionsProperty, Fading())
            ),
            On(
                selector =>
                    selector.OfType<Button>().Class(DockArea.TitleClass).Class(DockArea.LeadingClass),
                new Setter(TemplatedControl.BorderThicknessProperty, new Thickness(0))
            ),
            On(
                selector =>
                    selector.OfType<Button>().Class(DockArea.TitleClass).Class(DockArea.TrailingClass),
                new Setter(TemplatedControl.BorderThicknessProperty, new Thickness(1, 0, 1, 0))
            ),
            On(
                selector =>
                    selector
                        .OfType<Button>()
                        .Class(DockArea.TitleClass)
                        .Class(DockArea.LeadingClass)
                        .Class(DockArea.TrailingClass),
                new Setter(TemplatedControl.BorderThicknessProperty, new Thickness(0, 0, 1, 0))
            ),
            On(
                selector => selector.OfType<Button>().Class(DockArea.TitleClass).Class(":pointerover"),
                Brushed(TemplatedControl.BackgroundProperty, TabHover),
                Brushed(TemplatedControl.ForegroundProperty, Foreground)
            ),
            On(
                selector => selector.OfType<Button>().Class(DockArea.TitleClass).Class(DockArea.SelectedClass),
                Brushed(TemplatedControl.BackgroundProperty, Elevated),
                Brushed(TemplatedControl.ForegroundProperty, Foreground),
                // The name of the tab being read is heavier than the names beside it: on the dark
                // ground the two fills are one step apart, and the weight is what tells the reader
                // which of them the panel below belongs to.
                new Setter(TemplatedControl.FontWeightProperty, FontWeight.SemiBold),
                // Down by the line the strip draws along its foot, so that this tab is drawn over it: a tab
                // that is read is joined to what it is a tab of, and the line is the row's rather than the
                // tab's, so covering it is what leaves the join (see the strip's own rule). One pixel of
                // margin is the whole of it: the row is one pixel shorter than the strip, and this is the
                // pixel the line is drawn in.
                new Setter(Layoutable.MarginProperty, new Thickness(0, 0, 0, -1))
            ),
            // A held tab is the one thing darker than the sunken ground it already sits on, whether or not
            // it is the one being read: a press that changed nothing would read as a press that went nowhere.
            On(
                selector => selector.OfType<Button>().Class(DockArea.TitleClass).Class(":pressed"),
                Brushed(TemplatedControl.BackgroundProperty, Strong)
            ),
            On(
                selector =>
                    selector
                        .OfType<Button>()
                        .Class(DockArea.TitleClass)
                        .Class(DockArea.SelectedClass)
                        .Class(":pressed"),
                Brushed(TemplatedControl.BackgroundProperty, Elevated)
            ),

            // The title row's shelf: a layout's slot or a dock's window, filled with the sunken ground while
            // it is off and the elevated one while it is on. The ground is the whole of the state, so the ink
            // and the border stay still and the number or the mark does not move as the answer changes. A
            // pointer on a tool steps to the ground between the two, whichever state the tool is in.
            On(
                selector => selector.OfType<Button>().Class(TitleShelfClass),
                Brushed(TemplatedControl.BackgroundProperty, Sunken),
                Brushed(TemplatedControl.ForegroundProperty, Foreground),
                new Setter(TemplatedControl.BorderThicknessProperty, new Thickness(0)),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(0)),
                new Setter(TemplatedControl.CornerRadiusProperty, new CornerRadius(0)),
                new Setter(TemplatedControl.TransitionsProperty, Fading())
            ),
            On(
                selector => selector.OfType<Button>().Class(TitleShelfClass).Class(TitleShelfOnClass),
                Brushed(TemplatedControl.BackgroundProperty, Elevated)
            ),
            On(
                selector => selector.OfType<Button>().Class(TitleShelfClass).Class(":pointerover"),
                Brushed(TemplatedControl.BackgroundProperty, Bg)
            ),
            On(
                selector =>
                    selector
                        .OfType<Button>()
                        .Class(TitleShelfClass)
                        .Class(TitleShelfOnClass)
                        .Class(":pointerover"),
                Brushed(TemplatedControl.BackgroundProperty, Bg)
            ),
            On(
                selector => selector.OfType<Button>().Class(TitleShelfClass).Class(":pressed"),
                Brushed(TemplatedControl.BackgroundProperty, Bg)
            ),
            On(
                selector =>
                    selector
                        .OfType<Button>()
                        .Class(TitleShelfClass)
                        .Class(TitleShelfOnClass)
                        .Class(":pressed"),
                Brushed(TemplatedControl.BackgroundProperty, Bg)
            ),

            // A strip of one dock is a title, not a tab. A tab's fill and divider are what place it
            // among other tabs, and with nothing beside it the fill reads as an empty tab: the header
            // keeps the row, the drag area and the commands, and the name is drawn as a section title
            // at the strip's own inset. The close still appears under the pointer.
            On(
                selector =>
                    selector
                        .OfType<Border>()
                        .Class(DockArea.HeadersClass)
                        .Class(DockArea.SingleClass)
                        .Descendant()
                        .OfType<Button>()
                        .Class(DockArea.TitleClass),
                Brushed(TemplatedControl.BackgroundProperty, TabClear),
                new Setter(TemplatedControl.BorderThicknessProperty, new Thickness(0)),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(12, 0, 0, 0)),
                new Setter(TemplatedControl.FontSizeProperty, 13.0),
                new Setter(TemplatedControl.FontWeightProperty, FontWeight.SemiBold),
                new Setter(Layoutable.MarginProperty, new Thickness(0)),
                Brushed(TemplatedControl.ForegroundProperty, Foreground)
            ),

            // The close a tab carries: nothing of its own, no ground behind it, no border, no ink, so that it
            // is written in the tab's and reads as the end of the title rather than as a button that found its
            // way into one. Its room is the tab's to give (see `DockArea.Make`), which is why nothing about how
            // wide or how tall it is is said here: it is a strip of the tab's own right side, and a strip is
            // what the tab is shaped around rather than a box dropped into it.
            //
            // It is drawn while the pointer is on the tab rather than always, because a row of crosses is a row
            // of things to avoid pressing, and one that arrives under the pointer is one the eye finds when it
            // is wanted. Being on the cross *is* being on the tab, the toolkit marks every ancestor of what it
            // is over, and not only what it hit, so nothing has to hold it drawn under a pointer that has come
            // to rest on it.
            On(
                selector => selector.OfType<Button>().Class(DockArea.CloseClass),
                new Setter(TemplatedControl.BackgroundProperty, Brushes.Transparent),
                new Setter(TemplatedControl.BorderThicknessProperty, new Thickness(0)),
                new Setter(TemplatedControl.CornerRadiusProperty, new CornerRadius(0)),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(0)),
                new Setter(Visual.OpacityProperty, 0.0),
                new Setter(TemplatedControl.TransitionsProperty, Fading())
            ),
            On(
                selector =>
                    selector
                        .OfType<Button>()
                        .Class(DockArea.TitleClass)
                        .Class(":pointerover")
                        .Descendant()
                        .OfType<Button>()
                        .Class(DockArea.CloseClass),
                new Setter(Visual.OpacityProperty, 1.0)
            ),

            // A splitter is the line between two docks: one row of the drawing, drawn at rest rather than
            // only under the pointer, because the space between two docks is a divider and a gap that showed
            // only the ground read as two docks that did not meet. What it is drawn in is the border's own
            // colour, so every divider is the same one wherever two docks meet.
            //
            // The grab is wider than the line, see `DockArea.SplitterSize`, and the line is drawn through
            // the middle of it by a gradient rather than by a border, because a splitter is one surface with
            // no template part a theme may address: painting the grip clear and the middle of it not is the
            // only way to put one pixel of line inside five pixels of grip.
            On(
                selector =>
                    selector
                        .OfType<GridSplitter>()
                        .Class(DockArea.SplitterClass)
                        .Class(DockArea.SplitterColumnsClass),
                Brushed(TemplatedControl.BackgroundProperty, SplitterDown),
                new Setter(TemplatedControl.TransitionsProperty, Fading())
            ),
            On(
                selector =>
                    selector
                        .OfType<GridSplitter>()
                        .Class(DockArea.SplitterClass)
                        .Class(DockArea.SplitterRowsClass),
                Brushed(TemplatedControl.BackgroundProperty, SplitterAcross),
                new Setter(TemplatedControl.TransitionsProperty, Fading())
            ),
            On(
                selector =>
                    selector
                        .OfType<GridSplitter>()
                        .Class(DockArea.SplitterClass)
                        .Class(DockArea.SplitterColumnsClass)
                        .Class(":pointerover"),
                Brushed(TemplatedControl.BackgroundProperty, SplitterDownHover)
            ),
            On(
                selector =>
                    selector
                        .OfType<GridSplitter>()
                        .Class(DockArea.SplitterClass)
                        .Class(DockArea.SplitterRowsClass)
                        .Class(":pointerover"),
                Brushed(TemplatedControl.BackgroundProperty, SplitterAcrossHover)
            ),

            // A crossing is a hit area and not a drawing: the two seams already meet there, so the look
            // paints nothing at the crossing itself.

            // The points a dragged dock may be put on, filling the group the drag is over: four isosceles trapezoids
            // around a centre rectangle. They are the answer rather than a hint, a drag that is on one of them can
            // be let go of, so they are drawn filled rather than as hairlines, and the one the pointer is on is
            // filled with the accent. Nothing is drawn around or behind them: they fill the group, so a box over the
            // same rectangle would be a second surface saying what the five already say, and two translucent
            // surfaces over one another are a darker rectangle rather than a clearer answer.
            //
            // The shape is filled with the accent laid thin so that what is under it is still read: the points sit
            // over the group being aimed at, and a solid fill would be five cards drawn over the content rather
            // than five places it could go.
            On(
                selector => selector.OfType<Polygon>().Class(DockArea.DockPointClass),
                NewBrush(Shape.FillProperty, _accentWash),
                Brushed(Shape.StrokeProperty, Accent),
                new Setter(Shape.StrokeThicknessProperty, 1.0),
                new Setter(Visual.OpacityProperty, 0.85),
                // Which point the pointer is on changes as the hand moves, so the answer is short enough to
                // land with it. The thickness is a size and goes with motion reduced; the two brushes and the
                // opacity are kept.
                new Setter(
                    Visual.TransitionsProperty,
                    new Transitions
                    {
                        Motion.Brush(Shape.FillProperty, Motion.Instant),
                        Motion.Brush(Shape.StrokeProperty, Motion.Instant),
                        Motion.Fade(Visual.OpacityProperty, Motion.Instant),
                        Motion.Travel(Shape.StrokeThicknessProperty, Motion.Instant),
                    }
                )
            ),
            On(
                selector =>
                    selector
                        .OfType<Polygon>()
                        .Class(DockArea.DockPointClass)
                        .Class(DockArea.DockPointOverClass),
                NewBrush(Shape.FillProperty, _dropZone),
                Brushed(Shape.StrokeProperty, Accent),
                new Setter(Shape.StrokeThicknessProperty, 2.0),
                new Setter(Visual.OpacityProperty, 1.0)
            ),

            // The centre point is the one that says "among these tabs" rather than "beside them", so it is drawn a
            // little stronger than the four around it even when it is not the one being aimed at.
            On(
                selector =>
                    selector
                        .OfType<Polygon>()
                        .Class(DockArea.DockPointClass)
                        .Class(DockArea.DockPointCenterClass),
                NewBrush(Shape.FillProperty, _dropZone),
                new Setter(Shape.StrokeThicknessProperty, 1.0)
            ),

            // The room a dragged dock would take, where the look draws travel: the layout makes the room by moving,
            // and this is the one surface over it, so the gap reads as a place being kept rather than as a hole. It
            // is washed with the accent and drawn with an edge of its own, since what is under it is the ground and
            // not a dock.
            On(
                selector => selector.OfType<Rectangle>().Class(DockArea.IncomingClass),
                NewBrush(Shape.FillProperty, _accentWash),
                Brushed(Shape.StrokeProperty, Accent),
                new Setter(Shape.StrokeThicknessProperty, 1.0),
                new Setter(Shape.StrokeDashArrayProperty, new AvaloniaList<double> { 4, 3 }),
                new Setter(Rectangle.RadiusXProperty, 8.0),
                new Setter(Rectangle.RadiusYProperty, 8.0)
            ),
        ];

    /// <summary>
    /// How a window's own buttons are drawn, which is where the three styles part company.
    /// </summary>
    /// <remarks>
    /// One button is a mark on the right on Windows, a light on the left on macOS, and nothing at all under
    /// a tiling window manager, which keeps its window by a frame of its own, so buttons drawn here would
    /// be a second frame inside the first.
    /// <para>
    /// The marks are drawn the way the design draws a tool: nothing of their own until the pointer is on
    /// them, the sunken ground while it is, and the failure's red wash for the one that closes. A light is
    /// filled instead, because the colour is what says which of the three it is, and what it does is the
    /// mark macOS draws on it while the pointer is over it.
    /// </para>
    /// </remarks>
    private Style[] Captions() =>
        _style switch
        {
            WindowStyle.Mac =>
            [
                On(
                    selector => selector.OfType<Button>().Class(CaptionClass),
                    new Setter(TemplatedControl.BorderThicknessProperty, new Thickness(0)),
                    new Setter(TemplatedControl.CornerRadiusProperty, Pill),
                    new Setter(TemplatedControl.PaddingProperty, new Thickness(0)),
                    new Setter(Layoutable.WidthProperty, MacLight),
                    new Setter(Layoutable.HeightProperty, MacLight),
                    new Setter(TemplatedControl.TransitionsProperty, Fading())
                ),
                On(
                    selector => selector.OfType<Border>().Class(CaptionGlyphClass),
                    new Setter(Visual.OpacityProperty, 0.0)
                ),
                On(
                    selector =>
                        selector
                            .OfType<Button>()
                            .Class(CaptionClass)
                            .Class(":pointerover")
                            .Descendant()
                            .OfType<Border>()
                            .Class(CaptionGlyphClass),
                    new Setter(Visual.OpacityProperty, 1.0)
                ),
            ],
            WindowStyle.TilingWm => [],
            _ =>
            [
                On(
                    selector => selector.OfType<Button>().Class(CaptionClass),
                    Brushed(TemplatedControl.BackgroundProperty, SunkenClear),
                    new Setter(TemplatedControl.BorderThicknessProperty, new Thickness(0)),
                    new Setter(TemplatedControl.CornerRadiusProperty, new CornerRadius(0)),
                    new Setter(TemplatedControl.PaddingProperty, new Thickness(0)),
                    new Setter(Layoutable.WidthProperty, CaptionButtonWidth),
                    Brushed(TemplatedControl.ForegroundProperty, Muted),
                    new Setter(TemplatedControl.TransitionsProperty, Fading())
                ),
                On(
                    selector => selector.OfType<Button>().Class(CaptionClass).Class(":pointerover"),
                    Brushed(TemplatedControl.BackgroundProperty, Sunken),
                    Brushed(TemplatedControl.ForegroundProperty, Foreground)
                ),
                On(
                    selector =>
                        selector.OfType<Button>().Class(CaptionClass).Class(":pressed"),
                    Brushed(TemplatedControl.BackgroundProperty, Strong)
                ),
                On(
                    selector =>
                        selector.OfType<Button>().Class(CaptionClass).Class(CaptionCloseClass).Class(":pointerover"),
                    Brushed(TemplatedControl.BackgroundProperty, DelBackground),
                    Brushed(TemplatedControl.ForegroundProperty, DelInk)
                ),
            ],
        };

    /// <summary>
    /// The cards the plugin manager arranges: one raised surface per plugin, and its wash.
    /// </summary>
    /// <remarks>
    /// A card is the same raised surface as every other control, with one addition: a child border
    /// filled with a translucent colour, which is what says "the pointer is on this" and "this is
    /// the one being dragged" and "this cannot load" without the card becoming a different colour
    /// from the ones beside it. The wash is a child rather than the card's own background because a
    /// background cannot be laid over a ground, it replaces it, and a tint that replaced the
    /// surface would read as a different control rather than as the same one under the pointer.
    /// <para>
    /// The card's own error state is stated last, so that it beats the pointer and the drag: an
    /// error a hover could hide would be an error the user loses the moment they reach for it.
    /// </para>
    /// </remarks>
    private static Style[] Cards() =>
        [
            On(
                selector => selector.OfType<Border>().Class(PluginCard.CardClass),
                Brushed(Border.BackgroundProperty, Elevated),
                new Setter(Border.BorderThicknessProperty, Edge),
                Brushed(Border.BorderBrushProperty, BorderLine),
                new Setter(Border.CornerRadiusProperty, Radius),
                new Setter(Border.TransitionsProperty, Fading())
            ),
            On(
                selector => selector.OfType<Border>().Class(PluginCard.CardClass).Class(":pointerover"),
                Brushed(Border.BorderBrushProperty, Accent)
            ),
            On(
                selector =>
                    selector
                        .OfType<Border>()
                        .Class(PluginCard.CardClass)
                        .Class(PluginCard.DraggingClass),
                Brushed(Border.BorderBrushProperty, Accent)
            ),
            On(
                selector =>
                    selector.OfType<Border>().Class(PluginCard.CardClass).Class(PluginCard.ErrorClass),
                Brushed(Border.BorderBrushProperty, DelInk)
            ),

            // The mark a faulted card carries beside its switch: the card's red, at the size of a
            // word rather than of a line. It is a button only so that it can carry the words for the
            // fault as a tip; pressing it does nothing. Its red is stated again on the presenter,
            // because the base theme's hover and press rules reach that part rather than the button
            // and would otherwise grey the mark the moment the pointer came near it.
            On(
                selector => selector.OfType<Button>().Class(PluginCard.ErrorBadgeClass),
                Brushed(TemplatedControl.BackgroundProperty, DelBackground),
                Brushed(TemplatedControl.BorderBrushProperty, DelInk),
                Brushed(TemplatedControl.ForegroundProperty, DelInk),
                new Setter(TemplatedControl.BorderThicknessProperty, Edge),
                new Setter(TemplatedControl.CornerRadiusProperty, Small),
                new Setter(TemplatedControl.PaddingProperty, new Thickness(7, 2)),
                new Setter(TemplatedControl.FontSizeProperty, 11.0),
                new Setter(TemplatedControl.FontWeightProperty, FontWeight.Bold)
            ),
            On(
                selector =>
                    selector
                        .OfType<Button>()
                        .Class(PluginCard.ErrorBadgeClass)
                        .Template()
                        .Name("PART_ContentPresenter"),
                Brushed(ContentPresenter.BackgroundProperty, DelBackground),
                Brushed(ContentPresenter.BorderBrushProperty, DelInk),
                Brushed(ContentPresenter.ForegroundProperty, DelInk)
            ),

            // The wash: its shape, and the resting state it starts in. Which of the three colours it
            // takes is decided while the program runs, because it turns on a hover, a drag, and a
            // fault the look cannot see; the resources it chooses between are named above, so a
            // recolour reaches a wash that is up as readily as one that is not.
            On(
                selector => selector.OfType<Border>().Class(PluginCard.WashClass),
                Brushed(Border.BackgroundProperty, AccentWash),
                new Setter(Border.CornerRadiusProperty, new CornerRadius(8)),
                new Setter(Visual.OpacityProperty, 0.0),
                new Setter(Visual.TransitionsProperty, Fading())
            ),

            // The words for a fault, which a hover on a card's mark shows, in the same red the card's
            // edge takes.
            On(
                selector => selector.OfType<TextBlock>().Class(FaultText),
                Brushed(TextBlock.ForegroundProperty, DelInk)
            ),
        ];

    /// <summary>
    /// The selector for a button that is a thing to press rather than part of the shell's chrome.
    /// </summary>
    /// <remarks>
    /// The shell's own buttons are excluded: a dock's tab, a dock's close, and a window's minimize,
    /// maximize and close are chrome, not a thing to press, and a rule that is always on cannot be relied
    /// on to beat one that turns on with a state. Written so that it does not match, the question does
    /// not arise.
    /// </remarks>
    /// <param name="selector">Where the rule starts.</param>
    private static Selector Pressable(Selector? selector) =>
        selector!
            .OfType<Button>()
            .Not(previous => previous.Class(DockArea.TitleClass))
            .Not(previous => previous.Class(DockArea.CloseClass))
            .Not(previous => previous.Class(CaptionClass));

    /// <summary>
    /// The frame a window draws for itself, over the one the desktop would have drawn.
    /// </summary>
    /// <remarks>
    /// The desktop's title bar is not wanted and neither is a second one: what this states is a frame the
    /// window's own row shows through, carrying the two things the toolkit is still needed for, the area a
    /// press on the row moves the window by, and the window's own buttons. Everything the frame is drawn
    /// with is the window's own content, so the row and the frame are one thing.
    /// <para>
    /// It is made for the window it is put on rather than named as a resource, because an implicit theme
    /// is found by type and every window of the program would then be given it: a plugin's question and a
    /// notice are cards of their own with a title bar of the desktop's, which is what a card should have.
    /// </para>
    /// <para>
    /// The buttons come back with the theme because they are made while it is, and the window that puts the
    /// theme on is the only thing that can say what they are named and what they are drawn as.
    /// </para>
    /// </remarks>
    /// <param name="style">Which of the three ways a window's frame is drawn this window is drawn in.</param>
    /// <param name="row">
    /// The height the window draws its own row at, which is the room the frame keeps for it. It is the
    /// window's rather than one number for every window, because the row and what the toolkit reserves for a
    /// title bar have to be the same height or the frame's buttons are drawn where the row is not.
    /// </param>
    /// <returns>The theme to put on one window, and the buttons it draws.</returns>
    public static Frame DecorationsTheme(WindowStyle style, double row)
    {
        var scope = new NameScope();
        var buttons = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            HorizontalAlignment = style == WindowStyle.Mac ? HorizontalAlignment.Left : HorizontalAlignment.Right,

            // At the top, because what this is laid out in is the whole of the window's client area rather
            // than the row: the frame draws its buttons over everything, and a row centred in that would put
            // them in the middle of the window. The height is one row's, so where they are is where the row is.
            VerticalAlignment = VerticalAlignment.Top,
            Height = row,

            // The lights stand off the window's own edge and off one another, where the three marks are a
            // row of one control each: room left between two of them is room the menu bar would otherwise be
            // drawn in.
            Spacing = style == WindowStyle.Mac ? MacGap : 0,
            Margin = style == WindowStyle.Mac ? new Thickness(MacEdge, 0, 0, 0) : default,
        };

        // A tiling window manager's window has none: the manager outside keeps the window, and buttons drawn
        // here would be a frame inside the frame it already has.
        Button? minimize = null;
        Button? maximize = null;
        Button? close = null;

        if (style != WindowStyle.TilingWm)
        {
            // Made in the order they are drawn, which is the style's own: Windows puts its three marks in the
            // order they read (minimize, maximize, close) and macOS puts the one that closes the window at
            // the window's own corner, then the light that puts it away, then the one that makes it fill the
            // screen.
            if (style == WindowStyle.Mac)
            {
                close = Caption(scope, buttons, "PART_CloseButton", WindowDecorationsElementRole.CloseButton, style, MacClose, closes: true);
                minimize = Caption(scope, buttons, "PART_MinimizeButton", WindowDecorationsElementRole.MinimizeButton, style, MacMinimize);
                maximize = Caption(scope, buttons, "PART_MaximizeButton", WindowDecorationsElementRole.MaximizeButton, style, MacMaximize);
            }
            else
            {
                minimize = Caption(scope, buttons, "PART_MinimizeButton", WindowDecorationsElementRole.MinimizeButton, style, MacMinimize);
                maximize = Caption(scope, buttons, "PART_MaximizeButton", WindowDecorationsElementRole.MaximizeButton, style, MacMaximize);
                close = Caption(scope, buttons, "PART_CloseButton", WindowDecorationsElementRole.CloseButton, style, MacClose, closes: true);
            }
        }

        var theme = new ControlTheme(typeof(WindowDrawnDecorations));

        // The height the toolkit believes the bar is, which is the height the row is drawn at and the
        // height the window's own hint is given. The frame and the shadow are none: the one-pixel frame
        // is the desktop's own where the desktop draws edges, and on a display server that leaves the
        // frame to the program a line around the whole window would be the design's only one.
        theme.Setters.Add(new Setter(WindowDrawnDecorations.DefaultTitleBarHeightProperty, row));
        theme.Setters.Add(new Setter(WindowDrawnDecorations.DefaultFrameThicknessProperty, default(Thickness)));
        theme.Setters.Add(new Setter(WindowDrawnDecorations.DefaultShadowThicknessProperty, default(Thickness)));
        theme.Setters.Add(
            new Setter(
                WindowDrawnDecorations.TemplateProperty,
                new DecorationsTemplate(new TemplateResult<WindowDrawnDecorationsContent>(
                    new WindowDrawnDecorationsContent
                    {
                        Underlay = new Panel { Children = { DragArea(row) } },

                        // The buttons are in the overlay rather than in the window's own content, because
                        // that is what puts them above the menu: the menu is the window's, and a row whose
                        // buttons could be covered by it would be covered by it the moment a plugin added
                        // one menu too many.
                        Overlay = new Panel { Children = { buttons } },
                    },
                    scope))
            )
        );

        return new Frame(theme, minimize, maximize, close);
    }

    /// <summary>
    /// One of the window's own buttons.
    /// </summary>
    /// <remarks>
    /// What each does is the toolkit's, from the role it carries, and it is the toolkit that reads them out
    /// of the template's names and wires them up. What is left here is what a window button is made of: a
    /// part the toolkit looks for, a role, and the class the look draws it by, and, where the frame is
    /// drawn the way macOS draws one, the light's own colour, which is the one thing about it the look
    /// cannot say in a rule, three buttons of one class being three different colours.
    /// </remarks>
    /// <param name="scope">The names the toolkit reads the parts out of.</param>
    /// <param name="row">The row to add it to.</param>
    /// <param name="name">The part name the toolkit looks for.</param>
    /// <param name="role">What the toolkit makes a press on it do.</param>
    /// <param name="style">Which way the window's frame is being drawn.</param>
    /// <param name="light">The colour of the light, where the frame is drawn the way macOS draws one.</param>
    /// <param name="closes">Whether it is the one that closes the window.</param>
    /// <returns>The button, which the window names and draws.</returns>
    private static Button Caption(
        NameScope scope,
        StackPanel row,
        string name,
        WindowDecorationsElementRole role,
        WindowStyle style,
        Color light,
        bool closes = false
    )
    {
        var button = new Button
        {
            Name = name,
            Classes = { CaptionClass },
            VerticalAlignment = style == WindowStyle.Mac
                ? VerticalAlignment.Center
                : VerticalAlignment.Stretch,
            [WindowDecorationProperties.ElementRoleProperty] = role,
        };

        if (closes)
        {
            button.Classes.Add(CaptionCloseClass);
        }

        if (style == WindowStyle.Mac)
        {
            button.Width = MacLight;
            button.Height = MacLight;
            button.CornerRadius = Pill;
            button.Background = new SolidColorBrush(light);
            button.Foreground = new SolidColorBrush(MacInk);
        }

        scope.Register(name, button);
        row.Children.Add(button);

        return button;
    }

    /// <summary>The area a press on the row moves the window by.</summary>
    /// <remarks>
    /// Transparent and under everything: it is what a press finds where no menu and no button claimed it.
    /// The role is what a display server that draws its own decorations reads to move the window, the
    /// desktop moves it through the window's own code instead, which is why the role is here and the call
    /// is in the window's.
    /// </remarks>
    /// <param name="row">How tall the window's own row is, which is the band a press there moves it by.</param>
    private static Control DragArea(double row) =>
        new Panel
        {
            Background = Brushes.Transparent,
            Height = row,
            VerticalAlignment = VerticalAlignment.Top,
            [WindowDecorationProperties.ElementRoleProperty] = WindowDecorationsElementRole.TitleBar,
        };

    /// <summary>
    /// The parts of a window's own frame: the theme that states it, and the buttons it draws.
    /// </summary>
    /// <remarks>
    /// They travel together because they are made together, and the window that puts the theme on is the
    /// only thing that can say what the buttons are named and what they are drawn as.
    /// <para>
    /// A button is nothing where the frame is drawn for a tiling window manager, which has none of them: what
    /// the window does with a button it was not given is nothing, which is why they are asked for by name
    /// rather than assumed.
    /// </para>
    /// </remarks>
    /// <param name="Theme">The theme to put on the window.</param>
    /// <param name="Minimize">The button that minimizes it, or nothing where the frame has none.</param>
    /// <param name="Maximize">The button that maximizes it, or puts it back, or nothing.</param>
    /// <param name="Close">The button that closes it, or nothing.</param>
    public readonly record struct Frame(
        ControlTheme Theme,
        Button? Minimize,
        Button? Maximize,
        Button? Close
    );

    /// <summary>
    /// The two halves of a window's own frame: the area a press moves it by, and its buttons.
    /// </summary>
    /// <remarks>
    /// The parts are built rather than written as markup because what is wanted here is two panels and
    /// three buttons, and a file for that would be a second place the shape of the window is written down.
    /// Nothing in them binds to the decorations they belong to, since a built template is given no templated
    /// parent to bind against: the height the buttons are is the row's height, and that is the one number
    /// the window, the look and the markup all name (<see cref="MainWindow.TitleBarHeight"/>).
    /// </remarks>
    /// <param name="content">What the template hands the toolkit, built once while the window was made.</param>
    private sealed class DecorationsTemplate(TemplateResult<WindowDrawnDecorationsContent> content)
        : IWindowDrawnDecorationsTemplate
    {
        /// <inheritdoc />
        public TemplateResult<WindowDrawnDecorationsContent> Build() => content;

        /// <summary>
        /// The interface a template is held as, which is what the toolkit reads it through.
        /// </summary>
        /// <remarks>
        /// Written out because one type cannot answer one method with two return types: the toolkit's
        /// template interface is the one that carries the content and the names, and what a caller of the
        /// other would get is that same content.
        /// </remarks>
        object? ITemplate.Build() => content.Result;
    }

    /// <summary>A vertical scroll bar with no arrows and a track that fills the whole mark.</summary>
    /// <returns>The template.</returns>
    private static IControlTemplate VerticalBar() =>
        new FuncControlTemplate<ScrollBar>((bar, scope) =>
        {
            var track = new Track
            {
                IsDirectionReversed = true,
                Orientation = Orientation.Vertical,
            };

            track.Bind(Track.MaximumProperty, new TemplateBinding(ScrollBar.MaximumProperty));
            track.Bind(Track.MinimumProperty, new TemplateBinding(ScrollBar.MinimumProperty));
            track.Bind(Track.ViewportSizeProperty, new TemplateBinding(ScrollBar.ViewportSizeProperty));
            // A template binding rather than a local two-way binding: a local value written back by
            // the track would outrank the ScrollBar's own binding to the ScrollViewer, and a wheel that
            // moved the pane would leave the thumb where it was.
            track.Bind(
                Track.ValueProperty,
                new TemplateBinding(ScrollBar.ValueProperty) { Mode = BindingMode.TwoWay }
            );
            track.Bind(
                Track.DeferThumbDragProperty,
                new TemplateBinding(ScrollViewer.IsDeferredScrollingEnabledProperty)
            );

            var up = new RepeatButton
            {
                Name = "PART_PageUpButton",
                Focusable = false,
                IsVisible = false,
            };
            var down = new RepeatButton
            {
                Name = "PART_PageDownButton",
                Focusable = false,
                IsVisible = false,
            };
            var thumb = new Thumb { Name = "thumb" };

            track.DecreaseButton = up;
            track.IncreaseButton = down;
            track.Thumb = thumb;

            scope.Register("PART_PageUpButton", up);
            scope.Register("PART_PageDownButton", down);
            scope.Register("thumb", thumb);

            return new Border { Background = Brushes.Transparent, Child = track };
        });

    /// <summary>A thumb whose two ends are round, whatever its length.</summary>
    /// <returns>The template.</returns>
    private static IControlTemplate RoundedThumb() =>
        new FuncControlTemplate<Thumb>((_, _) =>
        {
            var border = new Border { CornerRadius = Pill };
            border.Bind(
                Border.BackgroundProperty,
                new TemplateBinding(TemplatedControl.BackgroundProperty)
            );

            return border;
        });

    /// <summary>
    /// A scrolling pane whose scrollbars lie over its content rather than beside it.
    /// </summary>
    /// <remarks>
    /// The content takes the whole pane, so a bar appearing does not move what is being read. Both
    /// bars are in the same cell as the content and are drawn after it, which is what puts them on
    /// top, and each keeps the alignment its own edge names.
    /// </remarks>
    /// <returns>The template.</returns>
    private static IControlTemplate OverlayScrolling() =>
        new FuncControlTemplate<ScrollViewer>((viewer, scope) =>
        {
            var content = new ScrollContentPresenter { Name = "PART_ContentPresenter" };

            content.Bind(
                ScrollContentPresenter.PaddingProperty,
                new TemplateBinding(ScrollViewer.PaddingProperty)
            );
            content.Bind(
                ScrollContentPresenter.BackgroundProperty,
                new TemplateBinding(ScrollViewer.BackgroundProperty)
            );
            content.Bind(
                ScrollViewer.IsScrollInertiaEnabledProperty,
                new TemplateBinding(ScrollViewer.IsScrollInertiaEnabledProperty)
            );

            var vertical = new ScrollBar
            {
                Name = "PART_VerticalScrollBar",
                Orientation = Orientation.Vertical,
                HorizontalAlignment = HorizontalAlignment.Right,
                VerticalAlignment = VerticalAlignment.Stretch,
                Margin = new Thickness(0, 2, 2, 2),
            };
            var horizontal = new ScrollBar
            {
                Name = "PART_HorizontalScrollBar",
                Orientation = Orientation.Horizontal,
                HorizontalAlignment = HorizontalAlignment.Stretch,
                VerticalAlignment = VerticalAlignment.Bottom,
                Margin = new Thickness(2, 0, 2, 2),
            };

            scope.Register("PART_ContentPresenter", content);
            scope.Register("PART_VerticalScrollBar", vertical);
            scope.Register("PART_HorizontalScrollBar", horizontal);

            var pane = new Grid();
            pane.Children.Add(content);
            pane.Children.Add(vertical);
            pane.Children.Add(horizontal);

            return pane;
        });

    /// <summary>A style over a selector, carrying the setters it was given.</summary>
    private static Style On(Func<Selector?, Selector> selector, params SetterBase[] setters)
    {
        var style = new Style(selector);

        foreach (var setter in setters)
        {
            style.Setters.Add(setter);
        }

        return style;
    }

    /// <summary>
    /// A setter whose value is one of the look's own resources.
    /// </summary>
    /// <remarks>
    /// The reference is resolved where the element is rather than here, so a colour is the one the
    /// element's own variant has. Resolving it here would fix it to the variant that was in force when
    /// the theme was applied, and a system that changed variant while the program ran would leave the
    /// overlay behind, half of the window following the system and half of it not. It is also what lets
    /// a colour changed at runtime reach every control that took it.
    /// </remarks>
    private static Setter Brushed(AvaloniaProperty property, string resource) =>
        new(property, new DynamicResourceExtension(resource));

    /// <summary>A setter whose value is a colour computed here rather than named as a resource.</summary>
    private static Setter NewBrush(AvaloniaProperty property, Color colour) =>
        new(property, new SolidColorBrush(colour));

    /// <summary>
    /// What is written on a surface filled with a colour.
    /// </summary>
    /// <remarks>
    /// Black or white, whichever can be read on it. The design names its own ink for its own primary; a
    /// primary the user chose has no such name, so it is worked out, which is why it is open to the
    /// tests as well as used here.
    /// </remarks>
    /// <param name="accent">The colour anything accented is drawn in.</param>
    /// <returns>The ink to write on it.</returns>
    internal static Color InkOn(Color accent) =>
        Contrasts(Colors.Black, accent) >= Contrasts(Colors.White, accent)
            ? Colors.Black
            : Colors.White;

    /// <summary>
    /// How much one colour stands out from another, as the ratio a reader's legibility is held to.
    /// </summary>
    /// <param name="one">One colour.</param>
    /// <param name="other">The other.</param>
    private static double Contrasts(Color one, Color other)
    {
        var (lighter, darker) = Luminance(one) > Luminance(other) ? (one, other) : (other, one);

        return (Luminance(lighter) + 0.05) / (Luminance(darker) + 0.05);
    }

    /// <summary>A colour's relative luminance, as the contrast ratio is defined over.</summary>
    /// <param name="colour">The colour.</param>
    private static double Luminance(Color colour) =>
        (0.2126 * Channel(colour.R)) + (0.7152 * Channel(colour.G)) + (0.0722 * Channel(colour.B));

    /// <summary>One channel, linearised from the value a display writes.</summary>
    /// <param name="value">The channel.</param>
    private static double Channel(byte value)
    {
        var encoded = value / 255.0;

        return encoded <= 0.03928 ? encoded / 12.92 : Math.Pow((encoded + 0.055) / 1.055, 2.4);
    }

    /// <summary>The fade a surface takes a new colour with.</summary>
    private static Transitions Fading() => Fading(Motion.Feedback);

    /// <summary>
    /// No transition at all, for the one surface a change must reach at once.
    /// </summary>
    /// <remarks>
    /// A hover has to land with the pointer rather than trail it, so the row or tile the pointer is merely
    /// over is drawn with this: its ground still changes, but it changes where it is rather than fading in
    /// behind the cursor. See where a list step is styled for the two states this tells apart.
    /// </remarks>
    private static Transitions Steady() => new();

    /// <summary>The fade a surface arrives with, over the given time.</summary>
    /// <param name="duration">How long it takes.</param>
    private static Transitions Fading(TimeSpan duration) =>
        new()
        {
            Motion.Brush(TemplatedControl.BackgroundProperty, duration),
            Motion.Brush(TemplatedControl.BorderBrushProperty, duration),
            Motion.Fade(Visual.OpacityProperty, duration),
        };

    /// <summary>
    /// The tween a bar's fill moves with, so that a step of progress is a slide rather than a jump.
    /// </summary>
    /// <remarks>
    /// Only the width is tweened, and only on the fill: the width is the number that means "how far", and it
    /// is written by the control rather than by anything here, so a transition on it is the whole of the
    /// animation, and a transition on the bar would have nothing of its own to move. The colour and the height
    /// are the look's, and arrive at once.
    /// </remarks>
    private static Transitions Tweening() =>
        new()
        {
            Motion.Travel(Layoutable.WidthProperty, Motion.Bar),
        };

    /// <summary>A brush of one colour.</summary>
    /// <param name="colour">The colour.</param>
    private static IBrush Fill(Color colour) => new SolidColorBrush(colour);

    /// <summary>
    /// One colour mixed into another by a fraction of the way there.
    /// </summary>
    /// <remarks>
    /// The design writes its hover as a colour mixed with white rather than as a second colour, because
    /// what a hover is is "this colour, lifted" and that is a property of the colour in hand.
    /// </remarks>
    /// <param name="colour">The colour to start from.</param>
    /// <param name="towards">The colour to walk towards.</param>
    /// <param name="amount">How much of the way there, from nothing to all of it.</param>
    private static Color Mix(Color colour, Color towards, double amount)
    {
        // Written as two steps so that the rounding is of the whole channel rather than of each half.
        var other = 1 - amount;

        return Color.FromRgb(
            (byte)Math.Round((colour.R * other) + (towards.R * amount)),
            (byte)Math.Round((colour.G * other) + (towards.G * amount)),
            (byte)Math.Round((colour.B * other) + (towards.B * amount))
        );
    }

    /// <summary>The same colour, at another alpha.</summary>
    /// <param name="colour">The colour.</param>
    /// <param name="alpha">The alpha.</param>
    private static Color WithAlpha(Color colour, byte alpha) =>
        Color.FromArgb(alpha, colour.R, colour.G, colour.B);
}
