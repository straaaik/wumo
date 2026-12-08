using System.Diagnostics;
using System.Windows;
using System.Windows.Controls.Primitives;
using System.Windows.Media;
using Border = System.Windows.Controls.Border;
using Brush = System.Windows.Media.Brush;
using Pen = System.Windows.Media.Pen;

namespace PixelThumbs.ClipboardHistory;

internal sealed class ShelfCategoryPanel : UniformGrid
{
    public const double EmphasizedScale = 1.3;
    private const double RailHeight = 36;
    private const double RailRadius = 4;
    private const double MaxSelectionSize = 44;
    private const double SelectionOverhang = 2;
    private const double SelectionRadius = 12;

    public static readonly DependencyProperty BorderBrushProperty = Border.BorderBrushProperty.AddOwner(
        typeof(ShelfCategoryPanel), new FrameworkPropertyMetadata(null, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty SelectionFillProperty = DependencyProperty.Register(
        nameof(SelectionFill), typeof(Brush), typeof(ShelfCategoryPanel),
        new FrameworkPropertyMetadata(null, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty SelectionStrokeProperty = DependencyProperty.Register(
        nameof(SelectionStroke), typeof(Brush), typeof(ShelfCategoryPanel),
        new FrameworkPropertyMetadata(null, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty SelectedIndexProperty = DependencyProperty.Register(
        nameof(SelectedIndex), typeof(int), typeof(ShelfCategoryPanel),
        new PropertyMetadata(-1, (target, e) => ((ShelfCategoryPanel)target).MoveSelection((int)e.OldValue)));

    public static readonly DependencyProperty ScaleTargetProperty = DependencyProperty.RegisterAttached(
        "ScaleTarget", typeof(double), typeof(ShelfCategoryPanel), new PropertyMetadata(1d, ScaleTargetChanged));

    public static readonly DependencyProperty ButtonScaleProperty = DependencyProperty.RegisterAttached(
        "ButtonScale", typeof(double), typeof(ShelfCategoryPanel), new PropertyMetadata(1d));

    private (double Position, double Velocity) selection = (-1, 0), selectionStart;
    private long springStarted;

    public ShelfCategoryPanel()
    {
        IsVisibleChanged += (_, _) => { if (!IsVisible) SettleSelection(); };
    }

    public Brush? BorderBrush { get => (Brush?)GetValue(BorderBrushProperty); set => SetValue(BorderBrushProperty, value); }
    public Brush? SelectionFill { get => (Brush?)GetValue(SelectionFillProperty); set => SetValue(SelectionFillProperty, value); }
    public Brush? SelectionStroke { get => (Brush?)GetValue(SelectionStrokeProperty); set => SetValue(SelectionStrokeProperty, value); }
    public int SelectedIndex { get => (int)GetValue(SelectedIndexProperty); set => SetValue(SelectedIndexProperty, value); }
    public static double GetScaleTarget(UIElement item) => (double)item.GetValue(ScaleTargetProperty);
    public static void SetScaleTarget(UIElement item, double value) => item.SetValue(ScaleTargetProperty, value);
    public static double GetButtonScale(UIElement item) => (double)item.GetValue(ButtonScaleProperty);

    private static void ScaleTargetChanged(DependencyObject target, DependencyPropertyChangedEventArgs e)
    {
        var item = (UIElement)target;
        double from = GetButtonScale(item);
        double to = (double)e.NewValue;
        item.SetValue(ButtonScaleProperty, to);
        item.BeginAnimation(ButtonScaleProperty,
            UiMotion.Enabled && item.IsVisible && from != to ? UiMotion.EaseOut(from, to, 150) : null);
    }

    private void MoveSelection(int previousIndex)
    {
        if (!IsVisible || !UiMotion.Enabled || previousIndex < 0 || SelectedIndex < 0)
        {
            SettleSelection();
            return;
        }

        selectionStart = selection;
        if (springStarted == 0)
            CompositionTarget.Rendering += RenderSelection;
        springStarted = Stopwatch.GetTimestamp();
    }

    private void RenderSelection(object? sender, EventArgs e)
    {
        selection = ShelfMotion.SelectionSpring(selectionStart.Position, selectionStart.Velocity, SelectedIndex,
            Stopwatch.GetElapsedTime(springStarted).TotalSeconds);
        if (!UiMotion.Enabled || (Math.Abs(selection.Position - SelectedIndex) < .005 && Math.Abs(selection.Velocity) < .1))
        {
            SettleSelection();
            return;
        }

        InvalidateVisual();
    }

    private void SettleSelection()
    {
        if (springStarted != 0)
        {
            CompositionTarget.Rendering -= RenderSelection;
            springStarted = 0;
        }
        selection = (SelectedIndex, 0);
        InvalidateVisual();
    }

    protected override void OnRender(DrawingContext dc)
    {
        int count = InternalChildren.Count;
        double width = RenderSize.Width;
        double height = RenderSize.Height;
        if (count == 0 || width <= 1 || height <= 1)
            return;

        double cellWidth = width / count;
        double selectionSize = Math.Min(MaxSelectionSize, Math.Min(height - 1, cellWidth + 2 * SelectionOverhang));
        double railHeight = Math.Min(RailHeight, Math.Max(selectionSize - 6, 1));
        Geometry rail = new RectangleGeometry(new Rect(.5, (height - railHeight) / 2, width - 1, railHeight),
            RailRadius, RailRadius);
        RectangleGeometry? marker = null;
        if (SelectedIndex >= 0 && SelectedIndex < count)
        {
            double inset = cellWidth / 2 - SelectionOverhang;
            double center = Math.Clamp((selection.Position + .5) * cellWidth, inset, width - inset);
            double radius = Math.Min(SelectionRadius, selectionSize / 3);
            marker = new RectangleGeometry(new Rect(center - selectionSize / 2, (height - selectionSize) / 2,
                selectionSize, selectionSize), radius, radius);
            rail = new CombinedGeometry(GeometryCombineMode.Union, rail, marker);
        }

        rail.Freeze();
        dc.DrawGeometry(Background, BorderBrush is { } brush ? new Pen(brush, 1) : null, rail);
        if (marker is not null)
            dc.DrawGeometry(SelectionFill, SelectionStroke is { } stroke ? new Pen(stroke, 1) : null, marker);
    }
}
