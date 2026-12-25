//! mpv draws into one texture; our shader reprojects it into a second one.
use crate::{mpv::Mpv, App, Camera};
use glow::HasContext;
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc};

const VERTEX: &str = "#version 330 core
out vec2 uv;
void main() {
    uv = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
    gl_Position = vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}";

const FRAGMENT: &str = "#version 330 core
in vec2 uv;
out vec4 color;
uniform sampler2D tex;
uniform int projection, layout_mode, output_mode, swap_eyes;
uniform float yaw, pitch, roll, fov, fisheye_fov, ipd, screen_aspect, video_aspect;
const float PI = 3.14159265359;

vec3 eye(vec2 p, int e) {
    int eye_idx = swap_eyes != 0 ? (1 - e) : e;
    float ipd_shift = (eye_idx == 0 ? -ipd : ipd);
    vec2 s;
    if (projection == 0) {
        float a = video_aspect;
        if (layout_mode == 1) { a /= 2.0; if (a < 1.2) a *= 2.0; }
        if (layout_mode == 2) { a *= 2.0; if (a > 3.0) a /= 2.0; }
        vec2 q = p - 0.5;
        if (screen_aspect > a) q.x *= screen_aspect / a; else q.y *= a / screen_aspect;
        s = q + 0.5;
        if (layout_mode != 0) s.x += ipd_shift;
    } else {
        float t = tan(fov / 2.0);
        vec2 n = p * 2.0 - 1.0;
        vec3 d = normalize(vec3(n.x * t, n.y * t / screen_aspect, 1.0));
        float cr = cos(roll), sr = sin(roll);
        d = vec3(d.x * cr - d.y * sr, d.x * sr + d.y * cr, d.z);
        float cp = cos(pitch), sp = sin(pitch), cy = cos(yaw), sy = sin(yaw);
        d = vec3(d.x, d.y * cp - d.z * sp, d.y * sp + d.z * cp);
        d = vec3(d.x * cy + d.z * sy, d.y, d.z * cy - d.x * sy);
        if (projection == 3) {
            float half_fov = max(fisheye_fov, 1.0) * 0.5;
            float r = acos(clamp(d.z, -1.0, 1.0)) / half_fov;
            if (r > 1.0) return vec3(0.0);
            vec2 dir = length(d.xy) > 0.0 ? normalize(d.xy) : vec2(0.0);
            s = 0.5 + 0.5 * r * dir;
        } else if (projection == 4 || projection == 6) {
            // Standard 3x2 cubemap (4) or Equi-Angular Cubemap / EAC (6)
            vec3 a = abs(d);
            float col, row, uc, vc;
            if (a.x >= a.y && a.x >= a.z) {
                if (d.x > 0.0) { col = 0.0; row = 1.0; uc = -d.z / a.x; vc = d.y / a.x; }
                else { col = 1.0; row = 1.0; uc = d.z / a.x; vc = d.y / a.x; }
            } else if (a.y >= a.x && a.y >= a.z) {
                if (d.y > 0.0) { col = 2.0; row = 1.0; uc = d.x / a.y; vc = -d.z / a.y; }
                else { col = 0.0; row = 0.0; uc = d.x / a.y; vc = d.z / a.y; }
            } else {
                if (d.z > 0.0) { col = 1.0; row = 0.0; uc = d.x / a.z; vc = d.y / a.z; }
                else { col = 2.0; row = 0.0; uc = -d.x / a.z; vc = d.y / a.z; }
            }
            if (projection == 6) {
                // EAC inverse projection: angle-uniform face mapping
                uc = atan(uc) * (4.0 / PI);
                vc = atan(vc) * (4.0 / PI);
            }
            float fu = clamp(0.5 + 0.5 * uc, 0.001, 0.999);
            float fv = clamp(0.5 + 0.5 * vc, 0.001, 0.999);
            s = vec2((col + fu) / 3.0, (row + fv) / 2.0);
        } else if (projection == 5) {
            // Cylindrical projection (360° horizontal, linear vertical)
            float u = 0.5 + atan(d.x, d.z) / (2.0 * PI);
            float v = 0.5 + (d.y / max(length(d.xz), 0.0001)) * 0.5;
            s = vec2(u, v);
        } else {
            float span = projection == 1 ? 2.0 * PI : PI;
            s = vec2(0.5 + atan(d.x, d.z) / span, 0.5 + asin(clamp(d.y, -1.0, 1.0)) / PI);
        }
        if (layout_mode != 0) s.x = clamp(s.x + ipd_shift, 0.0, 1.0);
    }
    if (any(lessThan(s, vec2(0.0))) || any(greaterThan(s, vec2(1.0)))) return vec3(0.0);
    if (layout_mode == 1) s.x = s.x * 0.5 + 0.5 * float(eye_idx);
    if (layout_mode == 2) s.y = s.y * 0.5 + 0.5 * float(eye_idx);
    return texture(tex, s).rgb;
}

