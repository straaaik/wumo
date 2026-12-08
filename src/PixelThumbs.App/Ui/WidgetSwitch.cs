using System.Windows;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using WpfCheckBox = System.Windows.Controls.CheckBox;
using WpfKeyEventArgs = System.Windows.Input.KeyEventArgs;
using WpfMouseEventArgs = System.Windows.Input.MouseEventArgs;
using WpfPoint = System.Windows.Point;
using WpfRect = System.Windows.Rect;

namespace PixelThumbs;

internal sealed class WidgetSwitch : WpfCheckBox
{
    public const double RailHeight = 30;
    public const double ThumbDiameter = RailHeight * 1.1;
    private const double ThumbInset = 2.5;

    private static readonly DependencyProperty ProgressProperty = DependencyProperty.Register(
        "Progress", typeof(double), typeof(WidgetSwitch), new PropertyMetadata(0d, ProgressChanged));

    private readonly TranslateTransform thumbOffset = new();
    private FrameworkElement? track;
    private FrameworkElement? thumb;
    private FrameworkElement? fill;
    private FrameworkElement? onTint;
    private FrameworkElement? offTitle;
    private FrameworkElement? onTitle;
    private double pressX;
    private double pressProgress;
    private bool pointerPressed;
    private bool dragged;

    private double Progress => (double)GetValue(ProgressProperty);
    private double CheckedProgress => IsChecked == true ? 1 : 0;
    private double Travel => track is not null && thumb is not null
        ? Math.Max(0, track.ActualWidth - thumb.ActualWidth - 2 * ThumbInset)
        : 0;

    public override void OnApplyTemplate()
    {
        ReleasePress();
        if (track is not null)
            track.SizeChanged -= PartSizeChanged;
        if (thumb is not null)
            thumb.SizeChanged -= PartSizeChanged;

        base.OnApplyTemplate();
        track = GetTemplateChild("PART_Track") as FrameworkElement;
        thumb = GetTemplateChild("PART_Thumb") as FrameworkElement;
        fill = GetTemplateChild("PART_Fill") as FrameworkElement;
        onTint = GetTemplateChild("PART_OnTint") as FrameworkElement;
        offTitle = GetTemplateChild("PART_OffTitle") as FrameworkElement;
        onTitle = GetTemplateChild("PART_OnTitle") as FrameworkElement;

        if (thumb is not null)
        {
            thumb.RenderTransform = thumbOffset;
            thumb.SizeChanged += PartSizeChanged;
        }
        if (fill is not null)
            fill.Clip = Geometry.Empty;
        if (track is not null)
            track.SizeChanged += PartSizeChanged;
        SetProgress(CheckedProgress);
        DrawProgress(Progress);
    }

    protected override void OnMouseLeftButtonDown(MouseButtonEventArgs e)
    {
        if (e.OriginalSource != thumb || Travel <= 0)
            return;

        Focus();
        if (!CaptureMouse())
            return;

        pointerPressed = true;
        dragged = false;
        pressX = e.GetPosition(this).X;
        pressProgress = Progress;
        SetProgress(pressProgress);
        e.Handled = true;
    }

    protected override void OnMouseMove(WpfMouseEventArgs e)
    {
        if (!pointerPressed)
        {
            base.OnMouseMove(e);
            return;
        }

        SetProgress(DragProgress(e.GetPosition(this).X));
        e.Handled = true;
    }

    protected override void OnMouseLeftButtonUp(MouseButtonEventArgs e)
    {
        if (!pointerPressed)
        {
            base.OnMouseLeftButtonUp(e);
            return;
        }

        var position = e.GetPosition(this);
        double progress = DragProgress(position.X);
        bool toggle = dragged
            ? (progress >= .5) != (IsChecked == true)
            : thumb is not null && new WpfRect(thumb.RenderSize).Contains(e.GetPosition(thumb));
        ReleasePress();
        e.Handled = true;

        if (IsEnabled && toggle)
            OnClick();
        else
            SetProgress(CheckedProgress, settle: true);
    }

    protected override void OnLostMouseCapture(WpfMouseEventArgs e)
    {
        base.OnLostMouseCapture(e);
        if (pointerPressed && !IsMouseCaptured)
        {
            pointerPressed = false;
            SetProgress(CheckedProgress, settle: true);
        }
    }

    protected override void OnPreviewKeyDown(WpfKeyEventArgs e)
    {
        if (pointerPressed && e.Key == Key.Escape)
        {
            ReleasePress();
            SetProgress(CheckedProgress, settle: true);
            e.Handled = true;
            return;
        }

        base.OnPreviewKeyDown(e);
    }

    protected override void OnPropertyChanged(DependencyPropertyChangedEventArgs e)
    {
        base.OnPropertyChanged(e);
        if (e.Property == IsCheckedProperty)
        {
            ReleasePress();
            SetProgress(CheckedProgress, settle: true);
        }
    }

