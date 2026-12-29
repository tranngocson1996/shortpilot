//! Cảnh người que: 1–2 nhân vật vẽ nét mực trên nền giấy, có tư thế, biểu cảm, bóng thoại,
//! miệng mấp máy khi nói, đạo cụ là icon. Vẽ bằng SVG như các cảnh khác.
use crate::scene::{self, esc, icon_tile, render_png, svg_doc, wrap, Look, SceneFrames, H, W};
use crate::script::{Actor, Scene};
use crate::sfx::Sfx;
use anyhow::Result;
use std::collections::HashMap;
use std::path::Path;

pub const POSES: [&str; 9] = [
    "stand",
    "point",
    "think",
    "shrug",
    "wave",
    "laptop",
    "celebrate",
    "facepalm",
    "run",
];
pub const MOODS: [&str; 6] = ["neutral", "happy", "sad", "angry", "surprised", "confused"];

/// Toạ độ khớp (so với điểm giữa hai chân trên mặt đất, nhân vật quay sang phải)
struct Joints {
    /// (khuỷu tay, bàn tay) phía sau / phía trước (phía trước = hướng nhân vật nhìn)
    back_arm: [(f32, f32); 2],
    front_arm: [(f32, f32); 2],
    back_leg: [(f32, f32); 2],
    front_leg: [(f32, f32); 2],
}

const HEAD: (f32, f32) = (0.0, -330.0);
const HEAD_R: f32 = 55.0;
const SHOULDER: (f32, f32) = (0.0, -255.0);
const HIP: (f32, f32) = (0.0, -95.0);

fn joints(pose: &str) -> Joints {
    let legs = ([(-22.0, -48.0), (-48.0, 0.0)], [(22.0, -48.0), (48.0, 0.0)]);
    let rest_back = [(-42.0, -175.0), (-58.0, -100.0)];
    let rest_front = [(42.0, -175.0), (58.0, -100.0)];
    let (back_arm, front_arm, back_leg, front_leg) = match pose {
        "point" => (rest_back, [(75.0, -240.0), (160.0, -262.0)], legs.0, legs.1),
        "think" => (
            [(-28.0, -175.0), (38.0, -185.0)],
            [(58.0, -195.0), (22.0, -292.0)],
            legs.0,
            legs.1,
        ),
        "shrug" => (
            [(-72.0, -212.0), (-112.0, -282.0)],
            [(72.0, -212.0), (112.0, -282.0)],
            legs.0,
            legs.1,
        ),
        "wave" => (rest_back, [(72.0, -300.0), (98.0, -385.0)], legs.0, legs.1),
        "celebrate" => (
            [(-58.0, -330.0), (-92.0, -415.0)],
            [(58.0, -330.0), (92.0, -415.0)],
            [(-30.0, -48.0), (-70.0, 0.0)],
            [(30.0, -48.0), (70.0, 0.0)],
        ),
        "facepalm" => (rest_back, [(52.0, -205.0), (14.0, -322.0)], legs.0, legs.1),
        "laptop" => (
            [(28.0, -180.0), (95.0, -168.0)],
            [(48.0, -178.0), (118.0, -165.0)],
            legs.0,
            legs.1,
        ),
        "run" => (
            [(-60.0, -200.0), (-40.0, -130.0)],
            [(60.0, -215.0), (95.0, -270.0)],
            [(-50.0, -40.0), (-105.0, -12.0)],
            [(45.0, -60.0), (40.0, 0.0)],
        ),
        _ => (rest_back, rest_front, legs.0, legs.1),
    };
    Joints {
        back_arm,
        front_arm,
        back_leg,
        front_leg,
    }
}

