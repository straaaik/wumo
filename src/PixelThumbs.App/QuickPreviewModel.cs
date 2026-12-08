using System.Diagnostics;
using System.Runtime.InteropServices;
using static PixelThumbs.QuickPreviewInputHook;

namespace PixelThumbs;

internal sealed class QuickPreviewModel : IDisposable
{
    private readonly string path;
    private readonly int size;
    private readonly ThumbnailStyle style;
    private readonly QuickPreviewForm window;
    private readonly PreviewCancellation lifetime = new();
    private readonly System.Windows.Forms.Timer workerIdle = new() { Interval = 2000 };
    private WorkerClient.DesktopMeshPreview? worker;
    private Camera camera;
    private Frame displayed;
    private Point? dragPointer;
    private bool dragging;
    private bool renderQueued;
    private bool rendering;
    private bool failed;
    private bool disposed;

    internal QuickPreviewModel(QuickPreviewForm window, string path, int size, ThumbnailStyle style)
    {
        this.path = path;
        this.size = size;
        this.style = style;
        this.window = window;
        camera = new Camera(style.Yaw, style.Pitch, 1);
        displayed = RequestedFrame;
        workerIdle.Tick += (_, _) => ReleaseWorker();
    }

    internal bool HandleMouse(MouseMessage message, Point pointer, int delta)
    {
        if (disposed || failed)
            return false;
        switch (message)
        {
            case MouseMessage.LeftDown when window.ContainsModel(pointer):
                dragPointer = pointer;
                return true;
            case MouseMessage.Move when dragPointer is { } previous && previous != pointer:
                dragPointer = pointer;
                dragging = true;
                float degreesPerPixel = 0.65f * 96 / window.DeviceDpi;
                camera = camera with
                {
                    Yaw = MathF.IEEERemainder(camera.Yaw + (pointer.X - previous.X) * degreesPerPixel, 360),
                    Pitch = Math.Clamp(camera.Pitch + (pointer.Y - previous.Y) * degreesPerPixel, -90, 90)
                };
                RequestFrame();
                return false; // Keep cursor motion available to Windows.
            case MouseMessage.LeftUp when dragPointer is not null:
                dragPointer = null;
                dragging = false;
                RequestFrame();
                return true;
            case MouseMessage.Wheel when window.ContainsModel(pointer):
                camera = camera with
                {
                    Zoom = Math.Clamp(camera.Zoom * MathF.Pow(1.2f, delta / 120f),
                        WorkerClient.DesktopMeshPreview.MinimumZoom, WorkerClient.DesktopMeshPreview.MaximumZoom)
                };
                RequestFrame();
                return true;
            default:
                return false;
        }
    }

    private Frame RequestedFrame => new(camera, dragging);

    private void RequestFrame()
    {
        if (rendering || renderQueued || RequestedFrame == displayed)
            return;

        renderQueued = true;
        workerIdle.Stop();
        window.BeginInvoke(() =>
        {
            renderQueued = false;
            if (!disposed)
                _ = RenderFramesAsync();
        });
    }

    private async Task RenderFramesAsync()
    {
        rendering = true;
        try
        {
            while (RequestedFrame != displayed)
            {
                // Sample the newest camera after the delay. Only one frame can be in flight.
                await Task.Delay(40, lifetime.Token);
                var frame = RequestedFrame;
                if (frame == displayed)
                    break;
                var image = await Task.Run(() => Render(frame, lifetime.Token), lifetime.Token);
                if (disposed)
                {
                    image?.Dispose();
                    return;
                }
                if (image is null)
                {
                    failed = true;
                    window.ModelUnavailable();
                    return;
                }
                window.ShowImage(image);
                displayed = frame;
            }
        }
        catch (OperationCanceledException) when (lifetime.IsCancellationRequested) { }
        catch (Exception error) when (error is IOException or ArgumentException or InvalidOperationException or
            UnauthorizedAccessException or ExternalException)
        {
            Trace.TraceWarning($"Wumo interactive preview: {error.Message}");
            failed = true;
            if (!disposed)
                window.ModelUnavailable();
        }
        finally
        {
            rendering = false;
            if (disposed)
            {
                worker?.Dispose();
                worker = null;
                await lifetime.DisposeAsync();
            }
            else if (failed)
                ReleaseWorker();
            else if (worker is not null)
                workerIdle.Start();
        }
    }

    private Bitmap? Render(Frame frame, CancellationToken cancellation)
    {
        cancellation.ThrowIfCancellationRequested();
        worker ??= WorkerClient.DesktopMeshPreview.Open(path, cancellation);
        var view = style with { Yaw = frame.Camera.Yaw, Pitch = frame.Camera.Pitch };
        int resolution = frame.ReducedQuality ? Math.Min(size, 192) : size;
        return worker?.RenderModel(resolution, view, frame.Camera.Zoom, frame.ReducedQuality, cancellation);
    }

    private void ReleaseWorker()
    {
        workerIdle.Stop();
        worker?.Dispose();
        worker = null;
    }

    public void Dispose()
    {
        if (disposed)
            return;
        disposed = true;
        workerIdle.Dispose();
        lifetime.Cancel();
        if (rendering)
            return;
        worker?.Dispose();
        worker = null;
        _ = lifetime.DisposeAsync();
    }

    private readonly record struct Camera(float Yaw, float Pitch, float Zoom);
    private readonly record struct Frame(Camera Camera, bool ReducedQuality);
}
