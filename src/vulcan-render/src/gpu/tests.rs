// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the 3D view, drawn offscreen on a GPU adapter.

use std::time::{Duration, Instant};

use glam::{DVec2, Vec3, dvec2, dvec3};

use super::fixtures;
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

/// A scene with no cut and nothing marked.
fn scene<'a>(items: &'a [SceneItem], plate: DVec3, handles: &'a GizmoDrawing) -> Scene<'a> {
    Scene {
        items,
        plate,
        handles,
        cut: None,
        mark_outside: false,
    }
}

/// A camera that looks straight down, with one pixel to the millimetre and the origin in the
/// middle of the picture.
fn top() -> Camera {
    Camera {
        eye: dvec3(0.0, 0.0, 500.0),
        target: DVec3::ZERO,
        up: DVec3::Y,
        projection: Projection::Orthographic {
            height: f64::from(SIDE),
        },
        ..Camera::fixed()
    }
}

/// The colour of the pixel at `x`, `y` of `pixels`.
fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 3] {
    let at = ((y * SIDE + x) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2]]
}

/// An item of `mesh` moved by `placement`.
fn item(mesh: &Arc<Mesh>, placement: DAffine3) -> SceneItem {
    SceneItem {
        object: 0,
        mesh: Arc::downgrade(mesh),
        placement,
        colour: [0.2, 0.6, 0.4],
        selected: false,
        dimmed: false,
        kind: ItemKind::Solid,
    }
}

/// Gives the renderer every block it asks for.
fn fill(renderer: &mut ViewRenderer, items: &[SceneItem]) {
    for (mesh, index) in renderer.missing_blocks(items) {
        renderer.add_block(&mesh, index, build_block(&mesh, index));
    }
}

/// The answer to a pick of the one pixel at `at`.
fn pick(renderer: &mut ViewRenderer, at: DVec2) -> Vec<PickHit> {
    renderer.request_pick(ScreenRect::spanning(at, at));
    // The tests share a device, and the answer arrives on the thread of any of them that polls it.
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        renderer
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("polled");
        if let Some(hits) = renderer.take_pick() {
            return hits;
        }
        assert!(Instant::now() < deadline, "the pick is not answered");
        std::thread::yield_now();
    }
}