void main() {
    vec3 c;
    if (output_mode == 1) c = eye(vec2(fract(uv.x * 2.0), uv.y), int(uv.x >= 0.5));
    else if (output_mode == 2) c = eye(vec2(uv.x, fract(uv.y * 2.0)), int(uv.y >= 0.5));
    else if (output_mode == 3) c = vec3(eye(uv, 0).r, eye(uv, 1).gb);
    else c = eye(uv, 0);
    color = vec4(c, 1.0);
}";

#[derive(Clone, Copy)]
struct Target { fbo: glow::Framebuffer, tex: glow::Texture, w: i32, h: i32 }

struct Gl {
    gl: glow::Context,
    program: glow::Program,
    vao: glow::VertexArray,
    source: Option<Target>,
    output: Option<Target>,
    // Uniform locations cached at link time (names may be pruned by the
    // driver on some platforms; None is tolerated by glow setters).
    loc_tex: Option<glow::UniformLocation>,
    loc_projection: Option<glow::UniformLocation>,
    loc_layout: Option<glow::UniformLocation>,
    loc_output: Option<glow::UniformLocation>,
    loc_swap_eyes: Option<glow::UniformLocation>,
    loc_yaw: Option<glow::UniformLocation>,
    loc_pitch: Option<glow::UniformLocation>,
    loc_roll: Option<glow::UniformLocation>,
    loc_fov: Option<glow::UniformLocation>,
    loc_fisheye_fov: Option<glow::UniformLocation>,
    loc_ipd: Option<glow::UniformLocation>,
    loc_screen_aspect: Option<glow::UniformLocation>,
    loc_video_aspect: Option<glow::UniformLocation>,
}

