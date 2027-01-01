use crate::desktop::Edge;
use anyhow::{Result, anyhow, ensure};
use eframe::{
    egui::{self, Rect, vec2},
    egui_glow,
    glow::{self, HasContext},
};
use std::sync::{Arc, Mutex};

const VERTEX: &str = r#"
out vec2 uv;
void main() {
    vec2 q=vec2((gl_VertexID<<1)&2, gl_VertexID&2);
    uv=vec2(q.x,1.-q.y);
    gl_Position=vec4(q*2.-1.,0.,1.);
}"#;

#[derive(Clone, Copy, PartialEq)]
pub struct Material {
    pub rect: Rect,
    pub corner: f32,
    pub edge: Option<Edge>,
    pub optics: [f32; 4],
    pub tint: [f32; 4],
    pub accent: [f32; 3],
    pub new_year: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct FrameKey {
    material: Material,
    scale: f32,
    screen: [u32; 2],
}

struct Surface {
    fbo: glow::Framebuffer,
    color: glow::Renderbuffer,
    key: FrameKey,
}

impl Surface {
    fn allocate(gl: &glow::Context, key: FrameKey) -> Result<Self> {
        unsafe {
            // GLES cannot blit into a multisampled default framebuffer.
            ensure!(
                gl.get_parameter_i32(glow::SAMPLE_BUFFERS) == 0,
                "多采样窗口"
            );
            let fbo = gl.create_framebuffer().map_err(|e| anyhow!(e))?;
            let color = gl.create_renderbuffer().map_err(|e| {
                gl.delete_framebuffer(fbo);
                anyhow!(e)
            })?;
            let surface = Self { fbo, color, key };
            let original = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let bound = gl.get_parameter_renderbuffer(glow::RENDERBUFFER_BINDING);
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(color));
            let [w, h] = key.screen;
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::RGBA8, w as i32, h as i32);
            gl.bind_renderbuffer(glow::RENDERBUFFER, bound);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(fbo));
            gl.framebuffer_renderbuffer(
                glow::DRAW_FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::RENDERBUFFER,
                Some(color),
            );
            let status = gl.check_framebuffer_status(glow::DRAW_FRAMEBUFFER);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, original);
            if status != glow::FRAMEBUFFER_COMPLETE {
                surface.release(gl);
                anyhow::bail!("OpenGL framebuffer {status:#x}");
            }
            Ok(surface)
        }
    }
    fn release(self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_renderbuffer(self.color);
        }
    }
    // Only copy the clipped glass rectangle. The mascot and controls draw afterwards.
    fn blit(&self, painter: &egui_glow::Painter, info: &egui::PaintCallbackInfo, target: u32) {
        let area = info.clip_rect_in_pixels();
        let x = area.left_px;
        let y = area.from_bottom_px;
        let x1 = x + area.width_px;
        let y1 = y + area.height_px;
        let gl = painter.gl();
        unsafe {
            gl.bind_framebuffer(target, Some(self.fbo));
            gl.blit_framebuffer(
                x,
                y,
                x1,
                y1,
                x,
                y,
                x1,
                y1,
                glow::COLOR_BUFFER_BIT,
                glow::NEAREST,
            );
            gl.bind_framebuffer(target, painter.intermediate_fbo());
        }
    }
}

#[derive(Default)]
struct Cache {
    previous: Option<FrameKey>,
    surface: Option<Surface>,
    unavailable: bool,
}

impl Cache {
    fn capture(&mut self, p: &egui_glow::Painter, info: &egui::PaintCallbackInfo, key: FrameKey) {
        // Wait for two identical backgrounds so resizing never forces allocation.
        if self.unavailable || self.previous.replace(key) != Some(key) {
            return;
        }
        if self
            .surface
            .as_ref()
            .is_some_and(|s| s.key.screen != key.screen)
        {
            self.release(p.gl());
        }
        if self.surface.is_none() {
            match Surface::allocate(p.gl(), key) {
                Ok(surface) => self.surface = Some(surface),
                Err(e) => {
                    self.unavailable = true;
                    eprintln!("玻璃缓存不可用，使用直接绘制 {e}");
                }
            }
        }
        if let Some(surface) = &mut self.surface {
            surface.blit(p, info, glow::DRAW_FRAMEBUFFER);
            surface.key = key;
        }
    }
    fn release(&mut self, gl: &glow::Context) {
        if let Some(surface) = self.surface.take() {
            surface.release(gl);
        }
    }
}

#[derive(Clone)]
pub struct Glass {
    cache: Arc<Mutex<Cache>>,
    program: glow::Program,
    vao: glow::VertexArray,
    slots: [Option<glow::UniformLocation>; 5],
}

