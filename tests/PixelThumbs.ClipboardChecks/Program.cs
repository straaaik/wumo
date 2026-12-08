using PixelThumbs;
using PixelThumbs.ClipboardHistory;

try { return Run(args); }
catch (Exception error) { Console.Error.WriteLine(error); return 1; }

static int Run(string[] args)
{
    if (args.Contains("--native") || args.Contains("--idle"))
        return NativeChecks.Run(args);
    CheckHistory();
    CheckShelfMotion();
    // Image and transfer checks can run without touching the system clipboard.
    Exception? failure = null;
    var sta = new Thread(() =>
    {
        try
        {
            NativeChecks.CheckTransfer();
            CheckJournal();
        }
        catch (Exception error) { failure = error; }
    });
    sta.SetApartmentState(ApartmentState.STA);
    sta.Start();
    sta.Join();
    if (failure is not null)
        throw failure;
    return 0;
}

static void CheckHistory()
{
    var defaults = System.Text.Json.JsonSerializer.Deserialize<AppSettings>("{}")!.ClipboardHistory;
    Require(!defaults.Enabled && defaults.Types == ClipboardKind.All && !defaults.KeepBetweenSessions &&
        !defaults.AnonymousEnabled && defaults.AnonymousCategories == ClipboardPrivacyCategory.All && defaults.AnonymousShortcut is null &&
        defaults.Edge == ClipboardEdge.Right && defaults.ExpireHours == 0 &&
        defaults.CopyFeedback == ClipboardCopyFeedback.Animation && defaults.MascotSize == ClipboardMascotSize.Large,
        "existing profile defaults");
    Require(new ClipboardHistoryOptions { CopyFeedback = (ClipboardCopyFeedback)99 }.Normalize().CopyFeedback ==
        ClipboardCopyFeedback.Animation, "invalid copy feedback falls back to the default");
    var legacy = System.Text.Json.JsonSerializer.Deserialize<ClipboardHistoryOptions>("""{"CopyFeedback":1,"MascotSize":99}""")!.Normalize();
    Require(legacy.CopyFeedback == ClipboardCopyFeedback.Animation && legacy.MascotSize == ClipboardMascotSize.Large,
        "the former file-catch choice becomes automatic and invalid mascot sizes use the default");
    var invalidPrivacy = new ClipboardHistoryOptions
    {
        AnonymousEnabled = true,
        AnonymousCategories = (ClipboardPrivacyCategory)128,
        AnonymousShortcut = new(ClipboardShortcutModifiers.Shift, 'A')
    }.Normalize();
    Require(invalidPrivacy.AnonymousEnabled && invalidPrivacy.AnonymousCategories == ClipboardPrivacyCategory.All &&
        invalidPrivacy.AnonymousShortcut is null, "invalid privacy settings fall back to blocking every category and no shortcut");
    var legacyPrivacy = System.Text.Json.JsonSerializer.Deserialize<ClipboardHistoryOptions>("""{"AnonymousEnabled":true,"AnonymousCategory":1}""")!.Normalize();
    Require(legacyPrivacy.AnonymousEnabled && legacyPrivacy.LegacyAnonymousCategory is null &&
        legacyPrivacy.AnonymousCategories == (ClipboardPrivacyCategory.Text | ClipboardPrivacyCategory.Links),
        "legacy text-and-links settings become two exclusions");

    var history = new HistoryStore(maxBytes: 86, maxEntries: 3);
    var time = new DateTime(2026, 11, 21, 12, 0, 0);
    history.Add(Item(ClipboardKind.Image, "first"), time);
    history.Add(Item(ClipboardKind.Text, "text"), time.AddMinutes(2));
    history.Add(Item(ClipboardKind.Image, "second"), time.AddMinutes(4));
    var late = history.Add(Item(ClipboardKind.Image, "first"), time.AddMinutes(10))!;
    Require(late.Copies == 2 && history.Entries.Count == 3 &&
        ReferenceEquals(history.Entries[0], late) && history.Entries.Count(entry => entry.Item.Key == "first") == 1, "deduplicate and move to newest");

    history.Add(Item(ClipboardKind.Image, "third", 48), time.AddMinutes(11));
    Require(history.Entries.Count == 2 && history.Bytes == 84, "byte eviction");
    var oversized = Item(ClipboardKind.Image, "third", 100);
    Require(history.Add(oversized, time.AddMinutes(12)) is null, "reject an oversized replacement");
    history.AddOlder(new(oversized, time.AddMinutes(13)));
    Require(history.Entries.Count == 2 && history.Bytes == 84 &&
        ReferenceEquals(history.Entries[1], late), "an oversized item preserves the existing history");
    var link = ClipboardCapture.FromDrop(new([], "https://example.net/reference"))!;
    Require(ShelfFilters.Matches(link, ShelfFilter.Links, "REFERENCE") &&
        !ShelfFilters.Matches(link, ShelfFilter.Text, ""), "category and case-insensitive link search");
    var longText = ClipboardCapture.FromDrop(new([], new string('x', 400) + "needle"))!;
    Require(ShelfFilters.Matches(longText, ShelfFilter.Text, "needle"), "search past the card preview");
    // CF_TEXT may come from an application using a different code page from Wumo.
    System.Text.Encoding.RegisterProvider(System.Text.CodePagesEncodingProvider.Instance);
    var japanese = new ClipboardPayload(1, -1, System.Text.Encoding.GetEncoding(932).GetBytes("日本語\0"));
    var locale = new ClipboardPayload(16, -1, BitConverter.GetBytes(0x0411));
    Require(ClipboardCapture.ReadText([japanese, locale], 2) == "日本", "ANSI locale and multibyte preview length");
    string address = "https://example.net/" + new string('x', 400);
    string sentence = address + " follow up tomorrow";
    Require(ShelfFilters.Category(ClipboardCapture.FromDrop(new([], address))!) == ShelfFilter.Links &&
        ShelfFilters.Category(ClipboardCapture.FromDrop(new([], sentence))!) == ShelfFilter.Text, "links use the full text");
    var exclusions = new ClipboardHistoryOptions
    {
        AnonymousEnabled = true, AnonymousCategories = ClipboardPrivacyCategory.Text
    };
    var drop = new System.Windows.DataObject(System.Windows.DataFormats.UnicodeText, sentence);
    Require(ClipboardDrop.Read(drop, exclusions) is null, "excluded text cannot pass as a truncated link");
    history.Clear();
    Require(history.Entries.Count == 0 && history.Bytes == 0, "clear history");
    Console.WriteLine("Clipboard shelf defaults, deduplication, limits, filters and full-text search passed.");
}

