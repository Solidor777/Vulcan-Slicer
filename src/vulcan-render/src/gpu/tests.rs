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
        look: Look::Solid,
        light: Light::Camera,
        colours: Colours::Own,
        wire_px: 1.0,
        palette: Palette::PRINT,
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
        support: false,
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
fn a_cut_of_one_object_leaves_the_others_whole() {
    let (device, queue) = fixtures::device();
    let mesh = Arc::new(cube());
    // Two cubes side by side, each 40 mm wide, and a cut under both of them.
    let at = |x| {
        DAffine3::from_translation(dvec3(x, 0.0, 50.0)) * DAffine3::from_scale(dvec3(0.4, 0.4, 0.4))
    };
    let other = SceneItem {
        object: 2,
        ..item(&mesh, at(40.0))
    };
    let items = [item(&mesh, at(-40.0)), other];
    let handles = GizmoDrawing::default();
    let shown = Scene {
        cut: Some(CutPlane {
            normal: DVec3::Z,
            at: DVec3::ZERO,
            slab_mm: None,
            ghost: false,
            of: Some(0),
        }),
        ..scene(&items, DVec3::ZERO, &handles)
    };
    let pixels = picture(&device, &queue, &top(), [SIDE, SIDE], &shown);
    assert_eq!(pixel(&pixels, 60, 100), Palette::PRINT.background);
    assert_eq!(pixel(&pixels, 140, 100), [51, 153, 102]);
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
        support: false,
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
    assert_eq!(pixel(0, 0), Palette::PRINT.background);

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
fn a_picture_wears_its_palette() {
    let (device, queue) = fixtures::device();
    let mut renderer = ViewRenderer::new(&device, &queue, MESH_MEMORY_BYTES);
    let handles = GizmoDrawing::default();
    let red = Palette {
        background: [200, 10, 10],
        ..Palette::PRINT
    };
    for (palette, expected) in [(red, [200, 10, 10]), (Palette::PRINT, [41, 43, 48])] {
        let shown = Scene {
            palette,
            ..scene(&[], DVec3::ZERO, &handles)
        };
        let view = renderer.draw(&top(), [SIDE, SIDE], &shown).clone();
        assert_eq!(pixel(&read_back(&device, &queue, &view), 0, 0), expected);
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
                slab_mm: None,
                ghost: false,
                of: None,
            }),
            ..scene(&items, DVec3::ZERO, &handles)
        };
        let view = renderer.draw(&top(), [SIDE, SIDE], &cut).clone();
        let pixels = read_back(&device, &queue, &view);
        // The wall is capped in one flat colour, the cavity shows its floor.
        assert_eq!(pixel(&pixels, 137, 100), [204, 204, 153]);
        assert_eq!(pixel(&pixels, 63, 63), [204, 204, 153]);
        assert_eq!(pixel(&pixels, 100, 100), [51, 153, 102]);
        assert_eq!(pixel(&pixels, 170, 100), Palette::PRINT.background);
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

#[test]
fn a_template_does_not_keep_a_pick_from_the_model_behind() {
    let (device, queue) = fixtures::device();
    let mut renderer = ViewRenderer::new(&device, &queue, MESH_MEMORY_BYTES);
    let mesh = Arc::new(cube());
    let above = DAffine3::from_translation(dvec3(0.0, 0.0, 150.0));
    let items = [
        item(&mesh, DAffine3::IDENTITY),
        SceneItem {
            object: UNPICKED,
            kind: ItemKind::Faint,
            ..item(&mesh, above)
        },
    ];
    fill(&mut renderer, &items);
    let handles = GizmoDrawing::default();
    renderer.draw(&top(), [SIDE, SIDE], &scene(&items, DVec3::ZERO, &handles));

    let hits = pick(&mut renderer, dvec2(100.0, 100.0));
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].object, 0);
}

