struct Params {
    output_rows: vec4<u32>,
    modes: vec4<u32>,
    flags: vec4<u32>,
    project_x: vec4<f32>,
    project_y: vec4<f32>,
    project_z: vec4<f32>,
    region: vec4<f32>,
    base: vec4<f32>,
    low: vec4<f32>,
    high: vec4<f32>,
    gain: vec4<f32>,
    basic: vec4<f32>,
    levels: vec4<f32>,
    effects: vec4<f32>,
    clipping: vec4<f32>,
    temperature: vec4<f32>,
    tint: vec4<f32>,
};

@group(0) @binding(0) var scan: texture_2d<u32>;
@group(0) @binding(1) var<storage, read_write> output_pixels: array<vec2<u32>>;
@group(0) @binding(2) var<uniform> p: Params;

const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);
const ONE: vec3<f32> = vec3<f32>(1.0);
const ZERO: vec3<f32> = vec3<f32>(0.0);

fn srgb_decode(v: vec3<f32>) -> vec3<f32> {
    return select(v / 12.92, pow((v + 0.055) / 1.055, vec3<f32>(2.4)), v > vec3<f32>(0.04045));
}

fn srgb_encode(v: vec3<f32>) -> vec3<f32> {
    let positive = max(v, ZERO);
    return select(positive * 12.92, 1.055 * pow(positive, vec3<f32>(1.0 / 2.4)) - 0.055,
        positive > vec3<f32>(0.0031308));
}

fn read_scan(at: vec2<i32>, bounds: vec2<i32>) -> vec3<f32> {
    let raw = vec3<f32>(textureLoad(scan, clamp(at, vec2<i32>(0), bounds - vec2<i32>(1)), 0).rgb) / 65535.0;
    if p.modes.z == 1u { return srgb_decode(raw); }
    return raw;
}

fn project(uv: vec2<f32>) -> vec2<f32> {
    let q = vec3<f32>(p.region.xy + uv * p.region.zw, 1.0);
    return vec2<f32>(dot(p.project_x.xyz, q), dot(p.project_y.xyz, q)) / dot(p.project_z.xyz, q);
}

fn invert(uv: vec2<f32>) -> vec3<f32> {
    let bounds = vec2<i32>(textureDimensions(scan));
    let px = project(uv) * vec2<f32>(bounds) - 0.5;
    let top = vec2<i32>(floor(px));
    let f = fract(px);
    let line_a = mix(read_scan(top, bounds), read_scan(top + vec2<i32>(1, 0), bounds), f.x);
    let line_b = mix(read_scan(top + vec2<i32>(0, 1), bounds), read_scan(top + vec2<i32>(1, 1), bounds), f.x);
    var trans = mix(line_a, line_b, f.y);
    if p.modes.x == 2u { return trans; }
    if p.modes.x == 1u { trans = vec3<f32>(dot(trans, LUMA)); }
    let ratio = max(trans / p.base.xyz, vec3<f32>(0.000015));
    let density = -log2(ratio) * p.gain.xyz;
    var signal = ONE - exp2(-density * 0.70);
    if p.modes.y == 1u { signal = density * 0.25; }
    if p.modes.y == 2u { signal = (ONE - ratio) * p.gain.xyz; }
    let normalized = max((signal - p.low.xyz) / (p.high.xyz - p.low.xyz), ZERO);
    if p.modes.y == 0u { return pow(normalized, vec3<f32>(1.45)); }
    return normalized;
}

fn neighbor_average(uv: vec2<f32>, delta: vec2<f32>, highlight_only: bool) -> vec3<f32> {
    let offsets = array<vec2<f32>, 4>(vec2<f32>(1.0, 0.0), vec2<f32>(-1.0, 0.0),
        vec2<f32>(0.0, -1.0), vec2<f32>(0.0, 1.0));
    var sum = ZERO;
    for (var i = 0u; i < 4u; i += 1u) {
        let at = clamp(uv + offsets[i] * delta, vec2<f32>(0.0), vec2<f32>(1.0));
        let color = invert(at);
        var weight = 1.0;
        if highlight_only { weight = smoothstep(0.38, 0.94, dot(color, LUMA)); }
        sum += color * weight;
    }
    return sum * 0.25;
}

