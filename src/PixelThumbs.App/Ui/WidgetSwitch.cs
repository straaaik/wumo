using System.Windows;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using WpfBorder = System.Windows.Controls.Border;
using WpfCheckBox = System.Windows.Controls.CheckBox;
using WpfKeyEventArgs = System.Windows.Input.KeyEventArgs;
using WpfMouseEventArgs = System.Windows.Input.MouseEventArgs;
using WpfRect = System.Windows.Rect;

namespace PixelThumbs;

internal sealed class WidgetSwitch : WpfCheckBox
{
    private static readonly DependencyProperty ProgressProperty = DependencyProperty.Register(
        "Progress", typeof(double), typeof(WidgetSwitch), new PropertyMetadata(0d, ProgressChanged));

    private readonly TranslateTransform thumbOffset = new();
    private FrameworkElement? track;
    private FrameworkElement? thumb;
    private VisualBrush? refraction;
    private FrameworkElement? onTint;
    private FrameworkElement? offTitle;
    private FrameworkElement? onTitle;
    private FrameworkElement? offIcon;
    private FrameworkElement? onIcon;
    private double pressX;
    private double pressProgress;
    private bool pointerPressed;
    private bool dragged;

    private double Progress => (double)GetValue(ProgressProperty);
    private double CheckedProgress => IsChecked == true ? 1 : 0;
    private double Travel => track is not null && thumb is not null
        ? Math.Max(0, track.ActualWidth - thumb.ActualWidth - thumb.Margin.Left - thumb.Margin.Right)
        : 0;

    public override void OnApplyTemplate()
    {
        ReleasePress();
        if (track is not null)
            track.SizeChanged -= TrackSizeChanged;

        base.OnApplyTemplate();
        track = GetTemplateChild("PART_Track") as FrameworkElement;
        thumb = GetTemplateChild("PART_Thumb") as FrameworkElement;
        onTint = GetTemplateChild("PART_OnTint") as FrameworkElement;
        offTitle = GetTemplateChild("PART_OffTitle") as FrameworkElement;
        onTitle = GetTemplateChild("PART_OnTitle") as FrameworkElement;
        offIcon = GetTemplateChild("PART_OffIcon") as FrameworkElement;
        onIcon = GetTemplateChild("PART_OnIcon") as FrameworkElement;
        refraction = null;
        if (GetTemplateChild("PART_Lens") is WpfBorder lens && GetTemplateChild("PART_Scene") is Visual scene)
        {
            refraction = new VisualBrush(scene) { ViewboxUnits = BrushMappingMode.Absolute };
            lens.Background = refraction;
        }

        if (thumb is not null)
            thumb.RenderTransform = thumbOffset;
        if (track is not null)
            track.SizeChanged += TrackSizeChanged;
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
        bool toggle = dragged ? (progress >= .5) != (IsChecked == true) : new WpfRect(RenderSize).Contains(position);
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

    private void TrackSizeChanged(object sender, SizeChangedEventArgs e) => DrawProgress(Progress);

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
        double x = Travel * progress;
        thumbOffset.X = x;
        SetOpacity(onTint, Fade(progress, .06, .69));
        SetOpacity(offTitle, 1 - Fade(progress, .03, .59));
        SetOpacity(onTitle, Fade(progress, .13, .86));
        double iconMix = Fade(progress, .23, .79);
        SetOpacity(offIcon, 1 - iconMix);
        SetOpacity(onIcon, iconMix);

        if (refraction is not null && thumb is { ActualWidth: > 0, ActualHeight: > 0 } && track is not null)
        {
            // Sample the rail under the lens and slightly enlarge the section it covers.
            const double lensZoom = 1.16;
            double width = thumb.ActualWidth / lensZoom;
            double height = thumb.ActualHeight / lensZoom;
            double centerX = x + thumb.Margin.Left + thumb.ActualWidth / 2;
            refraction.Viewbox = new WpfRect(centerX - width / 2, (track.ActualHeight - height) / 2, width, height);
        }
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

    private static DoubleAnimationUsingKeyFrames Glide(double from, double to) => new()
    {
        FillBehavior = FillBehavior.Stop,
        KeyFrames =
        {
            new LinearDoubleKeyFrame(from, KeyTime.FromTimeSpan(TimeSpan.Zero)),
            // The curve follows the lens positions sampled from the 60 FPS reference.
            new SplineDoubleKeyFrame(to, KeyTime.FromTimeSpan(TimeSpan.FromMilliseconds(120 + 160 * Math.Abs(to - from))),
                new KeySpline(.34, .39, .57, .93))
        }
    };
}
