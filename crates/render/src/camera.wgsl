// L6. Draws the camera's picture over the finished frame. The same formulas are
// in cpu.rs. Change both together: a test compares them.

struct Look {
    area: vec4f,     // x, y, width, height in output pixels
    corner: vec4f,   // corner, alpha, first column, first row
    shadow: vec4f,   // strength, blur, down, unused
    counts: vec4i,   // weights per column and row
}

@group(0) @binding(0) var<uniform> f: Look;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var columns: texture_2d<f32>;
@group(0) @binding(3) var rows: texture_2d<f32>;

@vertex fn whole(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

fn edge(p: vec2f, r: vec4f, corner: f32) -> f32 {
    let half = r.zw * 0.5;
    let q = abs(p - r.xy - half) - half + corner;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - corner;
}

// Across first, then down, as in scene.wgsl.
@fragment fn across(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let p = vec2i(at.xy);
    let x = i32(textureLoad(columns, vec2i(p.x, 0), 0).r);
    var sum = vec3f(0.0);
    for (var i = 0; i < f.counts.x; i++) {
        sum += textureLoad(picture, vec2i(x + i, p.y), 0).rgb * textureLoad(columns, vec2i(p.x, i + 1), 0).r;
    }
    return vec4f(sum, 1.0);
}

// Here, `picture` is what `across` made. Its bytes are blue, green, red.
fn sharp(at: vec2i) -> vec3f {
    let y = i32(textureLoad(rows, vec2i(at.y, 0), 0).r);
    var sum = vec3f(0.0);
    for (var j = 0; j < f.counts.y; j++) {
        sum += textureLoad(picture, vec2i(at.x, y + j), 0).bgr * textureLoad(rows, vec2i(at.y, j + 1), 0).r;
    }
    return clamp(sum, vec3f(0.0), vec3f(1.0));
}

// The result is multiplied by its alpha already.
fn paint(p: vec2f) -> vec4f {
    let s = clamp(0.5 - edge(p - vec2f(0.0, f.shadow.z), f.area, f.corner.x) / (2.0 * f.shadow.y), 0.0, 1.0);
    let shade = f.shadow.x * s * s * (3.0 - 2.0 * s);
    let part = clamp(0.5 - edge(p, f.area, f.corner.x), 0.0, 1.0);
    var c = vec3f(0.0);
    if part > 0.0 {
        c = sharp(vec2i(p) - vec2i(f.corner.zw)) * part;
    }
    return vec4f(c, part + (1.0 - part) * shade) * f.corner.y;
}

@fragment fn show(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return paint(at.xy);
}

@fragment fn save(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return paint(at.xy).bgra;
}
