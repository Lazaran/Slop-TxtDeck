//! GPU drawing of the cloud's points: shaded balls with a per-pixel rainbow shimmer for every tag.
//! Runs as an egui paint callback on the same OpenGL context egui draws with. If anything about it
//! fails (old driver, compile error) the cloud falls back to the painted version.

use eframe::egui_glow::glow::{self, HasContext};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;

/// Floats per vertex: pos(2) uv(2) base rgba(4) misc(4: radius, phase, tag count, unused) tags 5*rgb(15).
pub const FLOATS: usize = 27;
pub const MAX_TAGS: usize = 5;

#[derive(Default)]
pub struct Shared {
    state: Mutex<Option<Gpu>>,
    /// 0 = not tried yet, 1 = working, 2 = failed (use the painted fallback)
    pub status: AtomicU8,
}

impl Shared {
    pub fn failed(&self) -> bool {
        self.status.load(Ordering::Relaxed) == 2
    }
}

struct Gpu {
    program: glow::Program,
    vao: Option<glow::VertexArray>,
    vbo: glow::Buffer,
    u_time: Option<glow::UniformLocation>,
    u_size: Option<glow::UniformLocation>,
    u_outline: Option<glow::UniformLocation>,
    u_look: Option<glow::UniformLocation>,
    attribs: Vec<(u32, i32, i32)>, // location, components, float offset
}

/// One ball to draw (position in points, relative to the top-left of the callback rectangle).
pub struct Ball {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub rgb: [f32; 3],
    pub alpha: f32,
    pub phase: f32,
    pub tags: Vec<[f32; 3]>,
}

pub fn build_vertices(balls: &[Ball]) -> Vec<f32> {
    let mut v = Vec::with_capacity(balls.len() * 6 * FLOATS);
    for b in balls {
        let h = b.radius + 1.5;
        let k = h / b.radius.max(0.5);
        let mut tags = [0.0f32; MAX_TAGS * 3];
        for (i, t) in b.tags.iter().take(MAX_TAGS).enumerate() {
            tags[i * 3..i * 3 + 3].copy_from_slice(t);
        }
        let n = b.tags.len().min(MAX_TAGS) as f32;
        for (cx, cy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            v.extend_from_slice(&[b.x + cx * h, b.y + cy * h, cx * k, cy * k, b.rgb[0], b.rgb[1], b.rgb[2], b.alpha, b.radius, b.phase, n, 0.0]);
            v.extend_from_slice(&tags);
        }
    }
    v
}

const VERT: &str = r#"
#if NEW_SHADER_INTERFACE
    #define I in
    #define O out
#else
    #define I attribute
    #define O varying
#endif
#ifdef GL_ES
    precision highp float;
#endif
uniform vec2 u_size;
I vec2 a_pos;
I vec2 a_uv;
I vec4 a_base;
I vec4 a_misc;
I vec3 a_t0;
I vec3 a_t1;
I vec3 a_t2;
I vec3 a_t3;
I vec3 a_t4;
O vec2 v_uv;
O vec4 v_base;
O vec4 v_misc;
O vec3 v_t0;
O vec3 v_t1;
O vec3 v_t2;
O vec3 v_t3;
O vec3 v_t4;
void main() {
    gl_Position = vec4(2.0 * a_pos.x / u_size.x - 1.0, 1.0 - 2.0 * a_pos.y / u_size.y, 0.0, 1.0);
    v_uv = a_uv; v_base = a_base; v_misc = a_misc;
    v_t0 = a_t0; v_t1 = a_t1; v_t2 = a_t2; v_t3 = a_t3; v_t4 = a_t4;
}
"#;

const FRAG: &str = r#"
#ifdef GL_ES
    precision highp float;
#endif
#if NEW_SHADER_INTERFACE
    #define V in
    out vec4 f_color;
    #define gl_FragColor f_color
#else
    #define V varying
