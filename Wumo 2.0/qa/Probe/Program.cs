using System.Diagnostics;
using System.Drawing.Imaging;
using System.Globalization;
using System.Text.Json;
using PixelThumbs;

CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
if (args is ["rust",var worker,var fixtures,var reference,var destination])
    return RustCheck.Run(worker,fixtures,reference,destination);
if (args is ["generate",var target,var data])
{
    Fixtures.Generate(target,data);
    return 0;
}
var (command, build, stand, root, output) = (args[0],args[1],args[2],args[3],args[4]);
Directory.CreateDirectory(output);
var samples = JsonSerializer.Deserialize<Fixture[]>(File.ReadAllText(Path.Combine(root,"manifest.json")))!;
var style = new ThumbnailStyle { Yaw = 0, Pitch = 90, Lighting = 0 };
int failures = 0;
if (command is "check" or "smoke")
{
    foreach (var f in samples.Where(x => x.Expected != "history"))
    {
        if (command == "smoke" && f.Id is not ("stl-binary-color" or "stl-ascii" or "ring-165904" or "stl-truncated")) continue;
        using var stream = File.OpenRead(Path.Combine(root,f.Path));
        RenderDiagnostics? info = null;
        using var image = WorkerClient.Render(stream,f.Format,512,f.Format.Equals(".stl",StringComparison.OrdinalIgnoreCase)
            ? style : new ThumbnailStyle(), diagnostics: d=>info=d);
        bool ok = f.Expected switch {
            "image" => image is { Width:512, Height:512 } && info?.Failure == RenderFailure.None &&
                Enumerable.Range(0,32).Any(y=>Enumerable.Range(0,32).Any(x=>image.GetPixel(x*16,y*16).A>0)),
            "InputLimit" => info?.Failure == RenderFailure.InputLimit,
            _ => image == null && info?.Failure is RenderFailure.ReadError or RenderFailure.NoEmbeddedImage or RenderFailure.ExternalRenderer
        };
        if (image != null && f.Format.Equals(".stl",StringComparison.OrdinalIgnoreCase))
        {
            ok &= Quality(f.Id,image);
            image.Save(Path.Combine(output,f.Id+".png"),ImageFormat.Png);
        }
        Console.WriteLine($"{(ok ? "PASS" : "FAIL")} {build} {f.Id} {info?.Failure}");
        if (!ok) failures++;
    }
    return failures == 0 ? 0 : 1;
}
string path = Path.Combine(root,samples.Single(x=>x.Id=="ring-165904").Path);
bool fresh = command=="fresh";
if (command is not ("measure" or "fresh" or "motion")) throw new ArgumentException();
int series = fresh ? int.Parse(args[5]) : 0;
string filename = fresh ? $"fresh-{series}.csv" : command=="motion" ? "motion.csv" : "samples.csv";
using var csv = new StreamWriter(Path.Combine(output,filename)) { AutoFlush=true };
csv.WriteLine("build,stand,test,fixture,backend,cache,run,result,total_ms,first_frame_ms,peak_job_mib,private_mib,cpu_ms,startup_ms,read_ms,render_ms");
if (command=="motion")
{
    using var session = WorkerClient.DesktopMeshPreview.Open(path,default);
    byte[]? last = null;
    for (int i=0;i<3;i++) {
        last = session?.Render(512,style with { Yaw=i },default,reducedQuality:true);
        if (last == null) { Record("motion","warmup",i,"NoFrame",0); return 1; }
    }
    long origin = Stopwatch.GetTimestamp(), previous=origin;
    int number=0;
    var times = new List<(double Ms,string Result)>();
    while (Stopwatch.GetElapsedTime(origin).TotalSeconds<10)
    {
        // Равномерный шаг по азимуту. Сессию и вход не пересоздаём между кадрами.
        var current = session?.Render(512,style with { Yaw=(3+number++)%360 },default,reducedQuality:true);
        long now = Stopwatch.GetTimestamp();
        string state = current == null ? "NoFrame" : current.AsSpan().SequenceEqual(last) ? "Duplicate" : "ok";
        times.Add((Stopwatch.GetElapsedTime(previous,now).TotalMilliseconds,state));
        if (current==null) break;
        last=current;
        previous=now;
    }
    for (int i=0;i<times.Count;i++) Record("motion","open-model",i+1,times[i].Result,times[i].Ms);
    return failures == 0 ? 0 : 1;
}
// Первый запрос процесса сравнительной программы помечен отдельно от разогревов.
for (int i = fresh ? series : -3; i <= (fresh ? series : 30); i++)
{
    string cache = fresh ? "new-host" : i switch { -3 => "initial", <= 0 => "warmup", _ => "warm-host" };
    RenderDiagnostics? report = null;
    long start = Stopwatch.GetTimestamp();
    using var file = File.OpenRead(path);
    using var thumb = WorkerClient.Render(file, ".stl",512,style, diagnostics:d=>report=d);
    double elapsed = Stopwatch.GetElapsedTime(start).TotalMilliseconds;
    string result = thumb == null ? report?.Failure.ToString() ?? "NoResponse" :
        Quality("ring-165904",thumb) ? "ok" : "Quality";
    Record("thumbnail",cache,i,result,elapsed,report);

    start = Stopwatch.GetTimestamp();
    using var preview = WorkerClient.DesktopMeshPreview.Open(path,default);
    var first = preview?.Render(512,style,default);
    elapsed = Stopwatch.GetElapsedTime(start).TotalMilliseconds;
    bool valid = first is { Length:512*512*4 } && first[4*(256*512+256)+3]==0 &&
        first[4*(256*512+125)+3]==255 && first[3]==0;
    Record("first-buffer",cache,i,valid ? "ok":"NoFrame",elapsed);
    var rotated = style with { Yaw=10 };
    start = Stopwatch.GetTimestamp();
    var next = valid ? preview?.Render(512,rotated,default,reducedQuality:true) : null;
    elapsed = Stopwatch.GetElapsedTime(start).TotalMilliseconds;
    Record("first-turn",fresh ? "new-host-open-model" : i<=0 ? cache : "open-model",i,
        next != null && !next.AsSpan().SequenceEqual(first) && next[4*(256*512+125)+3]==255
        ? "ok":"NoNewFrame",elapsed);
}
return failures == 0 ? 0 : 1;

void Record(string test,string cache,int index,string result,double ms,RenderDiagnostics? d=null)
{
    if (result != "ok") failures++;
    csv.WriteLine($"{build},{stand},{test},ring-165904,cpu,{cache},{index},{result},{ms:F4},"+
        $"{(test=="first-buffer"?ms.ToString("F4"):"")},{d?.PeakMemory/1048576d:F4},,,"+
        $"{d?.Startup.TotalMilliseconds:F4},{d?.Read.TotalMilliseconds:F4},{d?.Render.TotalMilliseconds:F4}");
}

static bool Quality(string id,Bitmap b)
{
    bool Filled(int x,int y) => b.GetPixel(x,y).ToArgb()==unchecked((int)0xff75f2bf);
    bool Empty(int x,int y) => b.GetPixel(x,y).A==0;
    if (!Empty(0,0) || !Empty(511,511)) return false;
    return id switch {
        "ring-165904" or "ring-1394400" => Filled(125,256) && Empty(256,256) && Filled(380,256)
            && Empty(60,256) && Filled(70,256),
        "stl-binary-color" => Filled(105,165) && Empty(385,165) && Filled(385,360),
        "stl-ascii" => Filled(120,380) && Empty(380,120),
        _ => true
    };
}
