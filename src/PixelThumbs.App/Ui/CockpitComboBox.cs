using System.Windows;
using System.Windows.Controls.Primitives;

namespace PixelThumbs;

internal sealed class CockpitComboBox : System.Windows.Controls.ComboBox
{
    protected override void OnDropDownOpened(EventArgs e)
    {
        base.OnDropDownOpened(e);
        if (GetTemplateChild("PART_Popup") is Popup { Child: FrameworkElement surface })
            UiMotion.Enter(surface, .98, 3, 120);
    }
}
