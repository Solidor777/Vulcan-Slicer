// SPDX-License-Identifier: GPL-3.0-only
// Unlit coloured vertices: the plate grid and the handles. Positions are world millimetres.

struct View {
    view_proj: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> view: View;

struct FlatVertex {
    @builtin(position) clip: vec4<f32>,
    @location(0) colour: vec4<f32>,
}

// Flat vertex stage: places a grid or handle vertex in clip space and passes its colour on.
@vertex
fn flat_vs(
    @location(0) position: vec3<f32>,
    @location(1) colour: vec4<f32>,
) -> FlatVertex {
    var out: FlatVertex;
    out.clip = view.view_proj * vec4<f32>(position, 1.0);
    out.colour = colour;
    return out;
}

// Flat fragment stage: the vertex colour, unshaded.
@fragment
fn flat_fs(in: FlatVertex) -> @location(0) vec4<f32> {
    return in.colour;
}