unsafe fn resize(gl: &glow::Context, slot: &mut Option<Target>, w: i32, h: i32) -> Option<Target> {
    if let Some(t) = *slot {
        if t.w == w && t.h == h { return Some(t); }
        gl.delete_framebuffer(t.fbo);
        gl.delete_texture(t.tex);
    }
    let tex = gl.create_texture().ok()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA,
        glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
    for (k, v) in [(glow::TEXTURE_MIN_FILTER, glow::LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
        gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
    }
    let fbo = gl.create_framebuffer().ok()?;
    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
    gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
    let t = Target { fbo, tex, w, h };
    *slot = Some(t);
    Some(t)
}

unsafe fn draw(g: &mut Gl, player: &Mpv, camera: &Camera, app: &App) {
    let scale = app.window().scale_factor();
    let w = (app.get_view_w() * scale) as i32;
    let h = (app.get_view_h() * scale) as i32;
    let (vw, vh) = (player.number("dwidth") as i32, player.number("dheight") as i32);
    if w < 1 || h < 1 || vw < 1 || vh < 1 { return; }

    let proj = app.get_projection();
    let layout = app.get_layout();
    let out_mode = app.get_output();
    let Some(output) = resize(&g.gl, &mut g.output, w, h) else { return };

    // Fast path for flat 2D video: render directly into the viewport-sized
    // output FBO with minimal GL state save/restore (avoids 14 per-frame glGet* stalls).
    if proj == 0 && layout == 0 && out_mode == 0 {
        let old_fbo = g.gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
        let mut old_view = [0; 4];
        g.gl.get_parameter_i32_slice(glow::VIEWPORT, &mut old_view);

        player.render(output.fbo.0.get(), w, h);
        if crate::record::is_recording() {
            g.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(output.fbo));
            crate::record::frame(&g.gl, w, h, player.number("time-pos"));
        }

        g.gl.bind_framebuffer(glow::FRAMEBUFFER, old_fbo);
        g.gl.viewport(old_view[0], old_view[1], old_view[2], old_view[3]);
    } else {
        // Save full GL state we touch for the VR shader pass (and restore it in safe
        // order: active texture unit BEFORE binding the saved texture).
        let caps = [glow::BLEND, glow::SCISSOR_TEST, glow::DEPTH_TEST, glow::STENCIL_TEST, glow::CULL_FACE];
        let old_caps: Vec<bool> = caps.iter().map(|c| g.gl.is_enabled(*c)).collect();
        let mut old_scissor = [0; 4];
        g.gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut old_scissor);
        let old_array_buf = g.gl.get_parameter_buffer(glow::ARRAY_BUFFER_BINDING);
        let old_pack_buf = g.gl.get_parameter_buffer(glow::PIXEL_PACK_BUFFER_BINDING);
        let old_unpack_buf = g.gl.get_parameter_buffer(glow::PIXEL_UNPACK_BUFFER_BINDING);
        let old_draw_fbo = g.gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
        let old_read_fbo = g.gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING);
        let old_color_mask = g.gl.get_parameter_bool_array::<4>(glow::COLOR_WRITEMASK);
        let old_depth_mask = g.gl.get_parameter_bool(glow::DEPTH_WRITEMASK);
        let old_fbo = g.gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
        let old_program = g.gl.get_parameter_program(glow::CURRENT_PROGRAM);
        let old_vao = g.gl.get_parameter_vertex_array(glow::VERTEX_ARRAY_BINDING);
        let old_active = g.gl.get_parameter_i32(glow::ACTIVE_TEXTURE) as u32;
        let old_tex = g.gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
        let mut old_view = [0; 4];
        g.gl.get_parameter_i32_slice(glow::VIEWPORT, &mut old_view);

        // Cap intermediate VR texture at 4096px wide so 5K/8K videos don't stall GPU bandwidth.
        let (sw, sh) = if vw > 4096 {
            let s = 4096.0 / vw as f32;
            (4096, ((vh as f32) * s).round().max(1.0) as i32)
        } else {
            (vw, vh)
        };
        let Some(source) = resize(&g.gl, &mut g.source, sw, sh) else { return };
        player.render(source.fbo.0.get(), sw, sh);

        let gl = &g.gl;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(output.fbo));
        gl.viewport(0, 0, w, h);
        for cap in [glow::BLEND, glow::SCISSOR_TEST, glow::DEPTH_TEST, glow::STENCIL_TEST, glow::CULL_FACE] { gl.disable(cap); }
        gl.use_program(Some(g.program));
        gl.bind_vertex_array(Some(g.vao));
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(source.tex));
        for (loc, v) in [(&g.loc_tex, 0), (&g.loc_projection, proj),
            (&g.loc_layout, layout), (&g.loc_output, out_mode),
            (&g.loc_swap_eyes, if camera.swap_eyes { 1 } else { 0 })] {
            gl.uniform_1_i32(loc.as_ref(), v);
        }
        for (loc, v) in [(&g.loc_yaw, camera.yaw), (&g.loc_pitch, camera.pitch), (&g.loc_roll, camera.roll),
            (&g.loc_fov, camera.fov), (&g.loc_fisheye_fov, camera.fisheye_fov), (&g.loc_ipd, camera.ipd),
            (&g.loc_screen_aspect, w as f32 / h as f32), (&g.loc_video_aspect, vw as f32 / vh as f32)] {
            gl.uniform_1_f32(loc.as_ref(), v);
        }
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
        if crate::record::is_recording() {
            crate::record::frame(gl, w, h, player.number("time-pos"));
        }

        // Restore in safe order: texture unit first, then its binding.
        gl.active_texture(old_active);
        gl.bind_texture(glow::TEXTURE_2D, old_tex);
        gl.bind_framebuffer(glow::FRAMEBUFFER, old_fbo);
        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, old_draw_fbo);
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, old_read_fbo);
        gl.bind_buffer(glow::ARRAY_BUFFER, old_array_buf);
        gl.bind_buffer(glow::PIXEL_PACK_BUFFER, old_pack_buf);
        gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, old_unpack_buf);
        gl.use_program(old_program);
        gl.bind_vertex_array(old_vao);
        gl.color_mask(old_color_mask[0], old_color_mask[1], old_color_mask[2], old_color_mask[3]);
        gl.depth_mask(old_depth_mask);
        gl.scissor(old_scissor[0], old_scissor[1], old_scissor[2], old_scissor[3]);
        for (cap, was) in caps.iter().zip(old_caps.iter()) {
            if *was { gl.enable(*cap); } else { gl.disable(*cap); }
        }
        gl.viewport(old_view[0], old_view[1], old_view[2], old_view[3]);
    }

    let image = slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(
        output.tex.0, (w as u32, h as u32).into()).build();
    app.set_frame(image);
}

