// SPDX-License-Identifier: AGPL-3.0-only
//! The drawn picture: the renderer, the mesh blocks built on the Render queue, and the texture
//! egui shows.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Weak};

use eframe::egui;
use eframe::egui_wgpu::{RenderState, wgpu};
use glam::{DAffine3, DVec3};
use vulcan_cmd::SUPPORT_COLOUR;
use vulcan_geom::Mesh;
use vulcan_graph::ObjectId;
use vulcan_render::screen::ScreenRect;
use vulcan_render::{
    Camera, CutPlane, GizmoDrawing, ItemKind, MESH_MEMORY_BYTES, MeshBlock, PickHit, Scene,
    SceneItem, ViewRenderer, block_count, build_block,
};
use vulcan_task::{Pool, Queue, Task, TaskEnd};

use super::scene::{Model, Parts};

/// How far the colour of the model under the pointer goes toward white, from 0 to 1.
const HOVER_LIFT: f32 = 0.35;

/// A small mesh drawn over the models: a highlight or a ghost.
pub(super) struct Extra {
    pub(super) mesh: Arc<Mesh>,
    pub(super) placement: DAffine3,
    pub(super) colour: [f32; 3],
    pub(super) kind: ItemKind,
}

/// What a pick saw at a pixel.
pub(super) struct Hit {
    /// The model, whether the pixel shows its supports, and the point seen.
    pub(super) model: ObjectId,
    pub(super) support: bool,
    pub(super) point: DVec3,
}

/// What is drawn around the models.
pub(super) struct Surroundings<'a> {
    /// The number of the open project.
    pub(super) project: u64,
    pub(super) camera: &'a Camera,
    /// The size of the picture, in pixels.
    pub(super) size: [u32; 2],
    /// The plate's width, depth and height, in millimetres.
    pub(super) plate: DVec3,
    pub(super) handles: &'a GizmoDrawing,
    /// Where the models are cut open, if they are.
    pub(super) cut: Option<CutPlane>,
    /// What is drawn over the models.
    pub(super) extras: &'a [Extra],
}

/// The renderer of one view and what it draws.
pub(super) struct Picture {
    state: RenderState,
    renderer: ViewRenderer,
    /// The blocks being built, by mesh address and block number.
    building: HashMap<(usize, usize), (Arc<Mesh>, Task<MeshBlock>)>,
    /// The blocks whose building failed, by mesh address and block number. They are not built
    /// again while their mesh lives.
    failed: HashMap<(usize, usize), Weak<Mesh>>,
    /// The number of the project that `ready` belongs to.
    project: u64,
    /// The newest parts of each model whose blocks are all on the graphics card or failed, and
    /// how many of them are not supports.
    ready: BTreeMap<ObjectId, (Parts, usize)>,
    /// The model of each object number of the last drawn picture.
    numbers: Vec<ObjectId>,
    /// The models the last picture drew see-through.
    #[cfg(test)]
    pub(super) faint: Vec<ObjectId>,
    /// The texture egui shows and its size in pixels.
    texture: Option<(egui::TextureId, [u32; 2])>,
}

impl Picture {
    pub(super) fn new(state: &RenderState) -> Picture {
        Picture {
            renderer: ViewRenderer::new(&state.device, &state.queue, MESH_MEMORY_BYTES),
            state: state.clone(),
            building: HashMap::new(),
            failed: HashMap::new(),
            project: 0,
            ready: BTreeMap::new(),
            numbers: Vec::new(),
            #[cfg(test)]
            faint: Vec::new(),
            texture: None,
        }
    }

