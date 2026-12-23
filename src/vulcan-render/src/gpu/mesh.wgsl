// SPDX-License-Identifier: AGPL-3.0-only
// Mesh blocks: the flat-shaded picture and the picture of object numbers and depths. Positions
// are world millimetres after the instance's placement.

struct View {
    view_proj: mat4x4<f32>,
    // Perspective: the eye position and 1. Orthographic: the direction to the eye and 0.
    toward_eye: vec4<f32>,
    eye: vec4<f32>,
    forward: vec4<f32>,
}

@group(0) @binding(0) var<uniform> view: View;

struct MeshVertex {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) colour: vec4<f32>,
    @location(2) @interpolate(flat) id: u32,
}

@vertex
fn mesh_vs(
    @location(0) position: vec3<f32>,
    @location(1) x_axis: vec3<f32>,
    @location(2) y_axis: vec3<f32>,
    @location(3) z_axis: vec3<f32>,
    @location(4) origin: vec3<f32>,
    @location(5) colour: vec4<f32>,
    @location(6) id: u32,
) -> MeshVertex {
    var out: MeshVertex;
    out.world = mat3x3<f32>(x_axis, y_axis, z_axis) * position + origin;
    out.clip = view.view_proj * vec4<f32>(out.world, 1.0);
    out.colour = colour;
    out.id = id;
    return out;
}

// Lambert diffuse light at the eye with a 0.25 ambient floor. The face normal is the cross
// product of the screen-space derivatives of the position, so both sides are lit alike.
@fragment
fn shade_fs(in: MeshVertex) -> @location(0) vec4<f32> {
    let normal = normalize(cross(dpdx(in.world), dpdy(in.world)));
    let to_eye = normalize(view.toward_eye.xyz - in.world * view.toward_eye.w);
    let shade = 0.25 + 0.75 * abs(dot(normal, to_eye));
    return vec4<f32>(in.colour.rgb * shade, 1.0);
}

// The instance's number and the distance from the eye plane along the view direction.
@fragment
fn pick_fs(in: MeshVertex) -> @location(0) vec2<u32> {
    return vec2<u32>(in.id, bitcast<u32>(dot(in.world - view.eye.xyz, view.forward.xyz)));
}
