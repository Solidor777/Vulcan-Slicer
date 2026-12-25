---
name: vulcan-codebase-view
description: Use before reading, planning, writing or reviewing code under src/vulcan-render/ or src/vulcan-ui/src/view3d/, or any work on Vulcan Slicer 3D drawing, picking, cameras, handles, the cross-section, the layer slider, Lay on face, shaders, print file preview pictures or the 3D view panel. Says what lives where, the rules that bite and how to change the view.
---

# Vulcan codebase: the 3D view

Load `3d-engine-development:realtime-rendering-3d` for rendering techniques. Load `vulcan-codebase-window` for panels and `vulcan-codebase-cmd` for commands.

## What lives where

| Place in `src/` | Holds |
|---|---|
| `vulcan-render/src/camera.rs`, `navigate.rs`, `screen.rs` | `Camera`, `Ray3`, orbit, pan, zoom, frame, side cameras, screen rectangles |
| `vulcan-render/src/gizmo.rs` | Move, turn and scale handles: `Gizmo`, `Handle`, `GizmoChange`, `GizmoDrawing` |
| `vulcan-render/src/gpu.rs`, `gpu/` | `ViewRenderer`, `Scene`, `SceneItem`, mesh blocks, picking, grid and handle drawing, the cut and its face (`CutPlane`), WGSL |
| `vulcan-render/src/gpu_timer.rs` | GPU scope times of the view and pick passes (`profile` feature only) |
| `vulcan-geom/src/view.rs` | `ViewCamera`, `CameraPose`, `Projection`, saved with a project |
| `vulcan-ui/src/view3d/mod.rs` | `View3dUiMod`: panel `view.view3d`, the `view.` commands, the active tool, `screen_point` of the view drawn last |
| `view3d/view.rs` | Mouse, camera, overlays, the panel's `PanelView` |
| `view3d/picture.rs` | The renderer, block building on workers, the egui texture |
| `view3d/scene.rs`, `drag.rs`, `bars.rs`, `menu.rs` | What is read from the project, handle drags, tool rail and number bar, right-click menu |
| `view3d/section.rs`, `slider.rs`, `lay.rs` | `view.section`, `view.layer` and the cut's handle; the layer slider; Lay on face (flat areas of the hull) |
| `view3d/supports.rs`, `supports/` | Picking, adding, dragging and bracing supports, their highlights, the marks on islands, the ghost, the bar of the Support workspace |
| `vulcan-ui/src/pictures.rs` | `ViewPictures`: the preview pictures of print files, drawn on a device of its own |

`vulcan-render` has no egui and reads no records: it takes meshes, matrices and cameras.

## Rules that bite

- The world is Z up, the plate lies on z = 0, lengths are millimetres. Front looks along +Y; Top keeps +Y up.
- `ViewRenderer::draw` and `request_pick` work in pixels of the picture, not egui points. The picture is `Rgba8Unorm`, and its view is a new one after a size change, so register it with egui again.
- A new pick request replaces one not yet answered: ask once, keep repainting until `take_pick` answers.
- Meshes are drawn in blocks of 65,536 triangles. `missing_blocks` lists a block until `add_block` gets it; the caller keeps track of the ones being built. Build them with `build_block` on `Queue::Render`.
- `SceneItem::object` is below `u32::MAX` and is the number a `PickHit` answers with.
- The picture is redrawn only when the camera, size, `Scene` (items, plate, handles, cut, outside marking) or blocks change. New state that shows in the picture must take part in that comparison in `draw`; what changes which object a pixel shows belongs in `same_shapes`, which decides whether the pick picture stays.
- Prepare's section is part of the view state; Preview's stays in the window (`section::shown`). The window tells the view which workspace shows it (`View3dUiMod::set_in_preview`), and in Preview a cut along the layers follows the layer shown.
- A move, turn or scale starts from `vulcan_cmd::objects::placed`, which the commands, the handles and the number bar share; turn angles come from `turn_matrix` and `turn_angles` in `vulcan_graph::frames`.
- The number bar's fields are `param_field` editors, as in the Settings panel.
- `PanelContext::gpu` is `None` without a graphics card; the view must still work as a panel.
- The view changes a project only through commands, such as `select.set`, `object.move`, `object.turn`, `object.scale` and `object.lay_flat`. A drag is one `GestureId`; Escape cancels it. The camera is stored with `camera.set`, which makes no history entry.
- What a click or a release would do to a support is asked of `vulcan_cmd::supports` (the ghost) and worked out on a worker. The view shows the newest answer and never waits for one.
- Shaders and wgpu calls must run on Vulkan, Metal and DirectX 12; Linux CI uses a software Vulkan driver.

## Change the view

- A new overlay or drawing: put geometry and pipelines in `vulcan-render`, pass what it shows in `Scene`, and add it to the comparison there that decides whether to redraw. Text and widgets over the picture are egui in `view3d`.
- A new view command: add it in `View3dUiMod::register` in the `view` namespace; it leaves a `Request` in the shared state that the view acts on in its next frame. Place it with `menu_item` in `register_ui`, using `sections::VIEW_NAVIGATION`, `VIEW_CAMERA` or `VIEW_MORE`.
- A new tool: a `Tool` variant and its row in `Tool::ALL`, the handle mode, and what a drag sends in `drag.rs`.

## Check

`node scripts/limited-cargo.mjs cargo test -p vulcan-render`, again with `--features profile` for the GPU timer, and `-p vulcan-ui`; then `pnpm gate:commit`. The view's look and mouse behaviour are checked in the running window.
