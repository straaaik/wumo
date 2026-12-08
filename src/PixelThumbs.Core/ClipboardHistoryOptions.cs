using System.Text.Json.Serialization;

namespace PixelThumbs;

[Flags]
public enum ClipboardKind
{
    Text = 1,
    Image = 2,
    Files = 4,
    Other = 8,
    All = Text | Image | Files | Other
}

[Flags]
public enum ClipboardPrivacyCategory
{
    Text = (int)ClipboardKind.Text,
    Image = (int)ClipboardKind.Image,
    Files = (int)ClipboardKind.Files,
    Other = (int)ClipboardKind.Other,
    Links = 16,
    All = Text | Image | Files | Other | Links
}

public enum ClipboardEdge { Right, Left, Top, Bottom }

// Keep the stored value of Checkmark. The former FileCatch value normalizes to Animation.
public enum ClipboardCopyFeedback { Animation = 0, Checkmark = 2 }

public enum ClipboardMascotSize { Compact, Large, ExtraLarge }

public sealed record ClipboardHistoryOptions
{
    public bool Enabled { get; init; }
    public ClipboardKind Types { get; init; } = ClipboardKind.All;
    public ClipboardEdge Edge { get; init; }
    public ClipboardCopyFeedback CopyFeedback { get; init; }
    public ClipboardMascotSize MascotSize { get; init; } = ClipboardMascotSize.Large;
    public string? Monitor { get; init; }
    public int ExpireHours { get; init; }
    public bool KeepBetweenSessions { get; init; }
    public bool AnonymousEnabled { get; init; }
    public ClipboardPrivacyCategory AnonymousCategories { get; init; } = ClipboardPrivacyCategory.All;
    public ClipboardShortcut? AnonymousShortcut { get; init; }

    [JsonPropertyName("AnonymousCategory"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
    public ClipboardKind? LegacyAnonymousCategory { get; init; }

    internal ClipboardPrivacyCategory AnonymousExclusions => AnonymousEnabled ? AnonymousCategories : 0;

    internal ClipboardKind CaptureTypes
    {
        get
        {
            const ClipboardPrivacyCategory textAndLinks = ClipboardPrivacyCategory.Text | ClipboardPrivacyCategory.Links;
            var exclusions = AnonymousExclusions;
            var excludedTypes = (ClipboardKind)(exclusions & ~textAndLinks);
            // Text and links share the same clipboard formats and are distinguished by their content.
            if ((exclusions & textAndLinks) == textAndLinks)
                excludedTypes |= ClipboardKind.Text;
            return Types & ~excludedTypes;
        }
    }

    internal bool AllowsTextCapture(bool isLink) => (CaptureTypes & ClipboardKind.Text) != 0 &&
        (AnonymousExclusions & (isLink ? ClipboardPrivacyCategory.Links : ClipboardPrivacyCategory.Text)) == 0;

    public ClipboardHistoryOptions Normalize() => this with
    {
        Types = Types & ClipboardKind.All,
        Edge = Enum.IsDefined(Edge) ? Edge : ClipboardEdge.Right,
        CopyFeedback = Enum.IsDefined(CopyFeedback) ? CopyFeedback : ClipboardCopyFeedback.Animation,
        MascotSize = Enum.IsDefined(MascotSize) ? MascotSize : ClipboardMascotSize.Large,
        Monitor = Monitor is { Length: > 0 and <= 128 } ? Monitor : null,
        ExpireHours = ExpireHours is 1 or 6 or 24 or 168 ? ExpireHours : 0,
        AnonymousCategories = LegacyAnonymousCategory switch
        {
            null when (AnonymousCategories & ~ClipboardPrivacyCategory.All) == 0 => AnonymousCategories,
            ClipboardKind.Text => ClipboardPrivacyCategory.Text | ClipboardPrivacyCategory.Links,
            ClipboardKind category when category is ClipboardKind.Image or ClipboardKind.Files or ClipboardKind.Other =>
                (ClipboardPrivacyCategory)category,
            _ => ClipboardPrivacyCategory.All
        },
        LegacyAnonymousCategory = null,
        AnonymousShortcut = AnonymousShortcut is { IsValid: true } shortcut ? shortcut : null
    };
}
