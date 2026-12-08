using System.Collections.Concurrent;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Windows.Input;
using System.Windows.Threading;
using Border = System.Windows.Controls.Border;
using Microsoft.Win32;
using static PixelThumbs.ClipboardHistory.ClipboardNative;

namespace PixelThumbs.ClipboardHistory;

internal sealed class HistoryWidget : IDisposable
{
    private readonly Control dispatcher;
    private readonly HistoryStore history = new();
    private readonly HistoryJournal journal = new(Path.Combine(SettingsStore.DataDirectory, "clipboard-history.dat"));
    private readonly DispatcherTimer expiration = new();
    private readonly DispatcherTimer deferredSave = new() { Interval = TimeSpan.FromMilliseconds(1500) };
    private ClipboardShelf? shelf;
    private ClipboardHistoryOptions options = new();
    private Listener? listener;
    private CaptureWorker? worker;
    private ClipboardTransfer? published;
    private HistoryEntry? current;
    private uint currentSequence;
    private nint ownClipboard;
    private Pending? pending;
    private bool capturing;
    private bool dragging;
    private bool checkingPaths;
    private bool importing;
    private bool disposed;
    private bool waitingToSave;
    private bool journalReady;
    private bool journalDirty;
    private Task journalQueue = Task.CompletedTask;
    private Task<HistoryEntry[]?>? journalLoad;
    private Task<bool>? journalSave;
    private int journalEpoch;
    private int generation;
    private int privacyRevision;
    private int restoreVersion;

    internal event Action? TrayChanged;
    internal event Action? AnonymousShortcutPressed;
    internal bool Active => listener is not null;
    internal ClipboardHistoryOptions Options => options;
    internal bool ShortcutUnavailable => Active && options.AnonymousShortcut != listener?.Shortcut;

    internal void PreviewShelf() => shelf?.Preview();

    internal HistoryWidget(Control dispatcher)
    {
        this.dispatcher = dispatcher;
        expiration.Tick += (_, _) => { PruneExpired(); };
        deferredSave.Tick += SaveAfterJournal;
    }

    internal void Configure(ClipboardHistoryOptions next)
    {
        bool persisted = Active && options.KeepBetweenSessions;
        bool persistenceDisabled = options.Enabled && options.KeepBetweenSessions &&
            !(next.Enabled && next.KeepBetweenSessions);
        bool privacyChanged = options.AnonymousEnabled != next.AnonymousEnabled ||
            options.AnonymousExclusions != next.AnonymousExclusions;
        if (privacyChanged)
        {
            privacyRevision++;
            AdvanceGeneration();
            // A notification already queued for the current clipboard must not be captured after a toggle.
            uint sequence = GetClipboardSequenceNumber();
            if (sequence != currentSequence)
                current = null;
            currentSequence = sequence;
        }
        options = next;
        if (!options.Enabled)
        {
            if (listener is not null)
            {
                listener.Dispose();
                listener = null;
                CloseShelf();
                worker?.Dispose();
                worker = null;
                // OLE owns the published transfer until the Windows clipboard changes.
                published = null;
                ClearHistory();
            }
        }
        else
        {
            if (listener is null)
            {
                Application.OleRequired();
                try { listener = new Listener(dispatcher.Handle, ClipboardChanged, () => AnonymousShortcutPressed?.Invoke()); }
                catch (Win32Exception error) { Trace.TraceWarning($"Clipboard listener: {error.Message}"); }
            }
            if (Active)
                EnsureShelf();
        }
        listener?.ConfigureShortcut(options.AnonymousShortcut);
        shelf?.Configure(options);
        bool persist = Active && options.KeepBetweenSessions;
        if (persist != persisted || persistenceDisabled)
        {
            journalEpoch++;
            deferredSave.Stop();
            journalReady = journalDirty = false;
            journalLoad = null;
            journalSave = null;
            if (persist)
                LoadJournal();
            else
                _ = RunJournal(journal.Delete);
        }
        PruneExpired();
        TrayChanged?.Invoke();
    }

    private void EnsureShelf()
    {
        if (shelf is not null)
            return;
        shelf = new ClipboardShelf();
        shelf.Restore += RestoreToClipboard;
        shelf.Drag += BeginDrag;
        shelf.Remove += RemoveEntry;
        shelf.ClearClipboard += ClearSystemClipboard;
        shelf.Clear += ClearSelection;
        shelf.Imported += ImportDropped;
        shelf.SetEntries(history.Entries);
        SystemEvents.DisplaySettingsChanged += DisplayChanged;
        SystemEvents.UserPreferenceChanged += PreferenceChanged;
    }

