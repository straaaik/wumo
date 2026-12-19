// Сборка с неизменёнными HistoryJournal.cs и HistoryStore.cs из копии M0.
// Для единственной искусственной записи нет обращения к реестру форматов,
// WPF, системному буферу или пути установленного приложения.
using System.Diagnostics;
using System.Reflection;
using System.Text;
using PixelThumbs.ClipboardHistory;

if (args.Length != 2 || args[1] is not ("layout" or "isolated-dpapi"))
    throw new ArgumentException();
bool isolated = args[1] == "isolated-dpapi";
var image = new ClipboardPayload(17, -1, [0,1,2,255]);
var file = new ClipboardPayload(0xc010, 2, [255,0,254], true);
var entry = new HistoryEntry(new ClipboardItem(ClipboardKind.Files, "key", new string('Ж',64),
    [image,file], [@"C:\Макет\деталь.stl", @"C:\Макет\сборка.stl"], null, image, true, "Пример 🧩"),
    DateTime.FromBinary(0x48de000000000123L), 7);

var journal = new HistoryJournal(Path.GetFullPath("synthetic-v1.dat"));
byte[] request;
if (isolated)
{
    journal.Save([entry]);
    request = File.ReadAllBytes("synthetic-v1.dat");
    if (!request.AsSpan().StartsWith("WSC1"u8)) throw new InvalidDataException();
}
else
{
    using var memory = new MemoryStream();
    using var writer = new BinaryWriter(memory);
    Method("WriteItem").Invoke(null, [writer,entry]);
    writer.Flush();
    request = memory.ToArray();
}

var info = new ProcessStartInfo(args[0]) {
    CreateNoWindow = true,
    UseShellExecute = false,
    RedirectStandardInput = true,
    RedirectStandardOutput = true,
};
if (isolated) info.ArgumentList.Add("--isolated-dpapi");
using var child = Process.Start(info) ?? throw new IOException();
byte[] answer;
try
{
    using var result = new MemoryStream();
    var receive = child.StandardOutput.BaseStream.CopyToAsync(result);
    child.StandardInput.BaseStream.Write(request);
    child.StandardInput.Close();
    if (!child.WaitForExit(10000) || child.ExitCode != 0 || !receive.Wait(2000))
        throw new IOException("Ожидание программы проверки");
    answer = result.ToArray();
}
finally
{
    if (!child.HasExited) { child.Kill(true); child.WaitForExit(2000); }
}

HistoryEntry restored;
if (isolated)
{
    if (!answer.AsSpan().StartsWith("WSC1"u8)) throw new InvalidDataException();
    File.WriteAllBytes("synthetic-rust.dat",answer);
    restored = new HistoryJournal(Path.GetFullPath("synthetic-rust.dat")).Load().Single();
}
else
{
    using var memory = new MemoryStream(answer);
    using var reader = new BinaryReader(memory, Encoding.UTF8);
    restored = (HistoryEntry)Method("ReadItem").Invoke(null,[reader])!;
    if (memory.Position != memory.Length) throw new InvalidDataException("Лишние байты");
}

var item = restored.Item;
var parts = item.Payloads;
if (restored.Time.ToBinary() != entry.Time.ToBinary() || restored.Copies != 8 ||
    item.Kind != entry.Item.Kind || item.Key != entry.Item.Key || item.Label != entry.Item.Label ||
    item.TextPreview != "Копия 🧩" || !item.Incomplete ||
    !item.Paths.SequenceEqual(entry.Item.Paths.Reverse()) || parts.Length != 2 ||
    item.Image != parts[0] || parts[0].Index != -1 || parts[0].Stream || parts[0].Format != 17 ||
    !parts[0].Bytes.SequenceEqual(image.Bytes) ||
    !parts[1].Stream || parts[1].Format != 0xc010 || parts[1].Index != 3 ||
    !parts[1].Bytes.SequenceEqual(file.Bytes))
    throw new InvalidDataException("Изменились поля синтетической записи");
Array.Clear(answer);
Array.Clear(request);
Console.WriteLine($"PASS 1.1.0 -> Rust -> 1.1.0 mode={args[1]} paths=2 payloads=2 timestamp=true indexed=true");

static MethodInfo Method(string name) =>
    typeof(HistoryJournal).GetMethod(name, BindingFlags.NonPublic | BindingFlags.Static)
    ?? throw new InvalidOperationException("Изменился контракт HistoryJournal");

namespace PixelThumbs.ClipboardHistory
{
    internal enum ClipboardKind { Text = 1, Image = 2, Files = 4, Other = 8 }
    internal static class ClipboardNative
    {
        internal static string FormatName(uint format) => format == 0xc010
            ? "FileContents" : throw new InvalidDataException();
        internal static uint RegisterClipboardFormat(string name) => name == "FileContents"
            ? 0xc010u : throw new InvalidDataException();
    }
    internal static class ClipboardImages
    {
        internal static System.Windows.Media.Imaging.BitmapSource? Thumbnail(ClipboardPayload _) => null;
    }
}

namespace System.Windows.Media.Imaging
{
    internal class BitmapSource
    {
        public int PixelWidth => 0;
        public int PixelHeight => 0;
    }
}
