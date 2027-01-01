// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2020-2026 PTRTECH
// Mesh blocks: the flat-shaded picture, the picture of object numbers and depths and the counts
// of a cut. Positions are world millimetres after the instance's placement.

struct View {
    view_proj: mat4x4<f32>,
    // The colour of the face of a cut.
    cut_face: vec4<f32>,
    // Perspective: the eye position and 1. Orthographic: the direction to the eye and 0.
    toward_eye: vec4<f32>,
    eye: vec4<f32>,
    forward: vec4<f32>,
    // The plate's size and, in w, 1 to mark what is outside the build volume.
    plate: vec4<f32>,
    // The cut plane: its unit normal and the normal's product with a point of it. All 0 without
    // a cut.
    cut: vec4<f32>,
    // x: the light, 0 at the eye, 1 studio, 2 none. y: what colours solids, 0 their own, 1 the
    // slope, 2 the layer. z: the height of a layer. w: the number of layers.
    style: vec4<f32>,
    // x: the lower bound of a slab, as cut.w is its upper one; far below everything without a
    // slab. y: 1 where the face of the lower bound is the one filled. z: the width of the lines of a
    // wireframe, in pixels. w: the share of its colour a dimmed object keeps.
    slab: vec4<f32>,
    // The colours of the overhang of a mild slope and of a steep one.
    mild: vec4<f32>,
    steep: vec4<f32>,
    // The two stripes of what lies outside the build volume.
    stripe_light: vec4<f32>,
    stripe_dark: vec4<f32>,
    // What the colours by layer tell beyond the height. x: 0 nothing, 1 the parts, 2 the faces
    // that look down. y: with 1 the number of a cell that stands at 1 on the ramp, with 2 how
    // high above the plate a face counts as low, millimetres.
    detail: vec4<f32>,
    // The size of a cell of the parts, millimetres.
    cell: vec4<f32>,
    // With the parts, colours and in w the shares they stand at; with the faces that look down,
    // the colour on the plate and that of a low face.
    ramp: array<vec4<f32>, 4>,
}

// How far past the build volume a point still counts as inside, and how high above the plate as
// on it, millimetres, so that rounding does not mark a model that rests on the plate.
const OUTSIDE_SLACK: f32 = 0.01;
// The width of a pair of stripes, along x + y + z, millimetres.
const STRIPE_PERIOD: f32 = 8.0;
// How opaque a finding is through what hides it. Source: the issue overlay of UVtools
// (`LayerModel3DView`).
const HIDDEN: f32 = 0.28;
// How opaque what a cut takes away is, where it is drawn. Source: the ghost of the clipped model
// of UVtools (`LayerModel3DView`).
const CUT_PART: f32 = 0.12;
// How far down a face looks, as -z of its unit normal, from which its overhang is mild and from
// which steep. Source: UVtools (`LayerModel3DView`).
const MILD_FROM: f32 = 0.5;
const STEEP_FROM: f32 = 0.7071;
// The directions to the studio's two lights: from the upper left front, and weakly from behind.
const KEY_LIGHT: vec3<f32> = vec3<f32>(-0.45, -0.55, 0.75);
const BACK_LIGHT: vec3<f32> = vec3<f32>(0.4, 0.85, 0.35);
// The flags of an instance.
const HOLDS_SUPPORTS: u32 = 1u;
const IS_SELECTED: u32 = 2u;
const IS_DIMMED: u32 = 4u;
const IS_SUPPORTED: u32 = 8u;
const IS_UNCUT: u32 = 16u;
// How far down a face looks, as -z of its unit normal, from which it is an underside. Source:
// UVtools (`LayerModel3DView`).
const UNDER_FROM: f32 = 0.3;
// How far into a body its cell is read, so that a face on the side of a cell takes the cell of
// the body, millimetres.
const INSIDE: f32 = 0.05;
// How far the colour of a slope or a layer goes toward white on a selected object.
const SELECTED_LIFT: f32 = 0.45;
// How opaque a surface of glass is when seen edge-on, at least.
const RIM: f32 = 0.75;

fn cut_away(world: vec3<f32>, flags: u32) -> bool {
    if (flags & IS_UNCUT) != 0u {
        return false;
    }
    let along = dot(view.cut.xyz, world);
    return along > view.cut.w || along < view.slab.x;
}

