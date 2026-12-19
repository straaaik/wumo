//! Пограничные размеры из REN-02. Считаем реальные байты после Deflate.
use super::*;
use crate::archive::test_zip;

// 999 экземпляров одной детали и последний с отклонением на один элемент.
// Проверка развёрнутой сцены, а не только длины отдельного массива.
fn repeated_gltf(vertices: bool, delta: isize) -> Vec<u8> {
    use serde_json::json;
    let (positions, faces) = if vertices {
        (2000usize, 1usize)
    } else {
        (3, 1000)
    };
    let last_positions = if vertices {
        positions.checked_add_signed(delta).unwrap()
    } else {
        positions
    };
    let last_faces = if vertices {
        faces
    } else {
        faces.checked_add_signed(delta).unwrap()
    };
    let mut buffer: Vec<_> = [0f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    let split = positions.max(last_positions) * 12;
    buffer.resize(split, 0);
    buffer.extend([0, 1, 2].repeat(faces.max(last_faces)));
    let position = |count| {
        json!({"bufferView":0, "componentType":5126, "type":"VEC3",
        "min":[0,0,0], "max":[1,1,0], "count":count})
    };
    let indices = |count: usize| json!({"bufferView":1,"componentType":5121, "type":"SCALAR","count":3*count});
    let mut nodes = vec![json!({"mesh":0}); 999];
    nodes.push(json!({"mesh":1}));
    let doc = json!({
        "asset":{"version":"2.0"},"scene":0, "scenes":[{"nodes":(0..1000).collect::<Vec<_>>()}],
        "nodes":nodes, "buffers":[{"byteLength":buffer.len(),
            "uri":format!("data:application/octet-stream;base64,{}", STANDARD.encode(&buffer))}],
        "bufferViews":[{"buffer":0, "byteLength":split},
            {"buffer":0, "byteOffset":split, "byteLength":buffer.len()-split}],
        "accessors":[position(positions),indices(faces),position(last_positions),indices(last_faces)],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]},
            {"primitives":[{"attributes":{"POSITION":2},"indices":3}]}]
    });
    serde_json::to_vec(&doc).unwrap()
}

fn repeated_3mf(delta: isize, cover: bool) -> Vec<u8> {
    let object = |id: usize, n: usize| {
        let faces = r#"<triangle v1="0" v2="1" v3="2"/>"#.repeat(n);
        format!(
            r#"<object id="{id}" type="model"><mesh><vertices>
            <vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/>
            </vertices><triangles>{faces}</triangles></mesh></object>"#
        )
    };
    let root = format!(
        r#"<model><resources>{}{}</resources><build>{}<item objectid="2"/></build></model>"#,
        object(1, 1000),
        object(2, 1000usize.checked_add_signed(delta).unwrap()),
        r#"<item objectid="1"/>"#.repeat(999)
    );
    let image = png(2, 1, [12, 34, 56, 255]);
    let mut parts = vec![("3D/3dmodel.model", root.as_bytes())];
    if cover {
        parts.push(("Metadata/thumbnail.png", &image));
    }
    zip(&parts)
}

#[test]
#[ignore = "Сцена на миллион граней. Запускать последовательно в Release"]
fn scene_instance_limits() {
    for delta in [-1, 0, 1] {
        let faces = 1_000_000usize.checked_add_signed(delta).unwrap();
        let vertices = 2_000_000usize.checked_add_signed(delta).unwrap();
        for check_vertices in [false, true] {
            let result = gltf::parse(&repeated_gltf(check_vertices, delta), false);
            if delta > 0 {
                assert!(matches!(result, Err(Error::PolygonLimit)));
            } else {
                assert_eq!(
                    result.unwrap().len(),
                    if check_vertices { 1000 } else { faces }
                );
            }
        }
        let result = three_mf::open(&repeated_3mf(delta, false), false);
        if delta > 0 {
            assert!(matches!(result, Err(Error::PolygonLimit)));
        } else {
            assert!(matches!(result, Ok(Model::Triangles(data)) if data.len() == faces));
        }
        println!(
            "PASS instances=1000 gltf_vertices={vertices} gltf_and_3mf_triangles={faces} limited={}",
            delta > 0
        );
    }
    let package = repeated_3mf(1, true);
    for prefer_image in [true, false] {
        let Model::Picture(image) = three_mf::open(&package, prefer_image).unwrap() else {
            panic!("Не получен запасной кадр");
        };
        let pixels = image.draw(32, 0., 1.).unwrap();
        assert!(pixels.as_chunks::<4>().0.contains(&[56, 34, 12, 255]));
    }
    println!("PASS 3mf instances=1000 triangles=1000001 image=preferred_and_fallback");
}

