using System.Windows;
using System.Windows.Media.Imaging;

namespace PixelThumbs.ClipboardHistory;

internal sealed class CopyMascot
{
    private const double FramesPerSecond = 60;
    private const int FrameWidth = 108;
    private static readonly Lazy<CopyMascot> WebAnimation = new(() => new("CopyMascot.png"));
    private static readonly Lazy<CopyMascot> CatchAnimation = new(() => new("CopyMascotFileCatch.png"));
    private readonly BitmapSource[] frames;

    internal static CopyMascot WebDrop => WebAnimation.Value;
    internal static CopyMascot FileCatch => CatchAnimation.Value;
    internal BitmapSource Still => frames[^1];

    internal BitmapSource At(TimeSpan elapsed) =>
        frames[Math.Min((int)(elapsed.TotalSeconds * FramesPerSecond), frames.Length - 1)];

    private CopyMascot(string fileName)
    {
        var uri = new Uri($"pack://application:,,,/PixelThumbs;component/ClipboardHistory/{fileName}");
        var atlas = BitmapFrame.Create(uri, BitmapCreateOptions.PreservePixelFormat, BitmapCacheOption.OnLoad);
        atlas.Freeze();
        int height = atlas.PixelHeight;
        frames = new BitmapSource[atlas.PixelWidth / FrameWidth];
        for (int i = 0; i < frames.Length; i++)
        {
            var frame = new CroppedBitmap(atlas, new Int32Rect(i * FrameWidth, 0, FrameWidth, height));
            frame.Freeze();
            frames[i] = frame;
        }
    }
}
