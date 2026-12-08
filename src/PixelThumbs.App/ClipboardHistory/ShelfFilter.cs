namespace PixelThumbs.ClipboardHistory;

internal enum ShelfFilter { All, Text, Links, Images, Files, Other }

internal static class ShelfFilters
{
    internal const int MaxLinkLength = 65_536;

    internal static ShelfFilter Category(ClipboardItem item) => item.Kind switch
    {
        ClipboardKind.Image => ShelfFilter.Images,
        ClipboardKind.Files => ShelfFilter.Files,
        ClipboardKind.Other => ShelfFilter.Other,
        _ => ClipboardCapture.IsLink(item.Payloads) ? ShelfFilter.Links : ShelfFilter.Text
    };

    internal static bool IsLink(string? value) => IsLink(value.AsSpan());

    internal static bool IsLink(ReadOnlySpan<char> value)
    {
        value = value.Trim();
        return value.Length <= MaxLinkLength && (value.StartsWith("https:", StringComparison.OrdinalIgnoreCase) ||
            value.StartsWith("http:", StringComparison.OrdinalIgnoreCase) ||
            value.StartsWith("mailto:", StringComparison.OrdinalIgnoreCase)) &&
            Uri.TryCreate(value.ToString(), UriKind.Absolute, out var address) && address.IsWellFormedOriginalString();
    }

    internal static bool Matches(ClipboardItem item, ShelfFilter filter, string query) =>
        (filter == ShelfFilter.All || Category(item) == filter) &&
        (query.Length == 0 || Contains(item.Label, query) || item.Paths.Any(path => Contains(path, query)) ||
            Contains(item.TextPreview, query) ||
            item.Kind == ClipboardKind.Text && ClipboardCapture.ContainsText(item.Payloads, query));

    private static bool Contains(string? text, string query) => text?.Contains(query, StringComparison.OrdinalIgnoreCase) == true;
}
