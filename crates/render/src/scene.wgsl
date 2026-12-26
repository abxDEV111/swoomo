// One triangle covers the output, and this works out each pixel. The same
// formulas are in cpu.rs. Change both together: a test compares them.

struct Frame {
    first_color: vec4f,   // background, top left
    last_color: vec4f,    // background, bottom right
    inset_color: vec4f,
    card: vec4f,          // x, y, width, height
    picture: vec4f,
    view: vec4f,
    cursor: vec4f,        // x and y of the image's corner, scale, 1 to draw it
    corners: vec4f,       // card, picture, zoom, 1 to draw the wall
    shadow: vec4f,        // strength, blur, down, unused
    counts: vec4i,        // weights per column and row, rings, copies of the pointer
    trail: vec4f,         // x and y of the pointer's way, its alpha, unused
    rings: array<vec4f, 16>, // x, y, radius, width; then colour and alpha
    dim: vec4f,           // how dark the rest is, lights, magnifying glasses, unused
    lights: array<vec4f, 24>, // place; corner, softness, part, unused; line's width and alpha
    source: vec4f,        // the part of the recording on the card, in its pixels
    part: vec4f,          // from where to where it may be read: left, top, right, bottom
    lenses: array<vec4f, 12>, // middle, radius, level; line, alpha, thin line; shadow
}

@group(0) @binding(0) var<uniform> f: Frame;
@group(0) @binding(1) var recording: texture_2d<f32>;
@group(0) @binding(2) var columns: texture_2d<f32>;
@group(0) @binding(3) var rows: texture_2d<f32>;
@group(0) @binding(4) var pointer: texture_2d<f32>;
@group(0) @binding(5) var wall: texture_2d<f32>;
@group(0) @binding(6) var original: texture_2d<f32>;