#[test]
fn glass_shows_what_is_behind() {
    let (device, queue) = fixtures::device();
    let mesh = Arc::new(cube());
    let slab = |z: f64, share: f64, colour: [f32; 3]| {
        let placement = DAffine3::from_translation(dvec3(0.0, 0.0, z))
            * DAffine3::from_scale(dvec3(share, share, 0.3));
        SceneItem {
            colour,
            ..item(&mesh, placement)
        }
    };
    let items = [slab(0.0, 1.0, [0.5; 3]), slab(-40.0, 0.6, [1.0, 0.0, 0.0])];
    let handles = GizmoDrawing::default();
    let middle = |look| {
        let shown = Scene {
            look,
            ..scene(&items, DVec3::ZERO, &handles)
        };
        let pixels = picture(&device, &queue, &top(), [SIDE, SIDE], &shown);
        pixel(&pixels, 100, 100).map(i32::from)
    };
    let [r, g, _] = middle(Look::Xray);
    assert!(r > g + 20, "x-ray: {r} {g}");
    let [r, g, _] = middle(Look::Solid);
    assert!((r - g).abs() <= 2, "solid: {r} {g}");
}

#[test]
fn a_finding_shows_through_a_wall() {
    let (device, queue) = fixtures::device();
    let mesh = Arc::new(cube());
    let wall = SceneItem {
        colour: [0.5; 3],
        ..item(&mesh, DAffine3::IDENTITY)
    };
    let finding = SceneItem {
        colour: [1.0, 1.0, 0.0],
        kind: ItemKind::Finding,
        ..item(&mesh, DAffine3::from_scale(DVec3::splat(0.2)))
    };
    let handles = GizmoDrawing::default();
    let middle = |items: &[SceneItem], look| {
        let shown = Scene {
            look,
            ..scene(items, DVec3::ZERO, &handles)
        };
        let pixels = picture(&device, &queue, &top(), [SIDE, SIDE], &shown);
        pixel(&pixels, 100, 100)
    };
    for look in [Look::Solid, Look::Xray] {
        let without = middle(std::slice::from_ref(&wall), look);
        let with = middle(&[wall.clone(), finding.clone()], look);
        let differs = without.iter().zip(with).any(|(a, b)| a.abs_diff(b) > 20);
        assert!(differs, "{look:?}: {without:?} {with:?}");
    }
}

/// The middle of a side of the cube resting on z = 0, seen from the front.
fn front() -> Camera {
    Camera {
        eye: dvec3(0.0, -500.0, 50.0),
        target: dvec3(0.0, 0.0, 50.0),
        up: DVec3::Z,
        ..top()
    }
}

/// The cube straight from below.
fn below() -> Camera {
    Camera {
        eye: dvec3(0.0, 0.0, -500.0),
        ..top()
    }
}

/// The colour of one pixel of `shown` seen by `camera`.
fn drawn(camera: &Camera, shown: &Scene<'_>, x: u32, y: u32) -> [u8; 3] {
    let (device, queue) = fixtures::device();
    pixel(&picture(&device, &queue, camera, [SIDE, SIDE], shown), x, y)
}

#[test]
fn a_layer_has_the_colour_of_its_height() {
    let mesh = Arc::new(cube());
    let items = [item(
        &mesh,
        DAffine3::from_translation(dvec3(0.0, 0.0, 50.0)),
    )];
    let handles = GizmoDrawing::default();
    // Layers of 10 mm, each with its own red; the third from the plate has none.
    let colours = (0..10)
        .map(|layer| [layer * 20, 0, 200, if layer == 2 { 0 } else { 255 }])
        .collect();
    let shown = Scene {
        colours: Colours::Layers(Arc::new(LayerColours {
            detail: crate::Detail::None,
            layer_mm: 10.0,
            colours,
        })),
        ..scene(&items, DVec3::ZERO, &handles)
    };
    // 74.5 mm up, in the eighth layer, and 24.5 mm up, in the third.
    assert_eq!(drawn(&front(), &shown, 100, 75), [140, 0, 200]);
    assert_eq!(drawn(&front(), &shown, 100, 125), [51, 153, 102]);
}

