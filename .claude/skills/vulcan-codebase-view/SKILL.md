---
name: vulcan-codebase-view
description: Use before reading, planning, writing or reviewing code under src/vulcan-render/ or src/vulcan-ui/src/view3d/, or any work on Vulcan Slicer 3D drawing, picking, cameras, handles, the cross-section, the layer slider, Lay on face, the Cut, Drain hole, Attach and Paint tools, shaders, print file preview pictures or the 3D view panel. Says what lives where, the rules that bite and how to change the view.
---

# Vulcan codebase: the 3D view

Load `3d-engine-development:realtime-rendering-3d` for rendering techniques. Load `vulcan-codebase-window` for panels and `vulcan-codebase-cmd` for commands.

## What lives where

| Place in `src/` | Holds |
|---|---|
| `vulcan-render/src/camera.rs`, `navigate.rs`, `screen.rs` | `Camera`, `Ray3`, orbit, pan, zoom, frame, side cameras, screen rectangles |
| `vulcan-render/src/gizmo.rs` | Move, turn and scale handles: `Gizmo`, `Handle`, `GizmoChange`, `GizmoDrawing` |
| `vulcan-render/src/gpu.rs`, `gpu/` | `ViewRenderer`, `Scene`, `SceneItem`, mesh blocks, picking, grid and handle drawing, the cut and its face (`CutPlane`), looks and colours (`Look`, `Light`, `Colours`, `LayerColours`), x-ray (`gpu/xray.rs`), wireframe (`gpu/wire.rs`), WGSL |
| `vulcan-render/src/gpu_timer.rs` | GPU scope times of the view and pick passes (`profile` feature only) |
| `vulcan-geom/src/view.rs` | `ViewCamera`, `CameraPose`, `Projection`, saved with a project |
| `vulcan-ui/src/view3d/mod.rs` | `View3dUiMod`: panel `view.view3d`, the `view.` commands, the active tool, `screen_point` of the view drawn last |
| `view3d/view.rs` | Mouse, camera, overlays, the panel's `PanelView` |
| `view3d/picture.rs` | The renderer, building of blocks and wireframe corners on workers, the egui texture |
| `view3d/look.rs` | The commands for look, body, light, colours and what is shown (`view.look`, `view.body`, `view.xray`, `view.colours`, `view.light`, `view.show`), what each workspace keeps of them (`Choices`), their menus, the colour table by layer |
| `view3d/colours.rs` | The views by colour of the last slice (`ColourChoice`: Peel, Overhang, Zones, plate contact) and their legend |
| `view3d/body.rs` | When the sliced layers stand in place of the models, and what the view says of them |
| `view3d/facts.rs` | The box round the models with its sizes, the balance mark and its words (`vulcan_cmd::Balance`) |
| `view3d/issues.rs` | Issues on the models: the marks of the findings, the box and bar of the chosen one, the click on a mark, the slider ticks and their hover text |
| `view3d/scene.rs`, `drag.rs`, `bars.rs`, `menu.rs` | What is read from the project, handle drags, tool rail and number bar, right-click menu |
| `view3d/section.rs`, `slider.rs`, `lay.rs` | `view.section`, `view.layer` and the cut's handle; the layer slider; Lay on face (flat areas of the hull) |
| `view3d/measure.rs`, `play.rs` | The Measure tool (drawn as the layer picture draws its own, in `preview/layer/measure.rs`); playing the layers and the turntable |
| `view3d/cube.rs`, `save.rs` | The direction cube with the zoom in %; saving a picture of the view (a screenshot of the window cut to the view, written by a job) |
| `view3d/cut.rs`, `holes.rs`, `attach.rs`, `paint.rs` | The Cut, Drain hole, Attach and Paint tools, each with its bar. `holes.rs` also has `Caster`, the pointer ray on a worker, which Attach and Paint use |
| `view3d/supports.rs`, `supports/` | Picking, adding, dragging and bracing supports, their highlights, the ghost, the bar of the Support workspace |
| `vulcan-ui/src/pictures.rs` | `ViewPictures`: the preview pictures of print files, drawn on a device apart from the window's; the program opens one and keeps it (`DEVICE`) |

`vulcan-render` has no egui and reads no records: it takes meshes, matrices and cameras.

## Rules that bite

