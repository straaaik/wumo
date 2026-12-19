using System.Diagnostics;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using PixelThumbs;

// Только сравнительный стенд. Рендер не зависит от .NET, родитель заимствует
// настоящий Job Object из эталона и сохраняет пришедшие строки BGRA как PNG.
static class RustCheck
{
    static Process StartWorker(string worker) => Process.Start(new ProcessStartInfo(worker) {
        CreateNoWindow = true, UseShellExecute = false,
        RedirectStandardInput = true, RedirectStandardOutput = true
    }) ?? throw new IOException("Нет дочернего процесса");

    // Прерываем загрузку, когда процесс ещё ждёт остаток тяжёлой сетки.
    // Последующие задания в Run должны пройти в новых процессах.
    static void CheckCancellation(string worker,string path)
    {
        using var child = StartWorker(worker);
        try
        {
            using var job = RenderJob.Attach(child);
            if (job is null || job.IsInvalid) throw new IOException("Отказ Job Object до чтения");
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
            using var kill = deadline.Token.Register(()=>RenderJob.Terminate(job));
            using var source = File.OpenRead(path);
            var input = child.StandardInput.BaseStream;
            using var writer = new BinaryWriter(input,System.Text.Encoding.UTF8,true);
            writer.Write(checked(40+(int)source.Length));
            writer.Write((ushort)1); writer.Write((ushort)1); writer.Write(18);
            writer.Write(".stl"u8); writer.Write((int)source.Length);
            foreach (int v in new[]{0,90000,1000,0,120,512,0x75f2bf,0}) writer.Write(v);
            byte[] part = new byte[65536];
            source.ReadExactly(part);
            writer.Write(part);
            writer.Flush();
            if (child.HasExited || deadline.IsCancellationRequested) throw new IOException("Чтение уже завершилось");
            RenderJob.Terminate(job);
            if (!child.WaitForExit(1500) || child.StandardOutput.BaseStream.ReadByte()!=-1)
                throw new IOException("После отмены остался процесс или ответ");
            Console.WriteLine("PASS отмена на 65536 байтах, ответ отсутствует, процесс завершён");
        }
        finally { if (!child.HasExited) { child.Kill(true); child.WaitForExit(1500); } }
    }

    internal static int Run(string worker, string fixtures, string reference, string output)
    {
        Directory.CreateDirectory(output);
        CheckCancellation(worker,Path.Combine(fixtures,"cancel.stl"));
        foreach (var (id,file) in new[] {
            ("stl-truncated","truncated.stl"),("stl-binary-color","Деталь с вырезом.STL"),
            ("stl-ascii","triangle.stl"),("ring-165904","ring.stl"),("ring-1394400","cancel.stl")
        })
        {
            using var child = StartWorker(worker);
            try
            {
                using var job = RenderJob.Attach(child);
                if (job is null || job.IsInvalid) throw new IOException("Отказ Job Object до чтения");
                using var model = File.OpenRead(Path.Combine(fixtures,file));
                using var writer = new BinaryWriter(child.StandardInput.BaseStream);
                using var reader = new BinaryReader(child.StandardOutput.BaseStream);
                byte[] Frame(int request,int yaw, int pitch, int light, int zoom, int color, bool source)
                {
                    bool open = request == 1;
                    using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(open && model.Length > 16<<20 ? 15 : 5));
                    using var kill = timeout.Token.Register(()=>RenderJob.Terminate(job));
                    writer.Write(open ? checked(40+(int)model.Length) : 32);
                    writer.Write((ushort)1); writer.Write((ushort)(open ? 1 : 2)); writer.Write(request);
                    if (open) { writer.Write(".stl"u8); writer.Write((int)model.Length); }
                    foreach (int v in new[]{yaw,pitch,zoom,light,120,512,color,source ? 1:0}) writer.Write(v);
                    if (open) model.CopyTo(writer.BaseStream);
                    writer.Flush();
                    int length = reader.ReadInt32();
                    if (reader.ReadUInt16()!=1 || reader.ReadUInt16()!=0x8000 || reader.ReadInt32()!=request)
                        throw new InvalidDataException("Чужой ответ");
                    int status = reader.ReadInt32(), width=reader.ReadInt32(), height=reader.ReadInt32();
                    int row=reader.ReadInt32(), format=reader.ReadInt32(), count=reader.ReadInt32();
                    if (id == "stl-truncated" && status == 1 && count==0 && length==24) return [];
                    if (status!=0 || width!=512 || height!=512 || row!=2048 || format!=1 || count!=1048576 || length!=24+count)
                        throw new InvalidDataException($"Неверный кадр {id} ({status})");
                    byte[] pixels = new byte[count];
                    reader.BaseStream.ReadExactly(pixels);
                    return pixels;
                }
                var front = Frame(1,0,90000,0,1000,0x75f2bf,false);
                if (id == "stl-truncated")
                {
                    if (front.Length!=0) throw new InvalidDataException("Принят обрезанный файл");
                    Console.WriteLine("PASS truncated");
                    continue;
                }
                using var image = Save(front,Path.Combine(output,id+".png"));
                using var control = new Bitmap(Path.Combine(reference,id+".png"));
                int different = 0;
                for (int y=0;y<512;y++)
                for (int x=0;x<512;x++)
                    if (image.GetPixel(x,y).ToArgb()!=control.GetPixel(x,y).ToArgb()) different++;
                Console.WriteLine($"{id}: различаются {different} из 262144 пикселей");
                if (different!=0) throw new InvalidDataException("Регрессия изображения");
                if (id=="stl-binary-color")
                {
                    var color = Frame(2,0,90000,0,1000,0,false);
                    if (color[4*(165*512+105)+1]!=0 || color[4*(165*512+105)+3]!=255)
                        throw new InvalidDataException("Не сменился цвет");
                    var material = Frame(3,0,90000,0,1000,0,true);
                    if (material[4*(165*512+105)+2]!=255 || material[4*(360*512+385)]!=255)
                        throw new InvalidDataException("Потерян цвет граней");
                    var turn = Frame(4,35000,25000,650,1000,0x75f2bf,false);
                    var zoom = Frame(5,35000,25000,650,1200,0x75f2bf,false);
                    if (turn.AsSpan().SequenceEqual(front) || zoom.AsSpan().SequenceEqual(turn))
                        throw new InvalidDataException("Камера не изменилась");
                    using var rotated = Save(turn,Path.Combine(output,"turn.png"));
                    using var enlarged = Save(zoom,Path.Combine(output,"zoom.png"));
                    Console.WriteLine("PASS смена цвета, цвет граней, ракурс и масштаб без повторной передачи");
                }
            }
            finally
            {
                if (!child.WaitForExit(1500)) { child.Kill(true); child.WaitForExit(1500); throw new IOException("Не завершён процесс"); }
            }
        }
        return 0;
    }

    static Bitmap Save(byte[] bgra,string path)
    {
        using var bitmap = new Bitmap(512,512,PixelFormat.Format32bppPArgb);
        var data=bitmap.LockBits(new Rectangle(0,0,512,512), ImageLockMode.WriteOnly,bitmap.PixelFormat);
        try {
            if (data.Stride!=2048) throw new InvalidDataException();
            Marshal.Copy(bgra,0,data.Scan0,bgra.Length);
        } finally { bitmap.UnlockBits(data); }
        bitmap.Save(path,ImageFormat.Png);
        return new Bitmap(path);
    }
}