#[test]
fn a_flat_underside_is_red_and_a_wall_is_not() {
    let mesh = Arc::new(cube());
    let handles = GizmoDrawing::default();
    // Mirrored, the triangles wind the other way round on the screen.
    for mirror in [1.0, -1.0] {
        let placement = DAffine3::from_translation(dvec3(0.0, 0.0, 60.0))
            * DAffine3::from_scale(dvec3(mirror, 1.0, 1.0));
        let items = [item(&mesh, placement)];
        let shown = Scene {
            colours: Colours::Overhang,
            ..scene(&items, DVec3::ZERO, &handles)
        };
        assert_eq!(drawn(&below(), &shown, 100, 75), [245, 30, 0]);
        assert_eq!(drawn(&front(), &shown, 100, 75), [51, 153, 102]);
    }
}

#[test]
fn supports_and_the_face_on_the_plate_are_no_overhang() {
    let mesh = Arc::new(cube());
    let handles = GizmoDrawing::default();
    let resting = item(&mesh, DAffine3::from_translation(dvec3(0.0, 0.0, 50.0)));
    let support = SceneItem {
        support: true,
        ..item(&mesh, DAffine3::from_translation(dvec3(0.0, 0.0, 60.0)))
    };
    for items in [[resting], [support]] {
        let shown = Scene {
            colours: Colours::Overhang,
            ..scene(&items, DVec3::ZERO, &handles)
        };
        assert_eq!(drawn(&below(), &shown, 100, 75), [51, 153, 102]);
    }
}

#[test]
fn a_level_face_on_a_border_has_the_colour_of_its_own_layer() {
    let mesh = Arc::new(cube());
    let handles = GizmoDrawing::default();
    // Layers of 10 mm, each with its own red.
    let colours = Colours::Layers(Arc::new(LayerColours {
        detail: crate::Detail::None,
        layer_mm: 10.0,
        colours: (0..13).map(|layer| [layer * 20, 0, 200, 255]).collect(),
    }));
    // A top at 100 mm belongs to the layer that ends there, a bottom at 20 mm to the one that
    // starts there.
    for (camera, z, red) in [(top(), 50.0, 180), (below(), 70.0, 40)] {
        let items = [item(&mesh, DAffine3::from_translation(dvec3(0.0, 0.0, z)))];
        let shown = Scene {
            colours: colours.clone(),
            light: Light::Flat,
            ..scene(&items, DVec3::ZERO, &handles)
        };
        assert_eq!(drawn(&camera, &shown, 100, 75), [red, 0, 200]);
    }
}

#[test]
fn a_wireframe_shows_the_background_inside_a_triangle() {
    let mesh = Arc::new(cube());
    let items = [item(&mesh, DAffine3::IDENTITY)];
    let handles = GizmoDrawing::default();
    let shown = Scene {
        look: Look::Wire,
        ..scene(&items, DVec3::ZERO, &handles)
    };
    let background = Palette::PRINT.background;
    assert_eq!(drawn(&top(), &shown, 100, 75), background);
    // The left side of the top face lies between two pixels, which each take a part of it.
    let rim = drawn(&top(), &shown, 50, 75);
    assert!(rim[1] > background[1] && rim[1] < 153, "{rim:?}");
    let wide = Scene {
        wire_px: 2.0,
        ..shown
    };
    assert_eq!(drawn(&top(), &wide, 50, 75), [51, 153, 102]);
}

#[test]
fn drawing_builds_no_wireframe() {
    let (device, queue) = fixtures::device();
    let mut renderer = ViewRenderer::new(&device, &queue, MESH_MEMORY_BYTES);
    let mesh = Arc::new(cube());
    let items = [item(&mesh, DAffine3::IDENTITY)];
    let handles = GizmoDrawing::default();
    fill(&mut renderer, &items);
    let shown = |look| Scene {
        look,
        ..scene(&items, DVec3::ZERO, &handles)
    };
    let middle = |renderer: &mut ViewRenderer, look| {
        let view = renderer.draw(&top(), [SIDE, SIDE], &shown(look)).clone();
        pixel(&read_back(&device, &queue, &view), 100, 75)
    };
    let held = |renderer: &ViewRenderer| renderer.meshes[&Arc::as_ptr(&mesh).addr()].bytes();
    let solid = held(&renderer);
    // Until its corners are added the block shows solid.
    assert_eq!(middle(&mut renderer, Look::Wire), [51, 153, 102]);
    assert_eq!(held(&renderer), solid);
    for (mesh, index) in renderer.missing_wires(&items) {
        renderer.add_wire(&mesh, index, build_wire(&mesh, index));
    }
    assert_ne!(middle(&mut renderer, Look::Wire), [51, 153, 102]);
    assert!(held(&renderer) > solid);
    // Another look gives the memory back.
    middle(&mut renderer, Look::Solid);
    assert_eq!(held(&renderer), solid);
}