pub fn attach(app: &App, player: Rc<RefCell<Mpv>>, camera: Rc<RefCell<Camera>>, dirty: Rc<std::cell::Cell<bool>>) -> Result<(), slint::SetRenderingNotifierError> {
    let weak = app.as_weak();
    let mut state: Option<Gl> = None;
    app.window().set_rendering_notifier(move |phase, api| match phase {
        slint::RenderingState::RenderingSetup => {
            let slint::GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
                eprintln!("video: OpenGL backend required; rendering disabled");
                return;
            };
            unsafe {
                let gl = glow::Context::from_loader_function_cstr(|s| get_proc_address(s));
                crate::diag::log(format!(
                    "video: GL {} | {} | {}",
                    gl.get_parameter_string(glow::VENDOR),
                    gl.get_parameter_string(glow::RENDERER),
                    gl.get_parameter_string(glow::VERSION),
                ));
                let Ok(program) = gl.create_program() else {
                    eprintln!("video: failed to create GL program; rendering disabled");
                    return;
                };
                let mut shaders = Vec::new();
                let mut setup_ok = true;
                for (kind, src) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                    let Ok(shader) = gl.create_shader(kind) else {
                        eprintln!("video: failed to create GL shader");
                        setup_ok = false;
                        break;
                    };
                    gl.shader_source(shader, src);
                    gl.compile_shader(shader);
                    if !gl.get_shader_compile_status(shader) {
                        eprintln!("video: shader compile failed: {}", gl.get_shader_info_log(shader));
                        setup_ok = false;
                    }
                    gl.attach_shader(program, shader);
                    shaders.push(shader);
                }
                if setup_ok {
                    gl.link_program(program);
                    setup_ok = gl.get_program_link_status(program);
                    if !setup_ok {
                        eprintln!("video: program link failed: {}", gl.get_program_info_log(program));
                    }
                }
                for s in &shaders { gl.delete_shader(*s); }
                if !setup_ok {
                    gl.delete_program(program);
                    return;
                }
                let Ok(vao) = gl.create_vertex_array() else {
                    eprintln!("video: failed to create GL VAO; rendering disabled");
                    gl.delete_program(program);
                    return;
                };
                if !player.borrow_mut().init_gl(get_proc_address) {
                    eprintln!("video: mpv GL context failed; rendering disabled");
                    gl.delete_vertex_array(vao);
                    gl.delete_program(program);
                    return;
                }
                let loc = |n: &str| gl.get_uniform_location(program, n);
                let loc_tex = loc("tex");
                let loc_projection = loc("projection");
                let loc_layout = loc("layout_mode");
                let loc_output = loc("output_mode");
                let loc_swap_eyes = loc("swap_eyes");
                let loc_yaw = loc("yaw");
                let loc_pitch = loc("pitch");
                let loc_roll = loc("roll");
                let loc_fov = loc("fov");
                let loc_fisheye_fov = loc("fisheye_fov");
                let loc_ipd = loc("ipd");
                let loc_screen_aspect = loc("screen_aspect");
                let loc_video_aspect = loc("video_aspect");
                state = Some(Gl {
                    gl, program, vao, source: None, output: None,
                    loc_tex, loc_projection, loc_layout, loc_output, loc_swap_eyes,
                    loc_yaw, loc_pitch, loc_roll, loc_fov, loc_fisheye_fov, loc_ipd,
                    loc_screen_aspect, loc_video_aspect,
                });
            }
        }
        slint::RenderingState::BeforeRendering => {
            // Skipped entirely when the timer said nothing changed
            // (paused + static camera): Slint redraws the cached frame.
            if dirty.get() {
                if let (Some(g), Some(app)) = (state.as_mut(), weak.upgrade()) {
                    unsafe { draw(g, &player.borrow(), &camera.borrow(), &app) }
                    dirty.set(false);
                } else {
                    // Setup failed: don't spin redraws forever.
                    dirty.set(false);
                }
            }
        }
        slint::RenderingState::RenderingTeardown => {
            // glow types have no Drop: delete explicitly or they leak
            // per setup/teardown cycle.
            if let Some(g) = state.take() {
                unsafe {
                    for t in [g.source, g.output].into_iter().flatten() {
                        g.gl.delete_framebuffer(t.fbo);
                        g.gl.delete_texture(t.tex);
                    }
                    g.gl.delete_vertex_array(g.vao);
                    g.gl.delete_program(g.program);
                }
            }
            player.borrow_mut().free_gl();
        }
        _ => {}
    })
}
