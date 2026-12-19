using System.Buffers.Binary;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using PixelThumbs;
using PixelThumbs.ClipboardHistory;
using static PixelThumbs.ClipboardHistory.ClipboardNative;
using App = System.Windows.Forms.Application;

internal static class NativeChecks
{
    internal static int Run(string[] args)
    {
        // Each station has its own clipboard. Fail closed if Windows denies creating the station.
        int child = Array.IndexOf(args, "--child");
        if (child >= 0)
        {
            var name = new StringBuilder(256);
            NativeRequire(GetUserObjectInformation(GetProcessWindowStation(), 2, name, 512, out _) &&
                name.ToString() == args[child + 1], "clipboard isolation");
            Exception? failure = null;
            var sta = new Thread(() =>
            {
                string profile = Path.Combine(Path.GetTempPath(), $"WumoClipboardCheck-{Environment.ProcessId}");
                Environment.SetEnvironmentVariable("PIXELTHUMBS_DATA_DIR", profile);
                try
                {
                    Directory.CreateDirectory(profile);
                    RunOnDesktop(args);
                }
                catch (Exception error) { failure = error; }
                finally
                {
                    File.Delete(Path.Combine(profile, "settings.json"));
                    File.Delete(Path.Combine(profile, "clipboard-history.dat"));
                    Directory.Delete(profile);
                }
            });
            sta.SetApartmentState(ApartmentState.STA);
            sta.Start();
            sta.Join();
            if (failure is not null)
                System.Runtime.ExceptionServices.ExceptionDispatchInfo.Capture(failure).Throw();
            return 0;
        }
        string stationName = "WumoClipboardCheck" + Environment.ProcessId;
        nint station = CreateWindowStation(stationName, 0, 0x02000000, 0);
        NativeRequire(station != 0 && SetProcessWindowStation(station), "private window station");
        nint desktop = CreateDesktop("Default", 0, 0, 0, 0x02000000, 0);
        NativeRequire(desktop != 0, "private desktop");
        string exe = Environment.ProcessPath!;
        string flags = string.Join(' ', args.Where(arg => arg is "--native" or "--idle" or "--off" or "--open"));
        var command = new StringBuilder($"\"{exe}\" {flags} --child {stationName}");
        var startup = new StartupInfo { Size = Marshal.SizeOf<StartupInfo>(), Desktop = stationName + @"\Default" };
        NativeRequire(CreateProcess(exe, command, 0, 0, false, 0, 0, null, ref startup, out var process), "start in private desktop");
        CloseHandle(process.Thread);
        try
        {
            NativeRequire(WaitForSingleObject(process.Process, 340_000) == 0, "wait for test process");
            NativeRequire(GetExitCodeProcess(process.Process, out uint exit), "get test result");
            return (int)exit;
        }
        finally
        {
            CloseHandle(process.Process);
        }
    }

    private static void RunOnDesktop(string[] args)
    {
        _ = new System.Windows.Application { ShutdownMode = System.Windows.ShutdownMode.OnExplicitShutdown };
        if (args.Contains("--idle"))
        {
            MeasureIdle(args);
            return;
        }
        using var dispatcher = new Control();
        _ = dispatcher.Handle;
        using var publisher = new Control();
        _ = publisher.Handle;
        using var widget = new HistoryWidget(dispatcher);
        var enabled = new ClipboardHistoryOptions { Enabled = true };
        widget.Configure(enabled);
        Require(widget.Active, "listener subscription");
        Exception? failure = null;
        dispatcher.BeginInvoke(async () =>
        {
            try
            {
                await CheckNative(dispatcher, publisher.Handle, widget, enabled);
            }
            catch (Exception error) { failure = error; }
            finally { App.ExitThread(); }
        });
        App.Run();
        if (failure is not null)
            System.Runtime.ExceptionServices.ExceptionDispatchInfo.Capture(failure).Throw();
    }

    private static void MeasureIdle(string[] args)
    {
        bool off = args.Contains("--off");
        bool open = args.Contains("--open");
        SettingsStore.Save(new AppSettings { ClipboardHistory = new() { Enabled = !off } });
        ConsoleTheme.ConfigureNativeControls();
        using var publisher = new Control();
        using var tray = new PixelThumbs.Program.TrayContext(new TrayChannel(".ClipboardIdle" + Environment.ProcessId), openSettings: false);
        _ = publisher.Handle;
        Exception? failure = null;
        publisher.BeginInvoke(async () =>
        {
            try
            {
                if (!off && open)
                {
                    Set(publisher.Handle, (Unicode, Encoding.Unicode.GetBytes("idle panel\0")));
                    await Until(() => Shelf() is not null);
                    Shelf()!.Open();
                }
                using var process = Process.GetCurrentProcess();
                await Task.Delay(1000);
                process.Refresh();
                var cpu = process.TotalProcessorTime;
                long memory = process.PrivateMemorySize64;
                var watch = Stopwatch.StartNew();
                await Task.Delay(TimeSpan.FromMinutes(5));
                process.Refresh();
                Console.WriteLine($"idle off={off} open={open} wall={watch.Elapsed.TotalSeconds:F1}s " +
                    $"cpu={(process.TotalProcessorTime - cpu).TotalMilliseconds:F1}ms private={memory / 1048576d:F1}→{process.PrivateMemorySize64 / 1048576d:F1} MiB");
            }
            catch (Exception error) { failure = error; }
            finally { tray.ExitThread(); }
        });
        App.Run(tray);
        if (failure is not null)
            throw failure;
    }