static void CheckJournal()
{
    var directory = System.IO.Directory.CreateTempSubdirectory("WumoJournal-");
    string file = System.IO.Path.Combine(directory.FullName, "nested", "history.dat");
    var journal = new HistoryJournal(file);
    try
    {
        journal.Delete();
        var entry = new HistoryEntry(ClipboardCapture.FromDrop(new([], "journal round trip"))!, DateTime.UtcNow);
        journal.Save([entry]);
        Require(journal.Load() is [var loaded] && loaded.Item.Label == entry.Item.Label, "encrypted history round trip");
        byte[] content = System.IO.File.ReadAllBytes(file);
        System.IO.File.WriteAllBytes(file, content[..^1]);
        try
        {
            journal.Load();
            throw new InvalidOperationException("The journal accepted a truncated record.");
        }
        catch (System.IO.EndOfStreamException) { }
        content[^1] ^= 0x80;
        System.IO.File.WriteAllBytes(file, content);
        try
        {
            journal.Load();
            throw new InvalidOperationException("The journal accepted damaged encrypted data.");
        }
        catch (System.IO.InvalidDataException) { }
        string[] paths = Enumerable.Range(0, 100_001).Select(i => $@"C:\files\{i}").ToArray();
        var files = new HistoryEntry(ClipboardCapture.FromDrop(new(paths))!, DateTime.UtcNow);
        journal.Save([entry, files]);
        var restored = journal.Load();
        Require(restored.Length == 2 && restored[1].Item.Paths.SequenceEqual(paths), "large file drop survives restart");
        Console.WriteLine("Encrypted clipboard journal, truncation and damaged records passed.");
    }
    finally { directory.Delete(recursive: true); }
}

static ClipboardItem Item(ClipboardKind kind, string key, int bytes = 16) =>
    new(kind, key, key, [new ClipboardPayload(13, -1, new byte[bytes])], [], null, null, false, null);

