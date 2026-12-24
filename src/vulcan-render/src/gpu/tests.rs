// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the 3D view, drawn offscreen on a GPU adapter.

use glam::{DVec2, Vec3, dvec2, dvec3};

use super::fixtures::request_device;
use super::*;

/// The side of the picture, pixels; with the camera below one pixel is one millimetre.
const SIDE: u32 = 200;

/// A cube of side 100 mm centred on the origin.
fn cube() -> Mesh {
    let vertices = (0..8)
        .map(|at| {
            let side = |bit| if at & bit != 0 { 50.0 } else { -50.0 };
            Vec3::new(side(1), side(2), side(4))
        })
        .collect();
    let quads: [[u32; 4]; 6] = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let faces = quads
        .iter()
        .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]])
        .collect();
    Mesh::new(vertices, faces)
}

/// The pixels of the renderer's picture, as rows of RGBA bytes.
fn read_picture(renderer: &ViewRenderer, view: &wgpu::TextureView) -> Vec<u8> {
    let (device, queue) = (&renderer.device, &renderer.queue);
    let row = (SIDE * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test readback"),
        size: u64::from(row * SIDE),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        view.texture().as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        view.texture().size(),
    );
    queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |result| result.expect("mapped"));
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("polled");
    let data = buffer.get_mapped_range(..).expect("mapped");
    data.chunks(row as usize)
        .flat_map(|line| &line[..SIDE as usize * 4])
        .copied()
        .collect()
}

/// The answer to a pick of the one pixel at `at`.
fn pick(renderer: &mut ViewRenderer, at: DVec2) -> Vec<PickHit> {
    renderer.request_pick(ScreenRect::spanning(at, at));
    renderer
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("polled");
    renderer.take_pick().expect("answered")
}

#[test]
fn a_cube_is_drawn_and_found_at_three_pixels() {
    let (device, queue) = request_device(None);
    let mut renderer = ViewRenderer::new(&device, &queue);
    let mesh = Arc::new(cube());
    let items = [SceneItem {
        object: 7,
        mesh: Arc::downgrade(&mesh),
        placement: DAffine3::IDENTITY,
        colour: [0.2, 0.6, 0.4],
        selected: false,
    }];
    for (mesh, index) in renderer.missing_blocks(&items) {
        let block = build_block(&mesh, index);
        renderer.add_block(&mesh, index, block);
    }
    assert!(renderer.missing_blocks(&items).is_empty());
    let camera = Camera {
        eye: dvec3(0.0, 0.0, 500.0),
        target: DVec3::ZERO,
        up: DVec3::Y,
        projection: Projection::Orthographic {
            height: f64::from(SIDE),
        },
        ..Camera::fixed()
    };
    let view = renderer
        .draw(
            &camera,
            [SIDE, SIDE],
            &items,
            dvec3(285.696, 214.272, 300.0),
            &GizmoDrawing::default(),
        )
        .clone();
    let pixels = read_picture(&renderer, &view);
    let pixel = |x: u32, y: u32| {
        let at = ((y * SIDE + x) * 4) as usize;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    };
    assert_eq!(pixel(100, 100), [51, 153, 102]);
    assert_eq!(pixel(0, 0), BACKGROUND.map(|c| (c * 255.0).round() as u8));

    for (at, point) in [
        (dvec2(100.0, 100.0), dvec3(0.5, -0.5, 50.0)),
        (dvec2(148.0, 100.0), dvec3(48.5, -0.5, 50.0)),
    ] {
        let hits = pick(&mut renderer, at);
        assert_eq!(hits.len(), 1, "{at}: {hits:?}");
        assert_eq!(hits[0].object, 7);
        assert!(hits[0].point.distance(point) < 0.01, "{hits:?}");
    }
    assert_eq!(pick(&mut renderer, dvec2(155.0, 100.0)), Vec::new());

    // A change of colour keeps the picture of object numbers; a move does not.
    let lifted = [SceneItem {
        colour: [1.0; 3],
        ..items[0].clone()
    }];
    let handles = GizmoDrawing::default();
    renderer.draw(&camera, [SIDE, SIDE], &lifted, DVec3::ZERO, &handles);
    assert!(renderer.pick_fresh);
    let moved = [SceneItem {
        placement: DAffine3::from_translation(dvec3(10.0, 0.0, 0.0)),
        ..items[0].clone()
    }];
    renderer.draw(&camera, [SIDE, SIDE], &moved, DVec3::ZERO, &handles);
    assert!(!renderer.pick_fresh);

    // An orthographic view cuts nothing off in front of its eye.
    let inside = Camera {
        eye: dvec3(0.0, 0.0, 20.0),
        ..camera
    };
    renderer.draw(&inside, [SIDE, SIDE], &items, DVec3::ZERO, &handles);
    let hits = pick(&mut renderer, dvec2(100.0, 100.0));
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(
        hits[0].point.distance(dvec3(0.5, -0.5, 50.0)) < 0.01,
        "{hits:?}"
    );
}

/// The renderer records what the GPU spent on both passes.
#[cfg(feature = "profile")]
#[test]
fn both_passes_are_timed_on_the_gpu() {
    let (device, queue) = request_device(Some(crate::gpu_timer::timer_features));
    // A device that cannot time inside a pass has nothing to record.
    if crate::gpu_timer::timer_features(device.features()).is_empty() {
        return;
    }
    let session = vulcan_prof::start(vulcan_prof::SessionConfig {
        groups: Some(vec!["gpu".to_owned()]),
        ..vulcan_prof::SessionConfig::default()
    });
    let mut renderer = ViewRenderer::new(&device, &queue);
    let camera = Camera::fixed();
    renderer.draw(
        &camera,
        [SIDE, SIDE],
        &[],
        DVec3::ZERO,
        &GizmoDrawing::default(),
    );
    pick(&mut renderer, dvec2(1.0, 1.0));
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("polled");
    renderer.take_pick();
    let text = session.finish().expect("the profile");
    for scope in ["gpu.view_pass", "gpu.pick_pass"] {
        assert!(text.contains(&format!(" gpu {scope}")), "{text}");
    }
}
