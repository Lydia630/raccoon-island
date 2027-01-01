use crate::{
    art::{CORAL, Canvas, GOLD, Head},
    motion::{Greeting, smooth},
};
use chrono::{Datelike, Local};
use eframe::egui::*;
use std::f32::consts::TAU;

// Leave room below the top capsule even in the 244-point greeting viewport.
pub const GREETING_SIZE: Vec2 = vec2(252., 158.);

pub fn celebrate(c: &Canvas<'_>, center: Vec2, t: f32, pose: Greeting) {
    let origin = c.pt(center.into());
    if !c.composited {
        backdrop(&c.paint, origin);
    }
    burst(&c.paint, origin + vec2(-84., -16.), t - 0.22, GOLD);
    burst(&c.paint, origin + vec2(79., -24.), t - 0.39, CORAL);
    burst(&c.paint, origin + vec2(87., 16.), t - 0.81, GOLD);
    confetti(&c.paint, origin, t);
    c.head(
        [center.x, center.y - 7.],
        Head {
            width: 114. * pose.scale,
            angle: pose.angle,
            happy: true,
            look: Vec2::ZERO,
        },
    );
    wish(c, center, t);
}

fn backdrop(paint: &Painter, origin: Pos2) {
    // X Shape exposes an opaque capsule even while the greeting fades.
    let mut paint = paint.clone();
    paint.set_opacity(1.);
    let bounds = Rect::from_center_size(origin, GREETING_SIZE);
    let radius = GREETING_SIZE.y * 0.5;
    paint.rect_filled(bounds, radius, Color32::from_rgb(17, 22, 48));
    paint.rect_stroke(
        bounds.shrink(1.),
        radius - 1.,
        (1., GOLD),
        StrokeKind::Inside,
    );
}

fn burst(paint: &Painter, center: Pos2, age: f32, color: Color32) {
    if !(0.0..0.88).contains(&age) {
        return;
    }
    let travel = 1. - (1. - age / 0.88).powi(3);
    let fade = 1. - smooth((age - 0.42) / 0.46);
    let core = color.gamma_multiply(fade);
    paint.circle_filled(center, 9. * (1. - travel), core);
    for i in 0..14 {
        let (y, x) = (TAU * i as f32 / 14.).sin_cos();
        let ray = vec2(x, y) * if i % 2 == 0 { 28. } else { 18. };
        let end = center + ray * travel + vec2(0., 19. * age * age);
        let trail = [end - ray * (0.47 * fade * travel), end];
        paint.line_segment(trail, (4., core.gamma_multiply(0.15)));
        paint.line_segment(trail, (1.4, core));
        paint.circle_filled(end, 1.35, GOLD.gamma_multiply(fade));
    }
}

fn confetti(paint: &Painter, origin: Pos2, t: f32) {
    for i in 0..16 {
        let phase = i as f32 * 2.4;
        let age = t - 0.24 - (i % 5) as f32 * 0.09;
        let fade = smooth(age * 5.) * (1. - smooth((age - 0.73) / 0.53));
        if fade <= 0. {
            continue;
        }
        let side = if i % 2 == 0 { 1. } else { -1. };
        let x = side * (54. + (i * 17 % 46) as f32) + 7. * (age * 5. + phase).sin();
        let y = -39. + 13. * phase.cos() + 62. * age * age;
        let p = origin + vec2(x, y);
        let (sin, cos) = (age * 8. + phase).sin_cos();
        let half = vec2(cos, sin) * 2.1;
        let color = [GOLD, CORAL, Color32::WHITE][i % 3];
        paint.line_segment([p - half, p + half], (2., color.gamma_multiply(fade)));
    }
}

fn wish(c: &Canvas<'_>, center: Vec2, t: f32) {
    let mut paint = c.paint.clone();
    let appear = smooth((t - 0.25) / 0.23);
    paint.multiply_opacity(appear * (1. - smooth((t - 1.26) / 0.33)));
    let pos = c.pt(center.into()) + vec2(0., 49. + 6. * (1. - appear));
    let ribbon = Rect::from_center_size(pos, vec2(150., 30.));
    paint.rect_filled(ribbon, 15, Color32::from_rgb(135, 22, 47));
    paint.rect_stroke(ribbon, 15, (1., GOLD), StrokeKind::Inside);
    for side in [-1., 1.] {
        paint.circle_filled(pos + vec2(side * 61., 0.), 1.8, GOLD);
    }
    let year = Local::now().year().to_string();
    for (text, offset, color) in [
        (year.as_str(), vec2(-33., 1.5), GOLD),
        ("新年快乐", vec2(21., -0.5), c.theme.text),
    ] {
        let font = FontId::proportional(15.);
        paint.text(pos + offset, Align2::CENTER_CENTER, text, font, color);
    }
}
