using System.Windows;
using System.Windows.Media;
using Point = System.Windows.Point;

namespace PixelThumbs.ClipboardHistory;

internal static class ShelfMotion
{
    internal static bool Horizontal(ClipboardEdge edge) => edge is ClipboardEdge.Top or ClipboardEdge.Bottom;

    internal static readonly ShelfLayout Layout = new(412, 575, 945, 320, 16, 234, 142);
    internal const int CopyDuration = 650;

    internal static int Duration(bool opening) => opening ? 360 : 235;

    internal static (double Progress, double Velocity) Travel(double from, double to, double fromVelocity,
        double milliseconds, int duration)
    {
        if (milliseconds >= duration)
            return (to, 0);

        double time = milliseconds / duration;
        double distance = to - from;
        // Blend the incoming velocity into the usual linear timeline. The contour eases each phase.
        double carry = fromVelocity * duration - distance;
        double remainder = 1 - time;
        double progress = from + (distance + carry * remainder * remainder) * time;
        double velocity = (distance + carry * remainder * (1 - 3 * time)) / duration;
        return (Math.Clamp(progress, 0, 1), progress is < 0 or > 1 ? 0 : velocity);
    }

    internal static double OpenShoulder(double span) => Math.Min(40, span / 4);

    internal static double CopyAmplitude(double milliseconds, double from)
    {
        double pull = .32 * Phase(milliseconds, 0, 72);
        double release = .68 * Phase(milliseconds, 53, 135);
        double overshoot = .18 * Pulse(milliseconds, 110, 163, 235);
        return (Lerp(from, 1, pull + release) + overshoot) * (1 - Phase(milliseconds, 450, CopyDuration));
    }

    internal static double CopyOpacity(double amplitude) => Phase(amplitude, .22, .85);

    internal static Vector TowardEdge(ClipboardEdge edge) => edge switch
    {
        ClipboardEdge.Top => new(0, -1),
        ClipboardEdge.Bottom => new(0, 1),
        ClipboardEdge.Left => new(-1, 0),
        _ => new(1, 0)
    };

    internal static ShelfFrame Frame(double width, double height, ClipboardEdge edge, double progress, double copy = 0)
    {
        progress = Math.Clamp(progress, 0, 1);
        bool horizontal = Horizontal(edge);
        double depth = horizontal ? height : width;
        double span = horizontal ? width : height;
        double tabDepth = Math.Min(12 + 17 * copy, depth);
        double tabSpan = Math.Min(78 + 26 * copy, span);
        // A narrow drop pulls out first. The rest of the panel follows and briefly widens past its resting sides.
        double pullDepth = Math.Min(64, (depth - tabDepth) * .22);
        double pull = Phase(progress, 0, .34);
        double release = Phase(progress, .28, .68);
        double spanProgress = Phase(progress, .25, .75);
        double rebound = Pulse(progress, .71, .83, 1);
        double shapeDepth = tabDepth + pullDepth * pull + (depth - tabDepth - pullDepth) * release
            - Math.Min(5, (depth - tabDepth) * .025) * rebound;
        double shapeSpan = Lerp(tabSpan, span, spanProgress);
        double start = (span - shapeSpan) / 2;
        Rect bounds = edge switch
        {
            ClipboardEdge.Top => new(start, 0, shapeSpan, shapeDepth),
            ClipboardEdge.Bottom => new(start, height - shapeDepth, shapeSpan, shapeDepth),
            ClipboardEdge.Left => new(0, start, shapeDepth, shapeSpan),
            _ => new(width - shapeDepth, start, shapeDepth, shapeSpan)
        };
        double shoulder = Math.Min(Lerp(16 + 4 * copy, OpenShoulder(span), spanProgress), shapeSpan / 4);
        double shoulderDepth = Math.Min(Lerp(6 + 4 * copy, 44, release), shapeDepth / 2);
        double drop = Pulse(progress, .03, .25, .56);
        double copyDrop = .62 * Phase(copy, 0, .85) * (1 - Phase(progress, 0, .28));
        double roundness = 1 - (1 - drop) * (1 - copyDrop);
        double sideInset = shoulder * (1 - .7 * roundness) - Math.Min(8, .2 * shoulder) * rebound;
        double maxLipWidth = shapeSpan / 2 - sideInset;
        double lipWidth = Lerp(Math.Min(Lerp(14 + 4 * copy, 34, spanProgress), maxLipWidth), maxLipWidth, roundness);
        double lipDepth = Math.Min(Lerp(Lerp(8 + 4 * copy, 34, release), .48 * shapeDepth, roundness), shapeDepth - shoulderDepth);
        double toolbar = Phase(progress, .64, .89);
        double body = Phase(progress, .71, 1);
        var towardEdge = TowardEdge(edge);
        return new(new(bounds, shoulder, shoulderDepth, sideInset, lipWidth, lipDepth), toolbar, body,
            towardEdge * (8 * (1 - toolbar)), towardEdge * (12 * (1 - body)));
    }

