use super::*;
mod containers;

const TEXT: &[u8] = b"solid demo\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 2 0 0\nvertex 0 2 0\nendloop\nendfacet\nendsolid demo\n";

fn request(id: u32, data: Option<&[u8]>, color: u32) -> Vec<u8> {
    let len = VIEW_SIZE + data.map_or(0, |d| 8 + d.len() as u32);
    let mut b = len.to_le_bytes().to_vec();
    b.extend(VERSION.to_le_bytes());
    b.extend(if data.is_some() { OPEN } else { FRAME }.to_le_bytes());
    b.extend(id.to_le_bytes());
    if let Some(model) = data {
        b.extend(b".STL");
        b.extend((model.len() as u32).to_le_bytes());
    }
    for value in [0, 90000, 1000, 0, 120, 32, color, 0] {
        b.extend(value.to_le_bytes());
    }
    b.extend(data.unwrap_or_default());
    b
}

fn result(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    run(input, &mut out).unwrap();
    out
}

fn status(input: &[u8]) -> u32 {
    let response = result(input);
    assert_eq!(response.len(), 36);
    u32::from_le_bytes(response[12..16].try_into().unwrap())
}

#[test]
fn variable_extension_message_is_bounded_and_matches_legacy_stl() {
    fn extended(ext: &[u8], data: &[u8]) -> Vec<u8> {
        let legacy = request(10, Some(data), 0x75f2bf);
        let mut b = header(37 + ext.len() as u32 + data.len() as u32, OPEN_EXT, 10).to_vec();
        b.push(ext.len() as u8);
        b.extend(ext);
        b.extend(&legacy[16..]);
        b
    }
    let standard = result(&request(10, Some(TEXT), 0x75f2bf));
    assert_eq!(result(&extended(b".StL", TEXT)), standard);
    for bad in [
        b"".as_slice(),
        b".",
        b".stl\0",
        b"glTF",
        b".gltf/",
        b".no",
        b".unsupported12345",
    ] {
        assert_eq!(status(&extended(bad, TEXT)), Error::BadFrame as u32);
    }
    let mut scene = extended(b".GlTf", include_bytes!("../../../qa/models/assembly.gltf"));
    scene[26..30].fill(0);
    assert_eq!(result(&scene).len(), 36 + 32 * 32 * 4);
    for end in 1..54 {
        assert_eq!(status(&scene[..end]), Error::Truncated as u32);
    }
    let mut bad = scene.clone();
    bad[0] ^= 1;
    assert_eq!(status(&bad), Error::BadFrame as u32);
    for (ext, bound) in [
        (b".glb".as_slice(), wumo_core::MESH_LIMIT),
        (b".gltf", wumo_core::GLTF_JSON_LIMIT),
    ] {
        for size in [bound - 1, bound, bound + 1] {
            let mut prefix = header(37 + ext.len() as u32 + size as u32, OPEN_EXT, 3).to_vec();
            prefix.push(ext.len() as u8);
            prefix.extend(ext);
            prefix.extend((size as u32).to_le_bytes());
            assert_eq!(
                status(&prefix),
                if size > bound {
                    Error::Limit
                } else {
                    Error::Truncated
                } as u32
            );
        }
    }
}

#[test]
fn unavailable_f3d_rejects_the_header_before_camera_or_payload() {
    use wumo_core::INPUT_LIMIT;
    for ext in [".step", ".stp", ".iges", ".igs", ".fbx"] {
        for suffix in [ext.to_owned(), ext.to_ascii_uppercase()] {
            for op in [OPEN_EXT, OPEN] {
                if op == OPEN && suffix.len() != 4 {
                    continue;
                }
                let fixed = VIEW_SIZE + 4 + suffix.len() as u32 + u32::from(op == OPEN_EXT);
                for len in [
                    1,
                    INPUT_LIMIT as u32 - 1,
                    INPUT_LIMIT as u32,
                    INPUT_LIMIT as u32 + 1,
                ] {
                    let mut msg = header(fixed + len, op, 91).to_vec();
                    if op == OPEN_EXT {
                        msg.push(suffix.len() as u8);
                    }
                    msg.extend(suffix.as_bytes());
                    msg.extend(len.to_le_bytes());
                    let expected = if u64::from(len) > INPUT_LIMIT {
                        Error::Limit
                    } else {
                        Error::F3dUnavailable
                    };
                    let answer = result(&msg);
                    assert_eq!(&answer[8..12], &91u32.to_le_bytes());
                    assert_eq!(status(&msg), expected as u32);
                    msg[0] ^= 1;
                    assert_eq!(status(&msg), Error::BadFrame as u32);
                }
            }
        }
    }
}

#[test]
fn timing_reply_is_opt_in_bound_to_id_and_cleared_on_turn() {
    let mut input = request(22, Some(TEXT), 0);
    input.extend(header(0, CONFIRM_TIMED, 22));
    input.extend(request(23, None, 0));
    input.extend(header(0, CONFIRM_TIMED, 23));
    input.extend(header(0, CONFIRM_TIMED, 23));
    let out = result(&input);
    let frame = 36 + 32 * 32 * 4;
    let second = 2 * frame + 36;
    assert_eq!(&out[frame..frame + 12], &header(24, CONFIRMED_TIMED, 22));
    assert_eq!(&out[second..second + 12], &header(24, CONFIRMED_TIMED, 23));
    assert_eq!(&out[second + 12..second + 28], &[0; 16]);
    assert_eq!(out[second + 36 + 12], Error::BadFrame as u8);
}