fn attach(gl: &glow::Context, program: glow::Program, kind: u32, code: &str) -> Result<()> {
    let version = if gl.version().is_embedded {
        "#version 300 es\nprecision highp float;\n"
    } else {
        "#version 150\n"
    };
    // The window's GL context is current throughout setup and the paint callback.
    unsafe {
        let shader = gl.create_shader(kind).map_err(|e| anyhow!(e))?;
        gl.shader_source(shader, &format!("{version}{code}"));
        gl.compile_shader(shader);
        let ok = gl.get_shader_compile_status(shader);
        if ok {
            gl.attach_shader(program, shader);
        }
        let log = gl.get_shader_info_log(shader);
        gl.delete_shader(shader);
        ensure!(ok, "玻璃着色器编译失败 {log}");
    }
    Ok(())
}

impl Glass {
    pub fn new(gl: &glow::Context) -> Result<Self> {
        unsafe {
            let program = gl.create_program().map_err(|e| anyhow!(e))?;
            attach(gl, program, glow::VERTEX_SHADER, VERTEX)?;
            attach(
                gl,
                program,
                glow::FRAGMENT_SHADER,
                include_str!("glass.frag"),
            )?;
            gl.link_program(program);
            ensure!(
                gl.get_program_link_status(program),
                "玻璃程序链接失败 {}",
                gl.get_program_info_log(program)
            );
            let slots = ["box", "optics", "tint", "accent", "newYear"]
                .map(|s| gl.get_uniform_location(program, s));
            Ok(Self {
                cache: Default::default(),
                program,
                slots,
                vao: gl.create_vertex_array().map_err(|e| anyhow!(e))?,
            })
        }
    }
    pub fn paint(&self, painter: &egui::Painter, m: Material) {
        let glass = self.clone();
        let rect = m.rect.expand2(vec2(72., 44.));
        let callback = egui_glow::CallbackFn::new(move |info, p| {
            let key = FrameKey {
                material: m,
                scale: info.pixels_per_point,
                screen: info.screen_size_px,
            };
            let mut cache = glass.cache.lock().unwrap();
            if let Some(surface) = cache.surface.as_ref().filter(|s| s.key == key) {
                surface.blit(p, &info, glow::READ_FRAMEBUFFER);
                return;
            }
            // Preserve the full shader coordinate system when the halo crosses the screen edge.
            let scale = info.pixels_per_point;
            let viewport = info.viewport;
            unsafe {
                p.gl().viewport(
                    (viewport.left() * scale).round() as i32,
                    info.screen_size_px[1] as i32 - (viewport.bottom() * scale).round() as i32,
                    (viewport.width() * scale).round() as i32,
                    (viewport.height() * scale).round() as i32,
                );
            }
            glass.draw(p.gl(), &m);
            cache.capture(p, &info, key);
        });
        // Keep shader UVs stable while skipping fully transparent shadow margins.
        let mut clip = m.rect.expand(if m.edge.is_some() { 44. } else { 28. });
        if m.optics[3] > 0.001 {
            clip.max.x = rect.max.x;
        } else if m.optics[3] < -0.001 {
            clip.min.x = rect.min.x;
        }
        painter.with_clip_rect(clip).add(egui::PaintCallback {
            rect,
            callback: Arc::new(callback),
        });
    }
    fn draw(&self, gl: &glow::Context, m: &Material) {
        unsafe {
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            let edge = match m.edge {
                None => 0.,
                Some(Edge::Top) => 1.,
                Some(Edge::Bottom) => -1.,
                Some(Edge::Left) => 2.,
                Some(Edge::Right) => -2.,
            };
            gl.uniform_4_f32_slice(
                self.slots[0].as_ref(),
                &[m.rect.width(), m.rect.height(), m.corner, edge],
            );
            gl.uniform_4_f32_slice(self.slots[1].as_ref(), &m.optics);
            gl.uniform_4_f32_slice(self.slots[2].as_ref(), &m.tint);
            gl.uniform_3_f32_slice(self.slots[3].as_ref(), &m.accent);
            gl.uniform_1_i32(self.slots[4].as_ref(), i32::from(m.new_year));
            // The glass is the first layer on a transparent, cleared viewport.
            gl.disable(glow::BLEND);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.enable(glow::BLEND);
            gl.bind_vertex_array(None);
        }
    }
    pub fn release(&self, gl: &glow::Context) {
        self.cache.lock().unwrap().release(gl);
        unsafe {
            gl.delete_vertex_array(self.vao);
            gl.delete_program(self.program);
        }
    }
}