    private void CloseShelf()
    {
        if (shelf is not { } panel)
            return;
        shelf = null;
        SystemEvents.DisplaySettingsChanged -= DisplayChanged;
        SystemEvents.UserPreferenceChanged -= PreferenceChanged;
        panel.Close();
    }

    private void AdvanceGeneration()
    {
        Interlocked.Increment(ref generation);
        pending = null;
    }

    private void ClipboardChanged()
    {
        if (!Active)
            return;
        uint sequence = GetClipboardSequenceNumber();
        if (ownClipboard != 0 && GetClipboardOwner() == ownClipboard)
        {
            currentSequence = sequence;
            return;
        }
        if (sequence == currentSequence && pending is null)
            return;
        ownClipboard = 0;
        published = null;
        current = null;
        if (options.CaptureTypes == 0)
        {
            currentSequence = sequence;
            return;
        }
        pending = new(sequence, DateTime.UtcNow);
        StartCapture();
    }

    private void StartCapture()
    {
        if (capturing || pending is not { } request || !Active)
            return;
        pending = null;
        var captureOptions = options;
        if (captureOptions.CaptureTypes == 0)
            return;
        capturing = true;
        worker ??= new CaptureWorker();
        int revision = generation;
        worker.Enqueue(() =>
        {
            (uint Sequence, ClipboardItem? Item) result = default;
            try
            {
                for (int attempt = 0; attempt < 5 && revision == Volatile.Read(ref generation); attempt++)
                {
                    result = ClipboardCapture.Read(request.Sequence, captureOptions);
                    if (result.Sequence != 0)
                        break;
                    Thread.Sleep(8 + 4 * attempt);
                }
            }
            catch (Exception error) when (error is not (OutOfMemoryException or StackOverflowException))
            {
                Trace.TraceWarning($"Clipboard capture: {error.Message}");
            }
            Post(() => FinishCapture(request, revision, result));
        });
    }

    private void FinishCapture(Pending request, int revision, (uint Sequence, ClipboardItem? Item) result)
    {
        capturing = false;
        if (!Active || disposed)
            return;
        if (revision == generation && result.Item is { } item && (item.Kind & options.CaptureTypes) != 0)
        {
            var entry = history.Add(item, request.Time);
            if (pending?.Sequence == result.Sequence)
                pending = null; // Rendering a delayed format can generate another notification.
            if (GetClipboardSequenceNumber() == result.Sequence && ownClipboard == 0)
            {
                current = entry;
                currentSequence = result.Sequence;
            }
            if (entry is not null)
            {
                HistoryChanged();
                shelf?.NotifyCopy();
            }
        }
        if (pending is null && revision == generation && result.Sequence != 0 &&
            result.Item is null && result.Sequence != request.Sequence && ownClipboard == 0)
            pending = new(result.Sequence, DateTime.UtcNow);
        StartCapture();
    }

    internal void PopulateTray(ToolStripItemCollection items)
    {
        items.Add(new ToolStripMenuItem("Открыть историю", null, (_, _) => shelf?.Open()));
        items.Add(new ToolStripMenuItem("Очистить историю", null, (_, _) => ClearHistory()) { Enabled = history.Entries.Count > 0 });
    }

    private async void ImportDropped(ClipboardDrop input)
    {
        if (importing)
        {
            shelf?.SetStatus("Предыдущая запись ещё добавляется");
            return;
        }
        int version = journalEpoch;
        int privacy = privacyRevision;
        importing = true;
        try
        {
            var item = await Task.Run(() => ClipboardCapture.FromDrop(input));
            if (!Active || disposed || version != journalEpoch || privacy != privacyRevision)
                return;
            if (item is null || (item.Kind & options.CaptureTypes) == 0 ||
                item.Kind == ClipboardKind.Text && options.AnonymousEnabled &&
                !options.AllowsTextCapture(ShelfFilters.Category(item) == ShelfFilter.Links))
                shelf?.SetStatus("Эти данные не удалось добавить");
            else if (history.Add(item, DateTime.UtcNow) is not null)
            {
                HistoryChanged();
                shelf?.SetStatus("Добавлено в историю");
            }
            else
                shelf?.SetStatus("Запись превышает лимит истории");
        }
        catch (Exception error) when (error is IOException or ArgumentException or InvalidOperationException or
            NotSupportedException or COMException or InvalidDataException)
        {
            if (!disposed && privacy == privacyRevision)
                shelf?.SetStatus("Не удалось добавить перетащенные данные");
        }
        finally { importing = false; }
    }

