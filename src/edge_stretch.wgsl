// Copyright 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// Port of StretchShaderFactory.cpp. CONTENT_DISTANCE_STRETCHED is 1.
struct Params { rect: vec4<f32>, pull: vec2<f32>, padding: vec2<f32> };
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<uniform> p: Params;

@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let xy = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(xy * 2.0 - 1.0, 0.0, 1.0);
}

fn source_pos(x: f32, pull: f32) -> f32 {
    if pull == 0.0 { return x; }
    let d = abs(pull);
    let offset = select(1.0 - x, x, pull < 0.0);
    let pos = 1.0 / (1.0 + d) - offset / (1.0 + d * mix(1.0, offset, 0.7));
    return select(pos, 1.0 - pos, pull < 0.0);
}

@fragment fn fs(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = (pixel.xy - p.rect.xy) / p.rect.zw;
    if any(uv < vec2(0.0)) || any(uv >= vec2(1.0)) { discard; }
    let warped = vec2(source_pos(uv.x, p.pull.x), source_pos(uv.y, p.pull.y));
    let sample_px = clamp(p.rect.xy + warped * p.rect.zw,
        p.rect.xy + 0.5, p.rect.xy + p.rect.zw - 0.5);
    return textureSampleLevel(source, linear_sampler, sample_px / vec2<f32>(textureDimensions(source)), 0.0);
}
