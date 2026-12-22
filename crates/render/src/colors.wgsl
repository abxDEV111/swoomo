// Changes a picture between the video's format (see `Yuv` in crates/media) and
// blue, green, red. The numbers are BT.709 with limited range.

@group(0) @binding(0) var input: texture_2d<f32>;

@vertex fn whole(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment fn from_yuv(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let p = vec2i(at.xy);
    let size = vec2i(textureDimensions(input));
    let color = vec2i(p.x / 2, size.y / 3 * 2 + p.y / 2);
    let y = (textureLoad(input, p, 0).r * 255.0 - 16.0) / 219.0;
    let u = (textureLoad(input, color, 0).r * 255.0 - 128.0) / 224.0;
    let v = (textureLoad(input, color + vec2i(size.x / 2, 0), 0).r * 255.0 - 128.0) / 224.0;
    return vec4f(y + 1.8556 * u, y - 0.187324 * u - 0.468124 * v, y + 1.5748 * v, 1.0);
}

fn light(c: vec3f) -> f32 {
    return dot(c, vec3f(0.0722, 0.7152, 0.2126));
}

@fragment fn to_yuv(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let p = vec2i(at.xy);
    let size = vec2i(textureDimensions(input));
    if p.y < size.y {
        return vec4f((16.0 + 219.0 * light(textureLoad(input, p, 0).rgb)) / 255.0);
    }
    let right = p.x >= size.x / 2;
    let q = vec2i(select(p.x, p.x - size.x / 2, right), p.y - size.y) * 2;
    let c = (textureLoad(input, q, 0).rgb + textureLoad(input, q + vec2i(1, 0), 0).rgb
        + textureLoad(input, q + vec2i(0, 1), 0).rgb + textureLoad(input, q + vec2i(1, 1), 0).rgb) / 4.0;
    let part = select((c.x - light(c)) / 1.8556, (c.z - light(c)) / 1.5748, right);
    return vec4f((128.0 + 224.0 * part) / 255.0);
}