    private void ReleasePress()
    {
        if (!pointerPressed)
            return;

        pointerPressed = false;
        if (IsMouseCaptured)
            ReleaseMouseCapture();
    }

    private double DragProgress(double x)
    {
        double delta = x - pressX;
        dragged |= Math.Abs(delta) >= SystemParameters.MinimumHorizontalDragDistance;
        double travel = Travel;
        return travel > 0 ? Math.Clamp(pressProgress + delta / travel, 0, 1) : CheckedProgress;
    }

    private void PartSizeChanged(object sender, SizeChangedEventArgs e) => DrawProgress(Progress);

    private static void ProgressChanged(DependencyObject target, DependencyPropertyChangedEventArgs e) =>
        ((WidgetSwitch)target).DrawProgress((double)e.NewValue);

    private void SetProgress(double progress, bool settle = false)
    {
        double from = Progress;
        SetValue(ProgressProperty, progress);
        BeginAnimation(ProgressProperty, settle && IsLoaded && UiMotion.Enabled && from != progress
            ? Glide(from, progress)
            : null);
    }

    private void DrawProgress(double progress)
    {
        SetOpacity(onTint, Fade(progress, .015, .42));
        SetOpacity(offTitle, 1 - Fade(progress, .015, .57));
        SetOpacity(onTitle, Fade(progress, .16, .89));

        if (track is not { ActualWidth: > 1, ActualHeight: > 0 } || thumb is not { ActualWidth: > 0, ActualHeight: > 0 } ||
            fill is null)
            return;

        double centerY = track.ActualHeight / 2;
        double radius = thumb.ActualHeight / 2;
        thumbOffset.X = ThumbInset + Travel * progress;
        thumbOffset.Y = centerY - radius;
        double centerX = thumbOffset.X + thumb.ActualWidth / 2;
        fill.Clip = RailContour(track.ActualWidth, centerY, centerX, radius);
    }

    private static Geometry RailContour(double width, double centerY, double thumbX, double thumbRadius)
    {
        const double inset = .5;
        const double join = 3;
        double span = width - 2 * inset;
        double railRadius = Math.Min(RailHeight / 2 - inset, span / 2);
        double pocketRadius = thumbRadius + 1.5;
        var top = new WpfPoint[(int)Math.Ceiling(span / 1.5) + 1];

        for (int i = 0; i < top.Length; i++)
        {
            double x = inset + span * (1 - Math.Cos(Math.PI * i / (top.Length - 1))) / 2;
            double endDistance = Math.Max(0, Math.Abs(x - width / 2) - (span / 2 - railRadius));
            double rail = Math.Sqrt(Math.Max(0, railRadius * railRadius - endDistance * endDistance));
            double offset = x - thumbX;
            double pocketSquared = pocketRadius * pocketRadius - offset * offset;
            double pocket = Math.Sqrt(Math.Max(0, pocketSquared));

            // Blend the capsule and the circle with matching tangents along their join.
            double blend = pocketSquared > 0 ? Math.Max(0, join - Math.Abs(rail - pocket)) : 0;
            double extent = Math.Max(rail, pocket) + blend * blend / (4 * join);
            top[i] = new WpfPoint(x, centerY - extent);
        }

        var contour = new StreamGeometry();
        using (var context = contour.Open())
        {
            context.BeginFigure(top[0], isFilled: true, isClosed: true);
            for (int i = 1; i < top.Length; i++)
                context.LineTo(top[i], isStroked: true, isSmoothJoin: true);
            for (int i = top.Length - 2; i > 0; i--)
                context.LineTo(new WpfPoint(top[i].X, 2 * centerY - top[i].Y), isStroked: true, isSmoothJoin: true);
        }

        contour.Freeze();
        return contour;
    }

    private static double Fade(double progress, double start, double end)
    {
        double t = Math.Clamp((progress - start) / (end - start), 0, 1);
        return t * t * (3 - 2 * t);
    }

    private static void SetOpacity(FrameworkElement? element, double opacity)
    {
        if (element is not null)
            element.Opacity = opacity;
    }

    private static DoubleAnimationUsingKeyFrames Glide(double from, double to)
    {
        // The two directions have different travel times in the reference.
        double duration = 110 + (to > from ? 190 : 157) * Math.Abs(to - from);
        return new DoubleAnimationUsingKeyFrames
        {
            FillBehavior = FillBehavior.Stop,
            KeyFrames =
            {
                new LinearDoubleKeyFrame(from, KeyTime.FromTimeSpan(TimeSpan.Zero)),
                new SplineDoubleKeyFrame(to, KeyTime.FromTimeSpan(TimeSpan.FromMilliseconds(duration)),
                    new KeySpline(.34, .39, .57, .93))
            }
        };
    }
}