    internal static StreamGeometry CreateClip(ShelfContour contour, ClipboardEdge edge)
    {
        var (bounds, shoulder, shoulderDepth, sideInset, lipWidth, lipDepth) = contour;
        bool horizontal = Horizontal(edge);
        double span = horizontal ? bounds.Width : bounds.Height;
        double depth = horizontal ? bounds.Height : bounds.Width;
        double farShoulder = span - shoulder;
        double farSide = span - sideInset;
        double lipStart = depth - lipDepth;
        double sideControlDepth = (lipStart - shoulderDepth) * .45;
        // Cubic control distance for a quarter ellipse.
        const double ellipseControl = .55228475;
        double lipControlWidth = lipWidth * (1 - ellipseControl);
        double lipControlDepth = lipDepth * (1 - ellipseControl);
        var clip = new StreamGeometry();
        using (var path = clip.Open())
        {
            // WPF closes the fill implicitly. Leave the stroke open at the screen edge.
            path.BeginFigure(At(0, 0), isFilled: true, isClosed: false);
            path.BezierTo(At(.6 * shoulder, 0), At(shoulder, .45 * shoulderDepth), At(shoulder, shoulderDepth), true, false);
            path.BezierTo(At(shoulder, shoulderDepth + sideControlDepth), At(sideInset, lipStart - sideControlDepth),
                At(sideInset, lipStart), true, false);
            path.BezierTo(At(sideInset, depth - lipControlDepth), At(sideInset + lipControlWidth, depth),
                At(sideInset + lipWidth, depth), true, false);
            path.LineTo(At(farSide - lipWidth, depth), true, false);
            path.BezierTo(At(farSide - lipControlWidth, depth), At(farSide, depth - lipControlDepth),
                At(farSide, lipStart), true, false);
            path.BezierTo(At(farSide, lipStart - sideControlDepth), At(farShoulder, shoulderDepth + sideControlDepth),
                At(farShoulder, shoulderDepth), true, false);
            path.BezierTo(At(farShoulder, .45 * shoulderDepth), At(span - .6 * shoulder, 0), At(span, 0), true, false);
        }
        clip.Freeze();
        return clip;

        Point At(double along, double inward) => edge switch
        {
            ClipboardEdge.Top => new(bounds.Left + along, bounds.Top + inward),
            ClipboardEdge.Bottom => new(bounds.Left + along, bounds.Bottom - inward),
            ClipboardEdge.Left => new(bounds.Left + inward, bounds.Top + along),
            _ => new(bounds.Right - inward, bounds.Top + along)
        };
    }

    internal static double Lerp(double start, double end, double progress) => start + (end - start) * progress;
    private static double Phase(double progress, double start, double end) =>
        Smooth(Math.Clamp((progress - start) / (end - start), 0, 1));
    private static double Pulse(double progress, double start, double peak, double end) =>
        Phase(progress, start, peak) * (1 - Phase(progress, peak, end));
    private static double Smooth(double progress) => progress * progress * (3 - 2 * progress);
}

internal readonly record struct ShelfLayout(double SideWidth, double SideHeight, double HorizontalWidth,
    double HorizontalHeight, double Padding, double CardWidth, double PreviewHeight);
internal readonly record struct ShelfContour(Rect Bounds, double Shoulder, double ShoulderDepth, double SideInset,
    double LipWidth, double LipDepth);
internal readonly record struct ShelfFrame(ShelfContour Contour, double ToolbarOpacity, double BodyOpacity,
    Vector ToolbarOffset, Vector BodyOffset)
{
    internal Rect Bounds => Contour.Bounds;
}