#[test]
fn a_slab_hides_what_lies_below_it() {
    let mesh = Arc::new(cube());
    let items = [item(
        &mesh,
        DAffine3::from_translation(dvec3(0.0, 0.0, 50.0)),
    )];
    let handles = GizmoDrawing::default();
    // What is kept lies between 40 and 50 mm up.
    let shown = Scene {
        cut: Some(CutPlane {
            normal: DVec3::Z,
            at: dvec3(0.0, 0.0, 50.0),
            slab_mm: Some(10.0),
            ghost: false,
            of: None,
        }),
        ..scene(&items, DVec3::ZERO, &handles)
    };
    let background = Palette::PRINT.background;
    // 24.5 mm up from the front; from below, the face of the slab's underside.
    assert_eq!(drawn(&front(), &shown, 100, 125), background);
    assert_eq!(drawn(&below(), &shown, 100, 75), [204, 204, 153]);
}

#[test]
fn the_cut_part_is_faint() {
    let mesh = Arc::new(cube());
    let items = [item(&mesh, DAffine3::IDENTITY)];
    let handles = GizmoDrawing::default();
    let shown = Scene {
        cut: Some(CutPlane {
            normal: DVec3::Z,
            at: DVec3::ZERO,
            slab_mm: None,
            ghost: true,
            of: None,
        }),
        ..scene(&items, DVec3::ZERO, &handles)
    };
    // The top of the cube at 0.12 over the face of the cut.
    let seen = drawn(&top(), &shown, 100, 75);
    let expected: [u8; 3] = [186, 198, 147];
    assert!(
        seen.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1),
        "{seen:?}"
    );
}

#[cfg(windows)]
#[test]
fn edges_are_drawn_on_direct3d() {
    let (device, queue) = fixtures::direct3d_device();
    let mesh = Arc::new(cube());
    let items = [item(&mesh, DAffine3::IDENTITY)];
    let handles = GizmoDrawing::default();
    let shown = Scene {
        look: Look::Wire,
        wire_px: 2.0,
        ..scene(&items, DVec3::ZERO, &handles)
    };
    let dots = picture(&device, &queue, &top(), [SIDE, SIDE], &shown);
    let background = Palette::PRINT.background;
    assert_eq!(pixel(&dots, 100, 75), background);
    assert_eq!(pixel(&dots, 50, 75), [51, 153, 102]);
}

#[test]
fn each_part_has_the_colour_of_its_cell_and_a_layer_colour_wins() {
    let mesh = Arc::new(cube());
    let items = [item(
        &mesh,
        DAffine3::from_translation(dvec3(50.0, 50.0, 50.0)),
    )];
    let handles = GizmoDrawing::default();
    let camera = Camera {
        eye: dvec3(50.0, -500.0, 50.0),
        target: dvec3(50.0, 50.0, 50.0),
        up: DVec3::Z,
        ..top()
    };
    let (calm, pulled) = ([0, 0, 200], [200, 0, 0]);
    // Layers of 10 mm, of which only the eighth from the plate has a colour of its own.
    let colours = (0..10)
        .map(|layer| [0, 250, 0, if layer == 7 { 255 } else { 0 }])
        .collect();
    let shown = Scene {
        light: Light::Flat,
        colours: Colours::Layers(Arc::new(LayerColours {
            layer_mm: 10.0,
            colours,
            detail: Detail::Parts(PartColours {
                cell_mm: [50.0, 100.0, 100.0],
                size: [2, 1, 1],
                cells: Arc::new(vec![1, 100]),
                whole: 100.0,
                ramp: [(calm, 0.0), (calm, 0.25), (pulled, 0.55), (pulled, 0.8)],
            }),
        })),
        ..scene(&items, DVec3::ZERO, &handles)
    };
    assert_eq!(drawn(&camera, &shown, 75, 100), calm);
    assert_eq!(drawn(&camera, &shown, 125, 100), pulled);
    assert_eq!(drawn(&camera, &shown, 125, 75), [0, 250, 0]);
}

