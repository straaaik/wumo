namespace PixelThumbs;

[Flags]
public enum ClipboardShortcutModifiers { Alt = 1, Control = 2, Shift = 4, Windows = 8 }

public readonly record struct ClipboardShortcut(ClipboardShortcutModifiers Modifiers, int Key)
{
    private const ClipboardShortcutModifiers RequiredModifier = ClipboardShortcutModifiers.Control |
        ClipboardShortcutModifiers.Alt | ClipboardShortcutModifiers.Windows;

    internal bool IsValid => (Modifiers & RequiredModifier) != 0 &&
        (Modifiers & ~(RequiredModifier | ClipboardShortcutModifiers.Shift)) == 0 &&
        Key is >= 0x08 and < 0xff and not (0x10 or 0x11 or 0x12 or 0x1b or 0x5b or 0x5c or >= 0xa0 and <= 0xa5);

    internal string DisplayName()
    {
        var keys = new List<string>(5);
        if (Modifiers.HasFlag(ClipboardShortcutModifiers.Control)) keys.Add("Ctrl");
        if (Modifiers.HasFlag(ClipboardShortcutModifiers.Alt)) keys.Add("Alt");
        if (Modifiers.HasFlag(ClipboardShortcutModifiers.Shift)) keys.Add("Shift");
        if (Modifiers.HasFlag(ClipboardShortcutModifiers.Windows)) keys.Add("Win");
        keys.Add(QuickPreviewKeys.DisplayName(Key));
        return string.Join(" + ", keys);
    }
}
