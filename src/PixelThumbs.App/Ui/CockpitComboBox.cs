using System.Windows;
using System.Windows.Controls.Primitives;

namespace PixelThumbs;

internal sealed class CockpitComboBox : System.Windows.Controls.ComboBox
{
    protected override void OnDropDownOpened(EventArgs e)
    {
        base.OnDropDownOpened(e);
        if (UiMotion.Enabled && GetTemplateChild("PART_Popup") is Popup { Child: FrameworkElement surface, IsOpen: true } &&
            PresentationSource.FromVisual(surface) is not null && PresentationSource.FromVisual(this) is not null)
        {
            double anchorY = surface.PointToScreen(new System.Windows.Point()).Y < PointToScreen(new System.Windows.Point()).Y ? 1 : 0;
            UiMotion.Enter(surface, .98, 0, 150, new System.Windows.Point(0, anchorY));
        }
    }
}
