using System.Windows;
using Panel = System.Windows.Controls.Panel;
using Size = System.Windows.Size;

namespace PixelThumbs.ClipboardHistory;

internal sealed class ShelfCategoryPanel : Panel
{
    internal const double CompactHeight = 40;
    internal const double ExpandedHeight = 56;

    public static readonly DependencyProperty ExpansionProperty = DependencyProperty.RegisterAttached(
        "Expansion", typeof(double), typeof(ShelfCategoryPanel), new FrameworkPropertyMetadata(0d,
            FrameworkPropertyMetadataOptions.AffectsParentMeasure | FrameworkPropertyMetadataOptions.AffectsParentArrange));

    public static double GetExpansion(UIElement item) => (double)item.GetValue(ExpansionProperty);

    public static void SetExpansion(UIElement item, double value) => item.SetValue(ExpansionProperty, value);

    protected override Size MeasureOverride(Size availableSize)
    {
        var size = new Size(double.IsInfinity(availableSize.Width) ? 256 : availableSize.Width, ExpandedHeight);
        LayoutButtons(size, arrange: false);
        return size;
    }

    protected override Size ArrangeOverride(Size finalSize)
    {
        LayoutButtons(finalSize, arrange: true);
        return finalSize;
    }

    private void LayoutButtons(Size size, bool arrange)
    {
        int count = InternalChildren.Count;
        if (count == 0)
            return;

        double selectedWidth = Math.Min(88, size.Width / 2);
        double compactWidth = count == 1 ? size.Width : (size.Width - selectedWidth) / (count - 1);
        double extraWidth = size.Width - count * compactWidth;
        double totalExpansion = InternalChildren.Cast<UIElement>().Sum(GetExpansion);
        double x = 0;
        foreach (UIElement item in InternalChildren)
        {
            double expansion = GetExpansion(item);
            double share = totalExpansion > 0 ? expansion / totalExpansion : 1d / count;
            double width = compactWidth + extraWidth * share;
            double height = CompactHeight + (ExpandedHeight - CompactHeight) * expansion;
            if (arrange)
                item.Arrange(new Rect(x, size.Height - height, width, height));
            else
                item.Measure(new Size(width, height));
            x += width;
        }
    }
}
