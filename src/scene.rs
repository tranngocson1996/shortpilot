//! Bước 3: vẽ hình cho từng cảnh (nền, chữ, code, terminal) và phụ đề karaoke.
//! Vẽ bằng SVG → PNG (resvg), không cần trình duyệt. Khung 1080×1920 (9:16).
//!
//! Vùng an toàn: trên cùng ~200px bị thanh tab của TikTok/Reels che, dưới ~380px bị caption
//! và nút che, bên phải ~130px là cột nút like/share. Nội dung chính nằm ở y 260–1130,
//! phụ đề ở dải y 1170–1530.
use crate::script::Scene;
use crate::sfx::Sfx;
use crate::tts::Word;
use anyhow::{anyhow, Result};
use resvg::{tiny_skia, usvg};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

pub const W: u32 = 1080;
pub const H: u32 = 1920;
pub const SUB_Y: u32 = 1170;
pub const SUB_H: u32 = 360;
const SANS: &str = "Be Vietnam Pro, Arial, Helvetica Neue, Segoe UI, sans-serif";
const MONO: &str = "JetBrains Mono, Menlo, Consolas, DejaVu Sans Mono, monospace";

#[derive(Clone)]
pub struct Look {
    pub accent: String,
    pub bg_from: String,
    pub bg_to: String,
    pub highlight: String,
    pub handle: String,
    pub channel: String,
    /// nền giấy trắng (người que) thay vì nền tối
    pub paper: bool,
}

/// Nền giấy: đổi chữ / thẻ trắng thành màu mực (ô icon, bóng thoại dùng #fffffe nên giữ nguyên)
pub(crate) fn paper_ink(svg: &str) -> String {
    svg.replace(r##"fill="#ffffff""##, r##"fill="#1f1f1f""##)
}

pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(crate) fn fontdb() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        // Windows xếp Arial Black vào họ "Arial" (độ đậm 900) nên chữ 800–900 chọn trúng nó, mà font này thiếu
        // chữ có dấu tiếng Việt (ỡ, ắ, ệ…) → những từ đó rơi sang font mảnh. Bỏ đi để dùng Arial Bold (đủ dấu).
        let black: Vec<_> = db
            .faces()
            .filter(|f| f.post_script_name == "Arial-Black")
            .map(|f| f.id)
            .collect();
        for id in black {
            db.remove_face(id);
        }
        // người dùng có thể thả font riêng (vd Be Vietnam Pro) vào <thư mục dữ liệu>/fonts
        let extra = crate::default_data_dir().join("fonts");
        if extra.is_dir() {
            db.load_fonts_dir(extra);
        }
        Arc::new(db)
    })
    .clone()
}

pub fn render_png(svg: &str, w: u32, h: u32, out: &Path) -> Result<()> {
    render_png_scaled(svg, w, h, 1.0, out)
}

pub fn render_png_scaled(svg: &str, w: u32, h: u32, scale: f32, out: &Path) -> Result<()> {
    let mut opt = usvg::Options::default();
    opt.fontdb = fontdb();
    let tree = usvg::Tree::from_str(svg, &opt)?;
    let (pw, ph) = (
        (w as f32 * scale).round() as u32,
        (h as f32 * scale).round() as u32,
    );
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph).ok_or_else(|| anyhow!("không tạo được ảnh"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.save_png(out)?;
    Ok(())
}

/// Ngắt dòng theo độ rộng ước lượng (chữ đậm ≈ 0.56 cỡ chữ mỗi ký tự)
pub fn wrap(text: &str, font_px: f32, max_w: f32, factor: f32) -> Vec<String> {
    let max_chars = (max_w / (font_px * factor)).floor().max(6.0) as usize;
    let mut lines = vec![];
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let len = cur.chars().count() + usize::from(!cur.is_empty()) + word.chars().count();
        if len > max_chars && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

pub(crate) fn svg_doc(w: u32, h: u32, body: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="{SANS}">{body}</svg>"#
    )
}

/// Độ sáng tương đối của màu "#rrggbb" (WCAG)
fn luminance(c: [f64; 3]) -> f64 {
    let f = |v: f64| {
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
}

fn rgb(hex: &str) -> Option<[f64; 3]> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0) as f64 / 255.0;
    Some([p(0), p(2), p(4)])
}

/// Màu nhấn quá tối so với nền thì pha sáng dần cho dễ đọc (tương phản ít nhất 5.5:1), giữ tông màu.
/// Màu đã đủ sáng hoặc viết không đúng dạng "#rrggbb" thì giữ nguyên.
pub fn readable_accent(accent: &str, bg: &str) -> String {
    let (Some(a), Some(b)) = (rgb(accent), rgb(bg)) else {
        return accent.to_string();
    };
    let lb = luminance(b);
    for k in 0..=20 {
        let m = k as f64 / 20.0;
        let c = a.map(|v| v + (1.0 - v) * m);
        if (luminance(c) + 0.05) / (lb + 0.05) >= 5.5 {
            if k == 0 {
                return accent.to_string();
            }
            let [r, g, b] = c.map(|v| (v * 255.0).round() as u8);
            return format!("#{r:02x}{g:02x}{b:02x}");
        }
    }
    accent.to_string()
}