static void CheckShelfMotion()
{
    int openDuration = ShelfMotion.Duration(opening: true);
    var beforeReverse = ShelfMotion.Travel(0, 1, 1d / openDuration, openDuration / 2d, openDuration);
    int closeDuration = Math.Max(70, ShelfMotion.Duration(opening: false) / 2);
    var reversal = ShelfMotion.Travel(beforeReverse.Progress, 0, beforeReverse.Velocity, 0, closeDuration);
    var turning = ShelfMotion.Travel(beforeReverse.Progress, 0, beforeReverse.Velocity, 12, closeDuration);
    var returning = ShelfMotion.Travel(beforeReverse.Progress, 0, beforeReverse.Velocity, 55, closeDuration);
    Require(Math.Abs(reversal.Progress - beforeReverse.Progress) < 1e-9 &&
        Math.Abs(reversal.Velocity - beforeReverse.Velocity) < 1e-9 &&
        turning.Progress > reversal.Progress && returning.Velocity < 0 &&
        ShelfMotion.Travel(beforeReverse.Progress, 0, beforeReverse.Velocity, closeDuration, closeDuration) == (0d, 0d),
        "interrupted shelf motion preserves position and velocity before turning and settling");

    var traveling = ShelfMotion.SelectionSpring(0, 0, 3, .06);
    var reversed = ShelfMotion.SelectionSpring(traveling.Position, traveling.Velocity, 0, 0);
    var highlightRebound = ShelfMotion.SelectionSpring(0, 0, 3, .14);
    var resting = ShelfMotion.SelectionSpring(0, 0, 3, .4);
    Require(traveling.Position is > 0 and < 3 && traveling.Velocity > 0 &&
        Math.Abs(reversed.Position - traveling.Position) < 1e-9 &&
        Math.Abs(reversed.Velocity - traveling.Velocity) < 1e-9 &&
        highlightRebound.Position is > 3 and < 3.3 &&
        Math.Abs(resting.Position - 3) < .005 && Math.Abs(resting.Velocity) < .1,
        "category highlight travels, rebounds gently and preserves momentum when redirected");

    foreach (var edge in Enum.GetValues<ClipboardEdge>())
    {
        var layout = ShelfMotion.Layout;
        bool horizontal = ShelfMotion.Horizontal(edge);
        double width = horizontal ? layout.HorizontalWidth : layout.SideWidth;
        double height = horizontal ? layout.HorizontalHeight : layout.SideHeight;
        Require(horizontal ? width > height : height > width, "layout follows the screen edge");
        var closed = ShelfMotion.Frame(width, height, edge, 0);
        var copied = ShelfMotion.Frame(width, height, edge, 0, 1);
        var copyPeak = ShelfMotion.Frame(width, height, edge, 0, ShelfMotion.CopyAmplitude(163, 0));
        var opened = ShelfMotion.Frame(width, height, edge, 1);
        Require((horizontal ? closed.Bounds.Height : closed.Bounds.Width) == 2 &&
            (horizontal ? closed.Bounds.Width : closed.Bounds.Height) == 250 &&
            (horizontal ? copied.Bounds.Height : copied.Bounds.Width) == 29 &&
            (horizontal ? copied.Bounds.Width : copied.Bounds.Height) == 60 &&
            (horizontal ? copyPeak.Bounds.Width : copyPeak.Bounds.Height) == 60 &&
            (horizontal ? copyPeak.Bounds.Height : copyPeak.Bounds.Width) >
            (horizontal ? copied.Bounds.Height : copied.Bounds.Width) &&
            closed.ToolbarOpacity == 0 && closed.BodyOpacity == 0 && copied.ToolbarOpacity == 0 &&
            opened.Bounds.Width == width && opened.Bounds.Height == height &&
            opened.ToolbarOpacity == 1 && opened.BodyOpacity == 1 &&
            opened.ToolbarOffset.Length == 0 && opened.BodyOffset.Length == 0,
            "the copy pulse keeps a sixty-pixel span and overshoots only in depth");
        Require(ShelfMotion.Frame(width, height, edge, 1, 1) == opened, "the copy pulse does not resize an open panel");
        foreach (var folding in new[] { ShelfMotion.Frame(width, height, edge, .12),
                     ShelfMotion.Frame(width, height, edge, 0, .11, copyTabDepth: 53) })
        {
            double foldDepth = horizontal ? folding.Bounds.Height : folding.Bounds.Width;
            double foldSpan = horizontal ? folding.Bounds.Width : folding.Bounds.Height;
            Require(foldDepth == ShelfMotion.RestingTabDepth &&
                foldSpan is > ShelfMotion.ActiveTabSpan and < ShelfMotion.RestingTabSpan,
                "the strip folds and unfolds at resting depth before or after a drop");
        }
        var drop = ShelfMotion.Frame(width, height, edge, .25);
        var release = ShelfMotion.Frame(width, height, edge, .55);
        var rebound = ShelfMotion.Frame(width, height, edge, .83);
        double depth = horizontal ? height : width;
        double reboundDepth = horizontal ? rebound.Bounds.Height : rebound.Bounds.Width;
        var largeCopy = ShelfMotion.Frame(width, height, edge, 0, 1, copyTabDepth: 53);
        Require((horizontal ? largeCopy.Bounds.Height : largeCopy.Bounds.Width) == 53,
            "copy confirmation can grow to fit a larger mascot");
        Require((horizontal ? drop.Bounds.Width : drop.Bounds.Height) == 60 &&
            (horizontal ? drop.Bounds.Height : drop.Bounds.Width) < depth * .25 &&
            drop.Contour.SideInset < drop.Contour.Shoulder / 2 &&
            (horizontal ? release.Bounds.Height : release.Bounds.Width) > depth * .7 &&
            rebound.Contour.SideInset < opened.Contour.SideInset &&
            depth - reboundDepth is > 0 and <= 5,
            "a narrow drop pulls out, widens quickly and settles from a small overshoot");
        var growing = ShelfMotion.Frame(width, height, edge, .5);
        var toolbar = ShelfMotion.Frame(width, height, edge, .7);
        var body = ShelfMotion.Frame(width, height, edge, .83);
        Require(growing.Bounds != closed.Bounds && growing.ToolbarOpacity == 0 &&
            toolbar.ToolbarOpacity > 0 && toolbar.BodyOpacity == 0 &&
            body.ToolbarOpacity > body.BodyOpacity && body.BodyOpacity > 0 &&
            toolbar.ToolbarOffset.Length < growing.ToolbarOffset.Length &&
            body.BodyOffset.Length < toolbar.BodyOffset.Length,
            "the shape grows first, then the toolbar and cards enter from the screen edge");
        CheckPosition(copied);
        CheckPosition(copyPeak);
        for (int tick = 0; tick <= 20; tick++)
            CheckPosition(ShelfMotion.Frame(width, height, edge, tick / 20d));

        void CheckPosition(ShelfFrame frame)
        {
            var (bounds, shoulder, shoulderDepth, _, _, _) = frame.Contour;
            var anchored = edge switch
            {
                ClipboardEdge.Top => bounds.Top,
                ClipboardEdge.Bottom => bounds.Bottom - height,
                ClipboardEdge.Left => bounds.Left,
                _ => bounds.Right - width
            };
            double center = horizontal ? bounds.Left + bounds.Right - width : bounds.Top + bounds.Bottom - height;
            Require(Math.Abs(anchored) < .001 && Math.Abs(center) < .001 && bounds.Left >= -.001 &&
                bounds.Top >= -.001 && bounds.Right <= width + .001 && bounds.Bottom <= height + .001,
                "the notch stays centered, anchored and inside the working bounds");

            var clip = ShelfMotion.CreateClip(frame.Contour, edge);
            double span = horizontal ? bounds.Width : bounds.Height;
            double contourDepth = horizontal ? bounds.Height : bounds.Width;
            Require(HasShoulder(shoulder * .55) && HasShoulder(span - shoulder * .55) &&
                clip.FillContains(At(span / 2, contourDepth / 2)), "the contour flares into the screen edge at both ends");
            var pen = new System.Windows.Media.Pen(System.Windows.Media.Brushes.Black, 1);
            Require(!clip.StrokeContains(pen, At(span / 2, 0)) && clip.StrokeContains(pen, At(span / 2, contourDepth)),
                "the outline is open along the screen edge and visible along the lip");

            bool HasShoulder(double along) => clip.FillContains(At(along, shoulderDepth * .08)) &&
                !clip.FillContains(At(along, shoulderDepth));

            System.Windows.Point At(double along, double inward) => edge switch
            {
                ClipboardEdge.Top => new(bounds.Left + along, bounds.Top + inward),
                ClipboardEdge.Bottom => new(bounds.Left + along, bounds.Bottom - inward),
                ClipboardEdge.Left => new(bounds.Left + inward, bounds.Top + along),
                _ => new(bounds.Right - inward, bounds.Top + along)
            };
        }
    }
    Require(ShelfMotion.CopyAmplitude(0, 0) == 0 && ShelfMotion.CopyAmplitude(163, 0) > 1 &&
        ShelfMotion.CopyAmplitude(300, 0) == 1 &&
        ShelfMotion.CopyAmplitude(ShelfMotion.CopyDuration, 0) == 0 &&
        ShelfMotion.CopyAmplitude(0, .5) == .5, "copy feedback has a finite pulse and smoothly extends for consecutive copies");
    Console.WriteLine("The notch, open outline and copy pulse stay anchored on all four edges.");
}

static void Require(bool success, string name)
{
    if (!success)
        throw new InvalidOperationException(name);
}
