// Проверку версии выполняет сама сборка 1.1.0 из m0b. Её Main не вызывается.
using System.Diagnostics;
using System.Reflection;
using System.Reflection.PortableExecutable;

if (args.Length != 3 || args[2] is not ("metadata" or "isolated-redirect"))
    throw new ArgumentException();
var baseline = Assembly.LoadFrom(Path.GetFullPath(args[0]));
var root = Path.GetFullPath(args[1]);
var build = baseline.GetType("PixelThumbs.InstalledBuild",true)!;
const BindingFlags Static = BindingFlags.Static | BindingFlags.NonPublic | BindingFlags.Public;
var fromDirectory = build.GetMethod("FromDirectory",Static)!;
var parse = build.GetMethod("ParseRevision",Static)!;
var revision = build.GetProperty("Revision")!;
long Revision(object value) => (long)revision.GetValue(value)!;
var current = build.GetProperty("Current",Static)!.GetValue(null)!;
long expected = checked(Revision(current)+1);
var native = Path.Combine(root,"valid");
object? Find(string directory) => fromDirectory.Invoke(null,[directory]);

var good = Find(native) ?? throw new InvalidDataException("Старая сборка не приняла ресурс версии");
if (Revision(good) != expected) throw new InvalidDataException("Неверная ревизия");
foreach (string name in new[]{"no-exe","bad-name","bad-version","no-dll"})
    if (Find(Path.Combine(root,name)) is not null) throw new InvalidDataException(name);
if (Find("valid") is not null) throw new InvalidDataException("Относительный путь");
foreach (string value in new[]{"","2.0.0+pt.0","2+pt.-1","2+pt.9223372036854775808","2+pt.xyz"})
    if ((long)parse.Invoke(null,[value])! != 0) throw new InvalidDataException("Маркер");
foreach (bool library in new[]{false,true})
{
    using var file = File.OpenRead(Path.Combine(native,library ? "PixelThumbs.dll" : "PixelThumbs.exe"));
    using var pe = new PEReader(file);
    if (pe.HasMetadata || pe.PEHeaders.IsDll != library ||
        pe.PEHeaders.CoffHeader.Machine != Machine.Amd64 || pe.PEHeaders.PEHeader is not {} header ||
        library && (header.AddressOfEntryPoint != 0 || header.ResourceTableDirectory.Size == 0))
        throw new BadImageFormatException("Требуются нативные модули x64");
}
Console.WriteLine($"PASS MIG-03 metadata legacy={Revision(current)} native={expected} negative=10 x64=true clr=false");
if (args[2] == "metadata") return;

// Только на выделенном стенде. Уникальный каталог ограничивает область
// мьютексов и канала в старом TrayLauncher. Трей не должен запускаться.
var profile = Path.Combine(root,"synthetic-profile");
if (Directory.Exists(profile)) throw new IOException("Профиль должен быть новым");
Directory.CreateDirectory(profile);
Environment.SetEnvironmentVariable("PIXELTHUMBS_DATA_DIR",profile);
var launcher = baseline.GetType("PixelThumbs.TrayLauncher",true)!;
var state = baseline.GetType("PixelThumbs.LaunchState",true)!;
var actions = baseline.GetType("PixelThumbs.TrayLaunchAction",true)!;
var updates = state.GetProperty("UpdatesDirectory",Static)!.GetValue(null) as string;
if (!string.Equals(updates,Path.Combine(profile,"updates"),StringComparison.OrdinalIgnoreCase) ||
    launcher.GetProperty("UsesCustomProfile",Static)!.GetValue(null) is not true)
    throw new InvalidOperationException("Не подтверждён тестовый профиль");
state.GetMethod("Remember",Static)!.Invoke(null,[good]);
var run = launcher.GetMethod("Run",Static)!;
Action<object> forbidden = _ => throw new InvalidOperationException("Вызван старый трей");
foreach (string name in new[]{"OpenSettings","Background","Restart"})
{
    string nonce = Guid.NewGuid().ToString("N");
    Environment.SetEnvironmentVariable("WUMO_M1_PROBE",nonce);
    if ((int)run.Invoke(null,[Enum.Parse(actions,name), forbidden])! != 0)
        throw new InvalidOperationException("Ошибка перенаправления");
    string marker = Path.Combine(native,$"probe-{nonce}-{name}.ok");
    var time = Stopwatch.StartNew();
    while (!File.Exists(marker) && time.ElapsedMilliseconds<5000) Thread.Sleep(10);
    if (!File.Exists(marker)) throw new IOException("Нет подтверждения приёма");
    Console.WriteLine($"PASS MIG-03 redirect action={name}");
}