@group(0) @binding(0) var<uniform> view: View;
// The colours of the layers, row by row.
@group(0) @binding(1) var layers: texture_2d<f32>;
// The numbers of the cells of the parts.
@group(0) @binding(2) var parts: texture_3d<u32>;

// The colour of the ramp at `share`.
fn ramp_at(share: f32) -> vec3<f32> {
    var colour = view.ramp[0].rgb;
    for (var at = 1u; at < 4u; at++) {
        let below = view.ramp[at - 1u];
        let to = view.ramp[at];
        if share > below.w {
            colour = mix(below.rgb, to.rgb, clamp((share - below.w) / (to.w - below.w), 0.0, 1.0));
        }
    }
    return colour;
}

struct MeshVertex {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) colour: vec4<f32>,
    @location(2) @interpolate(flat) id: u32,
    // -1 where the placement mirrors the mesh, which turns its triangles around, else 1.
    @location(3) @interpolate(flat) turn: f32,
    @location(4) @interpolate(flat) flags: u32,
}

fn place(
    position: vec3<f32>,
    x_axis: vec3<f32>,
    y_axis: vec3<f32>,
    z_axis: vec3<f32>,
    origin: vec3<f32>,
    colour: vec4<f32>,
    id: u32,
    flags: u32,
) -> MeshVertex {
    var out: MeshVertex;
    out.world = mat3x3<f32>(x_axis, y_axis, z_axis) * position + origin;
    out.clip = view.view_proj * vec4<f32>(out.world, 1.0);
    out.colour = colour;
    out.id = id;
    out.flags = flags;
    out.turn = sign(dot(cross(x_axis, y_axis), z_axis));
    return out;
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
    @location(7) flags: u32,
) -> MeshVertex {
    return place(position, x_axis, y_axis, z_axis, origin, colour, id, flags);
}

struct WireVertex {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) colour: vec4<f32>,
    @location(2) @interpolate(flat) turn: f32,
    // 1 at one corner of the triangle and 0 at the other two, so each part is 0 along one side.
    @location(3) corner: vec3<f32>,
    @location(4) @interpolate(flat) flags: u32,
}

// The corners of each triangle follow one another, so the vertex number tells them apart.
@vertex
fn wire_vs(
    @builtin(vertex_index) index: u32,
    @location(0) position: vec3<f32>,
    @location(1) x_axis: vec3<f32>,
    @location(2) y_axis: vec3<f32>,
    @location(3) z_axis: vec3<f32>,
    @location(4) origin: vec3<f32>,
    @location(5) colour: vec4<f32>,
    @location(6) id: u32,
    @location(7) flags: u32,
) -> WireVertex {
    let placed = place(position, x_axis, y_axis, z_axis, origin, colour, id, flags);
    // Written part by part: Direct3D's compiler refuses a write to a computed place of a vector.
    let at = index % 3u;
    let corner = vec3<f32>(f32(at == 0u), f32(at == 1u), f32(at == 2u));
    return WireVertex(placed.clip, placed.world, placed.colour, placed.turn, corner, placed.flags);
}

// The face normal that looks toward the eye: the cross product of the screen-space derivatives of
// the position, so both sides are lit alike.
fn normal_to_eye(world: vec3<f32>) -> vec3<f32> {
    let normal = normalize(cross(dpdx(world), dpdy(world)));
    let to_eye = view.toward_eye.xyz - world * view.toward_eye.w;
    return select(-normal, normal, dot(normal, to_eye) >= 0.0);
}

// Lambert diffuse light over an ambient floor: at the eye, from the studio's lights, or none.
fn lit(normal: vec3<f32>, world: vec3<f32>) -> f32 {
    if view.style.x == 2.0 {
        return 1.0;
    }
    if view.style.x == 1.0 {
        let key = max(dot(normal, normalize(KEY_LIGHT)), 0.0);
        let back = max(dot(normal, normalize(BACK_LIGHT)), 0.0);
        return 0.28 + 0.6 * key + 0.12 * back;
    }
    let to_eye = normalize(view.toward_eye.xyz - world * view.toward_eye.w);
    return 0.25 + 0.75 * abs(dot(normal, to_eye));
}

fn light(world: vec3<f32>) -> f32 {
    return lit(normal_to_eye(world), world);
}

