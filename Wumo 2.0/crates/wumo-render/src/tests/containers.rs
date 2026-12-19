use super::*;
mod limits;
use crate::{
    archive::zip,
    picture::{SCAN, decode, embedded, gcode},
};
use base64::{Engine, engine::general_purpose::STANDARD};

const RELS:&[u8]=br#"<Relationships>
<Relationship Type="suite/3dmodel" Target="/3D/Main%20Part.model"/>
<Relationship Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail" Target="/cover.png"/>
</Relationships>"#;
const ROOT:&[u8]=br#"<model unit="millimeter" xmlns:p="http://schemas.microsoft.com/3dmanufacturing/production/2015/06"><resources>
<object id="1"><components><component objectid="7" p:path="sub/part.model" transform="1 0 0 0 1 0 0 0 1 3 2 0"/></components></object>
</resources><build><item objectid="1"/><item objectid="1" transform="1 0 0 0 1 0 0 0 1 15 0 0"/></build></model>"#;
const PART: &[u8] = br##"<model unit="centimeter"><resources>
<basematerials id="1"><base displaycolor="#ffaa00"/><base displaycolor="#0000ff"/></basematerials>
<object id="7" pid="1" pindex="0"><mesh><vertices>
<vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/>
</vertices><triangles><triangle v1="0" v2="1" v3="2" p3="1"/></triangles></mesh></object>
</resources></model>"##;

fn png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&rgba.repeat((width * height) as usize))
        .unwrap();
    writer.finish().unwrap();
    bytes
}

#[test]
fn three_mf_preference_multipart_units_palette_and_fallback() {
    let archive = |part: &[u8], cover: &[u8]| {
        zip(&[
            ("_rels/.rels", RELS),
            ("3D/Main Part.model", ROOT),
            ("3D/sub/part.model", part),
            ("cover.png", cover),
        ])
    };
    let pic = png(2, 1, [128, 40, 80, 128]);
    let data = archive(PART, &pic);
    let Model::Picture(image) = three_mf::open(&data, true).unwrap() else {
        panic!()
    };
    let pixels = image.draw(32, 0., 1.).unwrap();
    assert_eq!(&pixels[..4], &[0; 4]);
    assert_eq!(&pixels[32 * 16 * 4..32 * 16 * 4 + 4], &[40, 20, 64, 128]);
    let mesh = |model| {
        let Model::Triangles(faces) = model else {
            panic!()
        };
        assert_eq!(faces.len(), 2);
        assert_eq!(
            faces[0].vertices,
            [[3., 2., 0.], [13., 2., 0.], [3., 12., 0.]]
        );
        assert_eq!(faces[1].vertices[0], [18., 2., 0.]);
        assert_eq!(faces[0].color, Some(0xaa7155));
    };
    mesh(three_mf::open(&data, false).unwrap());
    mesh(three_mf::open(&archive(PART, b"not png"), true).unwrap());
    mesh(three_mf::open(&archive(PART, &png(2, 1, [0; 4])), true).unwrap());
    assert!(matches!(
        three_mf::open(&archive(b"bad", &pic), false),
        Ok(Model::Picture(_))
    ));
}

#[test]
fn invalid_components_entity_and_external_targets_do_not_produce_a_frame() {
    let root = std::str::from_utf8(ROOT).unwrap();
    for reference in [
        r#"<component objectid="1"/>"#,
        r#"<component objectid="7" p:path="../../root"/>"#,
        r#"<component objectid="7" p:path="https://example.invalid/a"/>"#,
        r#"<component objectid="1" transform="NaN"/>"#,
    ] {
        let start = root.find("<component ").unwrap();
        let end = root.find("</components>").unwrap();
        let xml = format!("{}{reference}{}", &root[..start], &root[end..]);
        let archive = zip(&[("3D/3dmodel.model", xml.as_bytes())]);
        assert!(three_mf::open(&archive, false).is_err());
    }
    let xml = br#"<!DOCTYPE model [<!ENTITY z SYSTEM "file:///unavailable">]><model>&z;</model>"#;
    let archive = zip(&[("3D/3dmodel.model", xml)]);
    assert!(matches!(
        three_mf::open(&archive, true),
        Err(Error::Invalid)
    ));
}

