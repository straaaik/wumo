using System.Drawing.Imaging;
using System.IO.Compression;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;

sealed record Fixture(string Id, string Path, string Format, long Bytes, string Source,
    string Sha256, string Expected, int? Facets);

static class Fixtures
{
    static byte[] AsBytes(Action<BinaryWriter> write)
    {
        using var buffer = new MemoryStream();
        using (var writer = new BinaryWriter(buffer, Encoding.UTF8, true)) write(writer);
        return buffer.ToArray();
    }

    static byte[] Zip(string name, byte[] payload)
    {
        using var stream = new MemoryStream();
        using (var archive = new ZipArchive(stream, ZipArchiveMode.Create, true))
        {
            var entry = archive.CreateEntry(name, CompressionLevel.NoCompression);
            entry.LastWriteTime = new DateTimeOffset(2020, 1, 1, 0, 0, 0, TimeSpan.Zero);
            using var output = entry.Open();
            output.Write(payload);
        }
        return stream.ToArray();
    }

    // Минимальная синтетическая запись PreviewPNG по EmbeddedSolidWorks 1.x.
    static byte[] PreviewRecord(byte[] png)
    {
        using var stream = new MemoryStream();
        using (var deflate = new DeflateStream(stream, CompressionLevel.Fastest, true)) deflate.Write(png);
        uint crc = uint.MaxValue;
        foreach (byte value in png)
        {
            crc ^= value;
            for (int bit = 0; bit < 8; bit++)
                crc = (crc >> 1) ^ ((crc & 1) * 0xEDB88320u);
        }
        return AsBytes(w => {
            w.Write(new byte[] { 20,0,6,0,8,0,0,0,0,0 });
            w.Write(~crc); w.Write((int)stream.Length); w.Write(png.Length);
            w.Write(10); w.Write("PreviewPNG"u8); w.Write(stream.ToArray());
        });
    }

    static byte[] Grid(int width, int height, int cutWidth, int cutHeight)
    {
        // Те же координаты и порядок вершин, что в RenderChecks.CheckRing.
        int left = (width - cutWidth) / 2, top = (height - cutHeight) / 2;
        return AsBytes(w => {
            w.Write(new byte[80]);
            w.Write(2 * (width * height - cutWidth * cutHeight));
            for (int y = 0; y < height; y++)
            for (int x = 0; x < width; x++)
            {
                if (x >= left && x < left + cutWidth && y >= top && y < top + cutHeight) continue;
                Facet(w, (x,y,0), (x+1,y,0), (x+1,y+1,0));
                Facet(w, (x,y,0), (x+1,y+1,0), (x,y+1,0));
            }
        });
    }

    static void Facet(BinaryWriter w, (float,float,float) a, (float,float,float) b,
        (float,float,float) c, ushort color = 0)
    {
        w.Write(0L); w.Write(0f);
        foreach (var (x,y,z) in new[] {a,b,c}) { w.Write(x); w.Write(y); w.Write(z); }
        w.Write(color);
    }

    static byte[] Sample() => AsBytes(w => {
        // Буква Г с высокой стойкой, разными цветами и вырезом справа сверху.
        w.Write(new byte[80]); w.Write(24);
        void Box(float x, float y, float width, float height, float z, ushort color)
        {
            (float,float,float)[] p = [(x,y,0),(x+width,y,0),(x+width,y+height,0),(x,y+height,0),
                (x,y,z),(x+width,y,z),(x+width,y+height,z),(x,y+height,z)];
            void Quad(int a, int b, int c, int d)
            {
                Facet(w,p[a],p[b],p[c],color); Facet(w,p[a],p[c],p[d],color);
            }
            Quad(0,3,2,1); Quad(4,5,6,7);
            for (int i=0; i<4; i++) Quad(i,(i+1)%4,(i+1)%4+4,i+4);
        }
        Box(0,0,1,3,1.3f,0xfc00);
        Box(1,0,3,1,0.6f,0x801f);
    });

