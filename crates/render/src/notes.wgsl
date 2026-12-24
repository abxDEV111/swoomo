// E18, E19. Draws a finished picture of a text or a shape. The same formulas are
// in cpu.rs. Change both together: a test compares them.

struct Look {
    area: vec4f,     // x, y, width, height in output pixels
    clip: vec4f,     // nothing shows outside of this
    look: vec4f,     // alpha, corner of the clip, unused, unused
}

@group(0) @binding(0) var<uniform> f: Look;
@group(0) @binding(1) var picture: texture_2d<f32>;

@vertex fn whole(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

fn edge(p: vec2f, r: vec4f, corner: f32) -> f32 {
    let half = r.zw * 0.5;
    let q = abs(p - r.xy - half) - half + corner;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - corner;
}

// The mean of all that one output pixel covers. The picture and the result are
// multiplied by alpha.
fn paint(at: vec2f) -> vec4f {
    let size = vec2f(textureDimensions(picture));
    let step = size / f.area.zw;
    let wide = max(step, vec2f(1.0));
    let middle = (at - f.area.xy) * step;
    let begin = middle - wide * 0.5;
    let end = middle + wide * 0.5;
    let first = max(vec2i(floor(begin)), vec2i(0));
    let last = min(vec2i(ceil(end)), vec2i(size));
    var sum = vec4f(0.0);
    for (var y = first.y; y < last.y; y++) {
        let down = min(end.y, f32(y) + 1.0) - max(begin.y, f32(y));
        for (var x = first.x; x < last.x; x++) {
            let across = min(end.x, f32(x) + 1.0) - max(begin.x, f32(x));
            sum += textureLoad(picture, vec2i(x, y), 0) * (across * down);
        }
    }
    let part = clamp(0.5 - edge(at, f.clip, f.look.y), 0.0, 1.0);
    return sum * (f.look.x * part / (wide.x * wide.y));
}

@fragment fn show(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return paint(at.xy);
}

@fragment fn save(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return paint(at.xy).bgra;
}
