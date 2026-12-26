struct Strip {
    canvas: vec4<f32>,
    place: vec4<f32>,
    columns: vec4<f32>,
    low: vec4<f32>,
    mid: vec4<f32>,
    high: vec4<f32>,
}
@group(0) @binding(0) var<uniform> strip: Strip;
@group(0) @binding(1) var bands: texture_2d<f32>;

struct WaveOut {
    @builtin(position) pos: vec4<f32>,
    // x in CSS pixels, y from -1 (top) to 1 (bottom).
    @location(0) at: vec2<f32>,
}

fn corner(i: u32) -> vec2<f32> {
    return vec2<f32>(f32(i & 1u), f32(i >> 1u));
}

fn clip(p: vec2<f32>, size: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(p.x / size.x * 2.0 - 1.0, 1.0 - p.y / size.y * 2.0, 0.0, 1.0);
}

@vertex
fn wave_vs(@builtin(vertex_index) i: u32) -> WaveOut {
    let c = corner(i);
    var o: WaveOut;
    o.pos = clip(vec2<f32>(c.x * strip.canvas.x, strip.place.x + c.y * strip.place.y), strip.canvas.xy);
    o.at = vec2<f32>(c.x * strip.canvas.x, c.y * 2.0 - 1.0);
    return o;
}

fn column(i: i32) -> vec3<f32> {
    if (i < 0 || i >= i32(strip.columns.w)) {
        return vec3<f32>(0.0);
    }
    return textureLoad(bands, vec2<i32>(i % 2048, i / 2048), 0).rgb;
}

// Average over the pixel, pulled towards the peak so that transients stay sharp.
fn bands_at(from_col: f32, width: f32) -> vec3<f32> {
    let base = i32(strip.columns.x);
    if (width <= 1.0) {
        let c = from_col + width * 0.5 - 0.5;
        let f = floor(c);
        return mix(column(base + i32(f)), column(base + i32(f) + 1), c - f);
    }
    var sum = vec3<f32>(0.0);
    var top = vec3<f32>(0.0);
    let first = floor(from_col);
    let steps = min(i32(ceil(width)) + 1, 24);
    for (var k = 0; k < steps; k = k + 1) {
        let a = first + f32(k);
        let cover = clamp(min(a + 1.0, from_col + width) - max(a, from_col), 0.0, 1.0);
        let v = column(base + i32(a));
        sum = sum + v * cover;
        top = max(top, v * min(cover * 2.0, 1.0));
    }
    return mix(sum / width, top, 0.6);
}

@fragment
fn wave_fs(in: WaveOut) -> @location(0) vec4<f32> {
    let px = 1.0 / strip.canvas.z;
    let per_px = strip.columns.z;
    let v = bands_at(strip.columns.y + (in.at.x - px * 0.5) * per_px, per_px * px);
    let y = abs(in.at.y);
    // One device pixel of smoothing at the edge.
    let soft = 2.0 / (strip.place.y * strip.canvas.z);
    let inside = 1.0 - smoothstep(v - soft, v + soft, vec3<f32>(y));
    let low = strip.low.rgb;
    let mid = strip.mid.rgb;
    let high = strip.high.rgb;
    var rgb = low;
    rgb = mix(rgb, mix(low, mid, 0.75), inside.g);
    rgb = mix(rgb, high, inside.b * 0.9);
    let a = max(inside.r, max(inside.g, inside.b));
    return vec4<f32>(rgb, a);
}

@group(0) @binding(0) var<uniform> screen: vec4<f32>;

struct QuadOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
}

@vertex
fn quad_vs(@builtin(vertex_index) i: u32, @location(0) rect: vec4<f32>, @location(1) color: vec4<f32>) -> QuadOut {
    var o: QuadOut;
    o.pos = clip(rect.xy + corner(i) * rect.zw, screen.xy);
    o.color = color;
    return o;
}

@fragment
fn quad_fs(in: QuadOut) -> @location(0) vec4<f32> {
    return in.color;
}
