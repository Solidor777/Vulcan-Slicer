// SPDX-License-Identifier: AGPL-3.0-only
// The flat face of a cut, drawn where the counts of surfaces the cut leaves are above 0.
// Positions are world millimetres.

struct View {
    view_proj: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var sum: texture_multisampled_2d<f32>;

const COLOUR: vec3<f32> = vec3<f32>(0.8, 0.8, 0.6);

@vertex
fn face_vs(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    return view.view_proj * vec4<f32>(position, 1.0);
}

@fragment
fn face_fs(
    @builtin(position) pixel: vec4<f32>,
    @builtin(sample_index) sample: u32,
) -> @location(0) vec4<f32> {
    if textureLoad(sum, vec2<i32>(pixel.xy), sample).r <= 0.0 {
        discard;
    }
    return vec4<f32>(COLOUR, 1.0);
}