    private static async Task CheckNative(Control dispatcher, nint owner, HistoryWidget widget, ClipboardHistoryOptions enabled)
    {
        await CheckSettings(enabled);
        var shelf = Shelf()!;
        nint handle = PanelPlacement.Handle(shelf);
        Require(handle != 0 && shelf.IsVisible && !shelf.IsExpanded && shelf.AllowDrop,
            "one live window shows the collapsed tab and accepts drops");
        shelf.UpdateLayout();
        var strip = RenderShelf(shelf);
        byte[] pixel = new byte[4];
        strip.CopyPixels(new Int32Rect(10, 20, 1, 1), pixel, 4, 0);
        Require(pixel[3] == 0, "the invisible part of the collapsed shelf is transparent");
        strip.CopyPixels(new Int32Rect(strip.PixelWidth - 3, strip.PixelHeight / 2, 1, 1), pixel, 4, 0);
        Require(pixel[3] == 0, "the resting strip is transparent past its two-pixel depth");
        strip.CopyPixels(new Int32Rect(strip.PixelWidth - 1, strip.PixelHeight / 2, 1, 1), pixel, 4, 0);
        var canvasColor = ((SolidColorBrush)shelf.FindResource("Canvas")).Color;
        Require(pixel.AsSpan().SequenceEqual(new byte[] { canvasColor.B, canvasColor.G, canvasColor.R, canvasColor.A }),
            "the attached edge has no visible outline");
        Set(owner, (Unicode, Encoding.Unicode.GetBytes("plain\0")));
        var tabCopied = (System.Windows.Controls.Image)shelf.FindName("TabCopied");
        var root = (FrameworkElement)shelf.Content;
        await Until(() => tabCopied.Opacity > .9 && root.Clip.Bounds.Width > tabCopied.Width);
        var silhouette = root.Clip.Bounds;
        Require(!shelf.IsExpanded && tabCopied.ActualWidth > 24 && tabCopied.Source is BitmapSource &&
            Math.Abs(silhouette.Height - ShelfMotion.ActiveTabSpan) < .01 &&
            Math.Abs(silhouette.Top + silhouette.Bottom - shelf.Height) < .01,
            "a real clipboard capture shows the centered mascot within the narrow drop");
        string? copyPath = Environment.GetEnvironmentVariable("WUMO_SHELF_SNAPSHOT");
        if (copyPath is { Length: > 0 })
            SaveShelf(shelf, copyPath, "copied");
        await Until(() => tabCopied.Opacity == 0 && root.Clip.Bounds.Width == ShelfMotion.RestingTabDepth &&
            root.Clip.Bounds.Height == ShelfMotion.RestingTabSpan);
        shelf.RaiseEvent(new System.Windows.Input.MouseEventArgs(System.Windows.Input.Mouse.PrimaryDevice, 0)
        {
            RoutedEvent = System.Windows.Input.Mouse.MouseEnterEvent
        });
        await Until(() => shelf.IsExpanded && shelf.Expansion == 1 && Rows(shelf).Items.Count == 1);
        Require(PanelPlacement.Handle(shelf) == handle &&
            System.Windows.Application.Current.Windows.OfType<ClipboardShelf>().Count() == 1,
            "hover expands the same history window");

        var categories = (System.Windows.Controls.ListBox)shelf.FindName("Categories");
        var search = (System.Windows.Controls.TextBox)shelf.FindName("Search");
        var count = (System.Windows.Controls.TextBlock)shelf.FindName("CategoryCount");
        var copied = (System.Windows.Controls.Image)shelf.FindName("ToolbarCopied");
        var firstRow = Rows(shelf).Items[0];
        var poses = new HashSet<ImageSource>();
        Set(owner, (Unicode, Encoding.Unicode.GetBytes("https://example.invalid/page\0")));
        await Until(() =>
        {
            if (copied.Opacity > .2 && copied.Source is BitmapSource pose)
                poses.Add(pose);
            return Rows(shelf).Items.Count == 2 && copied.Opacity > .9 && poses.Count >= (UiMotion.Enabled ? 2 : 1);
        });
        Require(tabCopied.Opacity == 0 && count.Text == "2", "expanded copy feedback and all-items count");
        Require(ReferenceEquals(Rows(shelf).Items[1], firstRow), "a new capture preserves the existing row instance");
        var entryArea = Rows(shelf).RenderSize;
        shelf.SetStatus("Запись в буфере обмена");
        shelf.UpdateLayout();
        Require(Rows(shelf).RenderSize == entryArea, "shelf status does not move or resize the list");
        if (copyPath is { Length: > 0 })
            SaveShelf(shelf, copyPath, "copied-expanded");
        await Until(() => copied.Opacity > .2 && ReferenceEquals(copied.Source, CopyMascot.FileCatch.Still));
        if (copyPath is { Length: > 0 })
            SaveShelf(shelf, copyPath, "copy-feedback-file");
        double defaultWidth = copied.Width;
        widget.Configure(enabled with { Edge = ClipboardEdge.Top, MascotSize = ClipboardMascotSize.ExtraLarge });
        Require(defaultWidth > 36 && copied.Width > defaultWidth && ReferenceEquals(copied.Source, CopyMascot.WebDrop.Still),
            "the top edge selects the silk drop and a larger size increases its display");
        shelf.NotifyCopy();
        await Until(() => copied.Opacity > .9 && copied.Source is BitmapSource);
        if (copyPath is { Length: > 0 })
            SaveShelf(shelf, copyPath, "copy-feedback-top-large");
        widget.Configure(enabled with { CopyFeedback = ClipboardCopyFeedback.Checkmark });
        shelf.NotifyCopy();
        await Until(() => copied.Opacity > .9 && copied.Source is DrawingImage);
        if (copyPath is { Length: > 0 })
            SaveShelf(shelf, copyPath, "copy-feedback-checkmark");
        widget.Configure(enabled);
        categories.SelectedIndex = (int)ShelfFilter.Links;
        await Until(() => Cards(shelf).Any(card => HasText(card, "example.invalid") && HasText(card, "https://example.invalid/page")));
        Require(Rows(shelf).Items.Count == 1 && count.Text == "1", "link filter and category count");
        search.Text = "missing";
        await Until(() => Rows(shelf).Items.Count == 0);
        Require(count.Text == "1" &&
            shelf.FindName("Empty") is System.Windows.Controls.TextBlock { Text: "Ничего не найдено", IsVisible: true },
            "an unmatched search shows a distinct empty state and keeps the category total");
        search.Text = "PAGE";
        await Until(() => Rows(shelf).Items.Count == 1);
        categories.SelectedIndex = (int)ShelfFilter.All;
        search.Clear();

        Set(owner, (Unicode, Encoding.Unicode.GetBytes("bold\0")), (Rtf, Encoding.ASCII.GetBytes(@"{\rtf1\b bold}" + "\0")));
        await Until(() => Cards(shelf).Any(card => CardName(card) == "bold"));
        var bold = Cards(shelf).Single(card => CardName(card) == "bold");
        InvokeCard(bold, 0);
        Require(OpenClipboard(0), "open restored rich text");
        try { Require(ReadGlobal(GetClipboardData(Rtf), 128) is { Length: > 0 }, "preserve rich text"); }
        finally { CloseClipboard(); }

        string path = Path.Combine(SettingsStore.DataDirectory, "from-explorer.step");
        File.WriteAllText(path, "drop fixture");
        try
        {
            uint sequence = GetClipboardSequenceNumber();
            var dropped = new System.Windows.DataObject();
            dropped.SetData(System.Windows.DataFormats.FileDrop, new[] { path });
            Require(shelf.AcceptDrop(dropped), "import via the drop handler");
            categories.SelectedIndex = (int)ShelfFilter.Files;
            await Until(() => Cards(shelf).Any(card => CardName(card) == "from-explorer.step"));
            Require(GetClipboardSequenceNumber() == sequence && HasText(Cards(shelf).Single(), "STEP"),
                "file cards show the extension, and drops leave the Windows clipboard untouched");
            InvokeCard(Cards(shelf).Single(), 0);
            await Until(() => GetClipboardSequenceNumber() != sequence);
            var restored = ClipboardCapture.Read(GetClipboardSequenceNumber(), enabled).Item!;
            Require(restored.Paths.SequenceEqual(new[] { path }), "restored original file path");
            var clear = (System.Windows.Controls.Button)shelf.FindName("ClearShelf");
            ((System.Windows.Controls.MenuItem)clear.ContextMenu.Items[0]).RaiseEvent(
                new RoutedEventArgs(System.Windows.Controls.MenuItem.ClickEvent));
            await Until(() => Rows(shelf).Items.Count == 0);
            categories.SelectedIndex = (int)ShelfFilter.All;
            Require(Rows(shelf).Items.Count == 3 && File.Exists(path), "scoped clear preserves other records and the original file");
        }
        finally { File.Delete(path); }

        var source = new ClipboardTransfer(new ClipboardItem(ClipboardKind.Text, "virtual", "virtual",
            [new(Unicode, -1, Encoding.Unicode.GetBytes("virtual\0"))], [], null, null, false, "virtual"), dragging: true);
        Require(OleSetClipboard(source) >= 0, "publish indexed OLE file");
        categories.SelectedIndex = (int)ShelfFilter.Files;
        await Until(() => Cards(shelf).Any(card => CardName(card) == "Текст.txt"));
        InvokeCard(Cards(shelf).Single(), 0);
        Require(OleGetClipboard(out var virtualFile) >= 0 && virtualFile is not null, "open restored indexed OLE file");
        var request = Format(Contents, 0, TYMED.TYMED_ISTREAM);
        virtualFile!.GetData(ref request, out var stream);
        try { Require(stream.tymed == TYMED.TYMED_ISTREAM, "virtual file stream survived the shelf"); }
        finally { ReleaseStgMedium(ref stream); }

        categories.SelectedIndex = (int)ShelfFilter.Images;
        Set(owner, (Dib, MakeDib(3840, 2160, 12)), (Unicode, Encoding.Unicode.GetBytes("https://example.invalid/image\0")));
        await Until(() => Cards(shelf).Any(card => CardName(card) == "Изображение"));
        Require(Rows(shelf).Items.Count == 1 && count.Text == "1", "image and source URL form one image entry");
        InvokeCard(Cards(shelf).Single(), 0);
        Require(OpenClipboard(0), "open restored bitmap");
        try
        {
            var dib = ReadGlobal(GetClipboardData(Dib), HistoryStore.MaxBytes)!;
            Require(BinaryPrimitives.ReadInt32LittleEndian(dib.AsSpan(4)) == 3840 &&
                Math.Abs(BinaryPrimitives.ReadInt32LittleEndian(dib.AsSpan(8))) == 2160, "restored full-size original");
        }
        finally { CloseClipboard(); }

        categories.SelectedIndex = (int)ShelfFilter.All;
        await CheckLayouts(widget, enabled, shelf, handle);
        widget.Configure(enabled);

        categories.SelectedIndex = (int)ShelfFilter.Text;
        widget.Configure(enabled with { KeepBetweenSessions = true });
        string marker = "encrypted-" + Guid.NewGuid().ToString("N");
        var textDrop = new System.Windows.DataObject(System.Windows.DataFormats.UnicodeText, marker);
        Require(shelf.AcceptDrop(textDrop), "drop text directly into history");
        await Until(() => Cards(shelf).Any(card => CardName(card) == marker));
        string dataFile = Path.Combine(SettingsStore.DataDirectory, "clipboard-history.dat");
        await Until(() => File.Exists(dataFile));
        Require(!Encoding.UTF8.GetString(File.ReadAllBytes(dataFile)).Contains(marker, StringComparison.Ordinal), "journal contains no plain text");
        await CheckAnonymousMode(dispatcher, owner, widget, shelf, marker);
        widget.Dispose();

        var journal = new HistoryJournal(dataFile);
        var expired = ClipboardCapture.FromDrop(new([], "expired entry"))!;
        var saved = journal.Load();
        Require(saved.Any(entry => entry.Item.TextPreview == marker), "saved history can be decrypted");
        Require(saved.Any(entry => entry.Item.TextPreview == "allowed-anonymous-text") &&
            saved.Any(entry => entry.Item.TextPreview == "https://example.invalid/allowed-link") &&
            saved.All(entry => entry.Item.TextPreview is not
                ("queued-before-anonymous" or "private-clipboard" or "selective-private-text" or "private-drop" or
                "private-native-link" or "https://example.invalid/private-link")),
            "only permitted anonymous data reaches the journal");
        Console.WriteLine("Anonymous clipboard mode, category exclusions, strip color and journal passed.");
        journal.Save([.. saved.Where(entry => entry.Item.TextPreview == marker),
            new HistoryEntry(expired, DateTime.UtcNow.AddHours(-2))]);
        using var reopened = new HistoryWidget(dispatcher);
        reopened.Configure(enabled with { KeepBetweenSessions = true, ExpireHours = 1, Edge = ClipboardEdge.Left });
        var again = Shelf()!;
        again.Open();
        await Until(() => Cards(again).Any(card => CardName(card) == marker));
        Require(Rows(again).Items.Count == 1, "reload session and auto-delete expired entry");
        reopened.Configure(enabled with { Enabled = false });
        Require(!again.IsVisible && !reopened.Active && PanelPlacement.Handle(again) == 0,
            "disable destroys the shelf window and removes the clipboard listener");
        await Until(() => !File.Exists(dataFile));
        File.WriteAllBytes(dataFile, [0x57, 0x53]);
        reopened.Configure(enabled with { KeepBetweenSessions = true });
        var enabledAgain = Shelf()!;
        Require(enabledAgain != again && reopened.Active && enabledAgain.IsVisible, "re-enabling starts a fresh shelf");
        Set(owner, (Unicode, Encoding.Unicode.GetBytes("after-truncation\0")));
        await Until(() =>
        {
            try { return journal.Load().Any(entry => entry.Item.TextPreview == "after-truncation"); }
            catch (EndOfStreamException) { return false; }
        });
        Require(OleSetClipboard(source) >= 0, "publish a virtual file before disabling history");
        enabledAgain.Open();
        await Until(() => Cards(enabledAgain).Any(card => CardName(card) == "Текст.txt"));
        InvokeCard(Cards(enabledAgain).Single(card => CardName(card) == "Текст.txt"), 0);
        reopened.Configure(enabled with { Enabled = false });
        Require(OleGetClipboard(out var whileDisabled) >= 0 && whileDisabled is not null,
            "disable leaves the restored virtual file in the system clipboard");
        whileDisabled!.GetData(ref request, out var remainingContent);
        try { Require(remainingContent.tymed == TYMED.TYMED_ISTREAM, "restored OLE content remains usable while history is disabled"); }
        finally { ReleaseStgMedium(ref remainingContent); }
        await Until(() => !File.Exists(dataFile));
        Console.WriteLine("Native clipboard, hover, filters, search, inbound files/text, scoped clear, formatted text, OLE, image restore and encrypted history passed.");
    }