    private void HistoryChanged()
    {
        if (current is { } entry && !history.Entries.Contains(entry))
            current = null;
        shelf?.SetEntries(history.Entries);
        ScheduleExpiration();
        if (!Active || !options.KeepBetweenSessions)
            return;
        journalDirty = true;
        if (!journalReady)
            return;
        deferredSave.Stop();
        deferredSave.Start();
    }

    private void RemoveEntry(HistoryEntry entry)
    {
        history.Remove(entry);
        if (ReferenceEquals(current, entry))
            current = null;
        HistoryChanged();
    }

    private void ClearHistory()
    {
        AdvanceGeneration();
        journalEpoch++;
        journalLoad = null;
        if (Active && options.KeepBetweenSessions && !journalReady)
            journalReady = true;
        history.Clear();
        current = null;
        HistoryChanged();
    }

    private void ClearSelection(HistoryEntry[]? selected)
    {
        if (selected is null)
        {
            ClearHistory();
            return;
        }
        foreach (var entry in selected)
        {
            history.Remove(entry);
            if (ReferenceEquals(current, entry))
                current = null;
        }
        HistoryChanged();
    }

    private void PruneExpired()
    {
        if (Active && options.ExpireHours > 0)
        {
            var cutoff = DateTime.UtcNow.AddHours(-options.ExpireHours);
            var expired = history.Entries.Where(entry => entry.Time <= cutoff).ToArray();
            if (expired.Length > 0)
            {
                ClearSelection(expired);
                return;
            }
        }
        ScheduleExpiration();
    }

    private void ScheduleExpiration()
    {
        expiration.Stop();
        if (!Active || options.ExpireHours == 0 || history.Entries.Count == 0)
            return;
        var due = history.Entries.Min(entry => entry.Time) - DateTime.UtcNow.AddHours(-options.ExpireHours);
        expiration.Interval = TimeSpan.FromMilliseconds(Math.Clamp(due.TotalMilliseconds, 1, int.MaxValue));
        expiration.Start();
    }

    private async void LoadJournal()
    {
        var loading = journalLoad = ReadJournalAsync();
        var loaded = await loading;
        if (disposed || journalLoad != loading)
            return;
        journalLoad = null;
        if (loaded is null)
            return;
        MergeJournal(loaded);
        PruneExpired();
        shelf?.SetEntries(history.Entries);
        if (journalDirty)
            HistoryChanged();
    }

    private async Task<HistoryEntry[]?> ReadJournalAsync()
    {
        HistoryEntry[]? loaded = null;
        await RunJournal(() =>
        {
            try { loaded = journal.Load(); }
            catch (Exception error) when (error is InvalidDataException or EndOfStreamException)
            {
                // New captures can replace a truncated journal at the next successful save.
                loaded = [];
                throw;
            }
        }).ConfigureAwait(false);
        return loaded;
    }

    private void MergeJournal(HistoryEntry[] loaded)
    {
        journalReady = true;
        if (loaded.Length == 0)
            return;
        var existing = history.Entries.Select(entry => (entry.Item.Kind, entry.Item.Key)).ToHashSet();
        foreach (var entry in loaded.OrderByDescending(entry => entry.Time))
            if (existing.Add((entry.Item.Kind, entry.Item.Key)))
                history.AddOlder(entry);
    }

    private async void SaveAfterJournal(object? sender, EventArgs args)
    {
        deferredSave.Stop();
        if (waitingToSave)
            return;
        waitingToSave = true;
        try { await journalQueue; }
        finally { waitingToSave = false; }
        if (!disposed && !deferredSave.IsEnabled)
            SaveJournal();
    }

    private void SaveJournal()
    {
        bool retry = journalSave is { IsCompletedSuccessfully: true, Result: false };
        if (!journalReady || !options.KeepBetweenSessions || (!journalDirty && !retry))
            return;
        journalDirty = false;
        var snapshot = history.Entries.ToArray();
        journalSave = RunJournal(() => journal.Save(snapshot));
    }

