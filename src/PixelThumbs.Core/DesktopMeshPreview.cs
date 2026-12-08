using System.ComponentModel;
using System.Diagnostics;
using System.Drawing.Imaging;
using System.Globalization;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace PixelThumbs;

public static partial class WorkerClient
{
    internal sealed class DesktopMeshPreview : IDisposable
    {
        internal const float MinimumZoom = 0.35f;
        internal const float MaximumZoom = 4;
        private readonly string path;
        private readonly DateTime modified;
        private readonly int length;
        private readonly Process process;
        private readonly SafeFileHandle job;
        private readonly BinaryWriter input;
        private readonly BinaryReader output;

        private DesktopMeshPreview(string path, DateTime modified, int length, Process process, SafeFileHandle job)
        {
            this.path = path;
            this.modified = modified;
            this.length = length;
            this.process = process;
            this.job = job;
            input = new BinaryWriter(process.StandardInput.BaseStream);
            output = new BinaryReader(process.StandardOutput.BaseStream);
        }

        internal static DesktopMeshPreview? Open(string path, CancellationToken cancellation)
        {
            string extension = Path.GetExtension(path).ToLowerInvariant();
            if (!MeshRenderer.SupportsMesh(extension.TrimStart('.')))
                return null;

            Process? process = null;
            SafeFileHandle? job = null;
            DesktopMeshPreview? session = null;
            try
            {
                const FileAttributes recallOnDataAccess = (FileAttributes)0x400000;
                if ((File.GetAttributes(path) & (FileAttributes.Offline | recallOnDataAccess)) != 0)
                    return null;
                var modified = File.GetLastWriteTimeUtc(path);
                using var source = File.Open(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
                if (source.Length <= 0 || source.Length > RenderPipeline.MaximumInputFor(extension))
                    return null;

                int length = (int)source.Length;
                string directory = Path.GetDirectoryName(typeof(WorkerClient).Assembly.Location)!;
                var command = new ProcessStartInfo(Path.Combine(directory, "PixelThumbs.exe"))
                {
                    CreateNoWindow = true,
                    UseShellExecute = false,
                    RedirectStandardInput = true,
                    RedirectStandardOutput = true,
                    WorkingDirectory = directory,
                };
                command.ArgumentList.Add("--preview-worker");
                command.ArgumentList.Add(extension);
                command.ArgumentList.Add(length.ToString(CultureInfo.InvariantCulture));
                cancellation.ThrowIfCancellationRequested();
                process = Process.Start(command);
                if (process is null)
                    return null;
                job = RenderJob.Attach(process);
                if (job is null || job.IsInvalid)
                    return null;
                session = new DesktopMeshPreview(path, modified, length, process, job);

                session.SendModel(source, cancellation);
                var opened = session;
                session = null;
                process = null;
                job = null;
                return opened;
            }
            catch (OperationCanceledException) when (!cancellation.IsCancellationRequested)
            {
                return null; // The worker exceeded its startup deadline.
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException or Win32Exception or InvalidOperationException)
            {
                cancellation.ThrowIfCancellationRequested();
                return null;
            }
            finally
            {
                if (session is not null)
                    session.Dispose();
                else if (process is not null)
                {
                    job?.Dispose();
                    StopWorker(process);
                    process.Dispose();
                }
            }
        }

        private void SendModel(Stream source, CancellationToken cancellation)
        {
            using var deadline = Deadline(cancellation);
            using var kill = deadline.Token.Register(() => RenderJob.Terminate(job));
            input.Write((byte)StartRendering);
            CopyBounded(source, input.BaseStream, length, deadline.Token, exactLength: true);
            input.Flush();
            deadline.Token.ThrowIfCancellationRequested();
        }

        internal bool Matches(string path)
        {
            if (!this.path.Equals(path, StringComparison.OrdinalIgnoreCase) || process.HasExited)
                return false;
            var file = new FileInfo(path);
            return file.Exists && file.LastWriteTimeUtc == modified && file.Length == length;
        }

        internal byte[]? Render(int size, ThumbnailStyle style, CancellationToken cancellation,
            float zoom = 1, bool reducedQuality = false, bool geometryOnly = false)
        {
            using var deadline = Deadline(cancellation);
            using var kill = deadline.Token.Register(() => RenderJob.Terminate(job));
            try
            {
                input.Write(size);
                input.Write(style.ModelColor);
                input.Write(style.BackgroundColor);
                input.Write(style.Transparent);
                input.Write(style.UseSourceColors);
                input.Write(style.PreferEmbedded);
                input.Write(style.Yaw);
                input.Write(style.Pitch);
                input.Write(style.Lighting);
                input.Write(style.Margin);
                input.Write(zoom);
                input.Write(reducedQuality);
                input.Write(geometryOnly);
                input.Flush();
                if (!output.ReadBoolean())
                    return null;
                var pixels = new byte[size * size * 4];
                output.BaseStream.ReadExactly(pixels);
                cancellation.ThrowIfCancellationRequested();
                return pixels;
            }
            catch (IOException)
            {
                cancellation.ThrowIfCancellationRequested();
                return null;
            }
        }

        internal Bitmap? RenderModel(int size, ThumbnailStyle style, float zoom, bool reducedQuality,
            CancellationToken cancellation)
        {
            if (Render(size, style, cancellation, zoom, reducedQuality, geometryOnly: true) is not { } pixels)
                return null;

            var bitmap = new Bitmap(size, size, PixelFormat.Format32bppPArgb);
            try
            {
                var data = bitmap.LockBits(new Rectangle(0, 0, size, size), ImageLockMode.WriteOnly, bitmap.PixelFormat);
                try
                {
                    int stride = size * 4;
                    if (data.Stride == stride)
                        Marshal.Copy(pixels, 0, data.Scan0, pixels.Length);
                    else
                        for (int row = 0; row < size; row++)
                            Marshal.Copy(pixels, row * stride, data.Scan0 + row * data.Stride, stride);
                }
                finally { bitmap.UnlockBits(data); }
                return bitmap;
            }
            catch
            {
                bitmap.Dispose();
                throw;
            }
        }

        private CancellationTokenSource Deadline(CancellationToken cancellation)
        {
            var deadline = CancellationTokenSource.CreateLinkedTokenSource(cancellation);
            deadline.CancelAfter(TimeSpan.FromSeconds(length > 16 * 1024 * 1024 ? 15 : 5));
            return deadline;
        }

        public void Dispose()
        {
            job.Dispose();
            try { input.Dispose(); }
            catch (IOException) { }
            output.Dispose();
            process.Dispose();
        }
    }