// The colour of a solid: its own, or that of its slope or layer. `normal` looks toward the eye
// and `front` says that the triangle is seen wound counter-clockwise. A slope leaves supports and
// what lies on the plate their own colour.
fn painted(
    own: vec3<f32>,
    world: vec3<f32>,
    normal: vec3<f32>,
    front: bool,
    turn: f32,
    flags: u32,
) -> vec3<f32> {
    if view.style.y == 0.0 {
        return own;
    }
    // The normal that points out of the body.
    let outward = select(-normal, normal, front == (turn > 0.0));
    if view.style.y == 1.0 {
        let down = -outward.z;
        let held = (flags & HOLDS_SUPPORTS) != 0u || world.z <= OUTSIDE_SLACK;
        if down >= MILD_FROM && !held {
            let steepness = min((down - MILD_FROM) / (STEEP_FROM - MILD_FROM), 1.0);
            let slope = mix(view.mild.rgb, view.steep.rgb, steepness);
            return chosen(slope, flags);
        }
    } else {
        let last = max(i32(view.style.w) - 1, 0);
        // Half a layer into the body: slicers sample each layer at its middle, so this is the
        // layer whose cure makes a level face.
        let z = world.z - outward.z * 0.5 * view.style.z;
        let layer = clamp(i32(floor(z / view.style.z)), 0, last);
        let row = i32(textureDimensions(layers).x);
        let colour = textureLoad(layers, vec2<i32>(layer % row, layer / row), 0);
        if view.detail.x == 2.0 && -outward.z > UNDER_FROM {
            if world.z <= OUTSIDE_SLACK {
                return chosen(view.ramp[0].rgb, flags);
            }
            if world.z <= view.detail.y && (flags & (HOLDS_SUPPORTS | IS_SUPPORTED)) == 0u {
                return chosen(view.ramp[1].rgb, flags);
            }
        }
        if colour.a > 0.0 {
            return chosen(colour.rgb, flags);
        }
        if view.detail.x == 1.0 {
            let inside = vec3<f32>(world.xy - outward.xy * INSIDE, z);
            let cell = vec3<i32>(floor(inside / view.cell.xyz));
            let count = vec3<i32>(textureDimensions(parts));
            if all(cell >= vec3<i32>(0)) && all(cell < count) {
                let number = textureLoad(parts, cell, 0).r;
                if number > 0u {
                    return chosen(ramp_at(f32(number) / view.detail.y), flags);
                }
            }
        }
    }
    return own;
}

// `colour` of a slope or a layer as a selected or a dimmed object shows it.
fn chosen(colour: vec3<f32>, flags: u32) -> vec3<f32> {
    var shown = colour;
    if (flags & IS_SELECTED) != 0u {
        shown = mix(shown, vec3<f32>(1.0), SELECTED_LIFT);
    }
    if (flags & IS_DIMMED) != 0u {
        shown *= view.slab.w;
    }
    return shown;
}

// `colour`, or outside the build volume stripes fixed in the world, which tell it apart from a
// model of their colour.
fn outside(colour: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    let low = world < vec3<f32>(-OUTSIDE_SLACK);
    let high = world > view.plate.xyz + OUTSIDE_SLACK;
    if view.plate.w > 0.0 && (any(low) || any(high)) {
        let along = (world.x + world.y + world.z) / STRIPE_PERIOD;
        return select(view.stripe_dark.rgb, view.stripe_light.rgb, fract(along) < 0.5);
    }
    return colour;
}
// A marking keeps its colour everywhere: it stands a little off the face it lies on, so on the
// bottom of a model that rests on the plate it is below the build volume though the model is not.
@fragment
fn marking_fs(in: MeshVertex) -> @location(0) vec4<f32> {
    let shade = light(in.world);
    if cut_away(in.world, in.flags) {
        discard;
    }
    return vec4<f32>(in.colour.rgb * shade, in.colour.a);
}

// A finding where something hides it: its own colour, faint.
@fragment
fn hidden_fs(in: MeshVertex) -> @location(0) vec4<f32> {
    let shade = light(in.world);
    if cut_away(in.world, in.flags) {
        discard;
    }
    return vec4<f32>(in.colour.rgb * shade, HIDDEN);
}

