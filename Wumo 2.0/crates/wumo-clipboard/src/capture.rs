//! Выбор представлений одной передачи до запроса байтов в системном адаптере.
use crate::history::{Category, Policy, SourcePermission};
use crate::wsc1::{Format, Kind};

pub const FORMAT_LIMIT: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Paths,
    Descriptor,
    AnsiDescriptor,
    Contents,
    Bitmap,
    Dib,
    Encoded,
    Png,
    Unicode,
    Text,
    Rich,
    Url,
    Other,
    Metadata,
    Block,
}

impl Role {
    fn classify(format: Format<'_>) -> Self {
        match format {
            Format::Standard(15) => Self::Paths,
            Format::Standard(2) => Self::Bitmap,
            Format::Standard(8 | 17) => Self::Dib,
            Format::Standard(6) => Self::Encoded,
            Format::Standard(13) => Self::Unicode,
            Format::Standard(1 | 7) => Self::Text,
            Format::Standard(4 | 10 | 11 | 12 | 14 | 16) => Self::Other,
            Format::Standard(_) => Self::Metadata,
            Format::Named(name) => {
                let is = |other: &str| name.eq_ignore_ascii_case(other);
                if is("ExcludeClipboardContentFromMonitor") {
                    return Self::Block;
                }
                if is("FileGroupDescriptorW") {
                    return Self::Descriptor;
                }
                if is("FileGroupDescriptor") {
                    return Self::AnsiDescriptor;
                }
                if is("FileContents") {
                    return Self::Contents;
                }
                if is("PNG") {
                    return Self::Png;
                }
                if is("HTML Format") || is("Rich Text Format") {
                    return Self::Rich;
                }
                if is("UniformResourceLocatorW") {
                    return Self::Url;
                }
                if [
                    "JFIF",
                    "GIF",
                    "WebP",
                    "image/png",
                    "image/jpeg",
                    "image/webp",
                ]
                .into_iter()
                .any(is)
                {
                    return Self::Encoded;
                }
                if name.is_empty()
                    || name.contains('\0')
                    || [
                        "DataObject",
                        "Ole Private Data",
                        "Preferred DropEffect",
                        "Performed DropEffect",
                        "Logical Performed DropEffect",
                        "Paste Succeeded",
                        "DropDescription",
                        "DragImageBits",
                        "DragContext",
                        "DragSourceHelperFlags",
                        "InShellDragLoop",
                        "CanIncludeInClipboardHistory",
                        "CanUploadToCloudClipboard",
                    ]
                    .into_iter()
                    .any(is)
                {
                    return Self::Metadata;
                }
                Self::Other
            }
        }
    }

    fn kind(self) -> Kind {
        match self {
            Self::Paths | Self::Descriptor | Self::AnsiDescriptor | Self::Contents => Kind::Files,
            Self::Bitmap | Self::Dib | Self::Png | Self::Encoded => Kind::Image,
            Self::Unicode | Self::Text | Self::Rich | Self::Url => Kind::Text,
            _ => Kind::Other,
        }
    }
    fn priority(self) -> u8 {
        match self {
            Self::Unicode | Self::Png | Self::Descriptor => 0,
            Self::Dib | Self::Rich | Self::AnsiDescriptor => 1,
            Self::Url => 2,
            _ => 3,
        }
    }
}

pub struct Plan<'a> {
    pub kind: Kind,
    pub incomplete: bool,
    pub paths: bool,
    pub virtual_files: bool,
    representations: Vec<(Format<'a>, Role)>,
}

impl<'a> Plan<'a> {
    /// Флаги запрета источника запрашиваются отдельно, до перечисления.
    /// Они могут отсутствовать в первых 128 предложенных форматах.
    pub fn from_formats(
        policy: Policy,
        permission: SourcePermission,
        source: impl IntoIterator<Item = Format<'a>>,
    ) -> Option<Self> {
        if !policy.enabled || permission != SourcePermission::Allowed {
            return None;
        }
        let mut representations: Vec<_> = source
            .into_iter()
            .take(FORMAT_LIMIT)
            .map(|f| (f, Role::classify(f)))
            .collect();
        let incomplete = representations.len() == FORMAT_LIMIT;
        if representations.is_empty()
            || incomplete && policy.exclusions != 0
            || representations.iter().any(|(_, role)| *role == Role::Block)
        {
            return None;
        }
        let has = |kind| representations.iter().any(|(_, role)| role.kind() == kind);
        let kind = [Kind::Files, Kind::Image, Kind::Text, Kind::Other]
            .into_iter()
            .find(|&k| has(k))?;
        let allowed = |category| policy.allows(Some(category), permission);
        let can_read = match kind {
            Kind::Files => allowed(Category::Files),
            Kind::Image => allowed(Category::Images),
            Kind::Text => allowed(Category::Text) || allowed(Category::Links),
            Kind::Other => allowed(Category::Other),
        };
        if !can_read {
            return None;
        }
        let paths = representations.iter().any(|(_, r)| *r == Role::Paths);
        let virtual_files = representations
            .iter()
            .any(|(_, r)| matches!(r, Role::Descriptor | Role::AnsiDescriptor | Role::Contents));
        representations.sort_by_key(|(_, role)| role.priority());
        Some(Self {
            kind,
            incomplete,
            paths,
            virtual_files,
            representations,
        })
    }