/// Nền tự tạo: gradient + lưới mờ + 2 quầng sáng màu nhấn
pub fn background_svg(look: &Look) -> String {
    if look.paper {
        // giấy kẻ chấm nhẹ
        let mut dots = String::new();
        for y in (60..H).step_by(60) {
            for x in (60..W).step_by(60) {
                dots += &format!(r#"<circle cx="{x}" cy="{y}" r="2.2"/>"#);
            }
        }
        return svg_doc(
            W,
            H,
            &format!(
                r##"<rect width="{W}" height="{H}" fill="#fbfaf6"/><g fill="#1f1f1f" fill-opacity="0.08">{dots}</g>"##
            ),
        );
    }
    let mut grid = String::new();
    for x in (0..=W).step_by(90) {
        grid += &format!(r#"<line x1="{x}" y1="0" x2="{x}" y2="{H}"/>"#);
    }
    for y in (0..=H).step_by(90) {
        grid += &format!(r#"<line x1="0" y1="{y}" x2="{W}" y2="{y}"/>"#);
    }
    svg_doc(
        W,
        H,
        &format!(
            r##"<defs>
<linearGradient id="bg" x1="0" y1="0" x2="0.4" y2="1"><stop offset="0" stop-color="{f}"/><stop offset="1" stop-color="{t}"/></linearGradient>
<radialGradient id="g1"><stop offset="0" stop-color="{a}" stop-opacity="0.35"/><stop offset="1" stop-color="{a}" stop-opacity="0"/></radialGradient>
</defs>
<rect width="{W}" height="{H}" fill="url(#bg)"/>
<g stroke="#ffffff" stroke-opacity="0.04" stroke-width="2">{grid}</g>
<circle cx="980" cy="260" r="520" fill="url(#g1)"/>
<circle cx="80" cy="1650" r="600" fill="url(#g1)"/>"##,
            f = look.bg_from,
            t = look.bg_to,
            a = look.accent
        ),
    )
}

pub(crate) fn handle_svg(look: &Look) -> String {
    if look.handle.trim().is_empty() {
        return String::new();
    }
    format!(
        r##"<text x="{}" y="235" text-anchor="middle" font-size="34" font-weight="700" fill="#ffffff" fill-opacity="0.6">{}</text>"##,
        W / 2,
        esc(look.handle.trim())
    )
}

/// Khối chữ căn giữa, trả về (svg, chiều cao)
fn centered_text(
    text: &str,
    y_center: f32,
    font_px: f32,
    color: &str,
    max_w: f32,
) -> (String, f32) {
    let lines = wrap(text, font_px, max_w, 0.56);
    let lh = font_px * 1.22;
    let total = lines.len() as f32 * lh;
    let mut y = y_center - total / 2.0 + font_px * 0.85;
    let mut s = String::new();
    for l in &lines {
        s += &format!(
            r#"<text x="{}" y="{y:.0}" text-anchor="middle" font-size="{font_px}" font-weight="800" fill="{color}">{}</text>"#,
            W / 2,
            esc(l)
        );
        y += lh;
    }
    (s, total)
}

fn title_size(text: &str) -> f32 {
    match text.chars().count() {
        0..=18 => 112.0,
        19..=36 => 96.0,
        37..=60 => 80.0,
        _ => 66.0,
    }
}

// ---------------- Tô màu code đơn giản ----------------

const KEYWORDS: &[&str] = &[
    "def",
    "return",
    "if",
    "else",
    "elif",
    "for",
    "while",
    "in",
    "not",
    "and",
    "or",
    "import",
    "from",
    "as",
    "class",
    "try",
    "except",
    "finally",
    "with",
    "lambda",
    "yield",
    "async",
    "await",
    "const",
    "let",
    "var",
    "function",
    "new",
    "this",
    "export",
    "default",
    "extends",
    "catch",
    "throw",
    "typeof",
    "fn",
    "pub",
    "use",
    "struct",
    "impl",
    "match",
    "mut",
    "enum",
    "trait",
    "where",
    "go",
    "func",
    "package",
    "type",
    "interface",
    "public",
    "private",
    "static",
    "void",
    "int",
    "string",
    "bool",
    "SELECT",
    "FROM",
    "WHERE",
    "JOIN",
    "ON",
    "GROUP",
    "BY",
    "ORDER",
    "INSERT",
    "INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE",
    "LIMIT",
    "AND",
    "OR",
    "None",
    "True",
    "False",
    "null",
    "true",
    "false",
    "undefined",
    "self",
    "echo",
    "sudo",
];

fn code_spans(line: &str) -> Vec<(String, &'static str)> {
    let chars: Vec<char> = line.chars().collect();
    let mut out: Vec<(String, &'static str)> = vec![];
    let mut i = 0;
    let push = |out: &mut Vec<(String, &'static str)>, s: String, c: &'static str| out.push((s, c));
    while i < chars.len() {
        let c = chars[i];
        let rest: String = chars[i..].iter().collect();
        if rest.starts_with("//")
            || rest.starts_with("--")
            || (c == '#' && !rest.starts_with("#include"))
        {
            push(&mut out, rest, "#8b949e");
            break;
        }
        if c == '"' || c == '\'' || c == '`' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != c {
                if chars[j] == '\\' {
                    j += 1;
                }
                j += 1;
            }
            let end = (j + 1).min(chars.len());
            push(&mut out, chars[i..end].iter().collect(), "#a5d6ff");
            i = end;
            continue;
        }
        if c.is_ascii_digit() {
            let mut j = i;
            while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '.') {
                j += 1;
            }
            push(&mut out, chars[i..j].iter().collect(), "#79c0ff");
            i = j;
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let mut j = i;
            while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            let color = if KEYWORDS.contains(&word.as_str()) {
                "#ff7b72"
            } else if chars.get(j) == Some(&'(') {
                "#d2a8ff"
            } else {
                "#e6edf3"
            };
            push(&mut out, word, color);
            i = j;
            continue;
        }
        push(&mut out, c.to_string(), "#e6edf3");
        i += 1;
    }
    out
}

/// Cắt dòng code quá dài
fn hard_wrap(line: &str, max: usize) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= max {
        return vec![line.to_string()];
    }
    chars.chunks(max).map(|c| c.iter().collect()).collect()
}

fn filename_for(lang: &str) -> String {
    let l = lang.trim().to_lowercase();
    let ext = match l.as_str() {
        "python" | "py" => "main.py",
        "javascript" | "js" | "node" => "index.js",
        "typescript" | "ts" => "index.ts",
        "sql" => "query.sql",
        "bash" | "sh" | "shell" => "script.sh",
        "rust" | "rs" => "main.rs",
        "go" | "golang" => "main.go",
        "java" => "Main.java",
        "c#" | "csharp" | "cs" => "Program.cs",
        "php" => "index.php",
        "html" => "index.html",
        "css" => "style.css",
        "json" => "data.json",
        "yaml" | "yml" => "config.yml",
        "dockerfile" | "docker" => "Dockerfile",
        "" => "code",
        other => return other.to_string(),
    };
    ext.to_string()
}

const CODE_PX: f32 = 36.0;
const CODE_LH: f32 = 52.0;
const CODE_COLS: usize = 40;
const MAX_LINES: usize = 11;

/// Cửa sổ editor/terminal; `lines` = danh sách dòng đã tô màu, chỉ hiện `shown` dòng đầu
fn window_svg(
    title: &str,
    terminal: bool,
    lines: &[Vec<(String, &'static str)>],
    shown: usize,
    top: f32,
) -> String {
    let x = 60.0;
    let w = 960.0;
    let h = 70.0 + 36.0 + lines.len() as f32 * CODE_LH + 28.0;
    let bg = if terminal { "#0a0a0a" } else { "#0d1117" };
    let mut s = format!(
        r##"<rect x="{x}" y="{top}" width="{w}" height="{h}" rx="22" fill="{bg}" fill-opacity="0.96" stroke="#ffffff" stroke-opacity="0.14" stroke-width="2"/>
<circle cx="{c1}" cy="{cy}" r="11" fill="#ff5f57"/><circle cx="{c2}" cy="{cy}" r="11" fill="#febc2e"/><circle cx="{c3}" cy="{cy}" r="11" fill="#28c840"/>
<text x="{tx}" y="{ty}" text-anchor="middle" font-size="26" fill="#8b949e" font-family="{MONO}">{t}</text>
<line x1="{x}" y1="{ly}" x2="{x2}" y2="{ly}" stroke="#ffffff" stroke-opacity="0.08" stroke-width="2"/>"##,
        c1 = x + 40.0,
        c2 = x + 76.0,
        c3 = x + 112.0,
        cy = top + 35.0,
        tx = x + w / 2.0,
        ty = top + 44.0,
        t = esc(title),
        ly = top + 70.0,
        x2 = x + w
    );
    let mut y = top + 70.0 + 36.0 + CODE_PX * 0.8;
    for spans in lines.iter().take(shown) {
        s += &format!(
            r#"<text x="{}" y="{y:.0}" font-size="{CODE_PX}" font-family="{MONO}">"#,
            x + 40.0
        );
        for (txt, color) in spans {
            // giữ khoảng trắng đầu dòng: thay bằng khoảng trắng không ngắt
            s += &format!(
                r#"<tspan fill="{color}">{}</tspan>"#,
                esc(&txt.replace(' ', "\u{00a0}"))
            );
        }
        s += "</text>";
        y += CODE_LH;
    }
    if shown < lines.len() || lines.is_empty() {
        // con trỏ nhấp nháy giả: ô vuông màu nhấn ở dòng kế tiếp
        s += &format!(
            r##"<rect x="{}" y="{:.0}" width="18" height="34" fill="#e6edf3" fill-opacity="0.7"/>"##,
            x + 40.0,
            y - CODE_PX * 0.8
        );
    }
    s
}

pub(crate) fn heading(text: &str, look: &Look, y: f32) -> (String, f32) {
    if text.trim().is_empty() {
        return (String::new(), 0.0);
    }
    let (s, h) = centered_text(text, y, 62.0, &look.accent, 900.0);
    (s, h)
}

/// Chia thời lượng cảnh cho `n` bước hiện dần; bước cuối giữ lâu nhất
fn reveal_durations(n: usize, dur: f64) -> Vec<f64> {
    if n <= 1 {
        return vec![dur];
    }
    let step = (dur * 0.75) / n as f64;
    let mut v = vec![step; n - 1];
    v.push(dur - step * (n - 1) as f64);
    v
}

/// Ô icon nền trắng bo góc (kiểu icon app)
pub(crate) fn icon_tile(uri: &str, x: f32, y: f32, size: f32, look: &Look) -> String {
    let pad = size * 0.2;
    format!(
        r##"<rect x="{x}" y="{y}" width="{size}" height="{size}" rx="{r}" fill="#fffffe" stroke="{a}" stroke-opacity="0.6" stroke-width="3"/><image href="{uri}" x="{ix}" y="{iy}" width="{is}" height="{is}" preserveAspectRatio="xMidYMid meet"/>"##,
        r = size * 0.24,
        a = look.accent,
        ix = x + pad,
        iy = y + pad,
        is = size - 2.0 * pad
    )
}

/// Hiệu ứng nảy lên: mờ → rõ, trượt từ dưới lên
fn pop_up(el: &str, t: f32) -> String {
    format!(
        r#"<g opacity="{t:.2}" transform="translate(0 {:.1})">{el}</g>"#,
        (1.0 - t) * 40.0
    )
}

/// Hiệu ứng phóng to từ tâm (cx, cy)
fn pop_scale(el: &str, t: f32, cx: f32, cy: f32) -> String {
    let s = 0.6 + 0.4 * t + 0.06 * (t * std::f32::consts::PI).sin();
    format!(
        r#"<g opacity="{t:.2}" transform="translate({cx} {cy}) scale({s:.3}) translate({} {})">{el}</g>"#,
        -cx, -cy
    )
}

/// Một bước hiện của cảnh: phần đã hiện + phần mới (có hiệu ứng) + âm thanh khi hiện
struct Step {
    shown: String,
    new: String,
    anim: Anim,
    sfx: Option<Sfx>,
}

#[derive(Clone, Copy)]
enum Anim {
    None,
    Up,
    Scale(f32, f32),
}

/// Kết quả vẽ 1 cảnh: chuỗi ảnh (ảnh, thời lượng) + hiệu ứng âm thanh (giây tính từ đầu cảnh)
pub struct SceneFrames {
    pub frames: Vec<(PathBuf, f64)>,
    pub events: Vec<(f64, Sfx)>,
}

const ANIM_T: [f32; 3] = [0.35, 0.68, 0.9];
const FRAME: f64 = 1.0 / 30.0;

fn icon_of<'a>(sc: &Scene, i: usize, icons: &'a HashMap<String, String>) -> Option<&'a String> {
    sc.icons
        .get(i)
        .and_then(|n| icons.get(&crate::icons::norm(n)))
}

/// Icon theo từng ý chỉ dùng khi đủ icon cho mọi ý (không thì lệch: ý có, ý không).
/// Thiếu thì icon đầu tiên thành biểu tượng chung đặt trên tiêu đề.
fn item_icons<'a>(
    sc: &Scene,
    n: usize,
    icons: &'a HashMap<String, String>,
) -> (bool, Option<&'a String>) {
    let per_item = n > 0 && (0..n).all(|i| icon_of(sc, i, icons).is_some());
    (
        per_item,
        if per_item {
            None
        } else {
            icon_of(sc, 0, icons)
        },
    )
}

/// Biểu tượng chung phía trên tiêu đề; trả về độ dời xuống của tiêu đề
fn header_icon(uri: Option<&String>, look: &Look, heading_y: f32) -> (String, f32) {
    match uri {
        Some(u) => (icon_tile(u, 480.0, heading_y - 20.0, 120.0, look), 150.0),
        None => (String::new(), 0.0),
    }
}

/// Vẽ lớp phủ (nền trong suốt) cho 1 cảnh
pub fn overlay_frames(
    sc: &Scene,
    look: &Look,
    has_media: bool,
    dur: f64,
    dir: &Path,
    idx: usize,
    icons: &HashMap<String, String>,
) -> Result<SceneFrames> {
    if sc.kind == "stick" {
        return crate::stick::frames(sc, look, dur, dir, idx, icons);
    }
    let low = matches!(sc.kind.as_str(), "bullets" | "diagram" | "compare");
    let dim = if has_media && low {
        // ảnh đặt ở nửa dưới: phủ tối phần chữ phía trên, để ảnh phía dưới sáng rõ
        r##"<defs><linearGradient id="dim" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#000" stop-opacity="0.6"/><stop offset="0.5" stop-color="#000" stop-opacity="0.55"/><stop offset="0.68" stop-color="#000" stop-opacity="0.12"/><stop offset="1" stop-color="#000" stop-opacity="0.3"/></linearGradient></defs><rect width="1080" height="1920" fill="url(#dim)"/>"##
    } else if has_media {
        r##"<defs><linearGradient id="dim" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#000" stop-opacity="0.35"/><stop offset="0.5" stop-color="#000" stop-opacity="0.45"/><stop offset="1" stop-color="#000" stop-opacity="0.7"/></linearGradient></defs><rect width="1080" height="1920" fill="url(#dim)"/>"##
    } else {
        ""
    };
    let base = format!("{dim}{}", handle_svg(look));
    let mut steps: Vec<Step> = vec![];
    let mut custom_durs: Option<Vec<f64>> = None;
    let push = |steps: &mut Vec<Step>, new: String, anim: Anim, sfx: Option<Sfx>| {
        let shown = steps
            .last()
            .map(|s: &Step| format!("{}{}", s.shown, s.new))
            .unwrap_or_default();
        steps.push(Step {
            shown,
            new,
            anim,
            sfx,
        });
    };
    match sc.kind.as_str() {
        "bullets" => {
            let n_items = sc.items.len().min(5);
            let (per_item, hdr) = item_icons(sc, n_items, icons);
            let (hicon, shift) = header_icon(hdr, look, 250.0);
            let hy = 360.0 + shift;
            let (head, hh) = heading(&sc.text, look, hy);
            let head = format!("{hicon}{head}");
            let mut y = hy + hh / 2.0 + 70.0;
            for (i, it) in sc.items.iter().take(5).enumerate() {
                let lines = wrap(it, 50.0, 720.0, 0.56);
                let ch = (60.0 + lines.len() as f32 * 62.0).max(124.0);
                let mut c = format!(
                    r##"<rect x="70" y="{y}" width="940" height="{ch}" rx="24" fill="#ffffff" fill-opacity="0.08" stroke="{a}" stroke-opacity="0.45" stroke-width="2"/>"##,
                    a = look.accent
                );
                match icon_of(sc, i, icons).filter(|_| per_item) {
                    Some(uri) => c += &icon_tile(uri, 96.0, y + ch / 2.0 - 46.0, 92.0, look),
                    None => {
                        c += &format!(
                            r##"<circle cx="140" cy="{cy}" r="34" fill="{a}"/><text x="140" y="{ty}" text-anchor="middle" font-size="38" font-weight="800" fill="#111111">{n}</text>"##,
                            a = look.accent,
                            cy = y + ch / 2.0,
                            ty = y + ch / 2.0 + 13.0,
                            n = i + 1
                        )
                    }
                }
                let mut ly = y + ch / 2.0 - (lines.len() as f32 * 62.0) / 2.0 + 46.0;
                for l in &lines {
                    c += &format!(
                        r##"<text x="216" y="{ly}" font-size="50" font-weight="700" fill="#ffffff">{}</text>"##,
                        esc(l)
                    );
                    ly += 62.0;
                }
                let new = if i == 0 { format!("{head}{c}") } else { c };
                push(
                    &mut steps,
                    new,
                    Anim::Up,
                    if i == 0 { None } else { Some(Sfx::Pop) },
                );
                y += ch + 26.0;
            }
            if steps.is_empty() {
                push(&mut steps, head, Anim::Up, None);
            }
        }
        "diagram" => {
            // sơ đồ luồng dọc: nút → mũi tên → nút
            let nodes: Vec<&String> = sc.items.iter().take(4).collect();
            let (per_item, hdr) = item_icons(sc, nodes.len(), icons);
            let (hicon, shift) = header_icon(hdr, look, 230.0);
            let hy = 320.0 + shift;
            let (head, hh) = heading(&sc.text, look, hy);
            let head = format!("{hicon}{head}");
            // ít bước thì vẽ to hơn cho đỡ trống
            let big = nodes.len() <= 3;
            let (nh, gap, isz, fpx) = if big {
                (170.0f32, 76.0f32, 124.0f32, 60.0f32)
            } else {
                (130.0, 58.0, 96.0, 50.0)
            };
            let total = nodes.len() as f32 * nh + (nodes.len().saturating_sub(1)) as f32 * gap;
            let top_min = hy + hh / 2.0 + 50.0;
            let mut y = (top_min + (1110.0 - top_min - total) / 2.0).max(top_min);
            for (i, label) in nodes.iter().enumerate() {
                let mut el = String::new();
                if i > 0 {
                    let ay = y - gap;
                    el += &format!(
                        r##"<line x1="540" y1="{a1}" x2="540" y2="{a2}" stroke="{c}" stroke-width="8" stroke-linecap="round"/><path d="M516 {p1} L564 {p1} L540 {p2} Z" fill="{c}"/>"##,
                        a1 = ay + 8.0,
                        a2 = ay + gap - 26.0,
                        p1 = ay + gap - 30.0,
                        p2 = ay + gap - 6.0,
                        c = look.accent
                    );
                }
                el += &format!(
                    r##"<rect x="130" y="{y}" width="820" height="{nh}" rx="30" fill="#ffffff" fill-opacity="0.09" stroke="{a}" stroke-opacity="0.6" stroke-width="3"/>"##,
                    a = look.accent
                );
                let tx = match icon_of(sc, i, icons).filter(|_| per_item) {
                    Some(uri) => {
                        el += &icon_tile(uri, 160.0, y + (nh - isz) / 2.0, isz, look);
                        160.0 + isz + 34.0
                    }
                    None => 180.0,
                };
                let lh = fpx * 1.16;
                let lines = wrap(label, fpx, 940.0 - tx, 0.56);
                let mut ly = y + nh / 2.0 - (lines.len().min(2) as f32 * lh) / 2.0 + fpx * 0.88;
                for l in lines.iter().take(2) {
                    el += &format!(
                        r##"<text x="{tx}" y="{ly}" font-size="{fpx}" font-weight="800" fill="#ffffff">{}</text>"##,
                        esc(l)
                    );
                    ly += lh;
                }
                let new = if i == 0 { format!("{head}{el}") } else { el };
                push(
                    &mut steps,
                    new,
                    Anim::Up,
                    if i == 0 { None } else { Some(Sfx::Pop) },
                );
                y += nh + gap;
            }
            if steps.is_empty() {
                push(&mut steps, head, Anim::Up, None);
            }
        }
        "compare" => {
            // so sánh 2 cột: dòng đầu là tiêu đề "A | B"
            let rows: Vec<(String, String)> = sc
                .items
                .iter()
                .filter_map(|r| {
                    r.split_once('|')
                        .map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))
                })
                .take(5)
                .collect();
            let (head, hh) = heading(&sc.text, look, 300.0);
            let top = if hh > 0.0 {
                300.0 + hh / 2.0 + 40.0
            } else {
                300.0
            };
            let (lx, rx) = (290.0f32, 790.0f32);
            if let Some((a, b)) = rows.first() {
                let mut h = head.clone();
                for (k, (cx, label)) in [(lx, a), (rx, b)].into_iter().enumerate() {
                    if let Some(uri) = icon_of(sc, k, icons) {
                        h += &icon_tile(uri, cx - 70.0, top, 140.0, look);
                    }
                    let color = if k == 0 {
                        "#ffffff"
                    } else {
                        look.accent.as_str()
                    };
                    h += &format!(
                        r##"<text x="{cx}" y="{}" text-anchor="middle" font-size="54" font-weight="800" fill="{color}">{}</text>"##,
                        top + 210.0,
                        esc(label)
                    );
                }
                h += &format!(
                    r##"<circle cx="540" cy="{cy}" r="52" fill="{a}"/><text x="540" y="{ty}" text-anchor="middle" font-size="40" font-weight="900" fill="#111111">VS</text>"##,
                    a = look.accent,
                    cy = top + 80.0,
                    ty = top + 94.0
                );
                push(&mut steps, h, Anim::Up, None);
                let mut y = top + 270.0;
                for (a, b) in rows.iter().skip(1) {
                    let la = wrap(a, 40.0, 410.0, 0.56);
                    let lb = wrap(b, 40.0, 410.0, 0.56);
                    let n = la.len().max(lb.len()).max(1) as f32;
                    let rh = n * 50.0 + 30.0;
                    let mut el = format!(
                        r##"<rect x="60" y="{y}" width="960" height="{rh}" rx="20" fill="#ffffff" fill-opacity="0.07"/><line x1="540" y1="{l1}" x2="540" y2="{l2}" stroke="#ffffff" stroke-opacity="0.25" stroke-width="2"/>"##,
                        l1 = y + 12.0,
                        l2 = y + rh - 12.0
                    );
                    for (cx, ls) in [(lx, &la), (rx, &lb)] {
                        let mut ly = y + rh / 2.0 - (ls.len() as f32 * 50.0) / 2.0 + 38.0;
                        for l in ls.iter() {
                            el += &format!(
                                r##"<text x="{cx}" y="{ly}" text-anchor="middle" font-size="40" font-weight="700" fill="#ffffff">{}</text>"##,
                                esc(l)
                            );
                            ly += 50.0;
                        }
                    }
                    push(&mut steps, el, Anim::Up, Some(Sfx::Pop));
                    y += rh + 18.0;
                    if y > 1110.0 {
                        break;
                    }
                }
            } else {
                push(&mut steps, head, Anim::Up, None);
            }
        }
        "code" | "terminal" => {
            let terminal = sc.kind == "terminal";
            let raw: Vec<String> = if terminal {
                sc.items.clone()
            } else {
                sc.code.lines().map(String::from).collect()
            };
            let mut lines: Vec<Vec<(String, &'static str)>> = vec![];
            for l in raw.iter() {
                for part in hard_wrap(l.trim_end(), CODE_COLS) {
                    lines.push(if terminal {
                        if let Some(cmd) = part.strip_prefix("$ ").or(part.strip_prefix("$")) {
                            vec![
                                ("$ ".into(), "#4ade80"),
                                (cmd.trim_start().to_string(), "#f5f5f5"),
                            ]
                        } else {
                            vec![(part, "#a1a1aa")]
                        }
                    } else {
                        code_spans(&part)
                    });
                }
            }
            lines.truncate(MAX_LINES);
            let (head, hh) = heading(&sc.text, look, 330.0);
            let top = if hh > 0.0 {
                330.0 + hh / 2.0 + 50.0
            } else {
                360.0
            };
            let title = if terminal {
                "Terminal".to_string()
            } else {
                filename_for(&sc.lang)
            };
            // hiện dần theo nhóm dòng (tối đa 6 bước), kèm tiếng gõ phím
            let n = lines.len().clamp(1, 6);
            for k in 1..=n {
                let shown = (lines.len() * k).div_ceil(n);
                // mỗi bước vẽ lại cả cửa sổ → đặt vào `new`, phần đã hiện để trống
                steps.push(Step {
                    shown: head.clone(),
                    new: window_svg(&title, terminal, &lines, shown, top),
                    anim: Anim::None,
                    sfx: Some(Sfx::Click),
                });
            }
        }
        "outro" => {
            let (t, th) = centered_text(&sc.text, 640.0, 78.0, "#ffffff", 900.0);
            let by = 640.0 + th / 2.0 + 80.0;
            push(&mut steps, t, Anim::Up, None);
            let who = if look.handle.trim().is_empty() {
                look.channel.clone()
            } else {
                look.handle.clone()
            };
            let btn = format!(
                r##"<rect x="340" y="{by}" width="400" height="110" rx="55" fill="{a}"/><text x="540" y="{ty}" text-anchor="middle" font-size="50" font-weight="800" fill="#111111">Follow</text><text x="540" y="{wy}" text-anchor="middle" font-size="44" font-weight="700" fill="#ffffff" fill-opacity="0.8">{w}</text>"##,
                a = look.accent,
                ty = by + 72.0,
                wy = by + 200.0,
                w = esc(&who)
            );
            push(
                &mut steps,
                btn,
                Anim::Scale(540.0, by + 55.0),
                Some(Sfx::Pop),
            );
            custom_durs = Some(vec![(dur * 0.3).min(0.6), dur - (dur * 0.3).min(0.6)]);
        }
        "hook" => {
            let icon = icon_of(sc, 0, icons);
            let size = title_size(&sc.text);
            let cy = if icon.is_some() { 840.0 } else { 700.0 };
            let (t, th) = centered_text(&sc.text, cy, size, "#ffffff", 920.0);
            let bar = format!(
                r##"<rect x="440" y="{}" width="200" height="14" rx="7" fill="{}"/>"##,
                cy + th / 2.0 + 40.0,
                look.accent
            );
            if let Some(uri) = icon {
                push(
                    &mut steps,
                    icon_tile(uri, 400.0, 370.0, 280.0, look),
                    Anim::Scale(540.0, 510.0),
                    None,
                );
                push(&mut steps, format!("{t}{bar}"), Anim::Up, Some(Sfx::Pop));
                custom_durs = Some(vec![(dur * 0.25).min(0.45), dur - (dur * 0.25).min(0.45)]);
            } else {
                push(
                    &mut steps,
                    format!("{t}{bar}"),
                    Anim::Scale(540.0, cy),
                    None,
                );
            }
        }
        _ => {
            // stock: câu ngắn trên nền video; không có video thì icon lớn minh hoạ
            let icon = if has_media {
                None
            } else {
                icon_of(sc, 0, icons)
            };
            let ty = if icon.is_some() { 900.0 } else { 720.0 };
            if let Some(uri) = icon {
                push(
                    &mut steps,
                    icon_tile(uri, 390.0, 420.0, 300.0, look),
                    Anim::Scale(540.0, 570.0),
                    None,
                );
            }
            if !sc.text.trim().is_empty() {
                let lines = wrap(&sc.text, 70.0, 860.0, 0.56);
                let bh = lines.len() as f32 * 86.0 + 70.0;
                let top = ty - bh / 2.0;
                let (t, _) = centered_text(&sc.text, ty, 70.0, "#ffffff", 860.0);
                push(
                    &mut steps,
                    if has_media {
                        format!(
                            r##"<rect x="70" y="{top}" width="940" height="{bh}" rx="28" fill="#000000" fill-opacity="0.45"/>{}"##,
                            t.replace(r##"fill="#ffffff""##, r##"fill="#fffffd""##)
                        )
                    } else {
                        format!(
                            r##"<rect x="70" y="{top}" width="940" height="{bh}" rx="28" fill="#ffffff" fill-opacity="0.08"/>{t}"##
                        )
                    },
                    Anim::Up,
                    if icon.is_some() { Some(Sfx::Pop) } else { None },
                );
            }
            if icon.is_some() && steps.len() == 2 {
                custom_durs = Some(vec![(dur * 0.25).min(0.5), dur - (dur * 0.25).min(0.5)]);
            }
            if steps.is_empty() {
                push(&mut steps, String::new(), Anim::None, None);
            }
        }
    }

    let durs = custom_durs
        .filter(|d| d.len() == steps.len())
        .unwrap_or_else(|| reveal_durations(steps.len(), dur));
    let mut out = vec![];
    let mut events = vec![];
    let mut t0 = 0.0;
    let mut n = 0;
    let mut render = |body: String, d: f64, out: &mut Vec<(PathBuf, f64)>| -> Result<()> {
        let p = dir.join(format!("ov-{idx:02}-{n:03}.png"));
        n += 1;
        let mut svg = svg_doc(W, H, &format!("{base}{body}"));
        if look.paper {
            svg = paper_ink(&svg);
        }
        render_png(&svg, W, H, &p)?;
        out.push((p, d));
        Ok(())
    };
    for (st, d) in steps.iter().zip(durs) {
        if let Some(s) = st.sfx {
            if s == Sfx::Click {
                // vài tiếng gõ phím
                for k in 0..4 {
                    events.push((t0 + k as f64 * 0.075, s));
                }
            } else {
                events.push((t0, s));
            }
        }
        let mut left = d;
        if !matches!(st.anim, Anim::None) && d > 0.25 {
            for t in ANIM_T {
                let el = match st.anim {
                    Anim::Up => pop_up(&st.new, t),
                    Anim::Scale(cx, cy) => pop_scale(&st.new, t, cx, cy),
                    Anim::None => st.new.clone(),
                };
                render(format!("{}{el}", st.shown), FRAME, &mut out)?;
                left -= FRAME;
            }
        }
        render(format!("{}{}", st.shown, st.new), left, &mut out)?;
        t0 += d;
    }
    Ok(SceneFrames {
        frames: out,
        events,
    })
}

// ---------------- Phụ đề karaoke ----------------

pub struct Cue {
    pub words: Vec<String>,
    pub starts: Vec<f64>,
    pub end: f64,
}

/// Gom từ thành cụm ≤ max_words; ngắt cụm khi có quãng nghỉ (hết câu)
/// `breaks`: mốc bắt đầu từng câu, cụm phụ đề không được dính 2 câu vào nhau
pub fn cues(words: &[Word], max_words: usize, breaks: &[f64]) -> Vec<Cue> {
    let mut out: Vec<Cue> = vec![];
    let mut cur: Vec<&Word> = vec![];
    let flush = |cur: &mut Vec<&Word>, out: &mut Vec<Cue>| {
        if cur.is_empty() {
            return;
        }
        out.push(Cue {
            words: cur.iter().map(|w| w.text.clone()).collect(),
            starts: cur.iter().map(|w| w.start).collect(),
            end: cur.last().unwrap().end,
        });
        cur.clear();
    };
    for w in words {
        let gap = cur.last().map(|l| w.start - l.end).unwrap_or(0.0);
        let new_sentence = breaks.iter().any(|b| (b - w.start).abs() < 1e-6);
        if cur.len() >= max_words.max(1) || gap > 0.3 || new_sentence {
            flush(&mut cur, &mut out);
        }
        cur.push(w);
    }
    flush(&mut cur, &mut out);
    out
}

/// Đo bề rộng chữ thật (dựng chữ bằng usvg rồi lấy khung bao), có cache
pub fn measure(text: &str, px: f32, weight: u32) -> f32 {
    use std::sync::Mutex;
    static CACHE: OnceLock<Mutex<HashMap<(String, u32, u32), f32>>> = OnceLock::new();
    let key = (text.to_string(), px as u32, weight);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(w) = cache.lock().unwrap().get(&key) {
        return *w;
    }
    let svg = svg_doc(
        4000,
        400,
        &format!(
            r##"<text x="0" y="200" font-size="{px}" font-weight="{weight}" fill="#000">{}</text>"##,
            esc(text)
        ),
    );
    let mut opt = usvg::Options::default();
    opt.fontdb = fontdb();
    let w = usvg::Tree::from_str(&svg, &opt)
        .ok()
        .and_then(|t| t.root().abs_bounding_box().width().into())
        .unwrap_or(text.chars().count() as f32 * px * 0.55);
    cache.lock().unwrap().insert(key, w);
    w
}

/// Phụ đề kiểu ô màu: chữ thường, từ đang đọc có nền màu (giống video review repo)
fn subtitle_box_svg(words: &[String], active: Option<usize>, color: &str) -> String {
    let px = 58.0;
    let sp = px * 0.3;
    let ws: Vec<f32> = words.iter().map(|w| measure(w, px, 800)).collect();
    let mut rows: Vec<Vec<usize>> = vec![vec![]];
    let mut cur = 0.0;
    for (i, w) in ws.iter().enumerate() {
        if cur + w > 940.0 && !rows.last().unwrap().is_empty() {
            rows.push(vec![]);
            cur = 0.0;
        }
        rows.last_mut().unwrap().push(i);
        cur += w + sp;
    }
    let lh = px * 1.45;
    let mut y = SUB_H as f32 / 2.0 - (rows.len() as f32 * lh) / 2.0 + px * 0.9;
    let mut s = String::new();
    for row in rows {
        let total: f32 =
            row.iter().map(|i| ws[*i]).sum::<f32>() + sp * (row.len().saturating_sub(1)) as f32;
        let mut x = W as f32 / 2.0 - total / 2.0;
        for i in row {
            if Some(i) == active {
                s += &format!(
                    r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="10" fill="{color}"/>"##,
                    x - 10.0,
                    y - px * 0.86,
                    ws[i] + 20.0,
                    px * 1.14
                );
            }
            s += &format!(
                r##"<text x="{x:.1}" y="{y:.1}" font-size="{px}" font-weight="800" fill="#fffffc" stroke="#000000" stroke-opacity="0.55" stroke-width="5" stroke-linejoin="round" paint-order="stroke">{}</text>"##,
                esc(&words[i])
            );
            x += ws[i] + sp;
        }
        y += lh;
    }
    svg_doc(W, SUB_H, &s)
}

fn subtitle_svg(words: &[String], active: Option<usize>, highlight: &str) -> String {
    let px = 74.0;
    let upper: Vec<String> = words.iter().map(|w| w.to_uppercase()).collect();
    // chia 1–2 dòng theo độ dài
    let joined = upper.join(" ");
    let max_chars = (900.0 / (px * 0.62)) as usize;
    let mut rows: Vec<Vec<usize>> = vec![vec![]];
    if joined.chars().count() > max_chars {
        let mut len = 0;
        let half = joined.chars().count() / 2;
        for (i, w) in upper.iter().enumerate() {
            if len >= half && rows.len() == 1 {
                rows.push(vec![]);
            }
            rows.last_mut().unwrap().push(i);
            len += w.chars().count() + 1;
        }
    } else {
        rows[0] = (0..upper.len()).collect();
    }
    let lh = px * 1.2;
    let mut y = SUB_H as f32 / 2.0 - (rows.len() as f32 * lh) / 2.0 + px * 0.85;
    let mut s = String::new();
    for row in rows {
        s += &format!(
            r##"<text x="{}" y="{y:.0}" text-anchor="middle" font-size="{px}" font-weight="900" stroke="#000000" stroke-width="12" stroke-linejoin="round" paint-order="stroke">"##,
            W / 2
        );
        for (k, i) in row.iter().enumerate() {
            let fill = if Some(*i) == active {
                highlight
            } else {
                "#ffffff"
            };
            let sp = if k + 1 < row.len() { " " } else { "" };
            s += &format!(r#"<tspan fill="{fill}">{}{sp}</tspan>"#, esc(&upper[*i]));
        }
        s += "</text>";
        y += lh;
    }
    svg_doc(W, SUB_H, &s)
}

/// Dựng chuỗi ảnh phụ đề phủ toàn bộ video (ảnh trống ở quãng không có lời)
pub fn subtitle_frames(
    words: &[Word],
    total: f64,
    max_words: usize,
    highlight: &str,
    dir: &Path,
    boxed: bool,
    breaks: &[f64],
) -> Result<Vec<(PathBuf, f64)>> {
    let blank = dir.join("sub-blank.png");
    render_png(&svg_doc(W, SUB_H, ""), W, SUB_H, &blank)?;
    let cs = cues(words, max_words, breaks);
    let mut out: Vec<(PathBuf, f64)> = vec![];
    let mut t = 0.0;
    let mut n = 0;
    for (ci, c) in cs.iter().enumerate() {
        let next_start = cs.get(ci + 1).map(|x| x.starts[0]).unwrap_or(total);
        // giữ cụm tới khi cụm sau bắt đầu (nếu nghỉ ngắn) hoặc thêm 0.25s sau từ cuối
        let end = if next_start - c.end < 0.5 {
            next_start
        } else {
            (c.end + 0.25).min(next_start)
        };
        if c.starts[0] > t + 0.01 {
            out.push((blank.clone(), c.starts[0] - t));
            t = c.starts[0];
        }
        for (k, s) in c.starts.iter().enumerate() {
            let until = c.starts.get(k + 1).copied().unwrap_or(end);
            let d = until - s.max(t);
            if d <= 0.0 {
                continue;
            }
            let p = dir.join(format!("sub-{n:04}.png"));
            n += 1;
            render_png(
                &if boxed {
                    subtitle_box_svg(&c.words, Some(k), "#2f6bff")
                } else {
                    subtitle_svg(&c.words, Some(k), highlight)
                },
                W,
                SUB_H,
                &p,
            )?;
            out.push((p, d));
            t = until;
        }
    }
    if total > t {
        out.push((blank, total - t));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_accent_gets_readable() {
        // màu tím đậm chìm trên nền tối → sáng lên; màu sẵn sáng và màu viết sai giữ nguyên
        let c = readable_accent("#6f1ed2", "#1e1b4b");
        let ratio =
            (luminance(rgb(&c).unwrap()) + 0.05) / (luminance(rgb("#1e1b4b").unwrap()) + 0.05);
        assert!(c != "#6f1ed2" && ratio >= 5.4, "{c} {ratio}");
        assert_eq!(readable_accent("#a78bfa", "#0f0a24"), "#a78bfa");
        assert_eq!(readable_accent("tím", "#0f0a24"), "tím");
    }

    fn w(t: &str, s: f64, e: f64) -> Word {
        Word {
            text: t.into(),
            start: s,
            end: e,
        }
    }

    #[test]
    fn cues_break_on_pause_and_size() {
        let ws = vec![
            w("a", 0.0, 0.2),
            w("b", 0.2, 0.4),
            w("c", 0.4, 0.6),
            w("d", 0.6, 0.8),
            w("e", 1.5, 1.7),
        ];
        let c = cues(&ws, 3, &[]);
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].words, vec!["a", "b", "c"]);
        assert_eq!(c[2].words, vec!["e"]);
        // câu mới bắt đầu ở "c" → tách cụm
        let c = cues(&ws, 3, &[0.0, 0.4]);
        assert_eq!(c[0].words, vec!["a", "b"]);
        assert_eq!(c[1].words, vec!["c", "d"]);
    }

    #[test]
    fn code_highlight_tokens() {
        let s = code_spans("def hi(x): return \"ok\" # cmt");
        assert_eq!(s[0], ("def".to_string(), "#ff7b72"));
        assert!(s.iter().any(|(t, c)| t == "hi" && *c == "#d2a8ff"));
        assert!(s.iter().any(|(t, c)| t == "\"ok\"" && *c == "#a5d6ff"));
        assert_eq!(s.last().unwrap().1, "#8b949e");
    }

    #[test]
    fn reveal_sums_to_duration() {
        let d = reveal_durations(4, 6.0);
        assert!((d.iter().sum::<f64>() - 6.0).abs() < 1e-9);
        assert!(d[3] > d[0]);
    }
}