#[test]
fn selects_canonical_fusion_and_only_a_confirmed_nested_design() {
    let blue = png(2, 2, [0, 0, 255, 255]);
    let red = png(4, 4, [255, 0, 0, 255]);
    let primary = zip(&[
        ("A[Active]/Previews/small.png", &red),
        ("FusionAssetName[Active]/Previews/small.png", &blue),
    ]);
    let pixels = |bytes: &[u8], format| embedded(format, bytes).unwrap().draw(32, 0., 1.).unwrap();
    assert_eq!(
        &pixels(&primary, MeshFormat::Fusion)[..4],
        &[255, 0, 0, 255]
    );
    let nested = zip(&[
        ("main.f3d", &primary),
        ("aux.f3d", b"bad"),
        ("manifest.json", br#"{"root":"main.f3d"}"#),
    ]);
    assert_eq!(
        pixels(&nested, MeshFormat::FusionAssembly),
        pixels(&primary, MeshFormat::Fusion)
    );
    let ambiguous = zip(&[("main.f3d", &primary), ("other.f3d", &primary)]);
    assert!(matches!(
        embedded(MeshFormat::FusionAssembly, &ambiguous),
        Err(Error::NoPreview)
    ));
    let freecad = zip(&[("Thumbnails/thumbnail.png", &red)]);
    assert_eq!(
        &pixels(&freecad, MeshFormat::FreeCad)[..4],
        &[0, 0, 255, 255]
    );
}

#[test]
fn gcode_uses_largest_complete_picture_from_two_separate_windows() {
    let block = |n, color| {
        format!(
            "; thumbnail_PNG begin {n}x{n} 0\r\n; {}\r\n; thumbnail_PNG end\r\n",
            STANDARD.encode(png(n, n, color))
        )
    };
    let small = block(2, [120, 0, 0, 255]);
    let larger = block(4, [0, 50, 0, 255]);
    let biggest = block(8, [0, 0, 250, 255]);
    let mut data = small.clone().into_bytes();
    data.resize(SCAN + 1, b'\n');
    data.extend(biggest.as_bytes());
    data.resize(SCAN * 3, b'\n');
    data.extend(larger.as_bytes());
    data.extend(b"; thumbnail begin 32x32 4\n; ****\n; thumbnail end\n");
    let pixels = gcode(&data).unwrap().draw(32, 0., 1.).unwrap();
    assert_eq!(&pixels[..4], &[0, 50, 0, 255]);
    let clipped = biggest.replace("; thumbnail_PNG end", "");
    assert!(matches!(gcode(clipped.as_bytes()), Err(Error::NoPreview)));
    let mut split = clipped.into_bytes();
    split.resize(SCAN * 3, b'\n');
    split.extend(b"; thumbnail_PNG end\n");
    assert!(gcode(&split).is_err());
}

#[test]
fn rejects_empty_oversized_and_truncated_images() {
    let valid = png(3, 3, [10, 20, 30, 255]);
    for i in 0..valid.len() {
        assert!(decode(&valid[..i]).is_err(), "len={i}");
    }
    assert!(decode(&valid).is_ok());
    assert!(matches!(decode(&png(4097, 1, [255; 4])), Err(Error::Limit)));
    assert!(matches!(
        decode(&vec![0; picture::MAX_IMAGE + 1]),
        Err(Error::Limit)
    ));
    assert!(decode(&[255, 216, 255, 0]).is_err());
}

#[test]
fn compound_solidworks_prioritizes_png_and_recovers_from_bad_preview() {
    use wumo_win::compound::test_document;
    let mut dib = vec![0; 40];
    dib[0] = 40;
    dib[4] = 1;
    dib[8..12].copy_from_slice(&(-1i32).to_le_bytes());
    dib[12] = 1;
    dib[14] = 32;
    dib.extend([30, 40, 50, 0]);
    let preview = png(2, 2, [255, 80, 40, 255]);
    let rgb = |image: &[u8], fallback: &[u8]| {
        let data = test_document(image, fallback);
        let pixels = solid::open(&data).unwrap().draw(32, 0., 1.).unwrap();
        pixels[..4].to_vec()
    };
    assert_eq!(rgb(&preview, &dib), [40, 80, 255, 255]);
    assert_eq!(rgb(&[3; 32], &dib), [30, 40, 50, 255]);
    assert_eq!(rgb(&[], &dib), [30, 40, 50, 255]);
    let mut prefixed = (dib.len() as u32).to_le_bytes().to_vec();
    prefixed.extend(&dib);
    assert_eq!(rgb(&[], &prefixed), [30, 40, 50, 255]);
    assert!(matches!(
        solid::open(&test_document(&[], &[])),
        Err(Error::NoPreview)
    ));
    let mut truncated = test_document(&preview, &dib);
    truncated.truncate(512);
    assert!(solid::open(&truncated).is_err());
}

#[test]
fn solid_preview_uses_valid_png_before_dib_and_checks_size_crc_and_rotation() {
    use std::io::Write;
    let record = |name: &[u8], data: &[u8]| {
        let mut compressor =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        compressor.write_all(data).unwrap();
        let bytes = compressor.finish().unwrap();
        let mut out = vec![20, 0, 6, 0, 8, 0, 0, 3, 0, 0];
        for n in [
            crc32fast::hash(data),
            bytes.len() as u32,
            data.len() as u32,
            name.len() as u32,
        ] {
            out.extend(n.to_le_bytes());
        }
        out.extend(name.iter().map(|b| b.rotate_right(3)));
        out.extend(bytes);
        out
    };
    let mut dib = vec![0; 40];
    dib[0] = 40;
    dib[4] = 1;
    dib[8] = 2;
    dib[12] = 1;
    dib[14] = 24;
    dib.extend([10, 20, 30, 0, 90, 80, 70, 0]);
    let mut model = record(b"Preview", &dib);
    model.resize(128, 0);
    let pixels = |bytes: &[u8]| solid::open(bytes).unwrap().draw(32, 0., 1.).unwrap();
    let view = pixels(&model);
    assert_eq!(&view[64..68], &[90, 80, 70, 255]);
    assert_eq!(&view[4032..4036], &[10, 20, 30, 255]);
    let mut pic = record(b"PreviewPNG", &png(3, 3, [254, 50, 5, 255]));
    for i in 0..pic.len() {
        assert!(solid::open(&pic[..i]).is_err());
    }
    for at in [7, 10, 14, 18, 22, 26] {
        pic[at] ^= 1;
        assert!(solid::open(&pic).is_err());
        // Ротация задаётся только в начале документа.
        if at != 7 {
            assert!(
                pixels(&[&model[..], &pic[..]].concat()) == view,
                "Поле {at}"
            );
        }
        pic[at] ^= 1;
    }
    model.extend(pic);
    assert_eq!(&pixels(&model)[..4], &[5, 50, 254, 255]);
}