    private static async Task CheckAnonymousMode(Control dispatcher, nint owner, HistoryWidget widget, ClipboardShelf shelf,
        string previousEntry)
    {
        var shortcut = new ClipboardShortcut(ClipboardShortcutModifiers.Control | ClipboardShortcutModifiers.Shift, 0x79);
        var normal = widget.Options with { Edge = ClipboardEdge.Top, AnonymousShortcut = shortcut };
        widget.Configure(normal);
        bool shortcutRegistered = !widget.ShortcutUnavailable;
        if (!shortcutRegistered)
        {
            // A private station can receive clipboard notifications but be denied interactive hotkeys.
            bool probe = RegisterHotKey(dispatcher.Handle, 2, (uint)shortcut.Modifiers | 0x4000, (uint)shortcut.Key);
            int error = Marshal.GetLastWin32Error();
            if (probe)
                UnregisterHotKey(dispatcher.Handle, 2);
            Require(!probe && error is 5 or 1459, $"Windows hotkey registration in the isolated station (error {error})");
            Console.WriteLine("The isolated window station denies global hotkeys. Testing privacy transitions via configuration.");
        }
        void Toggle() => widget.Configure(widget.Options with { AnonymousEnabled = !widget.Options.AnonymousEnabled });
        void SwitchMode()
        {
            if (shortcutRegistered)
                SendMessage(dispatcher.Handle, 0x0312, 1, shortcut.Key << 16 | (int)shortcut.Modifiers);
            else
                Toggle();
        }
        widget.AnonymousShortcutPressed += Toggle;
        try
        {
            var tab = (System.Windows.Controls.Border)shelf.FindName("AnonymousTab");
            var toolbar = (System.Windows.Controls.Border)shelf.FindName("ToolbarFrame");
            int priorCount = Rows(shelf).Items.Count;
            Set(owner, (Unicode, Encoding.Unicode.GetBytes("queued-before-anonymous\0")));
            // Deliver the notification now, leaving its worker completion queued on the UI thread.
            SendMessage(dispatcher.Handle, UpdateMessage, 0, 0);
            SwitchMode();
            Require(widget.Options.AnonymousEnabled && toolbar.BorderBrush == tab.Background, "anonymous mode enables the muted red strip");
            var privateDrop = new System.Windows.DataObject(System.Windows.DataFormats.UnicodeText, "private-drop");
            Require(!shelf.AcceptDrop(privateDrop), "anonymous mode rejects direct imports");
            Set(owner, (Unicode, Encoding.Unicode.GetBytes("private-clipboard\0")));
            SwitchMode();
            Require(!widget.Options.AnonymousEnabled && toolbar.BorderBrush != tab.Background, "leaving anonymous mode restores the strip color");
            await Task.Delay(150);
            Require(Rows(shelf).Items.Count == priorCount && Cards(shelf).Any(card => CardName(card) == previousEntry),
                "anonymous copies are discarded across both transitions and existing history stays visible");

            var selective = normal with { AnonymousEnabled = true, AnonymousCategories = ClipboardPrivacyCategory.Text };
            widget.Configure(selective);
            Set(owner, (Unicode, Encoding.Unicode.GetBytes("selective-private-text\0")));
            await Task.Delay(120);
            Require(Rows(shelf).Items.Count == priorCount && !shelf.AcceptDrop(privateDrop), "text alone is excluded");
            var categories = (System.Windows.Controls.ListBox)shelf.FindName("Categories");
            categories.SelectedIndex = (int)ShelfFilter.Links;
            Set(owner, (Unicode, Encoding.Unicode.GetBytes("https://example.invalid/allowed-link\0")));
            await Until(() => Cards(shelf).Any(card => CardName(card) == "https://example.invalid/allowed-link"));

            categories.SelectedIndex = (int)ShelfFilter.Images;
            int priorImages = Rows(shelf).Items.Count;
            var imageBytes = MakeDib(6, 6, 42);
            Set(owner, (Dib, imageBytes));
            await Until(() => Rows(shelf).Items.Count == priorImages + 1);

            var imageAndLinks = ClipboardPrivacyCategory.Image | ClipboardPrivacyCategory.Links;
            widget.Configure(selective with { AnonymousCategories = ClipboardPrivacyCategory.Text | imageAndLinks });
            var privateLink = new System.Windows.DataObject(System.Windows.DataFormats.UnicodeText, "https://example.invalid/private-link");
            Require(!shelf.AcceptDrop(privateDrop) && !shelf.AcceptDrop(privateLink), "text and links can both be excluded");
            var mixedDrop = new System.Windows.DataObject(System.Windows.DataFormats.UnicodeText, "fallback-from-private-image");
            mixedDrop.SetData("PNG", new byte[] { 1, 2, 3 });
            Require(!shelf.AcceptDrop(mixedDrop), "excluded images cannot become text imports via an alternate format");
            Set(owner, (Dib, MakeDib(7, 7, 12)));
            await Task.Delay(120);
            Require(Rows(shelf).Items.Count == priorImages + 1, "private images are excluded");
            widget.Configure(selective with { AnonymousCategories = imageAndLinks });
            categories.SelectedIndex = (int)ShelfFilter.Links;
            int priorLinks = Rows(shelf).Items.Count;
            Require(!shelf.AcceptDrop(privateLink), "links are rejected on drop while plain text is allowed");
            Set(owner, (Unicode, Encoding.Unicode.GetBytes("private-native-link\0")),
                (Url, Encoding.Unicode.GetBytes("https://example.invalid/private-link\0")));
            await Task.Delay(120);
            Require(Rows(shelf).Items.Count == priorLinks, "native URL format is recognized even with a plain text label");
            categories.SelectedIndex = (int)ShelfFilter.Text;
            Set(owner, (Unicode, Encoding.Unicode.GetBytes("allowed-anonymous-text\0")));
            await Until(() => Cards(shelf).Any(card => CardName(card) == "allowed-anonymous-text"));
        }
        finally { widget.AnonymousShortcutPressed -= Toggle; }
    }

