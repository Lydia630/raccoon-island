use crate::preferences::Skin;
use anyhow::Result;
use eframe::egui::{
    emath::Rot2,
    text::{LayoutJob, TextWrapping},
    *,
};
use std::fs;
#[cfg(target_os = "linux")]
use std::process::Command;

pub const GOLD: Color32 = Color32::from_rgb(255, 211, 136);
pub const ICE: Color32 = Color32::from_rgb(147, 238, 228);
pub const CORAL: Color32 = Color32::from_rgb(255, 141, 132);
pub const WHITE: Color32 = Color32::from_rgb(247, 250, 255);

#[derive(Clone, Copy)]
pub struct Palette {
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub tint: [f32; 4],
    pub new_year: bool,
}
impl crate::preferences::Preferences {
    pub fn palette(&self) -> Palette {
        let mut palette = self.theme_palette();
        if let Some(percent) = self.transparency {
            palette.tint[3] = 1. - f32::from(percent) / 100.;
        }
        palette
    }
    fn theme_palette(&self) -> Palette {
        let Some([paper, ink, accent]) = self.skin_override else {
            return self.skin.palette();
        };
        let [r, g, b] = paper.map(|v| f32::from(v) / 255.);
        let color = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        let text = color(ink);
        Palette {
            text,
            dim: text.gamma_multiply(0.8),
            accent: color(accent),
            tint: [r, g, b, 0.95],
            new_year: false,
        }
    }
}
impl Skin {
    pub fn palette(self) -> Palette {
        let (accent, tint) = match self {
            Skin::Black => (ICE, [0.013, 0.014, 0.02, 0.976]),
            Skin::Glass => (ICE, [0.068, 0.098, 0.185, 0.84]),
            Skin::Aurora => (
                Color32::from_rgb(252, 194, 242),
                [0.198, 0.114, 0.302, 0.78],
            ),
            Skin::Cream => {
                return Palette {
                    text: Color32::from_rgb(65, 42, 34),
                    dim: Color32::from_rgb(110, 77, 65),
                    accent: Color32::from_rgb(156, 68, 37),
                    tint: [0.989, 0.854, 0.731, 0.93],
                    new_year: false,
                };
            }
            Skin::NewYear => {
                return Palette {
                    text: Color32::from_rgb(255, 248, 234),
                    dim: Color32::from_rgb(218, 211, 224),
                    accent: GOLD,
                    tint: [0.043, 0.061, 0.156, 0.9],
                    new_year: true,
                };
            }
        };
        Palette {
            text: WHITE,
            dim: Color32::from_rgb(197, 207, 230),
            accent,
            tint,
            new_year: false,
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn font(pattern: &str) -> Option<FontData> {
    if pattern.starts_with("Lato") {
        return None;
    }
    #[cfg(windows)]
    let path = std::path::PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts/msyh.ttc");
    #[cfg(target_os = "macos")]
    let path = "/System/Library/Fonts/PingFang.ttc";
    fs::read(path).ok().map(FontData::from_owned)
}
#[cfg(target_os = "linux")]
fn font(pattern: &str) -> Option<FontData> {
    let path = Command::new("fc-match")
        .args(["-f", "%{file}", pattern])
        .output()
        .ok()?
        .stdout;
    fs::read(String::from_utf8(path).ok()?)
        .ok()
        .map(FontData::from_owned)
}
fn fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    for (name, pat) in [
        ("中文", "Source Han Sans SC:charset=4e2d"),
        ("lato", "Lato:style=Bold"),
    ] {
        if let Some(f) = font(pat) {
            fonts.font_data.insert(name.into(), f.into());
            fonts
                .families
                .get_mut(&FontFamily::Proportional)
                .unwrap()
                .insert(0, name.to_owned());
        }
    }
    ctx.set_fonts(fonts);
}

pub struct Assets {
    face: TextureHandle,
    smile: TextureHandle,
    party_hat: TextureHandle,
    icons: TextureHandle,
    pub cover: TextureHandle,
}
impl Assets {
    pub fn load(ctx: &Context) -> Result<Self> {
        fonts(ctx);
        fn png(ctx: &Context, name: &str, bytes: &[u8]) -> Result<TextureHandle> {
            let pic = image::load_from_memory(bytes)?.to_rgba8();
            let tex = ColorImage::from_rgba_unmultiplied(
                [pic.width() as usize, pic.height() as usize],
                &pic,
            );
            Ok(ctx.load_texture(
                name,
                tex,
                if name == "icons" {
                    TextureOptions::LINEAR
                } else {
                    TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear))
                },
            ))
        }
        Ok(Self {
            face: png(ctx, "face", include_bytes!("../assets/face.png"))?,
            smile: png(ctx, "smile", include_bytes!("../assets/smile.png"))?,
            party_hat: png(ctx, "party-hat", include_bytes!("../assets/party-hat.png"))?,
            icons: png(ctx, "icons", include_bytes!("../assets/icons.png"))?,
            cover: png(ctx, "cover", include_bytes!("../assets/cover.png"))?,
        })
    }
}