#[test]
fn a_cube_is_drawn_and_found_at_three_pixels() {
    let (device, queue) = fixtures::device();
    let mut renderer = ViewRenderer::new(&device, &queue, MESH_MEMORY_BYTES);
    let mesh = Arc::new(cube());
    let items = [SceneItem {
        object: 7,
        mesh: Arc::downgrade(&mesh),
        placement: DAffine3::IDENTITY,
        colour: [0.2, 0.6, 0.4],
        selected: false,
        dimmed: false,
        kind: ItemKind::Solid,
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
            &scene(&items, dvec3(285.5, 214.0, 300.0), &GizmoDrawing::default()),
        )
        .clone();
    let pixels = read_back(&renderer.device, &renderer.queue, &view);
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
    renderer.draw(
        &camera,
        [SIDE, SIDE],
        &scene(&lifted, DVec3::ZERO, &handles),
    );
    assert!(renderer.pick_fresh);
    let moved = [SceneItem {
        placement: DAffine3::from_translation(dvec3(10.0, 0.0, 0.0)),
        ..items[0].clone()
    }];
    renderer.draw(&camera, [SIDE, SIDE], &scene(&moved, DVec3::ZERO, &handles));
    assert!(!renderer.pick_fresh);

    // An orthographic view cuts nothing off in front of its eye.
    let inside = Camera {
        eye: dvec3(0.0, 0.0, 20.0),
        ..camera
    };
    renderer.draw(&inside, [SIDE, SIDE], &scene(&items, DVec3::ZERO, &handles));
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
    let (device, queue) = fixtures::timed_device();
    // A device that cannot time inside a pass has nothing to record.
    if crate::gpu_timer::timer_features(device.features()).is_empty() {
        return;
    }
    let session = vulcan_prof::start(vulcan_prof::SessionConfig {
        groups: Some(vec!["gpu".to_owned()]),
        ..vulcan_prof::SessionConfig::default()
    });
    let mut renderer = ViewRenderer::new(&device, &queue, MESH_MEMORY_BYTES);
    let camera = Camera::fixed();
    renderer.draw(
        &camera,
        [SIDE, SIDE],
        &scene(&[], DVec3::ZERO, &GizmoDrawing::default()),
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

#[test]
fn a_cut_hollow_box_shows_a_flat_cap_and_an_open_middle() {
    let (device, queue) = fixtures::device();
    let mut renderer = ViewRenderer::new(&device, &queue, MESH_MEMORY_BYTES);
    // A box of side 100 mm with a cavity of side 50 mm, whose walls face into it.
    let mut hollow = cube();
    let first = hollow.vertices.len() as u32;
    let inner = cube();
    hollow
        .vertices
        .extend(inner.vertices.iter().map(|&v| v * 0.5));
    hollow.faces.extend(
        inner
            .faces
            .iter()
            .map(|&[a, b, c]| [a + first, c + first, b + first]),
    );
    let mesh = Arc::new(Mesh::new(hollow.vertices, hollow.faces));
    let handles = GizmoDrawing::default();
    // Mirrored, the triangles wind the other way round on the screen.
    for mirror in [1.0, -1.0] {
        let items = [item(&mesh, DAffine3::from_scale(dvec3(mirror, 1.0, 1.0)))];
        fill(&mut renderer, &items);
        let cut = Scene {
            cut: Some(CutPlane {
                normal: DVec3::Z,
                at: DVec3::ZERO,
            }),
            ..scene(&items, DVec3::ZERO, &handles)
        };
        let view = renderer.draw(&top(), [SIDE, SIDE], &cut).clone();
        let pixels = read_back(&device, &queue, &view);
        // The wall is capped in one flat colour, the cavity shows its floor.
        assert_eq!(pixel(&pixels, 137, 100), [204, 204, 153]);
        assert_eq!(pixel(&pixels, 63, 63), [204, 204, 153]);
        assert_eq!(pixel(&pixels, 100, 100), [51, 153, 102]);
        assert_eq!(
            pixel(&pixels, 170, 100),
            BACKGROUND.map(|c| (c * 255.0).round() as u8)
        );
    }
    // What is cut away is not picked: the floor of the cavity, not the top of the box.
    let hits = pick(&mut renderer, dvec2(100.0, 100.0));
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!((hits[0].point.z + 25.0).abs() < 0.01, "{hits:?}");
}

#[test]
fn the_part_outside_the_plate_is_marked() {
    let (device, queue) = fixtures::device();
    // The plate starts at the origin, so this cube stands out over its left and front edges.
    let mesh = Arc::new(cube());
    let items = [item(
        &mesh,
        DAffine3::from_translation(dvec3(0.0, 0.0, 50.0)),
    )];
    let handles = GizmoDrawing::default();
    let plate = dvec3(100.0, 100.0, 200.0);
    let marked = Scene {
        mark_outside: true,
        ..scene(&items, plate, &handles)
    };
    let pixels = picture(&device, &queue, &top(), [SIDE, SIDE], &marked);
    assert_eq!(pixel(&pixels, 125, 75), [51, 153, 102]);
    let stripes: HashSet<[u8; 3]> = (55..95).map(|x| pixel(&pixels, x, 75)).collect();
    assert_eq!(stripes, HashSet::from([[255, 51, 51], [102, 0, 0]]));
    let plain = scene(&items, plate, &handles);
    let pixels = picture(&device, &queue, &top(), [SIDE, SIDE], &plain);
    assert_eq!(pixel(&pixels, 75, 75), [51, 153, 102]);
    let marking = [SceneItem {
        kind: ItemKind::Marking,
        ..items[0].clone()
    }];
    let marking = Scene {
        items: &marking,
        ..marked
    };
    let pixels = picture(&device, &queue, &top(), [SIDE, SIDE], &marking);
    assert_eq!(pixel(&pixels, 75, 75), [51, 153, 102]);
}

#[test]
fn a_mesh_out_of_view_goes_when_memory_is_short() {
    let (device, queue) = fixtures::device();
    // A cube takes 240 bytes, so two fit.
    let mut renderer = ViewRenderer::new(&device, &queue, 480);
    let meshes = [(); 3].map(|()| Arc::new(cube()));
    let along = |at: usize| dvec3(1000.0 * at as f64, 0.0, 0.0);
    let items: Vec<SceneItem> = (0..3)
        .map(|at| item(&meshes[at], DAffine3::from_translation(along(at))))
        .collect();
    let looking_at = |at: usize| Camera {
        eye: top().eye + along(at),
        target: along(at),
        ..top()
    };
    let handles = GizmoDrawing::default();
    let held = |renderer: &ViewRenderer| {
        meshes
            .each_ref()
            .map(|mesh| renderer.meshes[&Arc::as_ptr(mesh).addr()].bytes() > 0)
    };
    for at in 0..3 {
        let shown = &items[..=at];
        fill(&mut renderer, shown);
        renderer.draw(
            &looking_at(at),
            [SIDE, SIDE],
            &scene(shown, DVec3::ZERO, &handles),
        );
    }
    // The one drawn longest ago is gone and is not asked for while it is out of view.
    assert_eq!(held(&renderer), [false, true, true]);
    assert!(renderer.missing_blocks(&items).is_empty());
    let all = scene(&items, DVec3::ZERO, &handles);
    renderer.draw(&looking_at(0), [SIDE, SIDE], &all);
    let missing = renderer.missing_blocks(&items);
    assert_eq!(missing.len(), 1);
    assert!(Arc::ptr_eq(&missing[0].0, &meshes[0]));
    fill(&mut renderer, &items);
    renderer.draw(&looking_at(0), [SIDE, SIDE], &all);
    assert_eq!(held(&renderer), [true, false, true]);
}