    private static async Task CheckLayouts(HistoryWidget widget, ClipboardHistoryOptions enabled, ClipboardShelf shelf, nint handle)
    {
        foreach (var edge in Enum.GetValues<ClipboardEdge>())
        {
            widget.Configure(enabled with { Edge = edge });
            shelf.Preview();
            if (edge == ClipboardEdge.Right && UiMotion.Enabled &&
                Environment.GetEnvironmentVariable("WUMO_SHELF_SNAPSHOT") is { Length: > 0 } openingPath)
            {
                await Until(() => shelf.Expansion >= .22);
                if (shelf.Expansion < .38)
                    SaveShelf(shelf, openingPath, "drop");
                await Until(() => shelf.Expansion >= .73);
                if (shelf.Expansion < 1)
                    SaveShelf(shelf, openingPath, "opening");
            }
            await Until(() => shelf.Expansion == 1);
            shelf.UpdateLayout();
            var scroller = Rows(shelf);
            bool horizontal = edge is ClipboardEdge.Top or ClipboardEdge.Bottom;
            var monitor = Screen.PrimaryScreen!;
            var work = monitor.WorkingArea;
            double scale = PanelPlacement.Scale(monitor);
            var origin = PanelPlacement.Location(shelf);
            bool scrollsHorizontally = System.Windows.Controls.ScrollViewer.GetHorizontalScrollBarVisibility(scroller) !=
                System.Windows.Controls.ScrollBarVisibility.Disabled;
            Require(PanelPlacement.Handle(shelf) == handle && (horizontal ? shelf.Width > shelf.Height : shelf.Height > shelf.Width) &&
                scrollsHorizontally == horizontal,
                "edge sets direction on the same window");
            if (horizontal)
            {
                var viewer = FindVisual<System.Windows.Controls.ScrollViewer>(scroller)!;
                var rail = (System.Windows.Controls.Primitives.ScrollBar)viewer.Template.FindName("PART_HorizontalScrollBar", viewer);
                var thumb = (System.Windows.Controls.Primitives.Thumb)rail.Template.FindName("thumb", rail);
                var ink = (FrameworkElement)thumb.Template.FindName("ink", thumb);
                Require(viewer.ScrollableWidth > 0 && rail.IsVisible && rail.ActualWidth > 200 &&
                    ink.ActualWidth > 18 && ink.ActualHeight is > 0 and <= 5,
                    $"the scrollbar at {edge} uses a full-width track and a slim horizontal thumb");
                viewer.ScrollToHorizontalOffset(viewer.ScrollableWidth);
                await Until(() => viewer.HorizontalOffset > 0);
                viewer.ScrollToHorizontalOffset(0);
                await Until(() => viewer.HorizontalOffset == 0);
                if (Environment.GetEnvironmentVariable("WUMO_SHELF_SNAPSHOT") is { Length: > 0 } scrollPath)
                    SaveShelf(shelf, scrollPath, $"scroll-{edge.ToString().ToLowerInvariant()}");
            }
            Require(horizontal ? Math.Abs(origin.X + shelf.Width * scale / 2 - (work.Left + work.Width / 2d)) <= 1 :
                Math.Abs(origin.Y + shelf.Height * scale / 2 - (work.Top + work.Height / 2d)) <= 1,
                "the shelf window is centered on its monitor");
            Require(edge switch
            {
                ClipboardEdge.Top => origin.Y == work.Top,
                ClipboardEdge.Bottom => origin.Y + (int)Math.Ceiling(shelf.Height * scale) == work.Bottom,
                ClipboardEdge.Left => origin.X == work.Left,
                _ => origin.X + (int)Math.Ceiling(shelf.Width * scale) == work.Right
            }, "the notch sits flush with its screen edge");
            var filters = (System.Windows.Controls.ListBox)shelf.FindName("Categories");
            var categoryBar = (FrameworkElement)shelf.FindName("CategoryBar");
            CheckToolbar(shelf, filters, categoryBar);
            Require(filters.Items.Count == 6 &&
                filters.ItemContainerGenerator.ContainerFromIndex(3) is System.Windows.Controls.ListBoxItem
                { ToolTip: "Изображения" }, "all six icon filters are labelled");
            if (edge == ClipboardEdge.Right)
            {
                CheckToolbarAtScaledDpi(shelf, filters, categoryBar);
                widget.Configure(enabled with { Edge = edge, MascotSize = ClipboardMascotSize.ExtraLarge });
                shelf.UpdateLayout();
                CheckToolbar(shelf, filters, categoryBar);
                widget.Configure(enabled with { Edge = edge });
                shelf.UpdateLayout();
            }
            var content = (FrameworkElement)shelf.FindName("CategoryContent");
            filters.SelectedIndex = (int)ShelfFilter.Files;
            var folder = GetCategoryIcon(filters, ShelfFilter.Files);
            await Until(() => folder.Selected);
            Require(folder.ActualWidth >= 28, "the folder uses the larger, highlighted artwork");
            if (edge == ClipboardEdge.Right && UiMotion.Enabled)
            {
                await Until(() => folder.Motion > .25);
                await Until(() => folder.Motion == 0);
                if (Environment.GetEnvironmentVariable("WUMO_SHELF_SNAPSHOT") is { Length: > 0 } rightPreview)
                    SaveShelf(shelf, rightPreview, "right");
                await CheckHoverArtwork(shelf, filters);
            }
            var selected = (FrameworkElement)filters.ItemContainerGenerator.ContainerFromIndex(filters.SelectedIndex);
            await Until(() => ShelfCategoryPanel.GetButtonScale(selected) == ShelfCategoryPanel.GetScaleTarget(selected) && content.Opacity == 1);
            if (edge == ClipboardEdge.Right)
                await CheckCategoryEmphasis(shelf, filters);
            if (Environment.GetEnvironmentVariable("WUMO_SHELF_SNAPSHOT") is { Length: > 0 } path)
            {
                shelf.UpdateLayout();
                SaveShelf(shelf, path, edge.ToString().ToLowerInvariant());
            }
            Require(shelf.FindName("CloseShelf") is null, "the shelf has no manual collapse button");
            LeaveShelf();
            if (edge == ClipboardEdge.Right && UiMotion.Enabled)
            {
                await Until(() => !shelf.IsExpanded && shelf.Expansion is > .2 and < .75);
                double closingFrame = shelf.Expansion;
                shelf.Open();
                Require(shelf.Expansion == closingFrame, "reopening retargets from the current contour");
                await Until(() => shelf.Expansion == 1);
                LeaveShelf();
            }
            await Until(() => !shelf.IsExpanded && shelf.Expansion == 0 && shelf.IsVisible);
            if (Environment.GetEnvironmentVariable("WUMO_SHELF_SNAPSHOT") is { Length: > 0 } closedPath)
                SaveShelf(shelf, closedPath, $"closed-{edge.ToString().ToLowerInvariant()}");
            filters.SelectedIndex = (int)ShelfFilter.All;
        }
        shelf.Open();
        await Until(() => shelf.Expansion == 1);
        Console.WriteLine("Search, categories, count and clear share one row at all four edges.");

        void LeaveShelf() => shelf.RaiseEvent(new System.Windows.Input.MouseEventArgs(System.Windows.Input.Mouse.PrimaryDevice, 0)
        {
            RoutedEvent = System.Windows.Input.Mouse.MouseLeaveEvent
        });
    }

