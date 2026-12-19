use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

const ASSEMBLY: &[u8] = include_bytes!("../../../../qa/models/assembly.gltf");

fn scene() -> Value {
    serde_json::from_slice(ASSEMBLY).unwrap()
}

fn run(doc: &Value) -> Result<Vec<Triangle>, Error> {
    parse(&serde_json::to_vec(doc).unwrap(), false)
}

fn glb(mut doc: Value) -> Vec<u8> {
    let uri = doc["buffers"][0]
        .as_object_mut()
        .unwrap()
        .remove("uri")
        .unwrap();
    let payload = STANDARD
        .decode(uri.as_str().unwrap().split_once(',').unwrap().1)
        .unwrap();
    let mut json = serde_json::to_vec(&doc).unwrap();
    json.resize(json.len().next_multiple_of(4), b' ');
    let size = (28 + json.len() + payload.len()) as u32;
    let mut bytes = b"glTF".to_vec();
    for n in [2, size, json.len() as u32] {
        bytes.extend(n.to_le_bytes());
    }
    bytes.extend(b"JSON");
    bytes.extend(json);
    bytes.extend((payload.len() as u32).to_le_bytes());
    bytes.extend(b"BIN\0");
    bytes.extend(payload);
    bytes
}

#[test]
fn nested_instances_interleaved_attributes_materials_and_binary_match() {
    let model = parse(ASSEMBLY, false).unwrap();
    let bin = parse(&glb(scene()), true).unwrap();
    assert_eq!(model.len(), 36);
    assert_eq!(model.len(), bin.len());
    for (a, b) in model.iter().zip(bin) {
        assert_eq!(a.vertices, b.vertices);
        assert_eq!(a.color, b.color);
    }
    assert_eq!(model[0].vertices[0], [3.75, 1.5, -1.]);
    assert_eq!(model[12].vertices[0], [5.75, 1.5, -1.]);
    assert_eq!(model[24].vertices[0], [6.25, 1.625, -1.]);
    assert_eq!(model[0].color, Some(0xff9c52));
    assert_ne!(model[24].color, model[0].color);
}

#[test]
fn rejects_truncated_duplicate_or_bad_chunks() {
    let good = glb(scene());
    for end in 0..good.len() {
        assert!(parse(&good[..end], true).is_err());
    }
    for i in [0, 4, 8, 12, 16, good.len() - 208, good.len() - 204] {
        let mut bad = good.clone();
        bad[i] ^= 1;
        assert!(parse(&bad, true).is_err(), "{i}");
    }
    let mut bad = good;
    bad.extend(b"\0\0\0\0BIN\0");
    let len = bad.len() as u32;
    bad[8..12].copy_from_slice(&len.to_le_bytes());
    assert!(parse(&bad, true).is_err());
}

#[test]
fn offsets_stride_counts_and_external_buffers_are_checked() {
    for (key, value) in [
        ("/asset/version", json!("1.0")),
        ("/buffers/0/byteLength", json!(199)),
        ("/buffers/0/uri", json!("../geometry.bin")),
        (
            "/buffers/0/uri",
            json!("https://example.invalid/geometry.bin"),
        ),
        ("/buffers/0/uri", json!("data:;base64,%%%")),
        ("/bufferViews/0/byteStride", json!(11)),
        ("/bufferViews/0/byteStride", json!(usize::MAX)),
        ("/bufferViews/1/byteLength", json!(71)),
        ("/accessors/0/byteOffset", json!(usize::MAX)),
        ("/accessors/0/count", json!(MAX_VERTICES + 1)),
        ("/accessors/1/count", json!(7)),
        ("/accessors/2/sparse", json!({})),
        ("/nodes/0/children", json!([0])),
        ("/nodes/0/children", json!([usize::MAX])),
        ("/nodes/0/scale", json!([1e25, 1, 1])),
        ("/nodes/2/translation", json!([0, 1, 0])),
        ("/meshes/0/primitives/0/attributes/POSITION", json!(8)),
    ] {
        let mut doc = scene();
        let (path, field) = key.rsplit_once('/').unwrap();
        doc.pointer_mut(path).unwrap()[field] = value;
        assert!(run(&doc).is_err(), "{key}");
    }
    for (offset, word) in [(0, f32::NAN.to_bits()), (128, 0xffff_ffff)] {
        let mut bytes = glb(scene());
        let index = bytes.len() - 200 + offset;
        bytes[index..index + 4].copy_from_slice(&word.to_le_bytes());
        assert_eq!(parse(&bytes, true).unwrap_err(), Error::Invalid);
    }
}

#[test]
fn depth_and_json_limits_are_inclusive() {
    for depth in [63, 64, 65] {
        let mut doc = scene();
        let mut nodes: Vec<_> = (1..depth)
            .map(|child| json!({"children":[child]}))
            .collect();
        nodes.push(json!({"mesh":0}));
        doc["nodes"] = json!(nodes);
        assert_eq!(run(&doc).is_ok(), depth <= 64);
    }
    let mut bytes = ASSEMBLY.to_vec();
    bytes.resize(wumo_core::GLTF_JSON_LIMIT as usize - 1, b' ');
    assert!(parse(&bytes, false).is_ok());
    bytes.push(b' ');
    assert!(parse(&bytes, false).is_ok());
    bytes.push(b' ');
    assert_eq!(parse(&bytes, false).unwrap_err(), Error::Limit);
}

#[test]
fn fan_strip_and_roots_without_scene() {
    for mode in [5, 6] {
        let mut doc = scene();
        doc.as_object_mut().unwrap().remove("scenes");
        doc.as_object_mut().unwrap().remove("scene");
        doc["nodes"] = json!([{"mesh":0}]);
        doc["meshes"][0]["primitives"][0] = json!({"attributes":{"POSITION":0},"mode":mode});
        let faces = run(&doc).unwrap();
        assert_eq!(faces.len(), 6);
        assert!(faces.iter().all(|face| face.color.is_none()));
        assert_eq!(
            faces[1].vertices[0],
            faces[0].vertices[if mode == 5 { 2 } else { 0 }]
        );
    }
}