    /// Draws `models` and returns the texture, and whether a model still shows an older picture.
    pub(super) fn draw(
        &mut self,
        pool: &Pool,
        models: &[Model],
        hovered: Option<ObjectId>,
        scene: &Surroundings<'_>,
    ) -> (egui::TextureId, bool) {
        let size = scene.size;
        // Another project numbers its objects anew.
        if self.project != scene.project {
            self.project = scene.project;
            self.ready.clear();
        }
        for (key, (mesh, task)) in &mut self.building {
            match task.try_take() {
                Some(TaskEnd::Done(block)) => self.renderer.add_block(mesh, key.1, block),
                Some(TaskEnd::Panicked(error)) => {
                    tracing::error!(%error, "building a mesh block failed");
                    self.failed.insert(*key, Arc::downgrade(mesh));
                }
                Some(TaskEnd::Cancelled) | None => {}
            }
        }
        let extras: Vec<SceneItem> = scene
            .extras
            .iter()
            .map(|extra| SceneItem {
                object: 0,
                mesh: Arc::downgrade(&extra.mesh),
                placement: extra.placement,
                colour: extra.colour,
                selected: false,
                dimmed: false,
                kind: extra.kind,
            })
            .collect();
        // A mesh of one block is built here, so that a ghost that changes with the pointer does
        // not go out of the picture while a worker builds it.
        for (mesh, index) in self.renderer.missing_blocks(&extras) {
            if block_count(&mesh) == 1 {
                self.renderer
                    .add_block(&mesh, index, build_block(&mesh, index));
            }
        }
        let wanted: Vec<SceneItem> = models
            .iter()
            .flat_map(|model| items(&model.look, 0))
            .chain(extras.iter().cloned())
            .collect();
        let mut missing = self.renderer.missing_blocks(&wanted);
        self.failed.retain(|_, mesh| mesh.strong_count() > 0);
        missing.retain(|(mesh, index)| {
            !self
                .failed
                .contains_key(&(Arc::as_ptr(mesh).addr(), *index))
        });
        let keys: HashSet<(usize, usize)> = missing
            .iter()
            .map(|(mesh, index)| (Arc::as_ptr(mesh).addr(), *index))
            .collect();
        self.building.retain(|key, _| keys.contains(key));
        for (mesh, index) in missing {
            let key = (Arc::as_ptr(&mesh).addr(), index);
            self.building.entry(key).or_insert_with(|| {
                let held = Arc::clone(&mesh);
                let task = pool.submit(Queue::Render, "view.block", move |_| {
                    build_block(&held, index)
                });
                (mesh, task)
            });
        }

        let mut behind = false;
        self.ready
            .retain(|id, _| models.iter().any(|model| model.id == *id));
        for model in models {
            let complete = model.look.iter().all(|(mesh, _)| {
                let address = Arc::as_ptr(mesh).addr();
                !keys.iter().any(|(held, _)| *held == address)
            });
            if complete {
                self.ready.insert(model.id, (model.look.clone(), model.own));
            } else {
                behind = true;
            }
        }

        self.numbers.clear();
        #[cfg(test)]
        self.faint.clear();
        let mut drawn = Vec::new();
        for model in models {
            let Some((parts, own)) = self.ready.get(&model.id) else {
                continue;
            };
            // A model has two numbers, the second for its supports, so that a pick tells them
            // apart.
            let number = 2 * self.numbers.len() as u32;
            self.numbers.push(model.id);
            let lift = if hovered == Some(model.id) {
                HOVER_LIFT
            } else {
                0.0
            };
            let lifted = |colour: [f32; 3]| colour.map(|part| part + (1.0 - part) * lift);
            let kind = if model.faint {
                #[cfg(test)]
                self.faint.push(model.id);
                ItemKind::Faint
            } else {
                ItemKind::Solid
            };
            drawn.extend(items(&parts[..*own], number).map(|item| SceneItem {
                kind,
                colour: lifted(model.colour),
                selected: model.selected,
                dimmed: !model.current,
                ..item
            }));
            drawn.extend(items(&parts[*own..], number + 1).map(|item| SceneItem {
                kind,
                colour: lifted(SUPPORT_COLOUR),
                dimmed: !model.current,
                ..item
            }));
        }
        drawn.extend(extras);
        let view = self.renderer.draw(
            scene.camera,
            size,
            &Scene {
                items: &drawn,
                plate: scene.plate,
                handles: scene.handles,
                cut: scene.cut,
                mark_outside: true,
            },
        );
        let mut egui = self.state.renderer.write();
        let device = &self.state.device;
        let texture = match self.texture {
            Some((id, held)) => {
                if held != size {
                    egui.update_egui_texture_from_wgpu_texture(
                        device,
                        view,
                        wgpu::FilterMode::Linear,
                        id,
                    );
                }
                id
            }
            None => egui.register_native_texture(device, view, wgpu::FilterMode::Linear),
        };
        self.texture = Some((texture, size));
        // A mesh that went for lack of memory is asked for again once it is drawn in view.
        behind |= self
            .renderer
            .missing_blocks(&drawn)
            .iter()
            .any(|(mesh, index)| {
                !self
                    .failed
                    .contains_key(&(Arc::as_ptr(mesh).addr(), *index))
            });
        (texture, behind)
    }

    pub(super) fn request_pick(&mut self, pixels: ScreenRect) {
        self.renderer.request_pick(pixels);
    }

    /// What the last pick saw, nearest first.
    pub(super) fn take_pick(&mut self) -> Option<Vec<Hit>> {
        let hits = self.renderer.take_pick()?;
        let hit = |hit: PickHit| {
            Some(Hit {
                model: *self.numbers.get(hit.object as usize / 2)?,
                support: hit.object % 2 == 1,
                point: hit.point,
            })
        };
        Some(hits.into_iter().filter_map(hit).collect())
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        if let Some((id, _)) = self.texture {
            self.state.renderer.write().free_texture(&id);
        }
    }
}

fn items(parts: &[(Arc<Mesh>, DAffine3)], object: u32) -> impl Iterator<Item = SceneItem> {
    parts.iter().map(move |(mesh, placement)| SceneItem {
        object,
        mesh: Arc::downgrade(mesh),
        placement: *placement,
        colour: [0.0; 3],
        selected: false,
        dimmed: false,
        kind: ItemKind::Solid,
    })
}
