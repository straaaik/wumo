//! Форматы моделей и совместимость данных без доступа к ОС.
#![forbid(unsafe_code)]

pub mod ipc;
pub mod privacy;

pub const STL_LIMIT: u64 = 512 << 20;
pub const MESH_LIMIT: u64 = 128 << 20;
pub const INPUT_LIMIT: u64 = 192 << 20;
pub const GCODE_SCAN: usize = 1 << 20;

/// Форматы, для которых в процесс просмотра уже встроен декодер.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MeshFormat {
    Stl,
    Obj,
    Ply,
    Glb,
    Gltf,
    ThreeMf,
    Fusion,
    FusionAssembly,
    FreeCad,
    GCode,
    SolidPart,
    SolidAssembly,
}

impl MeshFormat {
    pub fn extension(self) -> &'static [u8] {
        match self {
            Self::Stl => b".stl",
            Self::Obj => b".obj",
            Self::Ply => b".ply",
            Self::Glb => b".glb",
            Self::Gltf => b".gltf",
            Self::ThreeMf => b".3mf",
            Self::Fusion => b".f3d",
            Self::FusionAssembly => b".f3z",
            Self::FreeCad => b".fcstd",
            Self::GCode => b".gcode",
            Self::SolidPart => b".sldprt",
            Self::SolidAssembly => b".sldasm",
        }
    }

    pub fn from_suffix(suffix: &[u8]) -> Option<Self> {
        [
            Self::Stl,
            Self::Obj,
            Self::Ply,
            Self::Glb,
            Self::Gltf,
            Self::ThreeMf,
            Self::Fusion,
            Self::FusionAssembly,
            Self::FreeCad,
            Self::GCode,
            Self::SolidPart,
            Self::SolidAssembly,
        ]
        .into_iter()
        .find(|f| f.extension()[1..].eq_ignore_ascii_case(suffix))
    }

    /// Суффикс без точки. Отсутствие внешнего декодера отличается от
    /// неизвестного типа запроса и отсутствия картинки в самом файле.
    pub fn for_input(suffix: &[u8], bytes: u64) -> Result<Self, ipc::RenderError> {
        if let Some(format) = Self::from_suffix(suffix) {
            return if bytes <= format.limit() {
                Ok(format)
            } else {
                Err(ipc::RenderError::Limit)
            };
        }
        if FORMATS.iter().any(|f| {
            f.source == Source::F3d && f.extension.as_bytes()[1..].eq_ignore_ascii_case(suffix)
        }) {
            return Err(if bytes > INPUT_LIMIT {
                ipc::RenderError::Limit
            } else {
                ipc::RenderError::F3dUnavailable
            });
        }
        Err(ipc::RenderError::BadFrame)
    }

    pub fn image_only(self) -> bool {
        matches!(
            self,
            Self::Fusion
                | Self::FusionAssembly
                | Self::FreeCad
                | Self::GCode
                | Self::SolidPart
                | Self::SolidAssembly
        )
    }

    pub fn limit(self) -> u64 {
        match self {
            Self::Stl => STL_LIMIT,
            Self::Gltf => GLTF_JSON_LIMIT,
            Self::ThreeMf => INPUT_LIMIT,
            format if format.image_only() => INPUT_LIMIT,
            _ => MESH_LIMIT,
        }
    }
}
pub const GLTF_JSON_LIMIT: u64 = 24 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Mesh,
    MeshOrPreview,
    F3d,
    Embedded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub extension: &'static str,
    pub label: &'static str,
    pub source: Source,
}

impl Format {
    const fn new(extension: &'static str, label: &'static str, source: Source) -> Self {
        Self {
            extension,
            label,
            source,
        }
    }

    pub fn input_limit(self) -> u64 {
        if self.extension == ".stl" {
            STL_LIMIT
        } else {
            192 << 20
        }
    }

    pub fn matches(self, query: &str) -> bool {
        let query = query.trim().to_ascii_lowercase();
        self.extension.contains(&query) || self.label.to_ascii_lowercase().contains(&query)
    }
}

/// Порядок и подписи соответствуют FormatCatalog 1.1.0.
pub const FORMATS: [Format; 17] = [
    Format::new(".stl", "STL", Source::Mesh),
    Format::new(".3mf", "3MF", Source::MeshOrPreview),
    Format::new(".obj", "Wavefront OBJ", Source::Mesh),
    Format::new(".ply", "PLY", Source::Mesh),
    Format::new(".f3d", "Fusion", Source::Embedded),
    Format::new(".f3z", "Fusion Assembly", Source::Embedded),
    Format::new(".step", "STEP", Source::F3d),
    Format::new(".stp", "STP", Source::F3d),
    Format::new(".iges", "IGES", Source::F3d),
    Format::new(".igs", "IGS", Source::F3d),
    Format::new(".glb", "glTF Binary", Source::Mesh),
    Format::new(".gltf", "glTF", Source::Mesh),
    Format::new(".fbx", "FBX", Source::F3d),
    Format::new(".fcstd", "FreeCAD", Source::Embedded),
    Format::new(".gcode", "G-code", Source::Embedded),
    Format::new(".sldprt", "SolidWorks Part", Source::Embedded),
    Format::new(".sldasm", "SolidWorks Assembly", Source::Embedded),
];

/// Принимает только расширение с точкой, как WorkerClient 1.x.
pub fn lookup(extension: &str) -> Option<Format> {
    FORMATS
        .iter()
        .copied()
        .find(|f| f.extension.eq_ignore_ascii_case(extension))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_unique_extensions_in_both_cases() {
        for (i, format) in FORMATS.iter().enumerate() {
            assert_eq!(lookup(format.extension), Some(*format));
            assert_eq!(lookup(&format.extension.to_uppercase()), Some(*format));
            assert!(
                FORMATS[..i]
                    .iter()
                    .all(|other| other.extension != format.extension)
            );
        }
    }

    #[test]
    fn rejects_partial_names_paths_and_unknown_extensions() {
        for value in [
            "",
            ".",
            "stl",
            ".st",
            "деталь.stl",
            ".stl ",
            ".stl\0",
            ".exe",
            ".gco",
        ] {
            assert_eq!(lookup(value), None);
        }
    }

    #[test]
    fn routes_fusion_to_preview_and_only_five_formats_to_f3d() {
        let external: Vec<_> = FORMATS
            .iter()
            .filter(|f| f.source == Source::F3d)
            .map(|f| f.extension)
            .collect();
        assert_eq!(external, [".step", ".stp", ".iges", ".igs", ".fbx"]);
        assert_eq!(lookup(".F3D").unwrap().source, Source::Embedded);
        assert_eq!(lookup(".3mF").unwrap().source, Source::MeshOrPreview);
    }

    #[test]
    fn filter_matches_labels_and_extensions() {
        assert_eq!(
            FORMATS.iter().filter(|f| f.matches(" SolidWORKS ")).count(),
            2
        );
        assert!(lookup(".obj").unwrap().matches("wavefront"));
        assert!(lookup(".fcstd").unwrap().matches(".FC"));
        assert!(FORMATS.iter().all(|f| f.matches("")));
    }

    #[test]
    fn only_stl_has_the_larger_budget() {
        for format in FORMATS {
            let mib = if format.extension == ".stl" { 512 } else { 192 };
            assert_eq!(format.input_limit(), mib * 1_048_576);
        }
    }
}
