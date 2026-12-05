using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Animation;
using Brush = System.Windows.Media.Brush;
using Color = System.Windows.Media.Color;
using ColorConverter = System.Windows.Media.ColorConverter;
using Pen = System.Windows.Media.Pen;
using Point = System.Windows.Point;

namespace PixelThumbs.ClipboardHistory;

internal sealed class ShelfCategoryIcon : FrameworkElement
{
    public static readonly DependencyProperty CategoryProperty = DependencyProperty.Register(
        nameof(Category), typeof(ShelfFilter), typeof(ShelfCategoryIcon),
        new FrameworkPropertyMetadata(ShelfFilter.All, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty SelectedProperty = DependencyProperty.Register(
        nameof(Selected), typeof(bool), typeof(ShelfCategoryIcon),
        new FrameworkPropertyMetadata(false, FrameworkPropertyMetadataOptions.AffectsRender, SelectionChanged));

    public static readonly DependencyProperty HoveredProperty = DependencyProperty.Register(
        nameof(Hovered), typeof(bool), typeof(ShelfCategoryIcon), new PropertyMetadata(false, HoverChanged));

    private static readonly DependencyProperty HoverMotionProperty = MotionProperty(nameof(HoverMotion), 0);
    private static readonly DependencyProperty SelectionTimeProperty = MotionProperty(nameof(SelectionTime), 1);

    private static readonly Palette Warm = new("#D2CCBB", "#A49F92", "#827E74", "#494238");
    private static readonly Palette Cyan = new("#22D3EE", "#5AC7D9", "#32889A", "#16515B");
    private static readonly Brush Interior = Ink("#101010");
    private static readonly Brush Paper = Ink("#D2CCBB");

    private static readonly Geometry BackCard = Shape(
        "M 12,5 C 13,2 20,2 25,3 C 28,4 30,5.5 29,9 L 27,20 C 26.5,23 24,24 20,23 L 11,20 Z");
    private static readonly Geometry FrontCard = Shape(
        "M 5,9 L 15,7 C 18,6.4 20,7.8 20.6,10.5 L 23,22 C 23.6,25 22.5,27 19.2,27.7 " +
        "L 9,30 C 6,30.5 4.2,29.3 3.6,26.5 L 1.6,15 C 1.1,12 2.4,9.7 5,9 Z");
    private static readonly Geometry Bubble = Shape(
        "M 8.5,9 C 11,3.8 18.8,3.1 22.2,8.1 C 27,7.4 30.4,11.1 30,15.8 " +
        "C 29.7,20.2 26.7,22.9 22.7,22.7 C 20.1,26 15.5,26.3 11.9,24.2 " +
        "C 9.6,26.6 5.3,29.8 4.5,28.5 C 4.4,27.6 5.9,25 6.5,23 C 2.4,21.4 0.7,17.4 2.1,13.7 " +
        "C 3,11 5.3,9.1 8.5,9 Z");
    private static readonly Geometry Chain = Shape(
        "M 13.4,10.2 C 15.8,6.4 20.2,2 24.6,2 C 28.3,2 30.6,4.7 30.2,8 " +
        "C 29.7,12.6 25,17.4 21,19 C 18.6,20 16.1,19.6 14.6,18.1 C 13.4,16.8 14.9,15.3 16.3,15.6 " +
        "C 19.2,16.8 23,13.5 25,10.8 C 26.4,8.9 27.1,7.1 25.5,6.3 C 23.2,5.2 19.8,8.6 17.2,11.7 Z");
    private static readonly Geometry PhotoWell = Frozen(new RectangleGeometry(new Rect(5.2, 8.3, 21.6, 15.4), 3, 3));
    private static readonly Geometry BackHill = Shape("M 3,24 C 6,17 10,13.6 14,17 C 17,19.3 19,21 23,26 H 3 Z");
    private static readonly Geometry FrontHill = Shape("M 11,25 C 16,22 20.9,15.8 24.3,19.5 L 29,24 V 26 H 11 Z");
    private static readonly Geometry FolderBack = Shape(
        "M 2.5,11 C 2.3,7.2 3.5,5.1 7.3,4.8 L 11,4.5 C 14.3,4.3 14.6,8.4 17.8,8.2 L 24.3,7.8 " +
        "C 28.3,7.7 29.4,10.3 28.9,13.5 L 27.4,23.2 C 27,26.4 24.6,27.4 21.4,27.5 L 8.7,27.6 " +
        "C 5.4,27.7 4,25.9 3.7,22.5 Z");
    private static readonly Geometry FolderOpening = Shape(
        "M 5,10.9 C 4.9,8.7 5.5,7.4 7.7,7.2 L 11,6.9 C 13.1,6.8 13.8,11 17.1,10.8 L 24.5,10.3 " +
        "C 26.3,10.2 26.9,11.5 26.5,13.8 L 25.3,21 L 6.2,22 Z");
    private static readonly Geometry FolderPaperArea = Frozen(new RectangleGeometry(new Rect(7, 2, 18, 24)));
    private static readonly Geometry FolderFront = Shape(
        "M 6.1,17.1 C 6.6,15.1 8.4,14 10.8,13.8 L 26.1,12.7 C 29.5,12.4 30.5,14.4 29.5,17.3 " +
        "L 27.6,23.4 C 26.9,26.3 25,27.7 22,27.8 L 8.8,28.1 C 5.7,28.2 4.6,26.4 5,23.8 Z");

    public ShelfFilter Category { get => (ShelfFilter)GetValue(CategoryProperty); set => SetValue(CategoryProperty, value); }
    public bool Selected { get => (bool)GetValue(SelectedProperty); set => SetValue(SelectedProperty, value); }
    public bool Hovered { get => (bool)GetValue(HoveredProperty); set => SetValue(HoveredProperty, value); }

    private double HoverMotion => (double)GetValue(HoverMotionProperty);
    private double SelectionTime => (double)GetValue(SelectionTimeProperty);
    internal double Motion =>
        HoverMotion + Math.Max(0, 1 - HoverMotion) * (EaseBetween(SelectionTime, .14, .53) - EaseBetween(SelectionTime, .53, 1));

    private static DependencyProperty MotionProperty(string name, double defaultValue) =>
        DependencyProperty.Register(name, typeof(double), typeof(ShelfCategoryIcon),
            new FrameworkPropertyMetadata(defaultValue, FrameworkPropertyMetadataOptions.AffectsRender));

    private static void HoverChanged(DependencyObject sender, DependencyPropertyChangedEventArgs e)
    {
        var icon = (ShelfCategoryIcon)sender;
        if (!icon.IsVisible || !UiMotion.Enabled)
        {
            icon.BeginAnimation(HoverMotionProperty, null);
            icon.SetValue(HoverMotionProperty, 0d);
            return;
        }

        bool entering = (bool)e.NewValue;
        double from = icon.HoverMotion;
        if (!entering)
        {
            if (from == 0)
            {
                icon.BeginAnimation(HoverMotionProperty, null);
                return;
            }
            icon.BeginAnimation(HoverMotionProperty, new DoubleAnimation(from, 0, Milliseconds(180))
            {
                EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut }
            });
            return;
        }

        var hover = new DoubleAnimationUsingKeyFrames();
        hover.KeyFrames.Add(new LinearDoubleKeyFrame(from, Milliseconds(0)));
        int delay = from < .08 ? 35 : 0;
        if (delay > 0)
            hover.KeyFrames.Add(new DiscreteDoubleKeyFrame(from, Milliseconds(delay)));
        hover.KeyFrames.Add(new EasingDoubleKeyFrame(1.055, Milliseconds(delay + 170), new QuadraticEase { EasingMode = EasingMode.EaseInOut }));
        hover.KeyFrames.Add(new EasingDoubleKeyFrame(1, Milliseconds(delay + 265), new CubicEase { EasingMode = EasingMode.EaseOut }));
        icon.BeginAnimation(HoverMotionProperty, hover);
    }

    private static void SelectionChanged(DependencyObject sender, DependencyPropertyChangedEventArgs e)
    {
        var icon = (ShelfCategoryIcon)sender;
        if (!(bool)e.NewValue || !icon.IsLoaded || !icon.IsVisible || !UiMotion.Enabled)
            return;

        icon.BeginAnimation(SelectionTimeProperty, new DoubleAnimation(0, 1, Milliseconds(320))
        {
            FillBehavior = FillBehavior.Stop
        });
    }

    protected override void OnRender(DrawingContext dc)
    {
        double scale = Math.Min(RenderSize.Width, RenderSize.Height) / 32 * (1 + .08 * HoverMotion);
        double press = -EaseBetween(SelectionTime, 0, .15) + 1.26 * EaseBetween(SelectionTime, .15, .48) -
                       .26 * EaseBetween(SelectionTime, .48, .84);
        double widthScale = scale * (1 - .025 * press);
        double heightScale = scale * (1 + .065 * press);
        dc.PushTransform(new MatrixTransform(widthScale, 0, 0, heightScale,
            RenderSize.Width / 2 - 16 * widthScale, RenderSize.Height / 2 - 16 * heightScale));
        var palette = Selected ? Cyan : Warm;
        double motion = Motion;
        switch (Category)
        {
            case ShelfFilter.All: DrawCards(dc, palette, motion); break;
            case ShelfFilter.Text: DrawBubble(dc, palette, motion); break;
            case ShelfFilter.Links: DrawChain(dc, palette, motion); break;
            case ShelfFilter.Images: DrawPhoto(dc, palette, motion); break;
            case ShelfFilter.Files: DrawFolder(dc, palette, motion); break;
            case ShelfFilter.Other: DrawDots(dc, palette, motion); break;
        }
        dc.Pop();
    }

    private static void DrawCards(DrawingContext dc, Palette p, double motion)
    {
        double front = Follow(motion, .18);
        Pose(dc, 1.25 * motion, -1.15 * motion, 7 * motion, 16, 24);
        dc.DrawGeometry(p.Shade, null, BackCard);
        EndPose(dc);
        Pose(dc, -.5 * front, .3 * front, -3 * front, 16, 24);
        dc.DrawGeometry(p.Main, null, FrontCard);
        Pose(dc, 0, 0, -11);
        Round(dc, p.Detail, 6.2, 13.0, 10.6, 2.5, 1.25);
        Round(dc, p.Detail, 6.5, 18.8, 8.7, 2.5, 1.25);
        EndPose(dc);
        EndPose(dc);
    }

    private static void DrawBubble(DrawingContext dc, Palette p, double motion)
    {
        double secondLine = Follow(motion, .24);
        Pose(dc, 0, -.55 * motion, 0);
        dc.DrawGeometry(p.Main, null, Bubble);
        Round(dc, p.Detail, 8.8 - .6 * motion, 12.5, 13.8 + 1.9 * motion, 2.5, 1.25);
        Round(dc, p.Detail, 8.8, 17.5, 9.5 + 2.8 * secondLine, 2.5, 1.25);
        EndPose(dc);
    }

    private static void DrawChain(DrawingContext dc, Palette p, double motion)
    {
        double front = Follow(motion, .14);
        Pose(dc, .7 * motion, -.6 * motion, 4.2 * motion);
        dc.DrawGeometry(p.Shade, null, Chain);
        EndPose(dc);
        Pose(dc, -.65 * front, .55 * front, 180 - 3.8 * front);
        dc.DrawGeometry(p.Main, null, Chain);
        EndPose(dc);
    }

    private static void DrawPhoto(DrawingContext dc, Palette p, double motion)
    {
        double sun = Follow(motion, .24);
        Pose(dc, 0, 0, -2.5);
        Round(dc, p.Main, 2.7, 5.8, 26.6, 20.6, 4.3);
        dc.PushClip(PhotoWell);
        dc.DrawGeometry(Interior, null, PhotoWell);
        Pose(dc, -.8 * motion, .5 * motion, 0);
        dc.DrawGeometry(p.Shade, null, BackHill);
        EndPose(dc);
        Pose(dc, .85 * Follow(motion, .12), 0, 0);
        dc.DrawGeometry(p.Depth, null, FrontHill);
        EndPose(dc);
        dc.DrawEllipse(p.Main, null, new Point(21.3 + .45 * sun, 13.1 - 2.8 * sun), 2.65, 2.65);
        dc.Pop();
        EndPose(dc);
    }

    private static void DrawFolder(DrawingContext dc, Palette p, double motion)
    {
        double sheet = Follow(motion, .28);
        dc.DrawGeometry(p.Main, null, FolderBack);
        dc.DrawGeometry(Interior, null, FolderOpening);
        dc.PushClip(FolderPaperArea);
        Pose(dc, .45 * sheet, 6 - 13.2 * sheet, -6.5 * sheet, 16, 24);
        Round(dc, Paper, 10, 12.8, 12.6, 12.8, 2);
        Round(dc, Warm.Shade, 12.5, 15.5, 6.2, 1.45, .72);
        Round(dc, Warm.Shade, 12.5, 18.2, 4.3, 1.45, .72);
        EndPose(dc);
        dc.Pop();
        dc.PushTransform(new ScaleTransform(1 + .014 * motion, 1 - .24 * motion, 16, 27));
        dc.DrawGeometry(p.Shade, new Pen(p.Main, 1.45), FolderFront);
        dc.Pop();
    }

    private static void DrawDots(DrawingContext dc, Palette p, double motion)
    {
        double right = Follow(motion, .17);
        double bottom = Follow(motion, .31);
        dc.DrawEllipse(p.Main, null, new Point(8.7 - 2.5 * motion, 8.9 - 2.2 * motion), 4.2, 4.2);
        dc.DrawEllipse(p.Shade, null, new Point(22.7 + 3.2 * right, 15.6 + .2 * right), 3.65, 3.65);
        dc.DrawEllipse(p.Depth, null, new Point(13.3 - 1.1 * bottom, 24 + 2.6 * bottom), 2.8, 2.8);
    }

    private static double Follow(double motion, double delay)
    {
        double t = Math.Max(0, (motion - delay) / (1 - delay));
        return t < 1 ? t * t * (2 - t) : t;
    }

    private static double EaseBetween(double value, double from, double to)
    {
        double t = Math.Clamp((value - from) / (to - from), 0, 1);
        return t * t * (3 - 2 * t);
    }

    private static void Round(DrawingContext dc, Brush brush, double x, double y, double w, double h, double radius) =>
        dc.DrawRoundedRectangle(brush, null, new Rect(x, y, w, h), radius, radius);

    private static void Pose(DrawingContext dc, double x, double y, double angle, double pivotX = 16, double pivotY = 16)
    {
        dc.PushTransform(new TranslateTransform(x, y));
        dc.PushTransform(new RotateTransform(angle, pivotX, pivotY));
    }

    private static void EndPose(DrawingContext dc)
    {
        dc.Pop();
        dc.Pop();
    }

    private static TimeSpan Milliseconds(int value) => TimeSpan.FromMilliseconds(value);
    private static Geometry Shape(string path) => Frozen(Geometry.Parse(path));
    private static Brush Ink(string value) => Frozen(new SolidColorBrush((Color)ColorConverter.ConvertFromString(value)));

    private static T Frozen<T>(T value) where T : Freezable
    {
        value.Freeze();
        return value;
    }

    private sealed class Palette(string main, string shade, string depth, string detail)
    {
        internal Brush Main { get; } = Ink(main);
        internal Brush Shade { get; } = Ink(shade);
        internal Brush Depth { get; } = Ink(depth);
        internal Brush Detail { get; } = Ink(detail);
    }
}
