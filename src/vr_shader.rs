//! Unified mpv360-style GLSL/libplacebo hook shader (`//!HOOK OUTPUT`) for VR/3D.
//!
//! Bakes the discrete mode integers (`projection`, `layout_mode`, `output_mode`,
//! `swap_eyes`) as `const int`s per tuple file (`orbit_vr_<p>_<l>_<o>_<s>.glsl`)
//! so libplacebo / SPIRV-Cross constant-folds away all unused branches—avoiding
//! Microsoft D3D11 FXC internal compiler errors (`error X8000`) while keeping
//! continuous camera parameters (`yaw`, `pitch`, `roll`, `fov`, `fisheye_fov`,
//! `ipd`, `screen_aspect`) live via `glsl-shader-opts`.

use crate::{library::data_dir, mpv::Mpv};
use std::path::PathBuf;

fn shader_source(projection: i32, layout: i32, output: i32, swap_eyes: bool) -> String {
    let swap = if swap_eyes { 1 } else { 0 };
    format!(
        r#"//!PARAM yaw
//!TYPE DYNAMIC float
0.0

//!PARAM pitch
//!TYPE DYNAMIC float
0.0

//!PARAM roll
//!TYPE DYNAMIC float
0.0

//!PARAM fov
//!TYPE DYNAMIC float
//!MINIMUM 0.4
//!MAXIMUM 2.6
2.3

//!PARAM fisheye_fov
//!TYPE DYNAMIC float
//!MINIMUM 1.0
//!MAXIMUM 4.2
3.14159

//!PARAM ipd
//!TYPE DYNAMIC float
//!MINIMUM -0.1
//!MAXIMUM 0.1
0.0

//!PARAM screen_aspect
//!TYPE DYNAMIC float
//!MINIMUM 0.1
1.7778

//!HOOK OUTPUT
//!BIND HOOKED
//!DESC Orbit VR/3D Reprojection

const int projection = {projection};
const int layout_mode = {layout};
const int output_mode = {output};
const int swap_eyes = {swap};
const float PI = 3.14159265359;

vec2 orbit_base_uv(vec2 p, out float ok) {{
    ok = 1.0;
    vec2 s = p;
    if (projection != 0) {{
        float t = tan(fov * 0.5);
        vec2 n = p * 2.0 - 1.0;
        float inv_sa = 1.0 / max(screen_aspect, 0.1);
        float ry = (0.0 - n.y) * t * inv_sa;
        vec3 d = normalize(vec3(n.x * t, ry, 1.0));
        float cr = cos(roll);
        float sr = sin(roll);
        d = vec3(d.x * cr - d.y * sr, d.x * sr + d.y * cr, d.z);
        float cp = cos(pitch);
        float sp = sin(pitch);
        float cy = cos(yaw);
        float sy = sin(yaw);
        d = vec3(d.x, d.y * cp - d.z * sp, d.y * sp + d.z * cp);
        d = vec3(d.x * cy + d.z * sy, d.y, d.z * cy - d.x * sy);
        if (projection == 3) {{
            float half_fov = max(fisheye_fov, 1.0) * 0.5;
            float r = acos(clamp(d.z, -1.0, 1.0)) / half_fov;
            if (r > 1.0) {{
                ok = 0.0;
                s = vec2(0.0);
            }} else {{
                float len_xy = length(d.xy);
                vec2 dir = len_xy > 0.0 ? (d.xy / len_xy) : vec2(0.0);
                s = vec2(0.5 + 0.5 * r * dir.x, 0.5 - 0.5 * r * dir.y);
            }}
        }} else if (projection == 4 || projection == 6) {{
            vec3 a = abs(d);
            float col = 0.0;
            float row = 0.0;
            float uc = 0.0;
            float vc = 0.0;
            if (a.x >= a.y && a.x >= a.z) {{
                float inv_x = 1.0 / max(a.x, 0.0001);
                row = 1.0;
                if (d.x > 0.0) {{ col = 0.0; uc = (0.0 - d.z) * inv_x; }}
                else {{ col = 1.0; uc = d.z * inv_x; }}
                vc = d.y * inv_x;
            }} else if (a.y >= a.x && a.y >= a.z) {{
                float inv_y = 1.0 / max(a.y, 0.0001);
                if (d.y > 0.0) {{ col = 2.0; row = 1.0; vc = (0.0 - d.z) * inv_y; }}
                else {{ col = 0.0; row = 0.0; vc = d.z * inv_y; }}
                uc = d.x * inv_y;
            }} else {{
                float inv_z = 1.0 / max(a.z, 0.0001);
                row = 0.0;
                if (d.z > 0.0) {{ col = 1.0; uc = d.x * inv_z; }}
                else {{ col = 2.0; uc = (0.0 - d.x) * inv_z; }}
                vc = d.y * inv_z;
            }}
            if (projection == 6) {{
                float k = 4.0 / PI;
                uc = atan(uc) * k;
                vc = atan(vc) * k;
            }}
            float fu = clamp(0.5 + 0.5 * uc, 0.001, 0.999);
            float fv = clamp(0.5 - 0.5 * vc, 0.001, 0.999);
            s = vec2((col + fu) * 0.33333334, ((1.0 - row) + fv) * 0.5);
        }} else if (projection == 5) {{
            float u = 0.5 + atan(d.x, d.z) / (2.0 * PI);
            float v = 0.5 - (d.y / max(length(d.xz), 0.0001)) * 0.5;
            s = vec2(u, v);
        }} else {{
            float span = projection == 1 ? (2.0 * PI) : PI;
            s = vec2(0.5 + atan(d.x, d.z) / span, 0.5 - asin(clamp(d.y, -1.0, 1.0)) / PI);
        }}
    }}
    return s;
}}

vec3 sample_eye(vec2 base_s, float base_ok, int e) {{
    int eye_idx = swap_eyes != 0 ? (1 - e) : e;
    float ipd_shift = eye_idx == 0 ? (0.0 - ipd) : ipd;
    vec2 s = base_s;
    if (layout_mode != 0) {{
        s.x = projection == 0 ? (s.x + ipd_shift) : clamp(s.x + ipd_shift, 0.0, 1.0);
    }}
    if (base_ok < 0.5 || s.x < 0.0 || s.x > 1.0 || s.y < 0.0 || s.y > 1.0) {{
        return vec3(0.0);
    }}
    if (layout_mode == 1) s.x = s.x * 0.5 + 0.5 * float(eye_idx);
    if (layout_mode == 2) s.y = s.y * 0.5 + 0.5 * float(eye_idx);
    return HOOKED_tex(s).rgb;
}}

vec4 hook() {{
    if (projection == 0 && output_mode == 0 && layout_mode == 0) {{
        return HOOKED_tex(HOOKED_pos);
    }}
    vec2 uv = HOOKED_pos;
    vec2 p = uv;
    int e = 0;
    if (output_mode == 1) {{ p = vec2(fract(uv.x * 2.0), uv.y); e = int(uv.x >= 0.5); }}
    else if (output_mode == 2) {{ p = vec2(uv.x, fract(uv.y * 2.0)); e = int(uv.y >= 0.5); }}
    float ok = 1.0;
    vec2 base_s = orbit_base_uv(p, ok);
    vec3 c;
    if (output_mode == 3) {{
        vec3 left_c = sample_eye(base_s, ok, 0);
        vec3 right_c = sample_eye(base_s, ok, 1);
        c = vec3(left_c.r, right_c.g, right_c.b);
    }} else {{
        c = sample_eye(base_s, ok, e);
    }}
    return vec4(c, 1.0);
}}
"#
    )
}