#[test]
fn a_low_underside_is_marked_unless_its_model_has_supports() {
    let mesh = Arc::new(cube());
    let handles = GizmoDrawing::default();
    let (on_plate, low) = ([0, 200, 0], [200, 0, 0]);
    let colours = Colours::Layers(Arc::new(LayerColours {
        layer_mm: 10.0,
        colours: vec![[0; 4]],
        detail: Detail::Undersides(UndersideColours {
            on_plate,
            low,
            low_mm: 3.0,
        }),
    }));
    let shown = |items: &[SceneItem]| {
        let shown = Scene {
            colours: colours.clone(),
            light: Light::Flat,
            ..scene(items, DVec3::ZERO, &handles)
        };
        drawn(&below(), &shown, 100, 75)
    };
    let at = |z| item(&mesh, DAffine3::from_translation(dvec3(0.0, 0.0, z)));
    assert_eq!(shown(&[at(50.0)]), on_plate);
    assert_eq!(shown(&[at(52.0)]), low);
    assert_eq!(shown(&[at(60.0)]), [51, 153, 102]);
    // A support of the same model, out of the picture.
    let support = SceneItem {
        object: 1,
        support: true,
        ..item(&mesh, DAffine3::from_translation(dvec3(500.0, 0.0, 52.0)))
    };
    assert_eq!(shown(&[at(52.0), support]), [51, 153, 102]);
}

#[test]
fn a_finding_on_a_face_is_drawn_whole() {
    let mesh = Arc::new(cube());
    let handles = GizmoDrawing::default();
    // A view aslant, in which faces that share a plane do not share the depth of every pixel.
    let camera = Camera {
        eye: dvec3(170.0, -290.0, 510.0),
        target: dvec3(0.0, 0.0, 100.0),
        up: DVec3::Z,
        ..top()
    };
    let (device, queue) = fixtures::device();
    // A finding half as wide as the model's top face, `lifted` millimetres above it.
    let red = |lifted: f64| -> Vec<bool> {
        let wall = item(&mesh, DAffine3::from_translation(dvec3(0.0, 0.0, 50.0)));
        let finding = SceneItem {
            colour: [1.0, 0.0, 0.0],
            kind: ItemKind::Finding,
            object: UNPICKED,
            ..item(
                &mesh,
                DAffine3::from_translation(dvec3(0.0, 0.0, 75.0 + lifted))
                    * DAffine3::from_scale(DVec3::splat(0.5)),
            )
        };
        let items = [wall, finding];
        let shown = Scene {
            light: Light::Flat,
            ..scene(&items, DVec3::ZERO, &handles)
        };
        let dots = picture(&device, &queue, &camera, [SIDE, SIDE], &shown);
        let (pixels, _) = dots.as_chunks::<4>();
        pixels
            .iter()
            .map(|pixel| pixel[..3] == [255, 0, 0])
            .collect()
    };
    let above = red(0.001);
    let missed = above
        .iter()
        .zip(red(0.0))
        .filter(|&(&above, on)| above && !on);
    assert_eq!(missed.count(), 0);
}

#[test]
fn x_ray_shows_a_finding_inside_a_model_in_full() {
    let mesh = Arc::new(cube());
    let wall = item(&mesh, DAffine3::from_translation(dvec3(0.0, 0.0, 50.0)));
    let inside = SceneItem {
        colour: [1.0, 0.0, 0.0],
        kind: ItemKind::Finding,
        object: UNPICKED,
        ..item(
            &mesh,
            DAffine3::from_translation(dvec3(0.0, 0.0, 50.0))
                * DAffine3::from_scale(DVec3::splat(0.5)),
        )
    };
    let handles = GizmoDrawing::default();
    let items = [wall, inside];
    let shown = Scene {
        look: Look::Xray,
        light: Light::Flat,
        ..scene(&items, DVec3::ZERO, &handles)
    };
    assert_eq!(drawn(&front(), &shown, 100, 100), [255, 0, 0]);
}