@vertex fn whole(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

// Distance to the edge of a rounded rectangle. Negative inside.
fn edge(p: vec2f, r: vec4f, corner: f32) -> f32 {
    let half = r.zw * 0.5;
    let q = abs(p - r.xy - half) - half + corner;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - corner;
}

// The recording is scaled across first, and down while drawing. That takes far
// fewer steps than both at once. Results go below 0 and above 1 in between.
@fragment fn across(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let p = vec2i(at.xy);
    let x = i32(textureLoad(columns, vec2i(p.x, 0), 0).r);
    var sum = vec3f(0.0);
    for (var i = 0; i < f.counts.x; i++) {
        sum += textureLoad(recording, vec2i(x + i, p.y), 0).rgb * textureLoad(columns, vec2i(p.x, i + 1), 0).r;
    }
    return vec4f(sum, 1.0);
}

// Here, `recording` is what `across` made. Its bytes are blue, green, red.
fn sharp(at: vec2i) -> vec3f {
    let y = i32(textureLoad(rows, vec2i(at.y, 0), 0).r);
    var sum = vec3f(0.0);
    for (var j = 0; j < f.counts.y; j++) {
        sum += textureLoad(recording, vec2i(at.x, y + j), 0).bgr * textureLoad(rows, vec2i(at.y, j + 1), 0).r;
    }
    return clamp(sum, vec3f(0.0), vec3f(1.0));
}

// The recording with everything dark but the lights.
fn lit(c: vec3f, p: vec2f) -> vec3f {
    let zoom = f.corners.z;
    var light = 0.0;
    var glow = 0.0;
    for (var i = 0; i < i32(f.dim.y); i++) {
        let l = f.lights[i * 3 + 1];
        let line = f.lights[i * 3 + 2];
        let d = edge(p, f.lights[i * 3], l.x);
        let s = clamp(0.5 - d / l.y, 0.0, 1.0);
        light = max(light, s * s * (3.0 - 2.0 * s) * l.z);
        glow = max(glow, clamp(0.5 - (abs(d) - line.x * 0.5) * zoom, 0.0, 1.0) * line.y);
    }
    return mix(c * (1.0 - f.dim.x * (1.0 - light)), vec3f(1.0), glow);
}

fn dot_of(p: vec2i, size: vec2i) -> vec4f {
    if any(p < vec2i(0)) || any(p >= size) { return vec4f(0.0); }
    let c = textureLoad(pointer, p, 0);
    return vec4f(c.rgb * c.a, c.a);
}

// The pointer at a place between its pixels.
fn copy_at(q: vec2f, size: vec2i) -> vec4f {
    if any(q <= vec2f(-1.0)) || any(q >= vec2f(size)) { return vec4f(0.0); }
    let i = vec2i(floor(q));
    let part = q - floor(q);
    return mix(mix(dot_of(i, size), dot_of(i + vec2i(1, 0), size), part.x),
               mix(dot_of(i + vec2i(0, 1), size), dot_of(i + vec2i(1, 1), size), part.x), part.y);
}

// The picture behind the recording, at a part of the canvas from 0 to 1.
fn wall_at(part: vec2f) -> vec3f {
    let last = vec2i(textureDimensions(wall)) - 1;
    let q = clamp(part * vec2f(last + 1) - 0.5, vec2f(0.0), vec2f(last));
    let i = vec2i(q);
    let j = min(i + 1, last);
    let between = q - vec2f(i);
    return mix(mix(textureLoad(wall, i, 0).rgb, textureLoad(wall, vec2i(j.x, i.y), 0).rgb, between.x),
               mix(textureLoad(wall, vec2i(i.x, j.y), 0).rgb, textureLoad(wall, j, 0).rgb, between.x), between.y);
}

// Everything behind the recording. One pixel is 1 / zoom wide.
fn behind(p: vec2f, zoom: f32) -> vec3f {
    let canvas = f.view.zw * f.corners.z;
    var c = mix(f.first_color.rgb, f.last_color.rgb, clamp(dot(p / canvas, vec2f(0.5)), 0.0, 1.0));
    if f.corners.w > 0.0 {
        c = wall_at(p / canvas);
    }

    if f.shadow.x > 0.0 {
        let d = edge(p - vec2f(0.0, f.shadow.z), f.card, f.corners.x);
        let s = clamp(0.5 - d / (2.0 * f.shadow.y), 0.0, 1.0);
        c *= 1.0 - f.shadow.x * s * s * (3.0 - 2.0 * s);
    }
    let card = clamp(0.5 - edge(p, f.card, f.corners.x) * zoom, 0.0, 1.0);
    return mix(c, f.inset_color.rgb, card);
}

fn catmull_rom(v: f32) -> f32 {
    let x = abs(v);
    if x < 1.0 { return (1.5 * x - 2.5) * x * x + 1.0; }
    if x < 2.0 { return ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0; }
    return 0.0;
}

// The original recording around one of its places, as taps.rs does it. `step` is
// how many of its pixels one output pixel covers.
fn spot(at: vec2f, step: vec2f) -> vec3f {
    let wide = clamp(step, vec2f(1.0), vec2f(9.5));
    let first = vec2i(max(floor(at - 2.0 * wide), f.part.xy));
    let count = clamp(vec2i(min(ceil(at + 2.0 * wide), f.part.zw)) - first, vec2i(0), vec2i(40));
    var weights: array<f32, 40>;
    var across = 0.0;
    for (var i = 0; i < count.x; i++) {
        weights[i] = catmull_rom((f32(first.x + i) + 0.5 - at.x) / wide.x);
        across += weights[i];
    }
    var down = 0.0;
    var sum = vec3f(0.0);
    for (var j = 0; j < count.y; j++) {
        let w = catmull_rom((f32(first.y + j) + 0.5 - at.y) / wide.y);
        down += w;
        for (var i = 0; i < count.x; i++) {
            sum += textureLoad(original, first + vec2i(i, j), 0).bgr * (w * weights[i]);
        }
    }
    if abs(across) < 0.001 || abs(down) < 0.001 { return vec3f(0.0); }
    return clamp(sum / (across * down), vec3f(0.0), vec3f(1.0));
}

// Z5. The magnifying glasses over a colour.
fn glasses(under: vec3f, p: vec2f) -> vec3f {
    var c = under;
    for (var i = 0; i < i32(f.dim.z); i++) {
        let l = f.lenses[i * 3];
        let look = f.lenses[i * 3 + 1];
        let shadow = f.lenses[i * 3 + 2];
        let d = length(p - l.xy) - l.z;
        let s = clamp(0.5 - (length(p - l.xy - vec2f(0.0, shadow.z)) - l.z) / (2.0 * shadow.y), 0.0, 1.0);
        let shade = shadow.x * s * s * (3.0 - 2.0 * s);
        let part = clamp(0.5 - d * f.corners.z, 0.0, 1.0);
        var glass = vec3f(0.0);
        if part > 0.0 {
            let zoom = f.corners.z * l.w;
            let q = l.xy + (p - l.xy) / l.w;
            var rim = 0.0;
            glass = behind(q, zoom);
            let picture = clamp(0.5 - edge(q, f.picture, f.corners.y) * zoom, 0.0, 1.0);
            if picture > 0.0 {
                let scale = f.source.zw / f.picture.zw;
                glass = mix(glass, spot(f.source.xy + (q - f.picture.xy) * scale, scale / zoom), picture);
            }
            if look.z > 0.0 {
                rim = clamp(0.5 + (d + look.z) * f.corners.z, 0.0, 1.0);
            }
            if look.x > 0.0 {
                glass = mix(glass, vec3f(1.0), clamp(0.5 + (d + look.x) * f.corners.z, 0.0, 1.0));
            }
            glass = mix(glass, vec3f(0.55), rim);
        }
        c = c * (1.0 - (part + (1.0 - part) * shade) * look.y) + glass * part * look.y;
    }
    return c;
}

// Everything below texts and shapes.
fn ground(at: vec4f) -> vec3f {
    let zoom = f.corners.z;
    let p = f.view.xy + at.xy / zoom;
    var c = behind(p, zoom);
    let picture = clamp(0.5 - edge(p, f.picture, f.corners.y) * zoom, 0.0, 1.0);
    if picture > 0.0 {
        var screen = sharp(vec2i(at.xy));
        if f.dim.y > 0.0 {
            screen = lit(screen, p);
        }
        c = mix(c, screen, picture);
    }
    return glasses(c, p);
}

// Clicks and the pointer over a colour that is multiplied by its alpha.
fn marks(under: vec4f, at: vec4f) -> vec4f {
    let zoom = f.corners.z;
    let p = f.view.xy + at.xy / zoom;
    var c = under.rgb;
    var alpha = under.a;
    for (var i = 0; i < f.counts.z; i++) {
        let r = f.rings[i * 2];
        let color = f.rings[i * 2 + 1];
        let off = abs(length(p - r.xy) - r.z + r.w * 0.5) - r.w * 0.5;
        let part = clamp(0.5 - off * zoom, 0.0, 1.0) * color.a;
        c = mix(c, color.rgb, part);
        alpha = mix(alpha, 1.0, part);
    }
    if f.cursor.w > 0.0 {
        let size = vec2i(textureDimensions(pointer));
        let q = (p - f.cursor.xy) / f.cursor.z - 0.5;
        let way = f.trail.xy / f.cursor.z;
        let half = abs(way) * 0.5;
        if all(q > vec2f(-1.0) - half) && all(q < vec2f(size) + half) {
            var sum = vec4f(0.0);
            for (var i = 0; i < f.counts.w; i++) {
                sum += copy_at(q - way * ((f32(i) + 0.5) / f32(f.counts.w) - 0.5), size);
            }
            sum *= f.trail.z / f32(f.counts.w);
            c = c * (1.0 - sum.a) + sum.rgb;
            alpha = alpha * (1.0 - sum.a) + sum.a;
        }
    }
    return vec4f(c, alpha);
}

fn paint(at: vec4f) -> vec4f {
    return vec4f(marks(vec4f(ground(at), 1.0), at).rgb, 1.0);
}

// For the screen.
@fragment fn show(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return paint(at);
}

// Blue first, as in the recording's pictures.
@fragment fn save(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return paint(at).bgra;
}

// With texts and shapes, these go below and above them.
@fragment fn show_ground(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return vec4f(ground(at), 1.0);
}

@fragment fn save_ground(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return vec4f(ground(at), 1.0).bgra;
}

@fragment fn show_marks(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return marks(vec4f(0.0), at);
}

@fragment fn save_marks(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return marks(vec4f(0.0), at).bgra;
}