    private Task<bool> RunJournal(Action operation)
    {
        var queued = journalQueue.ContinueWith(_ =>
        {
            try
            {
                operation();
                return true;
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException or Win32Exception or
                InvalidDataException or ArgumentException or NotSupportedException)
            {
                Trace.TraceWarning($"Clipboard history: {error.Message}");
                Post(() => { if (!disposed) shelf?.SetStatus("Не удалось прочитать или сохранить историю"); });
                return false;
            }
        }, CancellationToken.None, TaskContinuationOptions.None, TaskScheduler.Default);
        journalQueue = queued;
        return queued;
    }

    private async void RestoreToClipboard(HistoryEntry entry, ClipboardShelf panel)
    {
        int revision = ++restoreVersion;
        try
        {
            if (!await Available(entry, panel))
                return;
            var transfer = new ClipboardTransfer(entry.Item, dragging: false);
            for (int attempt = 0; attempt < 4 && revision == restoreVersion && CanUse(entry); attempt++)
            {
                if (transfer.Publish(dispatcher.Handle, entry.Item, out bool ole))
                {
                    // Clipboard notifications are dispatched after this handler returns.
                    current = entry;
                    currentSequence = GetClipboardSequenceNumber();
                    ownClipboard = GetClipboardOwner();
                    published = ole ? transfer : null;
                    AdvanceGeneration();
                    panel.SetStatus("Запись в буфере обмена");
                    return;
                }
                if (attempt < 3)
                    await Task.Delay(15);
            }
            if (revision == restoreVersion && CanUse(entry))
                panel.SetStatus("Не удалось открыть системный буфер");
        }
        catch (Exception error) when (error is COMException or InvalidOperationException or OutOfMemoryException)
        {
            panel.SetStatus("Не удалось вернуть запись в буфер");
        }
    }

    private async void BeginDrag(HistoryEntry entry, ClipboardShelf panel, Border card)
    {
        if (dragging)
            return;
        dragging = true;
        panel.SetDragging(true);
        DragPreview? preview = null;
        bool dropped = false;
        try
        {
            if (!await Available(entry, panel) || !Active || !panel.IsVisible ||
                System.Windows.Input.Mouse.LeftButton != MouseButtonState.Pressed)
                return;
            var transfer = new ClipboardTransfer(entry.Item, dragging: true);
            preview = new DragPreview(entry.Item, card);
            dropped = DoDragDrop(transfer, preview, CopyEffect, out int effect) == DragDrop && effect == CopyEffect;
        }
        catch (Exception error) when (error is COMException or InvalidOperationException or OutOfMemoryException)
        {
            panel.SetStatus("Не удалось перетащить запись");
        }
        finally
        {
            preview?.Finish(dropped);
            panel.SetDragging(false);
            dragging = false;
        }
    }

    private async Task<bool> Available(HistoryEntry entry, ClipboardShelf panel)
    {
        if (!CanUse(entry))
            return false;
        if (entry.Item.Payloads.Length == 0)
        {
            panel.SetStatus("Эту запись нельзя передать повторно");
            return false;
        }
        if (entry.Item.Paths.Length == 0)
            return true;
        if (checkingPaths)
        {
            panel.SetStatus("Проверка исходного объекта ещё выполняется");
            return false;
        }
        // In particular, probing a disconnected share must never block the UI or capture worker.
        string? missing;
        checkingPaths = true;
        try { missing = await Task.Run(() => entry.Item.Paths.FirstOrDefault(path => !Path.Exists(path))); }
        finally { checkingPaths = false; }
        if (!CanUse(entry))
            return false;
        if (missing is null)
            return true;
        panel.SetStatus($"Исходный объект недоступен: {Path.GetFileName(missing.TrimEnd('\\', '/'))}");
        return false;
    }

    private bool CanUse(HistoryEntry entry) =>
        Active && (entry.Item.Kind & options.Types) != 0 && history.Entries.Contains(entry);