#endif
uniform float u_time;
uniform vec3 u_outline;
// x: glow (rim light), y: shimmer strength, z: shimmer speed
uniform vec3 u_look;
V vec2 v_uv;
V vec4 v_base;
V vec4 v_misc;
V vec3 v_t0;
V vec3 v_t1;
V vec3 v_t2;
V vec3 v_t3;
V vec3 v_t4;

vec3 hsv(float h, float s, float v) {
    vec3 k = clamp(abs(fract(vec3(h) + vec3(0.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - 3.0) - 1.0, 0.0, 1.0);
    return v * mix(vec3(1.0), k, s);
}

float h11(float x) { return fract(sin(x * 12.9898) * 43758.5453); }
vec3 tagc(float i) {
    if (i < 0.5) return v_t0;
    if (i < 1.5) return v_t1;
    if (i < 2.5) return v_t2;
    if (i < 3.5) return v_t3;
    return v_t4;
}
// a gradient through all of the point's tag colors, f in 0..1
vec3 grad(float f, float n) {
    if (n < 1.5) return v_t0;
    float x = clamp(f, 0.0, 1.0) * (n - 1.0);
    float i = floor(x);
    return mix(tagc(i), tagc(min(i + 1.0, n - 1.0)), x - i);
}

// ONE band sweeps across the ball, its color shifting through every tag color; then the point rests 0.5-1 s.
// Each point runs its own clock, so they never pulse together.
vec3 shimmer(vec3 col, float n, vec2 uv, float z) {
    float phase = v_misc.y;
    float sp = max(u_look.z, 0.05);
    float dur = 2.7 / sp;
    float slot = dur + 0.75;
    float tt = u_time + fract(phase * 7.31) * 40.0;
    float k = floor(tt / slot);
    float local = tt - k * slot;
    float off = 0.25 * h11(k * 1.7 + phase * 3.1);
    float x = (local - off) / dur;
    if (x < 0.0 || x > 1.0) return col;
    float ang = 6.2831853 * h11(k * 2.3 + phase * 5.7);
    vec2 dir = vec2(cos(ang), sin(ang));
    float sc = mix(-1.55, 1.55, x);
    float d = (dot(uv, dir) - sc) / 0.42;
    float band = exp(-d * d);
    vec3 bandcol = mix(grad(d * 0.5 + 0.5, n), vec3(1.0), 0.12 * band);
    return mix(col, bandcol, clamp(band * 0.9 * u_look.y, 0.0, 1.0) * (0.5 + 0.5 * z));
}

void main() {
    float r = length(v_uv);
    float px = 1.0 / max(v_misc.x, 1.0);
    float cover = 1.0 - smoothstep(1.0 - px * 1.2, 1.0, r);
    if (cover <= 0.0) discard;
    float z = sqrt(max(0.0, 1.0 - r * r));
    vec3 n = vec3(v_uv, z);
    vec3 L = normalize(vec3(-0.45, -0.55, 0.7));
    float diff = max(dot(n, L), 0.0);
    vec3 col = v_base.rgb * (0.74 + 0.36 * diff);
    float n_tags = v_misc.z;
    if (n_tags > 0.5) col = shimmer(col, n_tags, v_uv, z);
    float spec = pow(max(dot(n, normalize(L + vec3(0.0, 0.0, 1.0))), 0.0), 28.0) * 0.3;
    col += vec3(spec);
    // neon rim light: the edge of the ball lights up in its own color
    float fres = pow(1.0 - z, 2.2);
    col += v_base.rgb * fres * 0.9 * u_look.x + vec3(fres * 0.18 * u_look.x);
    float ow = 1.6 * px;
    float rim = smoothstep(1.0 - ow - px, 1.0 - ow, r);
    col = mix(col, u_outline, rim);
    float a = v_base.a * cover;
    gl_FragColor = vec4(clamp(col, 0.0, 1.0) * a, a);
}
"#;

fn compile(gl: &glow::Context, kind: u32, src: &str) -> Result<glow::Shader, String> {
    unsafe {
        let s = gl.create_shader(kind)?;
        gl.shader_source(s, src);
        gl.compile_shader(s);
        if gl.get_shader_compile_status(s) {
            Ok(s)
        } else {
            Err(gl.get_shader_info_log(s))
        }
    }
}

fn init(gl: &glow::Context) -> Result<Gpu, String> {
    use eframe::egui_glow::ShaderVersion;
    let ver = ShaderVersion::get(gl);
    let head = format!("{}\n#define NEW_SHADER_INTERFACE {}\n", ver.version_declaration(), ver.is_new_shader_interface() as i32);
    unsafe {
        let vs = compile(gl, glow::VERTEX_SHADER, &format!("{head}{VERT}"))?;
        let fs = compile(gl, glow::FRAGMENT_SHADER, &format!("{head}{FRAG}"))?;
        let program = gl.create_program()?;
        gl.attach_shader(program, vs);
        gl.attach_shader(program, fs);
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(gl.get_program_info_log(program));
        }
        gl.detach_shader(program, vs);
        gl.detach_shader(program, fs);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        let mut attribs = Vec::new();
        let layout: [(&str, i32, i32); 9] = [("a_pos", 2, 0), ("a_uv", 2, 2), ("a_base", 4, 4), ("a_misc", 4, 8), ("a_t0", 3, 12), ("a_t1", 3, 15), ("a_t2", 3, 18), ("a_t3", 3, 21), ("a_t4", 3, 24)];
        for (name, n, off) in layout {
            let loc = gl.get_attrib_location(program, name).ok_or_else(|| format!("missing attribute {name}"))?;
            attribs.push((loc, n, off));
        }
        let vbo = gl.create_buffer()?;
        let vao = gl.create_vertex_array().ok();
        Ok(Gpu {
            u_time: gl.get_uniform_location(program, "u_time"),
            u_size: gl.get_uniform_location(program, "u_size"),
            u_outline: gl.get_uniform_location(program, "u_outline"),
            u_look: gl.get_uniform_location(program, "u_look"),
            program,
            vao,
            vbo,
            attribs,
        })
    }
}

/// Draw the prepared vertices. Called from inside the paint callback, where the viewport is the view's rectangle.
pub fn draw(shared: &Shared, gl: &glow::Context, verts: &[f32], size: [f32; 2], time: f32, outline: [f32; 3], look: [f32; 3]) {
    let mut guard = shared.state.lock().unwrap();
    if guard.is_none() {
        match init(gl) {
            Ok(g) => {
                *guard = Some(g);
                shared.status.store(1, Ordering::Relaxed);
            }
            Err(e) => {
                eprintln!("txtdeck: point shader unavailable, using painted points: {e}");
                shared.status.store(2, Ordering::Relaxed);
                return;
            }
        }
    }
    let Some(g) = guard.as_ref() else { return };
    if verts.is_empty() {
        return;
    }
    unsafe {
        gl.use_program(Some(g.program));
        gl.uniform_1_f32(g.u_time.as_ref(), time);
        gl.uniform_2_f32(g.u_size.as_ref(), size[0], size[1]);
        gl.uniform_3_f32(g.u_outline.as_ref(), outline[0], outline[1], outline[2]);
        gl.uniform_3_f32(g.u_look.as_ref(), look[0], look[1], look[2]);
        gl.bind_vertex_array(g.vao);
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(g.vbo));
        let bytes = std::slice::from_raw_parts(verts.as_ptr() as *const u8, std::mem::size_of_val(verts));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
        let stride = (FLOATS * 4) as i32;
        for &(loc, n, off) in &g.attribs {
            gl.enable_vertex_attrib_array(loc);
            gl.vertex_attrib_pointer_f32(loc, n, glow::FLOAT, false, stride, off * 4);
        }
        gl.draw_arrays(glow::TRIANGLES, 0, (verts.len() / FLOATS) as i32);
        for &(loc, _, _) in &g.attribs {
            gl.disable_vertex_attrib_array(loc);
        }
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        gl.bind_vertex_array(None);
    }
}
