// SPDX-License-Identifier: AGPL-3.0-only
// Mesh blocks: the flat-shaded picture, the picture of object numbers and depths and the counts
// of a cut. Positions are world millimetres after the instance's placement.

struct View {
    view_proj: mat4x4<f32>,
    // Perspective: the eye position and 1. Orthographic: the direction to the eye and 0.
    toward_eye: vec4<f32>,
    eye: vec4<f32>,
    forward: vec4<f32>,
    // The plate's size and, in w, 1 to mark what is outside the build volume.
    plate: vec4<f32>,
    // The cut plane: its unit normal and the normal's product with a point of it. All 0 without
    // a cut.
    cut: vec4<f32>,
}

// How far past the build volume a point still counts as inside, millimetres, so that rounding
// does not mark a model that rests on the plate.
const OUTSIDE_SLACK: f32 = 0.01;
// The width of a pair of stripes, along x + y + z, millimetres.
const STRIPE_PERIOD: f32 = 8.0;
const STRIPE_LIGHT: vec3<f32> = vec3<f32>(1.0, 0.2, 0.2);
const STRIPE_DARK: vec3<f32> = vec3<f32>(0.4, 0.0, 0.0);

fn cut_away(world: vec3<f32>) -> bool {
    return dot(view.cut.xyz, world) > view.cut.w;
}

@group(0) @binding(0) var<uniform> view: View;

struct MeshVertex {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) colour: vec4<f32>,
    @location(2) @interpolate(flat) id: u32,
    // -1 where the placement mirrors the mesh, which turns its triangles around, else 1.
    @location(3) @interpolate(flat) turn: f32,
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
    out.turn = sign(dot(cross(x_axis, y_axis), z_axis));
    return out;
}

// Lambert diffuse light at the eye with a 0.25 ambient floor. The face normal is the cross
// product of the screen-space derivatives of the position, so both sides are lit alike.
fn light(world: vec3<f32>) -> f32 {
    let normal = normalize(cross(dpdx(world), dpdy(world)));
    let to_eye = normalize(view.toward_eye.xyz - world * view.toward_eye.w);
    return 0.25 + 0.75 * abs(dot(normal, to_eye));
}

// A marking keeps its colour everywhere: it stands a little off the face it lies on, so on the
// bottom of a model that rests on the plate it is below the build volume though the model is not.
@fragment
fn marking_fs(in: MeshVertex) -> @location(0) vec4<f32> {
    let shade = light(in.world);
    if cut_away(in.world) {
        discard;
    }
    return vec4<f32>(in.colour.rgb * shade, in.colour.a);
}

// Outside the build volume the colour is red with stripes fixed in the world, which tell it apart
// from a red model.
@fragment
fn shade_fs(in: MeshVertex) -> @location(0) vec4<f32> {
    let shade = light(in.world);
    if cut_away(in.world) {
        discard;
    }
    var colour = in.colour.rgb;
    let low = in.world < vec3<f32>(-OUTSIDE_SLACK);
    let high = in.world > view.plate.xyz + OUTSIDE_SLACK;
    if view.plate.w > 0.0 && (any(low) || any(high)) {
        let along = (in.world.x + in.world.y + in.world.z) / STRIPE_PERIOD;
        colour = select(STRIPE_DARK, STRIPE_LIGHT, fract(along) < 0.5);
    }
    // Only the pipeline of ghosts blends, so elsewhere the opacity is 1.
    return vec4<f32>(colour * shade, in.colour.a);
}

// The instance's number and the distance from the eye plane along the view direction.
@fragment
fn pick_fs(in: MeshVertex) -> @location(0) vec2<u32> {
    if cut_away(in.world) {
        discard;
    }
    return vec2<u32>(in.id, bitcast<u32>(dot(in.world - view.eye.xyz, view.forward.xyz)));
}

// +1 for a surface seen from behind and -1 for one seen from the front, of what the cut leaves.
@fragment
fn sum_fs(in: MeshVertex, @builtin(front_facing) front: bool) -> @location(0) f32 {
    if cut_away(in.world) {
        discard;
    }
    return select(1.0, -1.0, front) * in.turn;
}