    private static void CheckToolbar(ClipboardShelf shelf, System.Windows.Controls.ListBox filters, FrameworkElement categoryBar)
    {
        var toolbar = (FrameworkElement)shelf.FindName("Toolbar");
        var field = (FrameworkElement)shelf.FindName("SearchSlot");
        var actions = (FrameworkElement)shelf.FindName("ToolbarActions");
        var count = (FrameworkElement)shelf.FindName("CategoryCount");
        var clear = (FrameworkElement)shelf.FindName("ClearShelf");
        var searchPosition = field.TranslatePoint(new System.Windows.Point(0, field.ActualHeight / 2), toolbar);
        var categoryPosition = categoryBar.TranslatePoint(
            new System.Windows.Point(categoryBar.ActualWidth / 2, categoryBar.ActualHeight / 2), toolbar);
        var countPosition = count.TranslatePoint(new System.Windows.Point(0, count.ActualHeight / 2), toolbar);
        var clearPosition = clear.TranslatePoint(new System.Windows.Point(clear.ActualWidth, clear.ActualHeight / 2), toolbar);
        Require(field.ActualWidth > 0 && Math.Abs(searchPosition.X) <= 1 &&
            Math.Abs(clearPosition.X - toolbar.ActualWidth) <= 1.5 &&
            Math.Abs(searchPosition.Y - categoryPosition.Y) <= 1.5 &&
            Math.Abs(searchPosition.Y - countPosition.Y) <= 1.5 &&
            Math.Abs(searchPosition.Y - clearPosition.Y) <= 1.5, "all toolbar controls share a vertical center");
        Require(Math.Abs(categoryPosition.X - toolbar.ActualWidth / 2) <= 1.5, "category bar is horizontally centered");
        double searchRight = searchPosition.X + field.ActualWidth;
        double categoriesLeft = categoryPosition.X - categoryBar.ActualWidth / 2;
        double categoriesRight = categoryPosition.X + categoryBar.ActualWidth / 2;
        double actionsLeft = actions.TranslatePoint(new System.Windows.Point(), toolbar).X;
        Require(searchRight <= categoriesLeft && categoriesRight <= actionsLeft,
            $"search, categories and actions do not overlap ({searchRight:F3}, {categoriesLeft:F3}–{categoriesRight:F3}, {actionsLeft:F3})");

        double nextLeft = 0;
        double cellWidth = filters.ActualWidth / filters.Items.Count;
        for (int i = 0; i < filters.Items.Count; i++)
        {
            var item = (System.Windows.Controls.ListBoxItem)filters.ItemContainerGenerator.ContainerFromIndex(i);
            var origin = item.TranslatePoint(new System.Windows.Point(), filters);
            Require(Math.Abs(origin.X - nextLeft) <= 1.5 && Math.Abs(origin.Y) <= 1 &&
                Math.Abs(item.ActualWidth - cellWidth) <= 1.5 && Math.Abs(item.ActualHeight - filters.ActualHeight) <= 1,
                "all categories stay in equal cells when the artwork grows");
            nextLeft = origin.X + item.ActualWidth;

            var artwork = GetCategoryIcon(filters, (ShelfFilter)i);
            var artworkCenter = artwork.TranslatePoint(new System.Windows.Point(artwork.ActualWidth / 2, artwork.ActualHeight / 2), toolbar);
            double itemCenter = item.TranslatePoint(new System.Windows.Point(item.ActualWidth / 2, 0), toolbar).X;
            Require(Math.Abs(artworkCenter.X - itemCenter) <= 1.5 && Math.Abs(artworkCenter.Y - searchPosition.Y) <= 1.5,
                "icons share the search field's centerline");
        }
        Require(Math.Abs(nextLeft - filters.ActualWidth) <= 1.5, "the category buttons fill their row");
    }

    private static async Task CheckCategoryEmphasis(ClipboardShelf shelf, System.Windows.Controls.ListBox filters)
    {
        var panel = FindVisual<ShelfCategoryPanel>(filters)!;
        int previous = filters.SelectedIndex;
        if (UiMotion.Enabled)
        {
            double start = MarkerCenter();
            filters.SelectedIndex = 0;
            await Until(() => MarkerCenter() < start - 4 && MarkerCenter() > panel.ActualWidth / 6);
            double inFlight = MarkerCenter();
            filters.SelectedIndex = previous;
            Require(MarkerCenter() == inFlight, "a rapid change keeps the current highlight position");
            await Until(() => Math.Abs(MarkerCenter() - CellCenter(previous)) < 1);
        }

        for (int i = 0; i < filters.Items.Count; i++)
        {
            var item = (System.Windows.Controls.ListBoxItem)filters.ItemContainerGenerator.ContainerFromIndex(i);
            var face = (FrameworkElement)item.Template.FindName("CategoryFace", item);
            var transform = (ScaleTransform)face.RenderTransform;
            Require(item.ToolTip is string { Length: > 0 } &&
                System.Windows.Controls.ToolTipService.GetShowsToolTipOnKeyboardFocus(item) is false &&
                FindVisual<System.Windows.Controls.TextBlock>(item) is null, "category names appear only as hover tooltips");
            filters.SelectedIndex = i;
            await Until(() => transform.ScaleX == 1.3 && transform.ScaleY == 1.3 &&
                Math.Abs(MarkerCenter() - CellCenter(i)) < 1);
            Require(!item.IsMouseOver, "selected artwork stays enlarged without pointer hover");
            var icon = GetCategoryIcon(filters, (ShelfFilter)i);
            var iconBounds = icon.TransformToVisual(panel).TransformBounds(new Rect(icon.RenderSize));
            var drawings = VisualTreeHelper.GetDrawing(panel).Children.OfType<GeometryDrawing>().ToArray();
            Require(drawings is [var rail, var marker] && marker.Geometry is RectangleGeometry rounded &&
                rounded.RadiusX > 4 && rounded.RadiusX * 2 < rounded.Rect.Width &&
                rounded.Rect.Width == rounded.Rect.Height && rounded.Rect.Contains(iconBounds) &&
                Math.Abs(rail.Geometry.Bounds.Top - rounded.Rect.Top) < .01 &&
                Math.Abs(rail.Geometry.Bounds.Bottom - rounded.Rect.Bottom) < .01,
                "one rounded square contains the enlarged artwork and defines the outer contour");
            if (i == (int)ShelfFilter.Images && Environment.GetEnvironmentVariable("WUMO_SHELF_SNAPSHOT") is { Length: > 0 } path)
                SaveShelf(shelf, path, "category-emphasis");
        }
        filters.SelectedIndex = previous;
        await Until(() => Math.Abs(MarkerCenter() - CellCenter(previous)) < 1);
        Console.WriteLine("A single rounded square moves between all six categories and contains each icon at 130% scale.");

        double MarkerCenter()
        {
            var marker = VisualTreeHelper.GetDrawing(panel).Children.OfType<GeometryDrawing>().Last().Geometry.Bounds;
            return marker.Left + marker.Width / 2;
        }

        double CellCenter(int index)
        {
            var item = (FrameworkElement)filters.ItemContainerGenerator.ContainerFromIndex(index);
            return item.TranslatePoint(new System.Windows.Point(item.ActualWidth / 2, 0), panel).X;
        }
    }

