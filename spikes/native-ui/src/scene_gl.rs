//! The same scene in plain OpenGL, for drivers that wgpu rejects.
//! GLSL 1.20 and ES 1.00 keep it working on OpenGL 2.1 and ES 2.0.

use eframe::egui::{PaintCallback, Rect};
use eframe::egui_glow::CallbackFn;
use eframe::glow::{self, HasContext};
use std::sync::Arc;

const VERTEX: &str = "attribute vec2 a; varying vec2 uv;
void main() { uv = vec2(a.x + 1.0, 1.0 - a.y) / 2.0; gl_Position = vec4(a, 0.0, 1.0); }";
const FRAGMENT: &str = "varying vec2 uv; uniform float time;
void main() {
    vec2 c = vec2(0.5 + 0.35 * cos(time * 2.0), 0.5 + 0.35 * sin(time * 3.0));
    float d = distance(uv * vec2(1.777, 1.0), c * vec2(1.777, 1.0));
    float glow = 1.0 - smoothstep(0.1, 0.12, d);
    float grid = step(0.96, fract(uv.x * 32.0 + time)) * 0.15;
    gl_FragColor = vec4(vec3(0.07, 0.08, 0.1) + vec3(1.0, 0.48, 0.27) * glow + grid, 1.0);
}";

#[derive(Clone, Copy)]
pub struct Scene {
    program: glow::Program,
    buffer: glow::Buffer,
    vao: Option<glow::VertexArray>,
}

impl Scene {
    pub fn new(gl: &glow::Context) -> Result<Self, String> {
        // SAFETY: plain GL calls on the context eframe made current for us.
        unsafe {
            let head = if gl.version().is_embedded { "#version 100\nprecision highp float;\n" } else { "#version 120\n" };
            let program = gl.create_program()?;
            for (kind, source) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                let s = gl.create_shader(kind)?;
                gl.shader_source(s, &format!("{head}{source}"));
                gl.compile_shader(s);
                if !gl.get_shader_compile_status(s) {
                    return Err(gl.get_shader_info_log(s));
                }
                gl.attach_shader(program, s);
            }
            gl.bind_attrib_location(program, 0, "a");
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            let buffer = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytemuck::cast_slice(&[-1f32, -1.0, 3.0, -1.0, -1.0, 3.0]), glow::STATIC_DRAW);
            Ok(Self { program, buffer, vao: gl.create_vertex_array().ok() })
        }
    }

    pub fn paint(self, rect: Rect, time: f32) -> PaintCallback {
        PaintCallback {
            rect,
            callback: Arc::new(CallbackFn::new(move |_, painter| {
                let gl = painter.gl();
                // SAFETY: as above; egui restores its own state after a callback.
                unsafe {
                    gl.use_program(Some(self.program));
                    if self.vao.is_some() {
                        gl.bind_vertex_array(self.vao);
                    }
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.buffer));
                    gl.enable_vertex_attrib_array(0);
                    gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);
                    gl.uniform_1_f32(gl.get_uniform_location(self.program, "time").as_ref(), time);
                    gl.draw_arrays(glow::TRIANGLES, 0, 3);
                }
            })),
        }
    }
}