    /// CF_HDROP обрабатывается отдельно до вызова. FileContents читается по
    /// индексу в virtual_files. DIBV5 можно запрашивать при неудаче чтения DIB.
    pub fn visit(&self, physical_files: bool, mut accept: impl FnMut(Format<'a>) -> bool) {
        let mut have_dib = false;
        for &(format, role) in &self.representations {
            if matches!(
                role,
                Role::Paths | Role::Contents | Role::Bitmap | Role::Metadata | Role::Block
            ) || role == Role::Dib && have_dib
                || physical_files
                    && matches!(format, Format::Named(_))
                    && !matches!(role.kind(), Kind::Text | Kind::Image)
            {
                continue;
            }
            if accept(format) && role == Role::Dib {
                have_dib = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Format::{Named as Name, Standard as Id};
    const ON: Policy = Policy {
        enabled: true,
        types: 15,
        keep: false,
        exclusions: 0,
    };
    const YES: SourcePermission = SourcePermission::Allowed;

    #[test]
    fn enumeration_is_bounded_even_for_unending_source() {
        for count in [127, 128, 129, usize::MAX] {
            let mut visited = 0;
            let source = std::iter::repeat_n(Id(13), count).inspect(|_| visited += 1);
            let plan = Plan::from_formats(ON, YES, source).unwrap();
            assert_eq!(visited, count.min(128));
            assert_eq!(plan.incomplete, count >= 128);
        }
        let blocked = std::iter::from_fn(|| -> Option<Format<'static>> { panic!() });
        assert!(Plan::from_formats(ON, SourcePermission::Excluded, blocked).is_none());
        assert!(
            Plan::from_formats(ON, YES, [Name("excludeclipboardcontentfrommonitor")]).is_none()
        );
        assert!(
            Plan::from_formats(
                Policy {
                    exclusions: 16,
                    ..ON
                },
                YES,
                [Id(13); 128]
            )
            .is_none()
        );
    }

    #[test]
    fn order_deduplicates_only_successful_dib_and_excludes_metadata() {
        let plan = Plan::from_formats(
            ON,
            YES,
            [
                Name("Preferred DropEffect"),
                Id(1),
                Id(8),
                Name("PNG"),
                Id(17),
                Id(13),
                Name("HTML Format"),
                Name("UniformResourceLocatorW"),
                Id(16),
            ],
        )
        .unwrap();
        assert!(plan.kind == Kind::Image);
        for fail in [false, true] {
            let mut selected = vec![];
            plan.visit(false, |f| {
                selected.push(f);
                !fail
            });
            let mut expected = vec![
                Name("PNG"),
                Id(13),
                Id(8),
                Name("HTML Format"),
                Name("UniformResourceLocatorW"),
                Id(1),
                Id(16),
            ];
            if fail {
                expected.insert(3, Id(17));
            }
            assert!(selected == expected);
        }
    }

    #[test]
    fn physical_paths_suppress_duplicate_virtual_files_and_private_metadata() {
        let formats = [
            Name("custom"),
            Name("FileGroupDescriptorW"),
            Name("FileContents"),
            Id(15),
            Id(13),
            Name("GIF"),
        ];
        let plan = Plan::from_formats(ON, YES, formats).unwrap();
        assert!(plan.kind == Kind::Files && plan.paths && plan.virtual_files);
        assert!(
            Plan::from_formats(
                Policy {
                    exclusions: 4,
                    ..ON
                },
                YES,
                formats
            )
            .is_none()
        );
        let mut parts = vec![];
        plan.visit(true, |f| {
            parts.push(f);
            true
        });
        assert!(parts == [Id(13), Name("GIF")]);
        parts.clear();
        plan.visit(false, |f| {
            parts.push(f);
            true
        });
        assert!(
            parts
                == [
                    Name("FileGroupDescriptorW"),
                    Id(13),
                    Name("custom"),
                    Name("GIF")
                ]
        );
    }
}