fn ensure_shader(projection: i32, layout: i32, output: i32, swap_eyes: bool) -> PathBuf {
    let dir = data_dir().join("shaders");
    let _ = std::fs::create_dir_all(&dir);
    let swap = if swap_eyes { 1 } else { 0 };
    let path = dir.join(format!("orbit_vr_{projection}_{layout}_{output}_{swap}.glsl"));
    let _ = std::fs::write(&path, shader_source(projection, layout, output, swap_eyes));
    path
}

#[derive(Default)]
pub struct HookState {
    attached_path: Option<String>,
    last_mode: Option<(i32, i32, i32, bool)>,
    last_opts: String,
}

impl HookState {
    pub fn reset(&mut self) {
        self.attached_path = None;
        self.last_mode = None;
        self.last_opts.clear();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        player: &Mpv,
        projection: i32,
        layout: i32,
        output: i32,
        swap_eyes: bool,
        yaw: f32,
        pitch: f32,
        roll: f32,
        fov: f32,
        fisheye_fov: f32,
        ipd: f32,
        screen_aspect: f32,
    ) {
        let needed = projection != 0 || output != 0 || layout != 0;
        if !needed {
            if let Some(old) = self.attached_path.take() {
                player.command(&["change-list", "glsl-shaders", "remove", &old]);
            }
            self.last_mode = None;
            self.last_opts.clear();
            return;
        }

        let mode = (projection, layout, output, swap_eyes);
        if self.last_mode != Some(mode) {
            if let Some(old) = self.attached_path.take() {
                player.command(&["change-list", "glsl-shaders", "remove", &old]);
            }
            let path = ensure_shader(projection, layout, output, swap_eyes);
            let path_str = path.to_string_lossy().into_owned();
            player.command(&["change-list", "glsl-shaders", "append", &path_str]);
            self.attached_path = Some(path_str);
            self.last_mode = Some(mode);
            self.last_opts.clear();
        }

        let opts = format!(
            "yaw={yaw:.5},pitch={pitch:.5},roll={roll:.5},fov={fov:.5},fisheye_fov={fisheye_fov:.5},ipd={ipd:.5},screen_aspect={screen_aspect:.5}"
        );
        if opts != self.last_opts {
            player.command(&["set", "glsl-shader-opts", &opts]);
            self.last_opts = opts;
        }
    }
}