    public static void Generate(string root, string data)
    {
        Directory.CreateDirectory(root);
        var entries = new List<Fixture>();
        void Record(string id, string name, string expected, string source, int? facets)
        {
            using var file = File.OpenRead(Path.Combine(root,name));
            entries.Add(new(id,name,Path.GetExtension(name),file.Length,source,
                Convert.ToHexString(SHA256.HashData(file)),expected,facets));
        }
        void Add(string id, string name, byte[] bytes, string expected = "image",
            int? facets = null, string source = "синтетика Wumo M0")
        {
            File.WriteAllBytes(Path.Combine(root,name),bytes);
            Record(id,name,expected,source,facets);
        }
        byte[] Text(string s) => Encoding.UTF8.GetBytes(s);
        var sample = Sample();
        Add("stl-binary-color","Деталь с вырезом.STL", sample, facets:24);
        Add("stl-ascii","triangle.stl",Text("solid a\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 2 0 0\nvertex 0 2 0\nendloop\nendfacet\nendsolid a\n"),facets:1);
        Add("stl-empty","empty.stl",[],"error");
        Add("stl-truncated","truncated.stl",sample[..^1],"error");
        Add("stl-degenerate","degenerate.stl",AsBytes(w=> {
            w.Write(new byte[80]); w.Write(1); Facet(w,(0,0,0),(0,0,0),(1,1,1));
        }),"error",1);
        Add("ring-165904","ring.stl",Grid(288,289,20,14),facets:165904,source:"RenderChecks.CheckRing(288,289,20,14)");
        Add("ring-1394400","cancel.stl",Grid(840,850,120,140),facets:1394400,source:"RenderChecks.CheckRing(840,850,120,140)");
        using (var file = File.Create(Path.Combine(root,"over.stl"))) file.SetLength((512L << 20) + 1);
        Record("stl-over","over.stl","InputLimit","синтетика, нули",null);

        Add("obj","triangle.obj",Text("v 0 0 0\nv 2 0 0\nv 0 2 0\nf 1 2 3\n"),facets:1,source:"WorkerChecks.Triangle");
        Add("ply","triangle.ply",Text("ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n2 0 0\n0 2 0\n3 0 1 2\n"),facets:1);
        var positions = AsBytes(w => { foreach (float f in new float[] {0,0,0,2,0,0,0,2,0}) w.Write(f); });
        string scene = """
            {"asset":{"version":"2.0"},"buffers":[{"byteLength":36}],"bufferViews":[{"buffer":0,"byteLength":36}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[2,2,0]}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}],"scene":0}
            """;
        Add("gltf","triangle.gltf",Text(scene.Replace("\"buffers\":[{","\"buffers\":[{\"uri\":\"data:application/octet-stream;base64,"+Convert.ToBase64String(positions)+"\",")),facets:1);
        byte[] json = Text(scene.PadRight((scene.Length+3) & ~3));
        Add("glb","triangle.glb",AsBytes(w=>{
            w.Write("glTF"u8); w.Write(2); w.Write(28+json.Length+positions.Length);
            w.Write(json.Length); w.Write("JSON"u8); w.Write(json);
            w.Write(positions.Length); w.Write(0x004e4942); w.Write(positions);
        }),facets:1);

        using var bitmap = new Bitmap(32,32);
        using (var g = Graphics.FromImage(bitmap)) g.Clear(Color.FromArgb(255,117,242,191));
        using var png = new MemoryStream();
        bitmap.Save(png, ImageFormat.Png);
        byte[] image = png.ToArray();
        Add("3mf","preview.3mf",Zip("Metadata/thumbnail.png", image));
        Add("fcstd","preview.fcstd",Zip("thumbnails/thumbnail.png", image));
        byte[] fusion = Zip("FusionAssetName[Active]/Previews/small.png", image);
        Add("fusion","preview.f3d",fusion);
        Add("fusion-nested","preview.f3z",Zip("part.f3d",fusion));
        foreach (var ext in new[] {"sldprt","sldasm"}) Add(ext,"preview."+ext,PreviewRecord(image));
        string payload = Convert.ToBase64String(image);
        Add("gcode","preview.gcode",Text($"; thumbnail begin 32x32 {payload.Length}\n; {payload}\n; thumbnail end\n"));
        foreach (var name in new[] {"cheese.stp","cheese.step","cheese.igs","cheese.iges","phong_cube.fbx"})
        {
            string original = name.Replace(".step",".stp").Replace(".iges",".igs");
            Add("f3d-"+Path.GetExtension(name)[1..],name,File.ReadAllBytes(Path.Combine(data,original)),
                source:"F3D v4.0.1 testing/data/"+original);
        }
        foreach (var ext in new[] {"obj","3mf","ply","f3d","f3z","step","stp","iges","igs","glb","gltf","fbx","fcstd","gcode","sldprt","sldasm"})
            Add("invalid-"+ext,"invalid."+ext,Text("Wumo M0\n"),"error");

        void History(string id, byte[] bytes) => Add("history-"+id,"history-"+id+".bin",bytes,"history");
        Encoding.RegisterProvider(CodePagesEncodingProvider.Instance);
        History("ansi-1251",Encoding.GetEncoding(1251).GetBytes("Тестовая строка\0"));
        History("long",Text(new string('Я',281)));
        History("url",Text("https://example.invalid/wumo"));
        History("rtf",Text(@"{\rtf1\ansi Wumo \b sample}"));
        History("html",Text("<html><body><b>Wumo</b></body></html>"));
        History("dibv5",AsBytes(w=>{
            w.Write(124); w.Write(3840); w.Write(2160); w.Write((ushort)1); w.Write((ushort)32);
            w.Write(3); w.Write(3840*2160*4); w.Write(new byte[16]);
            w.Write(0xff0000); w.Write(0xff00); w.Write(0xff); w.Write(0xff000000u);
            w.Write(0x73524742); w.Write(new byte[64]);
            for (int i=0;i<3840*2160;i++) w.Write(i%3840 < 1920 ? 0x8075f2bfu : 0u);
        }));
        History("paths",Text(string.Join('\n',Enumerable.Range(1,10001).Select(i=>$@"C:\WumoTest\sample-{i}.txt"))));
        History("virtual",Text("""[{"name":"пример.txt","base64":"V3Vtbw=="},{"name":"second.txt","base64":"Mg=="}]"""));
        History("batches",Text("""[["long","long","long"],["ansi-1251","url","rtf","html","dibv5","paths","virtual"]]"""));
        if (entries.DistinctBy(e=>e.Id).Count()!=entries.Count) throw new InvalidDataException();
        File.WriteAllText(Path.Combine(root,"manifest.json"),JsonSerializer.Serialize(entries,
            new JsonSerializerOptions { WriteIndented=true, Encoder=System.Text.Encodings.Web.JavaScriptEncoder.UnsafeRelaxedJsonEscaping }));
    }
}