    private void ClearSystemClipboard(HistoryEntry entry, ClipboardShelf panel)
    {
        if (!ReferenceEquals(current, entry))
        {
            panel.SetStatus("В буфере уже другая запись");
            return;
        }
        bool ownsOle = published is not null && OleIsCurrentClipboard(published) == 0;
        if (!OpenClipboard(dispatcher.Handle))
        {
            panel.SetStatus("Не удалось открыть системный буфер");
            return;
        }
        try
        {
            bool same = currentSequence == GetClipboardSequenceNumber() || (ownsOle && ownClipboard == GetClipboardOwner());
            if (!same)
                panel.SetStatus("В буфере уже другая запись");
            else if (EmptyClipboard())
            {
                current = null;
                ownClipboard = dispatcher.Handle;
                currentSequence = GetClipboardSequenceNumber();
                published = null;
                restoreVersion++;
                AdvanceGeneration();
                panel.SetStatus("Системный буфер очищен");
            }
        }
        finally { CloseClipboard(); }
    }

    private void DisplayChanged(object? sender, EventArgs args) => Post(() => shelf?.Reposition());
    private void PreferenceChanged(object sender, UserPreferenceChangedEventArgs args)
    {
        if (args.Category == UserPreferenceCategory.Desktop)
            Post(() => shelf?.Reposition());
    }

    private void Post(Action action)
    {
        try { dispatcher.BeginInvoke(action); }
        catch (InvalidOperationException) { }
    }

    public void Dispose()
    {
        if (disposed)
            return;
        disposed = true;
        AdvanceGeneration();
        listener?.Dispose();
        listener = null;
        worker?.Dispose();
        expiration.Stop();
        deferredSave.Stop();
        journalQueue.GetAwaiter().GetResult();
        if (journalLoad?.GetAwaiter().GetResult() is { } loaded)
            MergeJournal(loaded);
        SaveJournal();
        journalQueue.GetAwaiter().GetResult();
        CloseShelf();
        history.Clear();
    }

    private readonly record struct Pending(uint Sequence, DateTime Time);

    private sealed class Listener : NativeWindow, IDisposable
    {
        private const int HotkeyMessage = 0x0312;
        private const int ShortcutId = 1;
        private const uint NoRepeat = 0x4000;
        private readonly Action changed;
        private readonly Action shortcutPressed;

        internal ClipboardShortcut? Shortcut { get; private set; }

        internal Listener(nint owner, Action changed, Action shortcutPressed)
        {
            this.changed = changed;
            this.shortcutPressed = shortcutPressed;
            AssignHandle(owner);
            if (!AddClipboardFormatListener(Handle))
            {
                var error = new Win32Exception(Marshal.GetLastWin32Error());
                ReleaseHandle();
                throw error;
            }
        }

        internal void ConfigureShortcut(ClipboardShortcut? value)
        {
            if (Shortcut == value)
                return;
            if (Shortcut is not null)
            {
                UnregisterHotKey(Handle, ShortcutId);
                Shortcut = null;
            }
            if (value is not { } shortcut)
                return;
            if (RegisterHotKey(Handle, ShortcutId, (uint)shortcut.Modifiers | NoRepeat, (uint)shortcut.Key))
                Shortcut = shortcut;
            else
                Trace.TraceWarning($"Clipboard hotkey: {new Win32Exception().Message}");
        }

        protected override void WndProc(ref Message message)
        {
            if (message.Msg == UpdateMessage)
                changed();
            else if (message.Msg == HotkeyMessage && message.WParam == ShortcutId && Shortcut is { } shortcut &&
                ((uint)(nuint)message.LParam & 0xffff000f) == ((uint)shortcut.Key << 16 | (uint)shortcut.Modifiers))
                shortcutPressed();
            base.WndProc(ref message);
        }

        public void Dispose()
        {
            ConfigureShortcut(null);
            RemoveClipboardFormatListener(Handle);
            ReleaseHandle();
        }

        [DllImport("user32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool RegisterHotKey(nint window, int id, uint modifiers, uint key);

        [DllImport("user32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool UnregisterHotKey(nint window, int id);
    }

    private sealed class CaptureWorker : IDisposable
    {
        private readonly BlockingCollection<Action> queue = new(1);

        internal CaptureWorker()
        {
            var thread = new Thread(Run) { Name = "Wumo clipboard capture", IsBackground = true };
            thread.SetApartmentState(ApartmentState.STA);
            thread.Start();
        }

        private void Run()
        {
            int initialized = OleInitialize(0);
            try
            {
                foreach (var action in queue.GetConsumingEnumerable())
                    action();
            }
            finally
            {
                if (initialized >= 0)
                    OleUninitialize();
                queue.Dispose();
            }
        }

        internal void Enqueue(Action action) => queue.Add(action);
        public void Dispose() => queue.CompleteAdding();
    }
}
