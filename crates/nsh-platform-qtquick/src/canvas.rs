//! Replays a core canvas drawing as a Qt Quick Canvas `onPaint` script.

use std::fmt::Write as _;

use nsh_core::canvas::{CanvasOp, Drawing, GradientShape, Num, Paint, PathOp};

fn num(value: nsh_core::canvas::Num) -> String {
    match value {
        nsh_core::canvas::Num::Const(value) => value.to_string(),
        // Animated values need a per-frame repaint of the QML canvas; the
        // first version replays them as zero.
        nsh_core::canvas::Num::Slot(_) => "0".to_owned(),
    }
}

fn text(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn rgba(color: nsh_core::Color) -> String {
    let (r, g, b, a) = color.to_f64();
    format!(
        "\"rgba({}, {}, {}, {})\"",
        (r * 255.0).round() as u32,
        (g * 255.0).round() as u32,
        (b * 255.0).round() as u32,
        a
    )
}

fn paint(value: &Paint) -> Option<String> {
    match value {
        Paint::Color(color) => Some(rgba(*color)),
        Paint::Slot(_) => None,
        Paint::Gradient(gradient) => {
            let mut script = String::new();
            let _ = write!(script, "grad = ");
            let _ = match &gradient.shape {
                GradientShape::Linear { start, end } => write!(
                    script,
                    "ctx.createLinearGradient({}, {}, {}, {})",
                    num(Num::Const(start.x.0)),
                    num(Num::Const(start.y.0)),
                    num(Num::Const(end.x.0)),
                    num(Num::Const(end.y.0))
                ),
                GradientShape::Radial {
                    start,
                    start_radius,
                    end,
                    end_radius,
                } => write!(
                    script,
                    "ctx.createRadialGradient({}, {}, {}, {}, {}, {})",
                    num(Num::Const(start.x.0)),
                    num(Num::Const(start.y.0)),
                    num(Num::Const(start_radius.0)),
                    num(Num::Const(end.x.0)),
                    num(Num::Const(end.y.0)),
                    num(Num::Const(end_radius.0))
                ),
                GradientShape::Conic { center, .. } => write!(
                    script,
                    "ctx.createRadialGradient({}, {}, 0, {}, {}, 1)",
                    num(Num::Const(center.x.0)),
                    num(Num::Const(center.y.0)),
                    num(Num::Const(center.x.0)),
                    num(Num::Const(center.y.0))
                ),
            };
            script.push(';');
            for (position, color) in &gradient.stops {
                let _ = write!(
                    script,
                    "grad.addColorStop({}, {});",
                    position.0,
                    rgba(*color)
                );
            }
            script.push_str("grad");
            Some(script)
        }
    }
}

fn path_op(op: &PathOp) -> String {
    match op {
        PathOp::MoveTo(x, y) => format!("ctx.moveTo({}, {})", num(*x), num(*y)),
        PathOp::LineTo(x, y) => format!("ctx.lineTo({}, {})", num(*x), num(*y)),
        PathOp::QuadTo(v) => format!(
            "ctx.quadraticCurveTo({}, {}, {}, {})",
            num(v[0]),
            num(v[1]),
            num(v[2]),
            num(v[3])
        ),
        PathOp::CubicTo(v) => format!(
            "ctx.bezierCurveTo({}, {}, {}, {}, {}, {})",
            num(v[0]),
            num(v[1]),
            num(v[2]),
            num(v[3]),
            num(v[4]),
            num(v[5])
        ),
        PathOp::Arc {
            x,
            y,
            radius,
            start,
            end,
            ccw,
        } => format!(
            "ctx.arc({}, {}, {}, {}, {}, {})",
            num(*x),
            num(*y),
            num(*radius),
            num(*start),
            num(*end),
            ccw
        ),
        PathOp::ArcTo(v) => format!(
            "ctx.arcTo({}, {}, {}, {}, {})",
            num(v[0]),
            num(v[1]),
            num(v[2]),
            num(v[3]),
            num(v[4])
        ),
        PathOp::Ellipse {
            geometry,
            start,
            end,
            ccw,
        } => format!(
            "ctx.ellipse({}, {}, {}, {}, {}, {}, {}, {})",
            num(geometry[0]),
            num(geometry[1]),
            num(geometry[2]),
            num(geometry[3]),
            num(geometry[4]),
            num(*start),
            num(*end),
            ccw
        ),
        PathOp::Rect(v) => format!(
            "ctx.rect({}, {}, {}, {})",
            num(v[0]),
            num(v[1]),
            num(v[2]),
            num(v[3])
        ),
        PathOp::RoundRect(rect, radii) => format!(
            "ctx.roundRect({}, {}, {}, {}, [{}, {}, {}, {}])",
            num(rect[0]),
            num(rect[1]),
            num(rect[2]),
            num(rect[3]),
            num(radii[0]),
            num(radii[1]),
            num(radii[2]),
            num(radii[3])
        ),
        PathOp::Close => "ctx.closePath()".to_owned(),
    }
}

/// The `onPaint` body for `drawing`.
pub(crate) fn script(drawing: &Drawing) -> String {
    let mut out = String::from("var ctx = getContext(\"2d\"); var grad;\n");
    for op in &drawing.ops {
        let line =
            match op {
                CanvasOp::Save => "ctx.save()".to_owned(),
                CanvasOp::Restore => "ctx.restore()".to_owned(),
                CanvasOp::Translate(x, y) => format!("ctx.translate({}, {})", num(*x), num(*y)),
                CanvasOp::Scale(x, y) => format!("ctx.scale({}, {})", num(*x), num(*y)),
                CanvasOp::Rotate(angle) => format!("ctx.rotate({})", num(*angle)),
                CanvasOp::Transform(v) | CanvasOp::SetTransform(v) => {
                    let method = if matches!(op, CanvasOp::SetTransform(_)) {
                        "setTransform"
                    } else {
                        "transform"
                    };
                    format!(
                        "ctx.{}({}, {}, {}, {}, {}, {})",
                        method,
                        num(v[0]),
                        num(v[1]),
                        num(v[2]),
                        num(v[3]),
                        num(v[4]),
                        num(v[5])
                    )
                }
                CanvasOp::BeginPath => "ctx.beginPath()".to_owned(),
                CanvasOp::Path(op) => path_op(op),
                CanvasOp::Fill(_, rule) => format!(
                    "ctx.fill({})",
                    if matches!(rule, nsh_core::canvas::FillRule::EvenOdd) {
                        "\"evenodd\""
                    } else {
                        "\"nonzero\""
                    }
                ),
                CanvasOp::Stroke(_) => "ctx.stroke()".to_owned(),
                CanvasOp::Clip(_, rule) => format!(
                    "ctx.clip({})",
                    if matches!(rule, nsh_core::canvas::FillRule::EvenOdd) {
                        "\"evenodd\""
                    } else {
                        "\"nonzero\""
                    }
                ),
                CanvasOp::FillRect(v) => format!(
                    "ctx.fillRect({}, {}, {}, {})",
                    num(v[0]),
                    num(v[1]),
                    num(v[2]),
                    num(v[3])
                ),
                CanvasOp::StrokeRect(v) => format!(
                    "ctx.strokeRect({}, {}, {}, {})",
                    num(v[0]),
                    num(v[1]),
                    num(v[2]),
                    num(v[3])
                ),
                CanvasOp::ClearRect(v) => format!(
                    "ctx.clearRect({}, {}, {}, {})",
                    num(v[0]),
                    num(v[1]),
                    num(v[2]),
                    num(v[3])
                ),
                CanvasOp::FillStyle(value) => paint(value)
                    .map_or_else(String::new, |value| format!("ctx.fillStyle = {value}")),
                CanvasOp::StrokeStyle(value) => paint(value)
                    .map_or_else(String::new, |value| format!("ctx.strokeStyle = {value}")),
                CanvasOp::LineWidth(value) => format!("ctx.lineWidth = {}", num(*value)),
                CanvasOp::GlobalAlpha(value) => format!("ctx.globalAlpha = {}", num(*value)),
                CanvasOp::Font(font) => {
                    let family = font.family.as_deref().unwrap_or("sans-serif");
                    let css = format!(
                        "{}{} {}px {}",
                        if font.italic { "italic " } else { "" },
                        font.weight,
                        font.size.0,
                        family
                    );
                    format!("ctx.font = {}", text(&css))
                }
                CanvasOp::TextAlign(align) => {
                    format!(
                        "ctx.textAlign = {}",
                        text(&format!("{align:?}").to_lowercase())
                    )
                }
                CanvasOp::TextBaseline(baseline) => format!(
                    "ctx.textBaseline = {}",
                    text(&format!("{baseline:?}").to_lowercase())
                ),
                CanvasOp::FillText {
                    text: value, x, y, ..
                } => {
                    format!("ctx.fillText({}, {}, {})", text(value), num(*x), num(*y))
                }
                CanvasOp::StrokeText {
                    text: value, x, y, ..
                } => {
                    format!("ctx.strokeText({}, {}, {})", text(value), num(*x), num(*y))
                }
                // Shadows, line dash, composite modes and images stay native
                // defaults until the QML Canvas exposes them here.
                _ => String::new(),
            };
        if !line.is_empty() {
            let _ = writeln!(out, "{line};");
        }
    }
    out
}