    private static void CheckToolbarAtScaledDpi(ClipboardShelf shelf, System.Windows.Controls.ListBox filters, FrameworkElement categoryBar)
    {
        Visual root = shelf;
        while (VisualTreeHelper.GetParent(root) is Visual parent)
            root = parent;
        var originalDpi = VisualTreeHelper.GetDpi(root);
        double originalWidth = shelf.Width;
        try
        {
            foreach (var (scale, width) in new[] { (1.25, originalWidth), (1.5, 380d), (1.75, 344d) })
            {
                VisualTreeHelper.SetRootDpi(root, new DpiScale(scale, scale));
                shelf.Width = width;
                shelf.UpdateLayout();
                Require(VisualTreeHelper.GetDpi(categoryBar).DpiScaleX == scale, "category bar uses the requested DPI");
                CheckToolbar(shelf, filters, categoryBar);
            }
        }
        finally
        {
            VisualTreeHelper.SetRootDpi(root, originalDpi);
            shelf.Width = originalWidth;
            shelf.UpdateLayout();
        }
        Console.WriteLine("Category row verified at 125%, 150% and 175%, including a narrow toolbar.");
    }

    private static async Task CheckHoverArtwork(ClipboardShelf shelf, System.Windows.Controls.ListBox filters)
    {
        foreach (var category in Enum.GetValues<ShelfFilter>())
        {
            var icon = GetCategoryIcon(filters, category);
            byte[] resting = RenderIcon(shelf, icon);
            icon.SetCurrentValue(ShelfCategoryIcon.HoveredProperty, true);
            await Until(() => icon.Motion is > 0 and < 1);
            await Until(() => icon.Motion >= .98 && !resting.AsSpan().SequenceEqual(RenderIcon(shelf, icon)));
            if (category is ShelfFilter.Files or ShelfFilter.Other &&
                Environment.GetEnvironmentVariable("WUMO_SHELF_SNAPSHOT") is { Length: > 0 } path)
                SaveShelf(shelf, path, $"hover-{category.ToString().ToLowerInvariant()}");
            icon.SetCurrentValue(ShelfCategoryIcon.HoveredProperty, false);
            await Until(() => icon.Motion < .01 && resting.AsSpan().SequenceEqual(RenderIcon(shelf, icon)));
        }
        Console.WriteLine("All six category drawings animate on hover, and the folder animates on selection.");
    }

    private static ShelfCategoryIcon GetCategoryIcon(System.Windows.Controls.ListBox filters, ShelfFilter category)
    {
        var element = filters.ItemContainerGenerator.ContainerFromIndex((int)category);
        var icon = FindVisual<ShelfCategoryIcon>(element);
        Require(icon?.Category == category, "icon artwork matches the filter");
        return icon!;
    }

    private static byte[] RenderIcon(ClipboardShelf shelf, ShelfCategoryIcon icon)
    {
        int size = (int)Math.Ceiling(icon.ActualWidth);
        var position = icon.TranslatePoint(new System.Windows.Point(), (FrameworkElement)shelf.Content);
        byte[] pixels = new byte[size * size * 4];
        RenderShelf(shelf).CopyPixels(
            new Int32Rect((int)Math.Floor(position.X), (int)Math.Floor(position.Y), size, size),
            pixels, size * 4, 0);
        return pixels;
    }

    private static void SaveShelf(ClipboardShelf shelf, string path, string name) =>
        SaveVisual((FrameworkElement)shelf.Content, path, $"wumo-shelf-{name}");

    private static void SaveVisual(FrameworkElement visual, string path, string name)
    {
        var png = new PngBitmapEncoder();
        png.Frames.Add(BitmapFrame.Create(RenderVisual(visual)));
        using var file = File.Create(Path.Combine(Path.GetDirectoryName(path)!, $"{name}.png"));
        png.Save(file);
    }

    private static RenderTargetBitmap RenderShelf(ClipboardShelf shelf) => RenderVisual((FrameworkElement)shelf.Content);

    private static RenderTargetBitmap RenderVisual(FrameworkElement visual)
    {
        var snapshot = new RenderTargetBitmap((int)Math.Ceiling(visual.ActualWidth), (int)Math.Ceiling(visual.ActualHeight),
            96, 96, PixelFormats.Pbgra32);
        snapshot.Render(visual);
        return snapshot;
    }