fn face(mood: &str, talking: bool, ink: &str) -> String {
    let eye = |x: f32| format!(r#"<circle cx="{x}" cy="-8" r="6.5" fill="{ink}"/>"#);
    let mut f = String::new();
    match mood {
        "surprised" => {
            f += &format!(
                r#"<circle cx="-18" cy="-10" r="10" fill="none" stroke="{ink}" stroke-width="5"/><circle cx="18" cy="-10" r="10" fill="none" stroke="{ink}" stroke-width="5"/>"#
            );
        }
        "happy" => {
            f += &format!(
                r#"<path d="M-27 -6 Q-18 -18 -9 -6 M9 -6 Q18 -18 27 -6" fill="none" stroke="{ink}" stroke-width="5" stroke-linecap="round"/>"#
            );
        }
        _ => {
            f += &eye(-18.0);
            f += &eye(18.0);
        }
    }
    // lông mày
    f += &match mood {
        "angry" => format!(
            r#"<path d="M-30 -30 L-8 -20 M30 -30 L8 -20" stroke="{ink}" stroke-width="5" stroke-linecap="round"/>"#
        ),
        "sad" => format!(
            r#"<path d="M-28 -20 L-8 -28 M28 -20 L8 -28" stroke="{ink}" stroke-width="5" stroke-linecap="round"/>"#
        ),
        "confused" => format!(
            r#"<path d="M-28 -30 L-8 -34 M10 -24 L28 -26" stroke="{ink}" stroke-width="5" stroke-linecap="round"/>"#
        ),
        _ => String::new(),
    };
    // miệng
    f += &if talking {
        match mood {
            "happy" => format!(r#"<path d="M-20 14 Q0 42 20 14 Z" fill="{ink}"/>"#),
            "sad" | "angry" => format!(r#"<ellipse cx="0" cy="26" rx="13" ry="9" fill="{ink}"/>"#),
            _ => format!(r#"<ellipse cx="0" cy="24" rx="14" ry="11" fill="{ink}"/>"#),
        }
    } else {
        let d = match mood {
            "happy" => "M-20 14 Q0 36 20 14",
            "sad" => "M-18 30 Q0 14 18 30",
            "angry" => "M-16 28 Q0 20 16 28",
            "surprised" => "",
            "confused" => "M-18 24 Q-9 16 0 24 T18 24",
            _ => "M-15 22 L15 22",
        };
        if d.is_empty() {
            format!(r#"<circle cx="0" cy="25" r="9" fill="none" stroke="{ink}" stroke-width="5"/>"#)
        } else {
            format!(
                r#"<path d="{d}" fill="none" stroke="{ink}" stroke-width="5" stroke-linecap="round"/>"#
            )
        }
    };
    f
}

/// Vẽ 1 nhân vật tại (cx, mặt đất), quay phải hoặc trái
#[allow(clippy::too_many_arguments)]
pub fn figure(
    cx: f32,
    ground: f32,
    scale: f32,
    face_right: bool,
    pose: &str,
    mood: &str,
    talking: bool,
    ink: &str,
    head_fill: &str,
    accent: &str,
) -> String {
    let j = joints(pose);
    let sx = if face_right { 1.0 } else { -1.0 };
    let p = |(x, y): (f32, f32)| format!("{:.1} {:.1}", x * sx, y);
    let limb = |from: (f32, f32), pts: [(f32, f32); 2]| {
        format!(r#"<path d="M{} L{} L{}" />"#, p(from), p(pts[0]), p(pts[1]))
    };
    let mut body = String::new();
    body += &format!(
        r#"<g fill="none" stroke="{ink}" stroke-width="11" stroke-linecap="round" stroke-linejoin="round">"#
    );
    body += &limb(SHOULDER, j.back_arm);
    body += &limb(HIP, j.back_leg);
    body += &format!(r#"<path d="M{} L{}" />"#, p((0.0, HEAD.1 + HEAD_R)), p(HIP));
    body += &limb(HIP, j.front_leg);
    body += &limb(SHOULDER, j.front_arm);
    body += "</g>";
    // đầu + mặt (mặt nhìn hơi lệch theo hướng quay)
    body += &format!(
        r#"<circle cx="{}" cy="{}" r="{HEAD_R}" fill="{head_fill}" stroke="{ink}" stroke-width="10"/>"#,
        HEAD.0, HEAD.1
    );
    body += &format!(
        r#"<g transform="translate({} {})">{}</g>"#,
        8.0 * sx,
        HEAD.1,
        face(mood, talking, ink)
    );
    if pose == "laptop" {
        // bàn + laptop phía trước
        body += &format!(
            r##"<rect x="{dx}" y="-150" width="230" height="16" rx="6" fill="{ink}"/><path d="M{lx1} -150 L{lx2} -150 L{lx3} -262 L{lx4} -262 Z" fill="{accent}" fill-opacity="0.35" stroke="{ink}" stroke-width="8" stroke-linejoin="round"/>"##,
            dx = if face_right { 40.0 } else { -270.0 },
            lx1 = 95.0 * sx,
            lx2 = 205.0 * sx,
            lx3 = 225.0 * sx,
            lx4 = 120.0 * sx
        );
    }
    if mood == "confused" || pose == "think" {
        body += &format!(
            r##"<text x="{}" y="-410" font-size="70" font-weight="900" fill="{accent}" text-anchor="middle">?</text>"##,
            70.0 * sx
        );
    }
    if mood == "angry" {
        body += &format!(
            r##"<path d="M{a} -420 l14 -26 l10 22 l14 -24" fill="none" stroke="#ef4444" stroke-width="7" stroke-linecap="round"/>"##,
            a = 40.0 * sx
        );
    }
    format!(r#"<g transform="translate({cx} {ground}) scale({scale})">{body}</g>"#)
}

/// Bóng thoại có đuôi chỉ về (tx, ty)
fn bubble(cx: f32, top: f32, w: f32, text: &str, tx: f32, ty: f32, ink: &str) -> String {
    let lines = wrap(text, 44.0, w - 60.0, 0.55);
    let h = lines.len() as f32 * 54.0 + 46.0;
    let x = cx - w / 2.0;
    let bx = tx.clamp(x + 50.0, x + w - 50.0);
    let mut s = format!(
        r##"<path d="M{bx1} {b} L{tx} {ty} L{bx2} {b}" fill="#fffffe" stroke="{ink}" stroke-width="6" stroke-linejoin="round"/><rect x="{x}" y="{top}" width="{w}" height="{h}" rx="36" fill="#fffffe" stroke="{ink}" stroke-width="6"/><rect x="{rx}" y="{ry}" width="54" height="16" fill="#fffffe"/>"##,
        bx1 = bx - 24.0,
        bx2 = bx + 24.0,
        b = top + h - 3.0,
        rx = bx - 27.0,
        ry = top + h - 10.0
    );
    let mut y = top + 23.0 + 40.0;
    for l in &lines {
        s += &format!(
            r##"<text x="{cx}" y="{y}" text-anchor="middle" font-size="44" font-weight="800" fill="#1f1f1e">{}</text>"##,
            esc(l)
        );
        y += 54.0;
    }
    s
}

const FRAME: f64 = 1.0 / 30.0;
const TALK: f64 = 0.13;

/// Vẽ cảnh người que
pub fn frames(
    sc: &Scene,
    look: &Look,
    dur: f64,
    dir: &Path,
    idx: usize,
    icons: &HashMap<String, String>,
) -> Result<SceneFrames> {
    let (ink, head_fill) = if look.paper {
        ("#1f1f1f", "#fbfaf6")
    } else {
        ("#f5f5f5", look.bg_to.as_str())
    };
    let mut actors: Vec<Actor> = sc.actors.iter().take(2).cloned().collect();
    if actors.is_empty() {
        actors.push(Actor {
            name: String::new(),
            pose: "point".into(),
            mood: "happy".into(),
            say: String::new(),
        });
    }
    let prop = sc
        .icons
        .first()
        .and_then(|n| icons.get(&crate::icons::norm(n)));
    let ground = 1135.0;
    let scale = 1.25;
    let xs: Vec<(f32, bool)> = if actors.len() == 2 {
        vec![(270.0, true), (810.0, false)]
    } else if prop.is_some() {
        vec![(360.0, true)]
    } else {
        vec![(540.0, true)]
    };
    let head_top = ground - (-HEAD.1 + HEAD_R) * scale;
    let (cap, _) = scene::heading(&sc.text, look, 290.0);

    // bóng thoại
    let mut bubbles = String::new();
    for (k, a) in actors.iter().enumerate() {
        if a.say.trim().is_empty() {
            continue;
        }
        let (ax, _) = xs[k];
        let (w, cx) = if actors.len() == 2 {
            (450.0, ax.clamp(60.0 + 225.0, 1020.0 - 225.0))
        } else {
            (700.0, 540.0)
        };
        bubbles += &bubble(
            cx,
            380.0,
            w,
            a.say.trim(),
            ax + if xs[k].1 { 10.0 } else { -10.0 },
            head_top - 14.0,
            ink,
        );
    }
    let prop_svg = match prop {
        Some(uri) if actors.len() == 2 => icon_tile(uri, 455.0, 790.0, 170.0, look),
        Some(uri) => icon_tile(uri, 700.0, 740.0, 220.0, look),
        None => String::new(),
    };
    // tên nhân vật dưới chân
    let mut names = String::new();
    for (k, a) in actors.iter().enumerate() {
        if !a.name.trim().is_empty() {
            names += &format!(
                r##"<text x="{}" y="1162" text-anchor="middle" font-size="34" font-weight="800" fill="{}">{}</text>"##,
                xs[k].0,
                look.accent,
                esc(a.name.trim())
            );
        }
    }
    let figs = |talk_open: bool, slide: f32| -> String {
        actors
            .iter()
            .enumerate()
            .map(|(k, a)| {
                let (x, right) = xs[k];
                let dx = if right { -slide } else { slide };
                let talking = talk_open && !a.say.trim().is_empty();
                figure(
                    x + dx,
                    ground,
                    scale,
                    right,
                    &a.pose,
                    &a.mood,
                    talking,
                    ink,
                    head_fill,
                    &look.accent,
                )
            })
            .collect()
    };
    let base = scene::handle_svg(look);
    let mut out = vec![];
    let mut n = 0;
    let mut render = |body: String,
                      d: f64,
                      out: &mut Vec<(std::path::PathBuf, f64)>|
     -> Result<std::path::PathBuf> {
        let p = dir.join(format!("ov-{idx:02}-{n:03}.png"));
        n += 1;
        let mut svg = svg_doc(W, H, &format!("{base}{body}"));
        if look.paper {
            svg = scene::paper_ink(&svg);
        }
        render_png(&svg, W, H, &p)?;
        out.push((p.clone(), d));
        Ok(p)
    };
    let mut used = 0.0;
    // 1) nhân vật trượt vào
    for t in [0.3f32, 0.65, 0.9] {
        render(
            format!(
                r#"{cap}<g opacity="{t:.2}">{}</g>{names}"#,
                figs(false, (1.0 - t) * 260.0)
            ),
            FRAME,
            &mut out,
        )?;
        used += FRAME;
    }
    // 2) bóng thoại + đạo cụ nảy lên
    let pop_at = used;
    for t in [0.4f32, 0.75, 0.95] {
        let s = 0.7 + 0.3 * t;
        let pop = format!(
            r#"<g opacity="{t:.2}" transform="translate(540 600) scale({s:.3}) translate(-540 -600)">{bubbles}{prop_svg}</g>"#
        );
        render(
            format!("{cap}{}{names}{pop}", figs(false, 0.0)),
            FRAME,
            &mut out,
        )?;
        used += FRAME;
    }
    // 3) miệng mấp máy (2 ảnh dùng lặp lại)
    let open = render(
        format!("{cap}{}{names}{bubbles}{prop_svg}", figs(true, 0.0)),
        TALK,
        &mut out,
    )?;
    used += TALK;
    let closed = render(
        format!("{cap}{}{names}{bubbles}{prop_svg}", figs(false, 0.0)),
        TALK,
        &mut out,
    )?;
    used += TALK;
    let talkers = actors.iter().any(|a| !a.say.trim().is_empty());
    let mut flip = true;
    while used < dur - 0.001 {
        let d = TALK.min(dur - used);
        out.push((
            if talkers && flip {
                open.clone()
            } else {
                closed.clone()
            },
            d,
        ));
        flip = !flip;
        used += d;
    }
    let events = if bubbles.is_empty() && prop_svg.is_empty() {
        vec![]
    } else {
        vec![(pop_at, Sfx::Pop)]
    };
    Ok(SceneFrames {
        frames: out,
        events,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figure_mirrors_and_talks() {
        let r = figure(
            300.0, 1000.0, 1.0, true, "point", "happy", true, "#000", "#fff", "#f00",
        );
        let l = figure(
            300.0, 1000.0, 1.0, false, "point", "happy", false, "#000", "#fff", "#f00",
        );
        assert!(r.contains("160.0 -262.0") && l.contains("-160.0 -262.0"));
        assert!(r.contains("Z\" fill=\"#000\"")); // miệng mở khi nói
    }
}
