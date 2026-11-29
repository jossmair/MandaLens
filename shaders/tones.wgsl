struct Tone {
    values: array<u32, 256>,
    gains: vec4<f32>,
    shifts: vec4<f32>,
    saturation: f32,
    invert: u32,
    count: u32,
}

@group(0) @binding(0) var<storage, read> source: array<u32>;
@group(0) @binding(1) var<storage, read_write> output: array<u32>;
@group(0) @binding(2) var<storage, read> tone: Tone;

fn byte(value: vec3<f32>) -> vec3<u32> {
    return vec3<u32>(floor(clamp(value, vec3(0.0), vec3(255.0)) + vec3(0.5)));
}

fn luminance(rgb: vec3<u32>) -> u32 {
    return (54 * rgb.r + 183 * rgb.g + 19 * rgb.b + 128) >> 8;
}

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.x + id.y * 4194304;
    if index >= tone.count {
        return;
    }
    let px = source[index];
    var rgb = byte(vec3<f32>(vec3(px & 255, (px >> 8) & 255, (px >> 16) & 255))
        * tone.gains.xyz + tone.shifts.xyz);
    let y = luminance(rgb);
    rgb = byte(vec3<f32>(rgb) + vec3(f32(tone.values[y]) - f32(y)));
    let l = f32(luminance(rgb));
    rgb = byte(vec3(l) + tone.saturation * (vec3<f32>(rgb) - vec3(l)));
    if tone.invert != 0 {
        rgb = vec3<u32>(255) - rgb;
    }
    output[index] = rgb.r | (rgb.g << 8) | (rgb.b << 16) | (px & 0xff000000u);
}