    internal static int RunPreviewWorker(string extension, string bytes)
    {
        using var reader = new BinaryReader(Console.OpenStandardInput());
        if (reader.BaseStream.ReadByte() != StartRendering || !RenderJob.IsMemoryLimited())
            return (int)RenderFailure.Isolation;
        int limit = RenderPipeline.MaximumInputFor(extension);
        if (!MeshRenderer.SupportsMesh(extension.TrimStart('.')) ||
            !int.TryParse(bytes, NumberStyles.None, CultureInfo.InvariantCulture, out int length) || length <= 0 || length > limit)
            return (int)RenderFailure.ReadError;

        try
        {
            using var model = Spool(reader.BaseStream, limit, length, leaveInputOpen: true);
            using var output = new BinaryWriter(Console.OpenStandardOutput());
            var geometry = new Lazy<MeshRenderer.PreparedPreview?>(() => MeshRenderer.PreparePreview(model, extension));
            byte[] pixels = [];
            while (true)
            {
                int size = reader.ReadInt32();
                if (size is < 16 or > 512)
                    return (int)RenderFailure.ReadError;
                var style = new ThumbnailStyle
                {
                    ModelColor = reader.ReadInt32(),
                    BackgroundColor = reader.ReadInt32(),
                    Transparent = reader.ReadBoolean(),
                    UseSourceColors = reader.ReadBoolean(),
                    PreferEmbedded = reader.ReadBoolean(),
                    Yaw = reader.ReadSingle(),
                    Pitch = reader.ReadSingle(),
                    Lighting = reader.ReadSingle(),
                    Margin = reader.ReadSingle(),
                }.Normalize();
                float zoom = reader.ReadSingle();
                zoom = float.IsFinite(zoom) ? Math.Clamp(zoom, DesktopMeshPreview.MinimumZoom, DesktopMeshPreview.MaximumZoom) : 1;
                bool reducedQuality = reader.ReadBoolean();
                bool geometryOnly = reader.ReadBoolean();
                using Bitmap? bitmap = (style.PreferEmbedded && !geometryOnly
                        ? RenderPipeline.RenderEmbedded(model, extension, size, style) : null)
                    ?? geometry.Value?.Invoke(size, style, zoom, reducedQuality)
                    ?? (!style.PreferEmbedded && !geometryOnly ? RenderPipeline.RenderEmbedded(model, extension, size, style) : null);
                output.Write(bitmap is not null);
                if (bitmap is not null)
                    WriteFrame(bitmap);
                output.Flush();
            }

            void WriteFrame(Bitmap bitmap)
            {
                int stride = bitmap.Width * 4;
                int count = stride * bitmap.Height;
                if (pixels.Length != count)
                    pixels = new byte[count];
                var data = bitmap.LockBits(new Rectangle(0, 0, bitmap.Width, bitmap.Height), ImageLockMode.ReadOnly, PixelFormat.Format32bppPArgb);
                try
                {
                    if (data.Stride == stride)
                        Marshal.Copy(data.Scan0, pixels, 0, count);
                    else
                        for (int row = 0; row < bitmap.Height; row++)
                            Marshal.Copy(data.Scan0 + row * data.Stride, pixels, row * stride, stride);
                }
                finally { bitmap.UnlockBits(data); }
                output.Write(pixels);
            }
        }
        catch (EndOfStreamException) { return (int)RenderFailure.None; }
        catch (Exception error) when (error is not StackOverflowException) { return (int)RenderFailure.WorkerError; }
    }
}
