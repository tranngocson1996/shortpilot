//! Bước 3: vẽ hình cho từng cảnh (nền, chữ, code, terminal) và phụ đề karaoke.
//! Vẽ bằng SVG → PNG (resvg), không cần trình duyệt. Khung 1080×1920 (9:16).
//!
//! Vùng an toàn: trên cùng ~200px bị thanh tab của TikTok/Reels che, dưới ~380px bị caption
//! và nút che, bên phải ~130px là cột nút like/share. Nội dung chính nằm ở y 260–1130,
//! phụ đề ở dải y 1170–1530.
use crate::script::Scene;
use crate::tts::Word;
use anyhow::{anyhow, Result};
use resvg::{tiny_skia, usvg};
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
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn fontdb() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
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
    let mut opt = usvg::Options::default();
    opt.fontdb = fontdb();
    let tree = usvg::Tree::from_str(svg, &opt)?;
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or_else(|| anyhow!("không tạo được ảnh"))?;
    resvg::render(&tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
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

fn svg_doc(w: u32, h: u32, body: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="{SANS}">{body}</svg>"#
    )
}

/// Nền tự tạo: gradient + lưới mờ + 2 quầng sáng màu nhấn
pub fn background_svg(look: &Look) -> String {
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

fn handle_svg(look: &Look) -> String {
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

fn heading(text: &str, look: &Look, y: f32) -> (String, f32) {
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

/// Vẽ lớp phủ (nền trong suốt) cho 1 cảnh. Trả về danh sách (ảnh, thời lượng)
pub fn overlay_frames(
    sc: &Scene,
    look: &Look,
    has_media: bool,
    dur: f64,
    dir: &Path,
    idx: usize,
) -> Result<Vec<(PathBuf, f64)>> {
    let dim = if has_media {
        r##"<defs><linearGradient id="dim" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#000" stop-opacity="0.35"/><stop offset="0.5" stop-color="#000" stop-opacity="0.45"/><stop offset="1" stop-color="#000" stop-opacity="0.7"/></linearGradient></defs><rect width="1080" height="1920" fill="url(#dim)"/>"##
    } else {
        ""
    };
    let base = format!("{dim}{}", handle_svg(look));
    let mut frames: Vec<String> = vec![];
    match sc.kind.as_str() {
        "bullets" => {
            let (head, hh) = heading(&sc.text, look, 360.0);
            let items: Vec<&String> = sc.items.iter().take(5).collect();
            let mut cards: Vec<String> = vec![];
            let mut y = 360.0 + hh / 2.0 + 70.0;
            for (i, it) in items.iter().enumerate() {
                let lines = wrap(it, 50.0, 740.0, 0.56);
                let ch = 60.0 + lines.len() as f32 * 62.0;
                let mut c = format!(
                    r##"<rect x="70" y="{y}" width="940" height="{ch}" rx="24" fill="#ffffff" fill-opacity="0.08" stroke="{a}" stroke-opacity="0.45" stroke-width="2"/>
<circle cx="140" cy="{cy}" r="34" fill="{a}"/><text x="140" y="{ty}" text-anchor="middle" font-size="38" font-weight="800" fill="#111111">{n}</text>"##,
                    a = look.accent,
                    cy = y + ch / 2.0,
                    ty = y + ch / 2.0 + 13.0,
                    n = i + 1
                );
                let mut ly = y + 30.0 + 48.0;
                for l in &lines {
                    c += &format!(
                        r##"<text x="200" y="{ly}" font-size="50" font-weight="700" fill="#ffffff">{}</text>"##,
                        esc(l)
                    );
                    ly += 62.0;
                }
                cards.push(c);
                y += ch + 26.0;
            }
            for k in 1..=cards.len().max(1) {
                frames.push(format!(
                    "{base}{head}{}",
                    cards.iter().take(k).cloned().collect::<String>()
                ));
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
            // hiện dần theo nhóm dòng, tối đa 6 bước
            let steps = lines.len().clamp(1, 6);
            for k in 1..=steps {
                let shown = (lines.len() * k).div_ceil(steps);
                frames.push(format!(
                    "{base}{head}{}",
                    window_svg(&title, terminal, &lines, shown, top)
                ));
            }
        }
        "outro" => {
            let (t, th) = centered_text(&sc.text, 640.0, 78.0, "#ffffff", 900.0);
            let by = 640.0 + th / 2.0 + 80.0;
            let mut s = format!(
                r##"{t}<rect x="340" y="{by}" width="400" height="110" rx="55" fill="{a}"/><text x="540" y="{ty}" text-anchor="middle" font-size="50" font-weight="800" fill="#111111">Follow</text>"##,
                a = look.accent,
                ty = by + 72.0
            );
            let who = if look.handle.trim().is_empty() {
                look.channel.clone()
            } else {
                look.handle.clone()
            };
            s += &format!(
                r##"<text x="540" y="{}" text-anchor="middle" font-size="44" font-weight="700" fill="#ffffff" fill-opacity="0.8">{}</text>"##,
                by + 200.0,
                esc(&who)
            );
            frames.push(format!("{base}{s}"));
        }
        "hook" => {
            let size = title_size(&sc.text);
            let (t, th) = centered_text(&sc.text, 700.0, size, "#ffffff", 920.0);
            let bar = format!(
                r#"<rect x="440" y="{}" width="200" height="14" rx="7" fill="{}"/>"#,
                700.0 + th / 2.0 + 40.0,
                look.accent
            );
            frames.push(format!("{base}{t}{bar}"));
        }
        _ => {
            // stock: câu ngắn trên nền video
            if sc.text.trim().is_empty() {
                frames.push(base.clone());
            } else {
                let lines = wrap(&sc.text, 70.0, 860.0, 0.56);
                let bh = lines.len() as f32 * 86.0 + 70.0;
                let top = 720.0 - bh / 2.0;
                let (t, _) = centered_text(&sc.text, 720.0, 70.0, "#ffffff", 860.0);
                frames.push(format!(r##"{base}<rect x="70" y="{top}" width="940" height="{bh}" rx="28" fill="#000000" fill-opacity="0.45"/>{t}"##));
            }
        }
    }
    let durs = reveal_durations(frames.len(), dur);
    let mut out = vec![];
    for (k, (body, d)) in frames.iter().zip(durs).enumerate() {
        let p = dir.join(format!("ov-{idx:02}-{k:02}.png"));
        render_png(&svg_doc(W, H, body), W, H, &p)?;
        out.push((p, d));
    }
    Ok(out)
}

// ---------------- Phụ đề karaoke ----------------

pub struct Cue {
    pub words: Vec<String>,
    pub starts: Vec<f64>,
    pub end: f64,
}

/// Gom từ thành cụm ≤ max_words; ngắt cụm khi có quãng nghỉ (hết câu)
pub fn cues(words: &[Word], max_words: usize) -> Vec<Cue> {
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
        if cur.len() >= max_words.max(1) || gap > 0.3 {
            flush(&mut cur, &mut out);
        }
        cur.push(w);
    }
    flush(&mut cur, &mut out);
    out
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
) -> Result<Vec<(PathBuf, f64)>> {
    let blank = dir.join("sub-blank.png");
    render_png(&svg_doc(W, SUB_H, ""), W, SUB_H, &blank)?;
    let cs = cues(words, max_words);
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
            render_png(&subtitle_svg(&c.words, Some(k), highlight), W, SUB_H, &p)?;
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
        let c = cues(&ws, 3);
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].words, vec!["a", "b", "c"]);
        assert_eq!(c[2].words, vec!["e"]);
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