// A ghost or a faint object.
@fragment
fn shade_fs(in: MeshVertex) -> @location(0) vec4<f32> {
    let shade = light(in.world);
    if cut_away(in.world, in.flags) {
        discard;
    }
    // Only the pipeline of ghosts and faint objects blends; elsewhere the opacity is not used.
    return vec4<f32>(outside(in.colour.rgb, in.world) * shade, in.colour.a);
}

// A solid object.
@fragment
fn solid_fs(in: MeshVertex, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let normal = normal_to_eye(in.world);
    if cut_away(in.world, in.flags) {
        discard;
    }
    let colour = painted(in.colour.rgb, in.world, normal, front, in.turn, in.flags);
    return vec4<f32>(outside(colour, in.world) * lit(normal, in.world), in.colour.a);
}

// The depth of a solid alone.
@fragment
fn depth_fs(in: MeshVertex) {
    if cut_away(in.world, in.flags) {
        discard;
    }
}

// A surface of glass: denser the more it is seen edge-on, and less shaded than a solid, so that
// the outline of a body stays visible. Source of the rise toward the outline: the power of one
// minus the cosine to the eye of Schlick's approximation of Fresnel reflection (Schlick, "An
// Inexpensive BRDF Model for Physically-based Rendering", 1994).
@fragment
fn glass_fs(in: MeshVertex, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let normal = normal_to_eye(in.world);
    if cut_away(in.world, in.flags) {
        discard;
    }
    let colour = painted(in.colour.rgb, in.world, normal, front, in.turn, in.flags);
    let to_eye = normalize(view.toward_eye.xyz - in.world * view.toward_eye.w);
    let edge_on = pow(1.0 - abs(dot(normal, to_eye)), 3.0);
    let opacity = mix(in.colour.a, max(in.colour.a, RIM), edge_on);
    let shade = mix(lit(normal, in.world), 1.0, 0.4);
    return vec4<f32>(outside(colour, in.world) * shade, opacity);
}

// A solid object as its edges: the pixels within half a line's width of a side of their triangle,
// those on the rim of a line in part.
@fragment
fn wire_fs(in: WireVertex, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let normal = normal_to_eye(in.world);
    // How much each part of `corner` changes over one pixel.
    let across = dpdx(in.corner);
    let down = dpdy(in.corner);
    let pixels = in.corner / sqrt(across * across + down * down);
    // A pixel centre outside its triangle lies as far from the side as the negative value says.
    let away = abs(min(pixels.x, min(pixels.y, pixels.z)));
    let cover = clamp(0.5 * view.slab.z + 0.5 - away, 0.0, 1.0);
    if cut_away(in.world, in.flags) || cover <= 0.0 {
        discard;
    }
    let colour = painted(in.colour.rgb, in.world, normal, front, in.turn, in.flags);
    return vec4<f32>(outside(colour, in.world) * lit(normal, in.world), cover);
}

// What a cut takes away, faint.
@fragment
fn cut_part_fs(in: MeshVertex, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let normal = normal_to_eye(in.world);
    if !cut_away(in.world, in.flags) {
        discard;
    }
    let colour = painted(in.colour.rgb, in.world, normal, front, in.turn, in.flags);
    return vec4<f32>(colour * lit(normal, in.world), CUT_PART);
}

// The instance's number and the distance from the eye plane along the view direction.
@fragment
fn pick_fs(in: MeshVertex) -> @location(0) vec2<u32> {
    if cut_away(in.world, in.flags) {
        discard;
    }
    return vec2<u32>(in.id, bitcast<u32>(dot(in.world - view.eye.xyz, view.forward.xyz)));
}

// +1 for a surface seen from behind and -1 for one seen from the front, of what lies on the kept
// side of the plane whose face is filled. A slab's other plane is left out: the count is that of
// the winding at the face only while the ray goes on to where it ends.
@fragment
fn sum_fs(in: MeshVertex, @builtin(front_facing) front: bool) -> @location(0) f32 {
    // The face of the cut is filled in the object that is cut alone.
    let along = dot(view.cut.xyz, in.world);
    let outside = select((along > view.cut.w), (along < view.slab.x), (view.slab.y > 0.0));
    if outside || (in.flags & IS_UNCUT) != 0u {
        discard;
    }
    return select(1.0, -1.0, front) * in.turn;
}