const GLYPHS: [&str; 44] = [
    "moon", "pin", "settings", "chevron", "spark", "home", "music", "timer", "bell", "tray",
    "folder", "plus", "prev", "next", "play", "pause", "reset", "chat", "drop", "stretch",
    "battery", "eye", "close", "file", "check", "minus", "power", "arrow", "back", "sun", "grid",
    "calendar", "tasks", "note", "heart", "tea", "globe", "clip", "cloud", "pulse", "bt", "volume",
    "case", "dice",
];
pub const UV: Rect = Rect {
    min: Pos2::ZERO,
    max: pos2(1., 1.),
};

pub struct Head {
    pub width: f32,
    pub angle: f32,
    pub happy: bool,
    pub look: Vec2,
}
pub struct Canvas<'a> {
    pub paint: Painter,
    pub art: &'a Assets,
    pub theme: Palette,
    pub composited: bool,
    pub origin: Pos2,
    pub cursor: Option<Pos2>,
    pub click: bool,
    pub down: bool,
}

impl Canvas<'_> {
    pub fn pt(&self, p: [f32; 2]) -> Pos2 {
        self.origin + Vec2::from(p)
    }
    pub fn rect(&self, b: [f32; 4]) -> Rect {
        Rect::from_min_size(self.pt([b[0], b[1]]), vec2(b[2], b[3]))
    }
    pub fn hover(&self, b: [f32; 4]) -> bool {
        self.cursor.is_some_and(|p| self.rect(b).contains(p))
    }
    pub fn ink(&self, a: f32) -> Color32 {
        self.theme.text.gamma_multiply(a)
    }
    pub fn fill(&self, b: [f32; 4], radius: u8, c: Color32) {
        self.paint.rect_filled(self.rect(b), radius, c);
    }
    pub fn hit(&self, b: [f32; 4]) -> bool {
        if !self.hover(b) {
            return false;
        }
        self.paint.ctx().set_cursor_icon(CursorIcon::PointingHand);
        self.fill(
            b,
            ((b[3] * 0.5) as u8).min(16),
            self.ink(if self.down { 0.18 } else { 0.09 }),
        );
        self.click
    }
    pub fn icon(&self, name: &str, [x, y, size]: [f32; 3], tint: Color32) {
        let i = GLYPHS.iter().position(|s| *s == name).unwrap_or(8) as f32;
        let tile = Rect::from_min_max(
            pos2(i / GLYPHS.len() as f32, 0.),
            pos2((i + 1.) / GLYPHS.len() as f32, 1.),
        );
        self.paint.image(
            self.art.icons.id(),
            Rect::from_center_size(self.pt([x, y]), Vec2::splat(size)),
            tile,
            tint,
        );
    }
    pub fn tool(&self, name: &str, [x, y]: [f32; 2], color: Color32) -> bool {
        let clicked = self.hit([x - 16., y - 16., 32., 32.]);
        self.icon(name, [x, y, 18.], color);
        clicked
    }
    pub fn centered(&self, s: &str, [x, y, size]: [f32; 3], color: Color32) {
        self.paint.text(
            self.pt([x, y]),
            Align2::CENTER_CENTER,
            s,
            FontId::proportional(size),
            color,
        );
    }
    pub fn label(&self, s: &str, [x, y, size, max]: [f32; 4], color: Color32) {
        let mut job = LayoutJob::simple_singleline(s.to_owned(), FontId::proportional(size), color);
        job.wrap = TextWrapping::truncate_at_width(max);
        let line = self.paint.layout_job(job);
        self.paint
            .galley(self.pt([x, y - line.size().y * 0.5]), line, color);
    }
    pub fn head(&self, xy: [f32; 2], pose: Head) {
        let center = self.pt(xy);
        let scale = pose.width / 272.;
        let rect = Rect::from_center_size(center, vec2(272., 192.) * scale);
        let tex = if pose.happy {
            &self.art.smile
        } else {
            &self.art.face
        };
        let rot = Rot2::from_angle(pose.angle);
        let draw = |texture: &TextureHandle, bounds| {
            let mut mesh = Mesh::with_texture(texture.id());
            mesh.add_rect_with_uv(bounds, UV, Color32::WHITE);
            mesh.rotate(rot, center);
            self.paint.add(mesh);
        };
        draw(tex, rect);
        if self.theme.new_year {
            let hat = Rect::from_center_size(
                center + vec2(-23., -93.) * scale,
                Vec2::splat(120. * scale),
            );
            draw(&self.art.party_hat, hat);
        }
        if !pose.happy {
            for x in [-34., 43.] {
                let eye = center + rot * ((vec2(x, 10.) + pose.look) * scale);
                self.paint.add(Shape::ellipse_filled(
                    eye,
                    vec2(12., 15.) * scale,
                    Color32::from_rgb(50, 25, 20),
                ));
                self.paint
                    .circle_filled(eye + vec2(-4., -6.) * scale, 4.5 * scale, WHITE);
                self.paint
                    .circle_filled(eye + vec2(4., 5.) * scale, 2.4 * scale, GOLD);
            }
        }
    }
    pub fn bar(&self, [x, y, width]: [f32; 3], progress: f32, knob: bool) {
        let end = width * progress.clamp(0., 1.);
        self.fill([x, y - 2., width, 4.], 2, self.ink(0.14));
        if end > 0. {
            self.fill([x, y - 2., end, 4.], 2, self.theme.accent);
        }
        if knob {
            self.paint
                .circle_filled(self.pt([x + end, y]), 5.5, self.theme.text);
        }
    }
}