    private static async Task CheckSettings(ClipboardHistoryOptions enabled)
    {
        SettingsStore.Save(new AppSettings { ThumbnailsWidgetEnabled = false, QuickPreviewSize = 768 });
        var window = new SettingsForm();
        try
        {
            int clipboardChanges = 0;
            window.ClipboardOptionsSaved += _ => clipboardChanges++;
            window.Saved += (_, _) => throw new InvalidOperationException("clipboard invoked thumbnail settings apply");
            window.Show();
            var tab = (System.Windows.Controls.RadioButton)window.FindName("ClipboardChoice");
            tab.IsChecked = true;
            Require(((System.Windows.Controls.ScrollViewer)window.FindName("ClipboardPage")).Visibility == Visibility.Visible, "widget page");
            window.UpdateLayout();
            Require(HasText((FrameworkElement)window.FindName("ClipboardMonitor"), "Основной монитор"),
                "the selected monitor displays its user-facing label");
            var toggle = (System.Windows.Controls.CheckBox)window.FindName("ClipboardSwitch");
            Require(toggle.IsChecked == false, "widget defaults off");
            toggle.IsChecked = true;
            toggle.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Button.ClickEvent));
            var after = SettingsStore.Load();
            Require(clipboardChanges == 1 && after.ClipboardHistory == enabled &&
                !after.ThumbnailsWidgetEnabled && after.QuickPreviewSize == 768, "live settings independent of 3D");
            var edge = (System.Windows.Controls.ComboBox)window.FindName("ClipboardDockEdge");
            await Until(() => edge.IsLoaded);
            edge.IsDropDownOpen = true;
            var popup = (System.Windows.Controls.Primitives.Popup)edge.Template.FindName("PART_Popup", edge);
            await Until(() => popup.IsOpen);
            edge.SelectedIndex = (int)ClipboardEdge.Bottom;
            edge.IsDropDownOpen = false;
            bool preview = false;
            window.ClipboardPreviewRequested += () => preview = true;
            ((System.Windows.Controls.Button)window.FindName("ClipboardPreview")).RaiseEvent(
                new RoutedEventArgs(System.Windows.Controls.Button.ClickEvent));
            Require(clipboardChanges == 2 && preview &&
                SettingsStore.Load().ClipboardHistory == (enabled with { Edge = ClipboardEdge.Bottom }),
                "saved edge applies immediately and the preview command is retained");
            var feedback = (System.Windows.Controls.ComboBox)window.FindName("ClipboardFeedback");
            var mascotSize = (System.Windows.Controls.ComboBox)window.FindName("ClipboardMascotSize");
            var bottom = enabled with { Edge = ClipboardEdge.Bottom };
            feedback.SelectedIndex = 1;
            await Until(() => !mascotSize.IsEnabled);
            Require(feedback.Items.Count == 2 &&
                SettingsStore.Load().ClipboardHistory == (bottom with { CopyFeedback = ClipboardCopyFeedback.Checkmark }),
                "the checkmark is saved and disables the mascot size setting");
            feedback.SelectedIndex = 0;
            await Until(() => mascotSize.IsEnabled);
            mascotSize.SelectedIndex = (int)ClipboardMascotSize.Compact;
            Require(clipboardChanges == 5 &&
                SettingsStore.Load().ClipboardHistory == (bottom with { MascotSize = ClipboardMascotSize.Compact }),
                "animation and mascot size apply immediately and are saved independently");
            var anonymous = (System.Windows.Controls.CheckBox)window.FindName("ClipboardAnonymous");
            void SetExclusion(string name, bool value)
            {
                var checkbox = (System.Windows.Controls.CheckBox)window.FindName(name);
                checkbox.IsChecked = value;
                checkbox.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Button.ClickEvent));
            }
            anonymous.IsChecked = true;
            anonymous.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Button.ClickEvent));
            SetExclusion("ClipboardAnonymousFiles", false);
            SetExclusion("ClipboardAnonymousOther", false);
            var textAndLinks = ClipboardPrivacyCategory.Text | ClipboardPrivacyCategory.Links;
            Require(SettingsStore.Load().ClipboardHistory.AnonymousCategories == (textAndLinks | ClipboardPrivacyCategory.Image),
                "three exclusions can be selected together");
            SetExclusion("ClipboardAnonymousImages", false);
            var anonymousOptions = SettingsStore.Load().ClipboardHistory;
            Require(clipboardChanges == 9 && anonymousOptions.AnonymousEnabled && anonymousOptions.AnonymousCategories == textAndLinks,
                "unchecking images keeps both text and link exclusions saved");
            var shortcut = new ClipboardShortcut(ClipboardShortcutModifiers.Control, 'J');
            SettingsStore.Save(SettingsStore.Load() with { ClipboardHistory = anonymousOptions with { AnonymousShortcut = shortcut } });
            var savedPrivacy = SettingsStore.Load().ClipboardHistory;
            window.UpdateClipboardOptions(savedPrivacy with { AnonymousEnabled = false }, shortcutUnavailable: false);
            Require(savedPrivacy.AnonymousShortcut == shortcut && anonymous.IsChecked == false,
                "shortcut survives a settings round trip and external toggles update the open window");
            ((System.Windows.Controls.Button)window.FindName("ClearClipboardShortcut")).RaiseEvent(
                new RoutedEventArgs(System.Windows.Controls.Button.ClickEvent));
            Require(SettingsStore.Load().ClipboardHistory.AnonymousShortcut is null, "shortcut can be removed");
            CheckSettingsLayout(window);
            if (Environment.GetEnvironmentVariable("WUMO_SHELF_SNAPSHOT") is { Length: > 0 } path)
            {
                var visual = (FrameworkElement)window.Content;
                await Task.Delay(330);
                SaveVisual(visual, path, "wumo-clipboard-settings");
                ((System.Windows.Controls.RadioButton)window.FindName("PixelThumbsChoice")).IsChecked = true;
                ((System.Windows.Controls.CheckBox)window.FindName("ThumbnailsWidgetSwitch")).IsChecked = true;
                var previewImage = (System.Windows.Controls.Image)window.FindName("PreviewImage");
                await Until(() => previewImage.Source is not null);
                await Task.Delay(330);
                SaveVisual(visual, path, "wumo-settings");
                window.Width = 960;
                window.UpdateLayout();
                SaveVisual(visual, path, "wumo-settings-medium");
                window.Width = window.MinWidth;
                window.UpdateLayout();
                await Task.Delay(100);
                SaveVisual(visual, path, "wumo-settings-narrow");
                ((System.Windows.Controls.Button)window.FindName("SettingsTab")).RaiseEvent(
                    new RoutedEventArgs(System.Windows.Controls.Button.ClickEvent));
                await Task.Delay(200);
                SaveVisual(visual, path, "wumo-quick-preview-settings");
                ((System.Windows.Controls.Button)window.FindName("WumoSettingsButton")).RaiseEvent(
                    new RoutedEventArgs(System.Windows.Controls.Button.ClickEvent));
                await Task.Delay(200);
                SaveVisual(visual, path, "wumo-general-settings");
            }
        }
        finally { window.CloseForShutdown(); }
    }

    private static void CheckSettingsLayout(SettingsForm window)
    {
        FrameworkElement Element(string name) => (FrameworkElement)window.FindName(name);
        void Click(string name) => Element(name).RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Button.ClickEvent));
        Rect Bounds(string name)
        {
            var element = Element(name);
            return element.TransformToAncestor(window).TransformBounds(new Rect(element.RenderSize));
        }

        VisiblePageMustBe("ClipboardPage");
        Click("WumoSettingsButton");
        VisiblePageMustBe("WumoSettingsPage");
        Click("WumoSettingsButton");
        VisiblePageMustBe("ClipboardPage");
        Require(((System.Windows.Controls.Button)Element("ClipboardPreview")).IsEnabled, "enabled history can preview the shelf");

        double initialWidth = window.Width;
        double initialHeight = window.Height;
        window.Height = window.MinHeight;
        foreach (double width in new[] { 1342, 1088, 960, 840, 839, 768, window.MinWidth, 1342 })
        {
            window.Width = width;
            var clipboard = (System.Windows.Controls.RadioButton)Element("ClipboardChoice");
            clipboard.IsChecked = true;
            window.UpdateLayout();
            var sidebar = Bounds("ApplicationSidebar");
            var page = Bounds("ClipboardPage");
            Require(width < 840 ? sidebar.Bottom <= page.Top && sidebar.Width >= page.Width : sidebar.Right <= page.Left,
                $"widget navigation fits at {width} DIP");
            var types = Bounds("ClipboardTypesCard");
            var placement = Bounds("ClipboardPlacementCard");
            var storage = Bounds("ClipboardStorageCard");
            Require(types.Width > 200 && !types.IntersectsWith(placement) && !types.IntersectsWith(storage) &&
                !placement.IntersectsWith(storage), $"clipboard settings cards have room without overlap at {width} DIP");

            ((System.Windows.Controls.RadioButton)Element("PixelThumbsChoice")).IsChecked = true;
            ((System.Windows.Controls.CheckBox)Element("ThumbnailsWidgetSwitch")).IsChecked = true;
            window.UpdateLayout();
            var formats = Bounds("FormatCard");
            var style = Bounds("StyleCard");
            var preview = Bounds("PreviewCard");
            Require(formats.Width >= 200 && style.Width >= 280 && !formats.IntersectsWith(style) &&
                !formats.IntersectsWith(preview) && !style.IntersectsWith(preview),
                $"thumbnail workspace keeps all cards usable at {width} DIP");
            Require(Math.Abs(Bounds("WorkspaceContent").Right - Bounds("ModuleNavigation").Right) <= 1 &&
                Math.Abs(Bounds("WorkspaceContent").Right - Math.Max(style.Right, preview.Right)) <= 1,
                $"workbench and navigation share the same right edge at {width} DIP");
            if (width < 840)
                Require(preview.Top > formats.Top && style.Top == formats.Top, $"compact workspace uses two columns at {width} DIP");

            Click("SettingsTab");
            window.UpdateLayout();
            Require(Element("QuickCard").IsVisible && !Element("Workbench").IsVisible, "quick preview settings have their own page");
            Click("ThumbnailsTab");
        }
        window.Height = initialHeight;
        window.Width = initialWidth;
        ((System.Windows.Controls.CheckBox)Element("ThumbnailsWidgetSwitch")).IsChecked = false;
        ((System.Windows.Controls.RadioButton)Element("ClipboardChoice")).IsChecked = true;
        window.UpdateLayout();
        Console.WriteLine("Settings navigation and card geometry passed at eight window widths, including minimum height.");

        void VisiblePageMustBe(string name)
        {
            window.UpdateLayout();
            Require(Element(name).IsVisible && new[] { "PixelThumbsModule", "ClipboardPage", "WumoSettingsPage" }
                .Count(page => Element(page).IsVisible) == 1, $"one visible settings page: {name}");
        }
    }

    private static T? FindVisual<T>(DependencyObject root) where T : DependencyObject
    {
        if (root is T match)
            return match;

        for (int index = 0; index < VisualTreeHelper.GetChildrenCount(root); index++)
            if (FindVisual<T>(VisualTreeHelper.GetChild(root, index)) is { } child)
                return child;
        return null;
    }

    private static IEnumerable<System.Windows.Controls.Border> Cards(DependencyObject root)
    {
        if (root is System.Windows.Controls.Border { ContextMenu: not null } card)
            yield return card;
        for (int index = 0; index < VisualTreeHelper.GetChildrenCount(root); index++)
            foreach (var nested in Cards(VisualTreeHelper.GetChild(root, index)))
                yield return nested;
    }

    private static string CardName(System.Windows.Controls.Border card) =>
        System.Windows.Automation.AutomationProperties.GetName(card);

    private static bool HasText(DependencyObject root, string expected)
    {
        if (root is System.Windows.Controls.TextBlock { IsVisible: true } text && text.Text.StartsWith(expected, StringComparison.Ordinal))
            return true;
        for (int index = 0; index < VisualTreeHelper.GetChildrenCount(root); index++)
            if (HasText(VisualTreeHelper.GetChild(root, index), expected))
                return true;
        return false;
    }

    private static void InvokeCard(System.Windows.Controls.Border card, int command) =>
        ((System.Windows.Controls.MenuItem)card.ContextMenu.Items[command]).RaiseEvent(
            new RoutedEventArgs(System.Windows.Controls.MenuItem.ClickEvent));

    private static ClipboardShelf? Shelf() => System.Windows.Application.Current.Windows.OfType<ClipboardShelf>().LastOrDefault();
    private static System.Windows.Controls.ListBox Rows(ClipboardShelf shelf) =>
        (System.Windows.Controls.ListBox)shelf.FindName("Entries");
    private static async Task Until(Func<bool> complete)
    {
        var timeout = Stopwatch.StartNew();
        while (!complete())
        {
            Require(timeout.Elapsed < TimeSpan.FromSeconds(5), "wait for clipboard update");
            await Task.Delay(15);
        }
    }

    internal static void CheckTransfer()
    {
        Require(OleInitialize(0) >= 0, "initialize OLE");
        try
        {
            byte[] unicode = Encoding.Unicode.GetBytes("привет\0");
            var item = new ClipboardItem(ClipboardKind.Text, "key", "привет",
                [new(Unicode, -1, unicode), new(Rtf, -1, Encoding.ASCII.GetBytes(@"{\rtf1 test}" + "\0"))], [], null, null, false, "привет");
            var drop = new ClipboardTransfer(item, dragging: true);
            var text = ReadTransfer(drop, Unicode, -1);
            Require(text.AsSpan(0, unicode.Length).SequenceEqual(unicode), "Unicode drop");
            Require(Encoding.UTF8.GetString(ReadTransfer(drop, Contents, 0), 0, 12) == "привет", "virtual TXT drop");
            Require(ReadTransfer(drop, Rtf, -1)[0] == '{', "formatted text drop");
            byte[]? plain = ClipboardText.PlainFromRich([new ClipboardPayload(Rtf, -1, Encoding.ASCII.GetBytes(@"{\rtf1\b bold}"))]);
            Require(plain is not null && Encoding.Unicode.GetString(plain) == "bold\0", "rich-only clipboard can produce plain text");

            var image = new ClipboardPayload(Dib, -1, MakeDib(3840, 2160, 0));
            Require(ClipboardImages.Thumbnail(new(Dib, -1, [1, 2, 3])) is null,
                "an unreadable DIB allows capture to continue with alternate formats");
            var thumbnail = ClipboardImages.Thumbnail(image);
            Require(thumbnail is { PixelWidth: 320, PixelHeight: 180 }, "bounded 16:9 thumbnail");
            var bottomUp = MakeDib(2, 2, 11);
            bottomUp[48] = 37;
            var previewPixels = new byte[16];
            ClipboardImages.Thumbnail(new(Dib, -1, bottomUp))!.CopyPixels(previewPixels, 8, 0);
            Require(previewPixels[0] == 37 && previewPixels[8] == 11, "DIB thumbnail preserves orientation");
            byte[] withAlpha = [40, 60, 80, 128, 17, 18, 19, 255, 30, 40, 50, 64, 70, 80, 90, 255];
            var source = BitmapSource.Create(2, 2, 96, 96, PixelFormats.Bgra32, null, withAlpha, 8);
            var dibV5 = ClipboardImages.FromBitmap(source, 1024)!;
            ClipboardImages.Thumbnail(dibV5)!.CopyPixels(previewPixels, 8, 0);
            Require(withAlpha.AsSpan().SequenceEqual(previewPixels), "DIB V5 thumbnail preserves orientation and straight alpha");
            var png = ClipboardImages.EncodePng(image);
            var frame = new PngBitmapDecoder(new MemoryStream(png), BitmapCreateOptions.None, BitmapCacheOption.OnLoad).Frames[0];
            Require(frame.PixelWidth == 3840 && frame.PixelHeight == 2160, "full-size PNG drop");
            Console.WriteLine("OLE format offers, full-size PNG, bounded thumbnail and virtual TXT passed.");
        }
        finally { OleUninitialize(); }
    }

    private static byte[] ReadTransfer(ClipboardTransfer transfer, uint id, int index)
    {
        var format = Format(id, index, TYMED.TYMED_HGLOBAL);
        Require(transfer.QueryGetData(ref format) == 0, "query drop format");
        transfer.GetData(ref format, out var storage);
        try { return ReadGlobal(storage.unionmember, 1024 * 1024)!; }
        finally { ReleaseStgMedium(ref storage); }
    }

    private static byte[] MakeDib(int width, int height, byte color)
    {
        byte[] content = new byte[40 + width * height * 4];
        BinaryPrimitives.WriteInt32LittleEndian(content, 40);
        BinaryPrimitives.WriteInt32LittleEndian(content.AsSpan(4), width);
        BinaryPrimitives.WriteInt32LittleEndian(content.AsSpan(8), height);
        BinaryPrimitives.WriteInt16LittleEndian(content.AsSpan(12), 1);
        BinaryPrimitives.WriteInt16LittleEndian(content.AsSpan(14), 32);
        content[40] = color;
        return content;
    }

    private static void Set(nint owner, params (uint Format, byte[] Bytes)[] formats)
    {
        Require(OpenClipboard(owner), "open clipboard to publish fixture");
        try
        {
            Require(EmptyClipboard(), "empty fixture clipboard");
            foreach (var (format, bytes) in formats)
            {
                nint memory = WriteGlobal(bytes);
                if (SetClipboardData(format, memory) == 0)
                {
                    GlobalFree(memory);
                    throw new Win32Exception(Marshal.GetLastWin32Error(), "publish fixture");
                }
            }
        }
        finally { CloseClipboard(); }
    }

    private static void Require(bool success, string operation)
    {
        if (!success)
            throw new InvalidOperationException(operation);
    }

    private static void NativeRequire(bool success, string operation)
    {
        if (!success)
            throw new Win32Exception(Marshal.GetLastWin32Error(), operation);
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern nint CreateWindowStation(string name, uint flags, uint access, nint attributes);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool SetProcessWindowStation(nint station);
    [DllImport("user32.dll")] private static extern nint GetProcessWindowStation();
    [DllImport("user32.dll", EntryPoint = "SendMessageW")] private static extern nint SendMessage(nint window, uint message, nint wParam, nint lParam);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool RegisterHotKey(nint window, int id, uint modifiers, uint key);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool UnregisterHotKey(nint window, int id);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern nint CreateDesktop(string name, nint device, nint mode, uint flags, uint access, nint attributes);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool GetUserObjectInformation(nint handle, int index, StringBuilder data, int size, out int needed);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool CreateProcess(string application, StringBuilder command, nint processAttributes, nint threadAttributes,
        bool inherit, int flags, nint environment, string? directory, ref StartupInfo startup, out ProcessInformation process);
    [DllImport("kernel32.dll", SetLastError = true)] private static extern bool GetExitCodeProcess(nint process, out uint exit);
    [DllImport("kernel32.dll")] private static extern uint WaitForSingleObject(nint handle, uint milliseconds);
    [DllImport("kernel32.dll")] private static extern bool CloseHandle(nint handle);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct StartupInfo
    {
        internal int Size;
        internal string? Reserved, Desktop, Title;
        internal int X, Y, Width, Height, Columns, Rows, Fill, Flags;
        internal ushort Show, ExtraSize;
        internal nint Extra, Input, Output, Error;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ProcessInformation
    {
        internal nint Process, Thread;
        internal int ProcessId, ThreadId;
    }
}