fn sized_png(size: usize) -> Vec<u8> {
    let source = png(2, 1, [12, 34, 56, 255]);
    // Дополнительный приватный блок PNG между IHDR и IDAT, с корректной CRC.
    let length = size - source.len() - 12;
    let mut image = Vec::with_capacity(size);
    image.extend(&source[..33]);
    image.extend((length as u32).to_be_bytes());
    let start = image.len();
    image.extend(b"wuMo");
    image.resize(image.len() + length, 0);
    image.extend(crc32fast::hash(&image[start..]).to_be_bytes());
    image.extend(&source[33..]);
    assert_eq!(image.len(), size);
    image
}

fn nested(size: usize) -> Vec<u8> {
    let cover = png(2, 1, [12, 34, 56, 255]);
    let build = |payload: &[u8]| {
        test_zip(
            &[
                ("FusionAssetName[Active]/Previews/small.png", &cover),
                ("pad.dat", payload),
            ],
            true,
        )
    };
    let overhead = build(&[]).len();
    let design = build(&vec![0; size - overhead]);
    assert_eq!(design.len(), size);
    zip(&[("model.f3d", &design)])
}

fn multipart(size: usize) -> Vec<u8> {
    let mut root = ROOT.to_vec();
    root.resize(size - PART.len(), b' ');
    // Порог относится к сумме XML двух частей. По отдельности каждая меньше.
    zip(&[
        ("_rels/.rels", RELS),
        ("3D/Main Part.model", &root),
        ("3D/sub/part.model", PART),
    ])
}

#[test]
#[ignore = "Распаковка 64 МиБ. Отдельный последовательный прогон Release"]
fn real_archive_limits_and_recovery() {
    // Корректный архив после каждого превышения проверяет восстановление.
    for offset in [-1isize, 0, 1, -1] {
        let over = offset > 0;
        let size = |n: usize| n.checked_add_signed(offset).unwrap();
        let image = sized_png(size(8 << 20));
        let freecad = zip(&[("Thumbnails/thumbnail.png", &image)]);
        let assembly = nested(size(64 << 20));
        for (format, bytes) in [
            (MeshFormat::FreeCad, freecad),
            (MeshFormat::FusionAssembly, assembly),
        ] {
            let result = embedded(format, &bytes);
            if over {
                assert!(matches!(result, Err(Error::Limit)), "{format:?}");
            } else {
                let pixels = result.unwrap().draw(32, 0., 1.).unwrap();
                assert!(pixels.as_chunks::<4>().0.contains(&[56, 34, 12, 255]));
            }
        }
        let scene = multipart(size(64 << 20));
        let mesh = three_mf::open(&scene, false);
        if over {
            assert!(matches!(mesh, Err(Error::Limit)));
        } else {
            assert!(matches!(mesh, Ok(Model::Triangles(faces)) if faces.len() == 2));
        }
        let count = size(16_000);
        let names: Vec<_> = (1..count).map(|i| format!("p{i}")).collect();
        let cover = png(1, 1, [12, 34, 56, 255]);
        let mut entries: Vec<_> = names.iter().map(|name| (name.as_str(), &[][..])).collect();
        entries.push(("Thumbnails/thumbnail.png", &cover));
        let directory = test_zip(&entries, true);
        let preview = embedded(MeshFormat::FreeCad, &directory);
        if over {
            assert!(matches!(preview, Err(Error::Limit)));
        } else {
            assert!(preview.is_ok());
        }
        println!(
            "PASS T06 png={} nested={} xml_total={} entries={count} limited={over}",
            image.len(),
            size(64 << 20),
            size(64 << 20)
        );
    }
}
