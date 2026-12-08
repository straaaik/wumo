using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Animation;
using WpfElement = System.Windows.UIElement;

namespace PixelThumbs;

internal static class UiMotion
{
    public static readonly DependencyProperty HoveredProperty = DependencyProperty.RegisterAttached(
        "Hovered", typeof(bool), typeof(UiMotion), new PropertyMetadata(false, HoverChanged));

    public static bool GetHovered(DependencyObject target) => (bool)target.GetValue(HoveredProperty);

    public static void SetHovered(DependencyObject target, bool value) => target.SetValue(HoveredProperty, value);

    internal static bool Enabled => SystemParameters.ClientAreaAnimation && !SystemParameters.HighContrast;

    private static void HoverChanged(DependencyObject target, DependencyPropertyChangedEventArgs e)
    {
        if (target is not WpfElement layer)
            return;

        double from = layer.Opacity;
        double to = (bool)e.NewValue ? 1 : 0;
        layer.SetCurrentValue(WpfElement.OpacityProperty, to);
        layer.BeginAnimation(WpfElement.OpacityProperty,
            Enabled && layer.IsVisible && from != to ? EaseOut(from, to, 150) : null);
    }

    internal static void Enter(FrameworkElement surface, double fromScale, double fromY, int milliseconds,
        System.Windows.Point? origin = null)
    {
        if (!Enabled)
            return;

        var scale = new ScaleTransform();
        var offset = new TranslateTransform();
        var pose = new TransformGroup();
        pose.Children.Add(scale);
        pose.Children.Add(offset);
        surface.RenderTransformOrigin = origin ?? new System.Windows.Point(.5, .5);
        surface.RenderTransform = pose;
        surface.BeginAnimation(UIElement.OpacityProperty, EaseOut(0, 1, milliseconds));
        scale.BeginAnimation(ScaleTransform.ScaleXProperty, EaseOut(fromScale, 1, milliseconds));
        scale.BeginAnimation(ScaleTransform.ScaleYProperty, EaseOut(fromScale, 1, milliseconds));
        offset.BeginAnimation(TranslateTransform.YProperty, EaseOut(fromY, 0, milliseconds));
    }

    internal static DoubleAnimationUsingKeyFrames EaseOut(double from, double to, int milliseconds) =>
        new()
        {
            FillBehavior = FillBehavior.Stop,
            KeyFrames =
            {
                new LinearDoubleKeyFrame(from, KeyTime.FromTimeSpan(TimeSpan.Zero)),
                new SplineDoubleKeyFrame(to, KeyTime.FromTimeSpan(TimeSpan.FromMilliseconds(milliseconds)),
                    new KeySpline(.16, 1, .3, 1))
            }
        };
}