fn soft_white(v: vec3<f32>) -> vec3<f32> {
    let above = max(v - 0.89, ZERO);
    return select(v, vec3<f32>(0.89) + above / (ONE + above / 0.11), v > vec3<f32>(0.89));
}

fn grade(input: vec3<f32>) -> vec3<f32> {
    var value = input * exp2(p.basic.x);
    if p.modes.x != 1u {
        let y = clamp(dot(srgb_encode(value), LUMA), 0.0, 1.0);
        let shadows = 1.0 - smoothstep(0.07, 0.49, y);
        let highs = smoothstep(0.49, 0.93, y);
        let mid = 1.0 - shadows - highs;
        let weights = vec4<f32>(1.0, mid, highs, shadows);
        let temperature = dot(p.temperature, weights);
        let tint = dot(p.tint, weights);
        value *= exp2(vec3<f32>(temperature * 0.72 + tint * 0.27, -tint * 0.44,
            -temperature * 0.80 + tint * 0.31));
    }
    var display = srgb_encode(value);
    let l = dot(display, LUMA);
    let y = clamp(l, 0.0, 1.0);
    let s = y * (1.0 - y) * (2.0 * y - 1.0);
    var curve = 0.0;
    if p.modes.w == 1u { curve = -0.36 * s; }
    if p.modes.w == 2u { curve = 1.05 * s; }
    if p.modes.w == 3u { curve = (0.5 - y) * 0.22; }
    let lights = smoothstep(0.35, 0.83, y) * (1.0 - y);
    let darks = (1.0 - smoothstep(0.14, 0.64, y)) * y;
    let whites = smoothstep(0.64, 1.0, y);
    let blacks = 1.0 - smoothstep(0.0, 0.37, y);
    let tonal_weights = vec4<f32>(lights * 0.60, darks * 0.80, whites * 0.24, blacks * 0.24);
    let contrast = (l - 0.5) * (exp2(p.basic.z * 0.84) - 1.0);
    let brightness = p.basic.y * 0.30 * (0.25 + 3.0 * y * (1.0 - y));
    display += vec3<f32>(curve + contrast + brightness + dot(p.levels, tonal_weights));
    let gray = dot(display, LUMA);
    display = mix(vec3<f32>(gray), display, 1.0 + p.basic.w);
    display = mix(display, vec3<f32>(0.36), p.effects.y * 0.24);
    display = (display - p.clipping.y) / (1.0 - p.clipping.x - p.clipping.y);
    if p.flags.x == 1u { display = soft_white(display); }
    if p.flags.y == 1u {
        let below = max(vec3<f32>(0.10) - display, ZERO);
        display = select(display, vec3<f32>(0.10) - below / (ONE + below / 0.10), display < vec3<f32>(0.1));
    }
    return clamp(display, ZERO, ONE);
}

@compute @workgroup_size(8, 8)
fn process(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= p.output_rows.x || id.y >= p.output_rows.w { return; }
    let size = vec2<f32>(p.output_rows.xy);
    let uv = (vec2<f32>(f32(id.x), f32(id.y + p.output_rows.z)) + 0.5) / size;
    var color = invert(uv);
    if p.effects.z > 0.0 {
        let blur = neighbor_average(uv, max(vec2<f32>(1.0) / size, vec2<f32>(0.00045)), false);
        color = max(color + (color - blur) * p.effects.z * 0.65, ZERO);
    }
    if p.effects.x > 0.0 {
        let bloom = neighbor_average(uv, vec2<f32>(0.007), true);
        color += bloom * p.effects.x * 0.36;
    }
    let result = vec3<u32>(round(grade(color) * 65535.0));
    output_pixels[id.y * p.output_rows.x + id.x] = vec2<u32>(result.x | (result.y << 16u), result.z);
}