#[test]
fn source_confirmation_requires_the_matching_frame_and_cannot_be_replayed() {
    let mut data = request(33, Some(TEXT), 0);
    let confirm = header(0, CONFIRM_SOURCE, 33);
    data.extend(confirm);
    let frame = 36 + 32 * 32 * 4;
    assert_eq!(&result(&data)[frame..], &header(0, CONFIRMED_MESH, 33));
    data.extend(confirm);
    assert_eq!(result(&data)[frame + 24], Error::BadFrame as u8);
    let mut other = request(33, Some(TEXT), 0);
    other.extend(header(0, CONFIRM_SOURCE, 34));
    assert_eq!(result(&other)[frame + 12], Error::BadFrame as u8);
}

#[test]
fn confirmation_belongs_to_one_successful_response() {
    let open = request(10, Some(TEXT), 0);
    let confirm = header(0, CONFIRM, 10);
    let ack = header(0, CONFIRMED, 10);
    assert_eq!(status(&confirm), Error::BadFrame as u32);
    let mut input = open.clone();
    input.extend(confirm);
    let frame_len = 36 + 32 * 32 * 4;
    assert_eq!(&result(&input)[frame_len..], &ack);
    input.extend(confirm);
    assert_eq!(result(&input)[frame_len + 12 + 12], Error::BadFrame as u8);
    for bad in [
        header(1, CONFIRM, 10),
        header(0, CONFIRM, 11),
        header(0, CONFIRMED, 10),
    ] {
        let mut input = open.clone();
        input.extend(bad);
        assert_eq!(result(&input)[frame_len + 12], Error::BadFrame as u8);
    }
    let mut input = open;
    input.push(0x5a);
    input.extend(confirm);
    assert_eq!(result(&input)[frame_len + 12], Error::BadFrame as u8);
}

#[test]
fn frame_changes_without_resending_geometry() {
    let mut data = request(15, Some(TEXT), 0x75f2bf);
    data.extend(request(16, None, 0xff0000));
    let out = result(&data);
    let stride = 36 + 32 * 32 * 4;
    assert_eq!(out.len(), stride * 2);
    for (i, pixel) in [[191, 242, 117, 255], [0, 0, 255, 255]].iter().enumerate() {
        let frame = &out[stride * i..stride * (i + 1)];
        assert_eq!(frame[8], 15 + i as u8);
        assert_eq!(frame[12], 0);
        let at = 36 + 4 * (22 * 32 + 10);
        assert_eq!(&frame[at..at + 4], pixel);
        assert_eq!(frame[36 + 4 * (10 * 32 + 22) + 3], 0);
    }
}

#[test]
fn malformed_messages_return_errors_without_a_partial_image() {
    let good = request(1, Some(TEXT), 0);
    for end in 1..good.len() {
        assert_eq!(status(&good[..end]), Error::Truncated as u32);
    }
    for offset in [0, 4, 6, 12, 16, 40, 48] {
        let mut bad = good.clone();
        bad[offset] = 255;
        if offset == 40 {
            bad[41] = 255;
        }
        assert_eq!(status(&bad), Error::BadFrame as u32);
    }
    assert_eq!(status(&request(1, None, 0)), Error::BadFrame as u32);
    assert_eq!(status(&request(1, Some(b""), 0)), Error::Invalid as u32);
}

#[test]
fn formats_are_case_insensitive_and_limited_before_upload() {
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let ply = b"ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n";
    let mut frames = Vec::new();
    for (ext, model) in [(b".ObJ", obj.as_slice()), (b".PLY", ply.as_slice())] {
        let mut data = request(10, Some(model), 0xffbb00);
        data[12..16].copy_from_slice(ext);
        data[24..28].fill(0);
        let frame = result(&data);
        assert_eq!(frame.len(), 36 + 32 * 32 * 4);
        assert!(frame[36..].as_chunks::<4>().0.iter().any(|p| p[3] == 255));
        frames.push(frame);
        let len = wumo_core::MESH_LIMIT as u32 + 1;
        data[..4].copy_from_slice(&(len + 40).to_le_bytes());
        data[16..20].copy_from_slice(&len.to_le_bytes());
        assert_eq!(status(&data[..52]), Error::Limit as u32);
    }
    assert!(frames[0] == frames[1]);
}

#[test]
fn limit_checked_before_reading_the_body() {
    let mut data = request(3, Some(b""), 0);
    data[..4].copy_from_slice(&(STL_LIMIT + 41).to_le_bytes());
    data[16..20].copy_from_slice(&(STL_LIMIT + 1).to_le_bytes());
    assert_eq!(status(&data), Error::Limit as u32);
    for len in [STL_LIMIT - 1, STL_LIMIT] {
        data[..4].copy_from_slice(&(len + 40).to_le_bytes());
        data[16..20].copy_from_slice(&len.to_le_bytes());
        assert_eq!(status(&data), Error::Truncated as u32);
    }
}
