use super::*;
use crate::{raster::View, stl::Model};

fn pixels(mesh: Mesh) -> Vec<u8> {
    View {
        size: 128,
        yaw: 0.,
        pitch: 0.,
        zoom: 1.,
        light: 0.,
        margin: 0.,
        color: 0xabcdef,
        source_colors: true,
    }
    .render(&Model::Indexed(mesh))
    .unwrap()
}

#[test]
fn concave_face_preserves_cutout_reversed_and_tiny() {
    // Фигура в форме буквы Г. Веер от первой вершины в таком порядке
    // закрасил бы вырез в правой верхней части модели.
    let mut reference = None;
    for winding in ["1 2 3 4 5 6 1", "-1 -2 -3 -4 -5 -6", "1/1 2//1 3/1/1 4 5 6"] {
        for scale in ["", "e-24"] {
            let input = format!(
                "v 3{scale} 0 0\nv 3{scale} 1{scale} 0\nv 1{scale} 1{scale} 0\nv 1{scale} 3{scale} 0\nv 0 3{scale} 0\nv 0 0 0\nf {winding} # face\n"
            );
            let mesh = obj(input.as_bytes()).unwrap();
            assert_eq!(mesh.faces.len(), 4);
            let image = pixels(mesh);
            let alpha = |x: usize, y: usize| image[(128 * y + x) * 4 + 3];
            assert_eq!(alpha(90, 30), 0);
            assert_eq!(alpha(20, 30), 255);
            assert_eq!(alpha(90, 110), 255);
            if let Some(first) = &reference {
                assert!(&image == first);
            } else {
                reference = Some(image);
            }
        }
    }
}

#[test]
fn obj_rejects_bad_indices_and_face_overflow_and_keeps_rgb() {
    let source = "mtllib ignore.mtl\nv 0 0 0 1 0 0\nv 1 0 0 0 255 0\nv 0 1 0 1 0 0 1\nf ";
    let image = pixels(obj(format!("{source}1 2 3").as_bytes()).unwrap());
    assert!(image.as_chunks::<4>().0.contains(&[85, 85, 85, 255]));
    for indices in ["0 2 3", "1 2 4", "-4 -1 -2", "1 2", "-2147483648 1 2"] {
        assert!(obj(format!("{source}{indices}").as_bytes()).is_err());
    }
    assert!(obj(b"v NaN 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3").is_err());
    assert!(matches!(
        obj(format!("{source}{}", "1 ".repeat(4097)).as_bytes()),
        Err(Error::PolygonLimit)
    ));
}

fn ply_data(encoding: &str) -> Vec<u8> {
    let mut bytes=format!("ply\r\nformat {encoding} 1.0\r\ncomment comment\nelement vertex 3\nproperty uchar red\nproperty float y\nproperty uchar green\nproperty float x\nproperty uchar blue\nproperty float z\nelement face 1\nproperty list uchar int vertex_index\nend_header\n").into_bytes();
    if encoding == "ascii" {
        bytes.extend(b"255 0 0 0 0 0\n255 0 0 1 0 0\n255 1 0 0 0 0\n3 0 1 2\n");
    } else {
        let number = |n: u32| {
            if encoding == "binary_big_endian" {
                n.to_be_bytes()
            } else {
                n.to_le_bytes()
            }
        };
        for (x, y) in [(0f32, 0f32), (1., 0.), (0., 1.)] {
            for (shade, coord) in [(255, y), (0, x), (0, 0.)] {
                bytes.push(shade);
                bytes.extend(number(coord.to_bits()));
            }
        }
        bytes.push(3);
        for id in 0..3 {
            bytes.extend(number(id));
        }
    }
    bytes
}

#[test]
fn ply_ascii_little_and_big_endian_match_obj_pixel_for_pixel() {
    let reference = pixels(obj(b"v 0 0 0 1 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3").unwrap());
    for name in ["ascii", "binary_little_endian", "binary_big_endian"] {
        let data = ply_data(name);
        assert!(pixels(ply(&data).unwrap()) == reference);
        for end in 0..data.len() - 1 {
            assert!(ply(&data[..end]).is_err());
        }
        if name != "ascii" {
            assert!(ply(&data[..data.len() - 1]).is_err());
        }
    }
}

#[test]
fn ply_rejects_invalid_counts_nonfinite_and_bad_header() {
    let ascii = String::from_utf8(ply_data("ascii")).unwrap();
    for invalid in [
        ascii.replace("vertex 3", "vertex 2000001"),
        ascii.replace("float y", "other y"),
        ascii.replace("3 0 1 2", "3 0 1 3"),
        ascii.replace("3 0 1 2", "-1"),
        ascii.replace("255 1 0", "255 NaN 0"),
        ascii
            .replace("list uchar", "list int")
            .replace("3 0 1 2", "4097"),
        ascii.replace("end_header", ""),
        ascii.replace("comment comment", &"x".repeat(4096)),
        ascii.replace("comment comment", &"comment\n".repeat(1024)),
    ] {
        assert!(ply(invalid.as_bytes()).is_err());
    }
}
