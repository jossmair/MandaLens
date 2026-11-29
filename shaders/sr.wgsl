@group(0) @binding(0) var<storage, read> source: array<f32>;
@group(0) @binding(1) var<storage, read_write> dest: array<f32>;
@group(0) @binding(2) var<storage, read> params: array<u32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let w = params[0];
    let h = params[1];
    let kernel = params[2];
    let cin = params[3];
    let cout = params[4];
    let activation = params[5];
    let index = id.x + id.y * (32768u * 64u);
    if (index >= w * h * cout) { return; }
    let channel = index % cout;
    let p = index / cout;
    let pad = i32(kernel / 2u);
    let x = i32(p % w);
    let y = i32(p / w);
    var value = bitcast<f32>(params[6u + channel]);
    for (var ky = 0u; ky < kernel; ky++) {
        let sy = y + i32(ky) - pad;
        if (sy < 0 || sy >= i32(h)) { continue; }
        for (var kx = 0u; kx < kernel; kx++) {
            let sx = x + i32(kx) - pad;
            if (sx < 0 || sx >= i32(w)) { continue; }
            let pixel = (u32(sy) * w + u32(sx)) * cin;
            let offset = 6u + 2u * cout + ((ky * kernel + kx) * cin) * cout + channel;
            for (var c = 0u; c < cin; c++) {
                value += source[pixel + c] * bitcast<f32>(params[offset + c * cout]);
            }
        }
    }
    if (value < 0.0) {
        if (activation == 1u) { value = 0.0; }
        if (activation == 2u) { value *= bitcast<f32>(params[6u + cout + channel]); }
    }
    if (activation == 3u) { value = tanh(clamp(value, -10.0, 10.0)); }
    dest[index] = value;
}