- The world is Z up, the plate lies on z = 0, lengths are millimetres. Front looks along +Y; Top keeps +Y up.
- `ViewRenderer::draw` and `request_pick` work in pixels of the picture, not egui points. The picture is `Rgba8Unorm`, and its view is a new one after a size change, so register it with egui again.
- A new pick request replaces one not yet answered: ask once, keep repainting until `take_pick` answers.
- Meshes are drawn in blocks of 65,536 triangles. `missing_blocks` lists a block until `add_block` gets it; the caller keeps track of the ones being built. Build them with `build_block` on `Queue::Render`.
- Wireframe corners are a second, larger buffer per block. `missing_wires` lists a block until `add_wire` gets them (`build_wire`, on `Queue::Render`); until then the block shows solid, and `draw` gives the memory back when the look is another one. `picture()` builds both itself. Blocks and corners share one rule for the ranges of faces (`blocks::faces`).
- `Look` is solid, x-ray or wireframe. `Colours` paints models by their own colour, their overhangs or their layers (with a `Detail` per part of the plate or per underside); supports and the face on the plate are no overhang, and a level face on a border belongs to the layer it bounds. Selected and dimmed models are marked in the shader, so they differ under every choice. In x-ray the order is glass, markings, then the depth of the solids.
- The findings of the listed issues are marked in the view. Show > Issues, kept per workspace with the look, governs those marks and the slider ticks; the chosen issue always has its box and bar. While marks show, a click on one chooses its issue, also through a model; a support under the pointer goes first.
- A colour in the view is a role of the theme: `theme::mesh_colour`, `line_colour`, `veil` and `palette`. Print file pictures keep `Palette::PRINT` whatever the theme.
- `Colours::Layers` is compared by the pointer of its table: build a new table when the colours change.
- The sliced layers show only with no tool on that works on the models (`body::takes_over`: Select and Measure, and not supporting). They are one mesh in which supports cannot be told apart, so no face of them is marked as a low underside, and the overhang colours show as own colours.
- A template step is drawn faintly and cannot be picked (`scene.rs`).
- Escape takes back one step at a time: what was last set in the tool, then the tool (`step_back` in `view.rs`).
- The Peel colours take their limit and levels from `peel_limit` and `levels` in `preview/peel.rs`, as the Peel panel does. A slice out of date keeps its colours.
- A ray that a tool casts takes only what the view shows: `CutAway` holds the rule for the cross-section and the slab.
- `SceneItem::object` is below `u32::MAX` and is the number a `PickHit` answers with.
- The picture is redrawn only when the camera, size, `Scene` (items, plate, handles, cut, outside marking) or blocks change. New state that shows in the picture must take part in that comparison in `draw`; what changes which object a pixel shows belongs in `same_shapes`, which decides whether the pick picture stays.
- Prepare's section is part of the view state; Preview's stays in the window (`section::shown`). The window tells the view which workspace shows it (`View3dUiMod::set_in_preview`), and in Preview a cut along the layers follows the layer shown.
- A move, turn or scale starts from `vulcan_cmd::objects::placed`, which the commands, the handles and the number bar share; turn angles come from `turn_matrix` and `turn_angles` in `vulcan_graph::frames`.
- The number bar's fields are `param_field` editors, as in the Settings panel.
- `PanelContext::gpu` is `None` without a graphics card; the view must still work as a panel.
- The view changes a project only through commands, such as `select.set`, `object.move`, `object.turn`, `object.scale` and `object.lay_flat`. A drag is one `GestureId`; Escape cancels it. The camera is stored with `camera.set`, which makes no history entry.
- What a click or a release would do to a support is asked of `vulcan_cmd::supports` (the ghost) and worked out on a worker. The view shows the newest answer and never waits for one.
- Shaders and wgpu calls must run on Vulkan, Metal and DirectX 12; Linux CI uses a software Vulkan driver.

## The four tools

All four change the project by commands, one `GestureId` per drag. Rays onto a model are cast on a worker (`Queue::LivePreview`), so an answer can be a frame or more late, and the tool acts when it arrives.

- **Cut.** The plane is held in the model's imported coordinates and cuts the picture in place of the cross-section. Its handles move a plane not yet made (`shape.cut` on the button), or, with a Cut step selected, run `shape.set_cut` while the view shows what comes into that step.
- **Drain hole.** The ghost under the pointer is asked of the engine (`ask_hole`, `hole_ghost`). A click adds a hole (`shape.add_hole`) or picks one; a drag writes each new place with `step.set_item`. Rays go to the parts that come into the Drain holes step, which have no holes yet. The picked hole is shared with the list in the Settings panel (`pick_hole`).
- **Attach.** The first click takes the model and its place, the second the place it goes to (`object.attach`); in between, `attach_ghost` shows it there. The mark of an attached model can be dragged.
- **Paint.** A stroke casts the whole way of the pointer, so a fast drag leaves no gap, and sends `shape.paint`; a stroke that grows replaces itself. The brush belongs to the workspace it was started in (`keep_brush`) and ends when something else that takes a click is asked for. In Support it paints the selected Supports step.
- **Tint.** A worker splits the faces near the paint as a skin does and copies the pieces inside it a little above the surface; they are drawn as extra meshes. A band shows a stroke until the tint does. With the tool off, only the selected step's paint shows.

Tools (models that cut) are drawn faint, and a body with a skin is drawn with `PanelContext::skinned` once that is made.

## Drawing fins

- With shape Fin in the Add bar, two clicks or a press, drag and release draw a fin (`view3d/supports/fins.rs`). The faint fin is a `GhostAsk`; a second click that comes before its answer is kept.
- A chosen fin shows three handles, two ends and the middle (`vulcan_support::pick::FinPart`); a drag of one runs `support.move_fin`.
- While Re-place waits for a fin's end, no faint tree is drawn and the bar asks for the new place of the end.

## Change the view

- A new overlay or drawing: put geometry and pipelines in `vulcan-render`, pass what it shows in `Scene`, and add it to the comparison there that decides whether to redraw. Text and widgets over the picture are egui in `view3d`.
- What moves by itself runs on the time that passed, asks for a frame only while it runs, and stops when the view was not drawn (`Motion` in `play.rs`).
- A new view command: add it in `View3dUiMod::register` in the `view` namespace; it leaves a `Request` in the shared state that the view acts on in its next frame. Place it with `menu_item` in `register_ui`, using `sections::VIEW_NAVIGATION`, `VIEW_CAMERA` or `VIEW_MORE`.
- A new tool: a `Tool` variant and its row in `Tool::ALL`, the handle mode, and what a drag sends in `drag.rs`. A tool that points at the surface has a file of its own and is called from `view.rs` for the press, the click, each frame (`follow`), its bar and `leave`.

## Check

`node scripts/limited-cargo.mjs cargo test -p vulcan-render`, again with `--features profile` for the GPU timer, and `-p vulcan-ui`; then `pnpm gate:commit`. The view's look and mouse behaviour are checked in the running window.
