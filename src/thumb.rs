//! Ảnh bìa (thumbnail) 1080×1920 kiểu các kênh công nghệ viral: nhãn vàng trên cùng, tít 2 dòng chữ rất to
//! (dòng 2 tô màu phát sáng), hình minh hoạ 3D ở giữa (logo hãng trong ô kính + biểu tượng Fluent Emoji 3D),
//! nền phát sáng theo bảng màu. AI đang dùng (LM Studio, Claude…) làm designer: viết tít, chọn hình, chọn màu.
//! Hoạt hình 3D / người que: nhân vật lấy từ khung hình trong video.
//! Dùng khi đăng Facebook Reels, YouTube Shorts, và gắn vào khung cuối bản TikTok để chọn làm ảnh bìa.
use crate::claude::Ask;
use crate::project::Project;
use crate::scene::{esc, H, W};
use crate::Engine;
use anyhow::{anyhow, Context, Result};
use base64::Engine as _;
use resvg::{tiny_skia, usvg};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// Font tít ảnh bìa: Be Vietnam Pro (SIL OFL 1.1), nét đậm, đủ dấu tiếng Việt
const FONT: &str = "Be Vietnam Pro";
static FONT_BLACK: &[u8] = include_bytes!("thumb/BeVietnamPro-Black.ttf");
static FONT_XBOLD: &[u8] = include_bytes!("thumb/BeVietnamPro-ExtraBold.ttf");

/// Biểu tượng 3D (Fluent Emoji của Microsoft, MIT) cho AI chọn
pub const EMOJI: &[&str] = &[
    "robot",
    "mobile-phone",
    "laptop",
    "desktop-computer",
    "keyboard",
    "rocket",
    "fire",
    "light-bulb",
    "brain",
    "money-bag",
    "money-with-wings",
    "dollar-banknote",
    "coin",
    "chart-increasing",
    "chart-decreasing",
    "bar-chart",
    "warning",
    "locked",
    "key",
    "shield",
    "gear",
    "hammer-and-wrench",
    "magnifying-glass-tilted-left",
    "bell",
    "envelope",
    "speech-balloon",
    "thinking-face",
    "exploding-head",
    "star-struck",
    "face-screaming-in-fear",
    "smiling-face-with-sunglasses",
    "party-popper",
    "trophy",
    "crown",
    "gem-stone",
    "high-voltage",
    "hourglass-done",
    "alarm-clock",
    "calendar",
    "package",
    "globe-showing-asia-australia",
    "cloud",
    "floppy-disk",
    "open-book",
    "graduation-cap",
    "briefcase",
    "shopping-cart",
    "credit-card",
    "bug",
    "puzzle-piece",
    "link",
    "red-question-mark",
    "cross-mark",
    "check-mark-button",
    "eyes",
    "sparkles",
    "pig-face",
    "man-technologist",
    "video-game",
    "camera",
    "movie-camera",
    "television",
    "headphone",
    "microphone",
    "battery",
    "electric-plug",
    "satellite-antenna",
    "joystick",
    "house-with-garden",
    "automobile",
    "airplane",
    "dna",
    "test-tube",
    "microscope",
    "telescope",
    "crystal-ball",
    "magic-wand",
    "ghost",
    "alien",
    "skull",
    "brick",
    "computer-mouse",
    "printer",
];

/// Bảng màu ảnh bìa
pub const THEMES: &[&str] = &["night", "sky", "grape", "sunset", "mint"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Design {
    /// Nhãn nhỏ trên cùng (nền vàng), vd "MỚI · THÁNG 1/2027"
    pub kicker: String,
    /// Dòng 1 (chữ trắng / đen)
    pub line1: String,
    /// Dòng 2 (từ khoá, tô màu phát sáng)
    pub line2: String,
    /// Hãng / sản phẩm có logo nổi tiếng (google, openai, github…), rỗng = không có
    pub brand: String,
    /// 1–2 biểu tượng 3D (tên trong EMOJI)
    pub emoji: Vec<String>,
    pub theme: String,
}

struct Palette {
    bg0: &'static str,
    bg1: &'static str,
    glow: &'static str,
    text: &'static str,
    hi0: &'static str,
    hi1: &'static str,
    light: bool,
}

fn palette(theme: &str) -> Palette {
    match theme {
        "sky" => Palette {
            bg0: "#eaf6ff",
            bg1: "#a9d8ff",
            glow: "#ffffff",
            text: "#0b1020",
            hi0: "#1d5cff",
            hi1: "#0a3fd6",
            light: true,
        },
        "grape" => Palette {
            bg0: "#1b0d33",
            bg1: "#0c0618",
            glow: "#8b5cf6",
            text: "#ffffff",
            hi0: "#e9d5ff",
            hi1: "#a78bfa",
            light: false,
        },
        "sunset" => Palette {
            bg0: "#2a0e06",
            bg1: "#120603",
            glow: "#f97316",
            text: "#ffffff",
            hi0: "#fde047",
            hi1: "#fb923c",
            light: false,
        },
        "mint" => Palette {
            bg0: "#032a22",
            bg1: "#02120e",
            glow: "#10b981",
            text: "#ffffff",
            hi0: "#a7f3d0",
            hi1: "#34d399",
            light: false,
        },
        _ => Palette {
            bg0: "#141a33",
            bg1: "#07090f",
            glow: "#3b82f6",
            text: "#ffffff",
            hi0: "#7dd3fc",
            hi1: "#38bdf8",
            light: false,
        },
    }
}

fn thumb_db() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = (*crate::scene::fontdb()).clone();
        db.load_font_data(FONT_BLACK.to_vec());
        db.load_font_data(FONT_XBOLD.to_vec());
        Arc::new(db)
    })
    .clone()
}

/// Bề rộng chữ thật khi dựng bằng font tít
fn measure(text: &str, px: f32, weight: u32) -> f32 {
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="6000" height="600"><text x="0" y="400" font-family="{FONT}, Arial, sans-serif" font-size="{px}" font-weight="{weight}">{}</text></svg>"##,
        esc(text)
    );
    let mut opt = usvg::Options::default();
    opt.fontdb = thumb_db();
    usvg::Tree::from_str(&svg, &opt)
        .ok()
        .map(|t| t.root().abs_bounding_box().width())
        .filter(|w| *w > 0.0)
        .unwrap_or(text.chars().count() as f32 * px * 0.62)
}

fn render(svg: &str, out: &Path) -> Result<()> {
    let mut opt = usvg::Options::default();
    opt.fontdb = thumb_db();
    let tree = usvg::Tree::from_str(svg, &opt)?;
    let mut pm = tiny_skia::Pixmap::new(W, H).ok_or_else(|| anyhow!("không tạo được ảnh"))?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pm.as_mut());
    pm.save_png(out)?;
    Ok(())
}

/// Bỏ emoji / ký hiệu ngoài bảng chữ (font vẽ ảnh không có emoji màu)
fn strip_symbols(s: &str) -> String {
    s.chars()
        .filter(|c| {
            let u = *c as u32;
            !c.is_control()
                && (!(u >= 0x2190
                    && !(0x1E00..=0x1EFF).contains(&u)
                    && !(0x2000..=0x206F).contains(&u))
                    || c.is_alphanumeric())
        })
        .collect::<String>()
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Tách tít "dòng 1|dòng 2"; không có "|" thì dòng 2 là 1–2 từ cuối
fn split_headline(h: &str) -> (String, String) {
    if let Some((a, b)) = h.split_once('|') {
        return (a.trim().to_string(), b.trim().to_string());
    }
    let w: Vec<&str> = h.split_whitespace().collect();
    let k = match w.len() {
        0 | 1 => w.len(),
        2..=3 => w.len() - 1,
        _ => w.len() - 2,
    };
    (w[..k].join(" "), w[k..].join(" "))
}

/// Tít gợi ý: do người dùng sửa → tít AI đã thiết kế → chữ màn hình cảnh mở đầu → tiêu đề. "Dòng 1|dòng màu".
pub fn headline(p: &Project, dir: &Path) -> String {
    if let Some(t) = p.thumb_text.as_deref().filter(|t| !t.trim().is_empty()) {
        return strip_symbols(t);
    }
    if let Some(d) = load_design(dir) {
        return format!("{}|{}", d.line1, d.line2);
    }
    plain_headline(p)
}

fn plain_headline(p: &Project) -> String {
    let s = p.script.clone().unwrap_or_default();
    let first = s.scenes.first().map(|x| x.text.clone()).unwrap_or_default();
    let t = if first.trim().chars().count() >= 6 {
        first
    } else {
        s.title.clone()
    };
    let t = strip_symbols(&t);
    if t.is_empty() {
        strip_symbols(&p.topic)
    } else {
        t
    }
}

fn load_design(dir: &Path) -> Option<Design> {
    serde_json::from_str(&std::fs::read_to_string(dir.join("thumb.json")).ok()?).ok()
}

fn hash(s: &str) -> usize {
    s.bytes()
        .fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619)) as usize
}

fn clip_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect::<String>().trim().to_string()
}

/// Chuẩn hoá thiết kế AI trả về (chữ in hoa, cắt độ dài, tên biểu tượng hợp lệ, bảng màu hợp lệ)
fn sanitize(mut d: Design, id: &str) -> Design {
    let up = |s: &str, n: usize| clip_chars(&strip_symbols(s).replace('|', " ").to_uppercase(), n);
    d.kicker = up(&d.kicker, 28);
    d.line1 = up(&d.line1, 22);
    d.line2 = up(&d.line2, 18);
    if d.line2.is_empty() {
        let (a, b) = split_headline(&d.line1);
        d.line1 = a;
        d.line2 = b;
    }
    d.brand = d
        .brand
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '-' || *c == '.')
        .collect::<String>()
        .trim()
        .to_string();
    let mut em: Vec<String> = vec![];
    for e in &d.emoji {
        let n = e.trim().to_lowercase().replace([' ', '_'], "-");
        if EMOJI.contains(&n.as_str()) && !em.contains(&n) {
            em.push(n);
        }
    }
    em.truncate(2);
    d.emoji = em;
    if !THEMES.contains(&d.theme.as_str()) {
        d.theme = THEMES[hash(id) % THEMES.len()].to_string();
    }
    d
}

fn fmt_stars(n: u64) -> String {
    if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.0).replace(".0k", "k")
    } else {
        n.to_string()
    }
}

/// Nhãn trên cùng mặc định: sao GitHub / thể loại
fn default_kicker(p: &Project) -> String {
    match &p.repo {
        Some(r) if p.language == "en" => format!("GITHUB · {} STARS", fmt_stars(r.stars)),
        Some(r) => format!("GITHUB · {} SAO", fmt_stars(r.stars)),
        None => crate::script::template(&p.template)
            .map(|t| t.name.to_uppercase())
            .unwrap_or_default(),
    }
}

fn default_emoji(template: &str) -> &'static [&'static str] {
    match template {
        "toon3d" => &["pig-face", "sparkles"],
        "stick_story" => &["man-technologist", "light-bulb"],
        "it_news" => &["high-voltage", "mobile-phone"],
        "it_mistake" => &["warning", "bug"],
        "it_tips" => &["light-bulb", "keyboard"],
        "repo_review" | "repo_list" => &["rocket", "star-struck"],
        "ai_tool" => &["robot", "sparkles"],
        _ => &["laptop", "light-bulb"],
    }
}

/// Lấy file SVG có kích thước px thật (iconify ghi 1em) để resvg dựng đúng cỡ
fn fix_svg_size(svg: &str) -> String {
    let Some(end) = svg.find('>') else {
        return svg.to_string();
    };
    let (head, tail) = svg.split_at(end);
    let mut h = head.to_string();
    for attr in ["width", "height"] {
        if let Some(i) = h.find(&format!(" {attr}=\"")) {
            let st = i + attr.len() + 3;
            if let Some(j) = h[st..].find('"') {
                h.replace_range(st..st + j, "512");
            }
        }
    }
    h + tail
}

fn svg_uri(svg: &str) -> String {
    format!(
        "data:image/svg+xml;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(fix_svg_size(svg))
    )
}

async fn fetch_text(http: &reqwest::Client, url: &str) -> Option<String> {
    let r = http
        .get(url)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .ok()?;
    if !r.status().is_success() {
        return None;
    }
    r.text().await.ok()
}

/// Biểu tượng Fluent Emoji 3D (qua Iconify), lưu đệm ở <dữ liệu>/icons/thumb
async fn emoji_svg(http: &reqwest::Client, name: &str, dir: &Path) -> Option<String> {
    let f = dir.join(format!("fe-{name}.svg"));
    if let Ok(s) = std::fs::read_to_string(&f) {
        return Some(s);
    }
    let s = fetch_text(
        http,
        &format!("https://api.iconify.design/fluent-emoji/{name}.svg"),
    )
    .await?;
    if !s.starts_with("<svg") {
        return None;
    }
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(&f, &s);
    Some(s)
}

/// Logo màu của hãng (bộ SVG Logos, CC0, qua Iconify), lưu đệm
async fn brand_svg(http: &reqwest::Client, brand: &str, dir: &Path) -> Option<String> {
    let slug: String = brand
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    if slug.is_empty() {
        return None;
    }
    let f = dir.join(format!("logo-{slug}.svg"));
    if let Ok(s) = std::fs::read_to_string(&f) {
        return (!s.is_empty()).then_some(s);
    }
    let q = fetch_text(
        http,
        &format!("https://api.iconify.design/search?query={slug}&prefix=logos&limit=32"),
    )
    .await?;
    let v: serde_json::Value = serde_json::from_str(&q).ok()?;
    let names: Vec<String> = v["icons"]
        .as_array()?
        .iter()
        .filter_map(|x| {
            x.as_str()
                .map(|s| s.trim_start_matches("logos:").to_string())
        })
        .collect();
    let pick = [format!("{slug}-icon"), slug.clone()]
        .into_iter()
        .find(|n| names.contains(n))
        .or_else(|| {
            names
                .iter()
                .find(|n| n.starts_with(&slug) && n.ends_with("-icon"))
                .cloned()
        })
        .or_else(|| names.iter().find(|n| n.starts_with(&slug)).cloned());
    let _ = std::fs::create_dir_all(dir);
    let Some(pick) = pick else {
        let _ = std::fs::write(&f, ""); // nhớ là không có logo, lần sau khỏi tìm
        return None;
    };
    let s = fetch_text(
        http,
        &format!("https://api.iconify.design/logos/{pick}.svg"),
    )
    .await?;
    if !s.starts_with("<svg") {
        return None;
    }
    let _ = std::fs::write(&f, &s);
    Some(s)
}

/// Hình minh hoạ đã tải (data URI)
#[derive(Default)]
pub struct Hero {
    /// biểu tượng 3D chính, phụ
    pub emoji: Vec<String>,
    /// logo hãng hoặc avatar repo, đặt trong ô kính bo tròn
    pub tile: Option<String>,
    /// khung hình nhân vật trong video (JPEG), dùng cho hoạt hình
    pub frame: Vec<u8>,
}

/// Chọn cỡ chữ lớn nhất cho một dòng; quá dài thì ngắt làm 2 dòng
fn fit_line(text: &str, max_px: f32, min_px: f32, max_w: f32) -> (f32, Vec<String>) {
    let mut px = max_px;
    while px > min_px && measure(text, px, 900) > max_w {
        px -= 6.0;
    }
    if measure(text, px, 900) <= max_w || !text.contains(' ') {
        // một từ quá dài: thu nhỏ tiếp cho vừa
        while px > 60.0 && measure(text, px, 900) > max_w {
            px -= 6.0;
        }
        return (px, vec![text.to_string()]);
    }
    // ngắt đôi chỗ cân nhất
    let w: Vec<&str> = text.split_whitespace().collect();
    let best = (1..w.len())
        .min_by_key(|k| {
            let a = w[..*k].join(" ").chars().count() as i32;
            let b = w[*k..].join(" ").chars().count() as i32;
            (a - b).abs()
        })
        .unwrap_or(1);
    let lines = vec![w[..best].join(" "), w[best..].join(" ")];
    let mut px = max_px;
    while px > 60.0 && lines.iter().any(|l| measure(l, px, 900) > max_w) {
        px -= 6.0;
    }
    (px, lines)
}

/// Ngôi sao lấp lánh 4 cánh
fn sparkle(x: f32, y: f32, r: f32, fill: &str, op: f32) -> String {
    let k = r * 0.22;
    format!(
        r##"<path d="M{x} {a} Q{b} {c} {d} {y} Q{b} {e} {x} {f} Q{g} {e} {h} {y} Q{g} {c} {x} {a}Z" fill="{fill}" fill-opacity="{op}"/>"##,
        a = y - r,
        b = x + k,
        c = y - k,
        d = x + r,
        e = y + k,
        f = y + r,
        g = x - k,
        h = x - r,
    )
}

/// SVG ảnh bìa
pub fn svg(d: &Design, hero: &Hero, handle: &str) -> String {
    let pl = palette(&d.theme);
    let cx = W as f32 / 2.0;
    let mut defs = format!(
        r##"<radialGradient id="bg" cx="0.5" cy="0.62" r="0.75"><stop offset="0" stop-color="{bg0}"/><stop offset="1" stop-color="{bg1}"/></radialGradient>
<linearGradient id="hi" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{hi0}"/><stop offset="1" stop-color="{hi1}"/></linearGradient>
<linearGradient id="tile" x1="0" y1="0" x2="0.3" y2="1"><stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#dfe7f3"/></linearGradient>
<filter id="glow" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="90"/></filter>
<filter id="tglow" x="-20%" y="-40%" width="140%" height="180%"><feGaussianBlur stdDeviation="16"/></filter>
<filter id="soft" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="22"/></filter>
<filter id="drop" x="-30%" y="-30%" width="160%" height="170%"><feDropShadow dx="0" dy="28" stdDeviation="26" flood-color="#000" flood-opacity="{sh}"/></filter>
<filter id="tdrop" x="-10%" y="-20%" width="120%" height="150%"><feDropShadow dx="0" dy="8" stdDeviation="8" flood-color="#000" flood-opacity="{tsh}"/></filter>
<pattern id="grid" width="90" height="90" patternUnits="userSpaceOnUse"><path d="M90 0H0V90" fill="none" stroke="{gridc}" stroke-opacity="0.07" stroke-width="2"/></pattern>"##,
        bg0 = pl.bg0,
        bg1 = pl.bg1,
        hi0 = pl.hi0,
        hi1 = pl.hi1,
        sh = if pl.light { 0.22 } else { 0.5 },
        tsh = if pl.light { 0.12 } else { 0.55 },
        gridc = if pl.light { "#1d4ed8" } else { "#ffffff" },
    );
    let mut body = format!(
        r##"<rect width="{W}" height="{H}" fill="url(#bg)"/><rect width="{W}" height="{H}" fill="url(#grid)"/>"##
    );

    // nhãn vàng trên cùng
    let mut y = 190.0;
    if !d.kicker.is_empty() {
        let kw = measure(&d.kicker, 40.0, 800) + 112.0;
        let x = cx - kw / 2.0;
        body += &format!(
            r##"<g filter="url(#tdrop)"><rect x="{x:.0}" y="{y:.0}" width="{kw:.0}" height="78" rx="39" fill="#ffd21f"/></g><circle cx="{:.0}" cy="{:.0}" r="9" fill="#111"/><text x="{:.0}" y="{:.0}" font-family="{FONT}" font-size="40" font-weight="800" fill="#111">{}</text>"##,
            x + 44.0,
            y + 39.0,
            x + 68.0,
            y + 53.0,
            esc(&d.kicker)
        );
        y += 78.0 + 40.0;
    } else {
        y += 30.0;
    }

    // tít
    let (p1, l1) = if d.line1.is_empty() {
        (0.0, vec![])
    } else {
        fit_line(&d.line1, 170.0, 110.0, 980.0)
    };
    let (p2, l2) = if d.line2.is_empty() {
        (0.0, vec![])
    } else {
        fit_line(&d.line2, 250.0, 130.0, 1000.0)
    };
    let mut text = String::new();
    for l in &l1 {
        y += p1 * 0.86;
        text += &format!(
            r##"<text x="{cx}" y="{y:.0}" text-anchor="middle" font-family="{FONT}" font-size="{p1}" font-weight="900" letter-spacing="-2" fill="{}" filter="url(#tdrop)">{}</text>"##,
            pl.text,
            esc(l)
        );
        y += p1 * 0.14;
    }
    if !l1.is_empty() {
        y += p2 * 0.1; // chừa chỗ cho dấu tiếng Việt của dòng 2
    }
    for l in &l2 {
        y += p2 * 0.84;
        let t = esc(l);
        // quầng sáng sau chữ màu (nền tối), bóng nhẹ (nền sáng)
        if !pl.light {
            text += &format!(
                r##"<text x="{cx}" y="{y:.0}" text-anchor="middle" font-family="{FONT}" font-size="{p2}" font-weight="900" letter-spacing="-3" fill="{}" fill-opacity="0.85" filter="url(#tglow)">{t}</text>"##,
                pl.hi1
            );
        }
        text += &format!(
            r##"<text x="{cx}" y="{y:.0}" text-anchor="middle" font-family="{FONT}" font-size="{p2}" font-weight="900" letter-spacing="-3" fill="url(#hi)"{}>{t}</text>"##,
            if pl.light {
                r#" filter="url(#tdrop)""#
            } else {
                ""
            }
        );
        y += p2 * 0.16;
    }
    let text_bottom = y;

    // hình minh hoạ
    let top = text_bottom + 30.0;
    let bottom = H as f32 - 170.0;
    let room = (bottom - top).max(420.0);
    let hy = top + room / 2.0;
    if !hero.frame.is_empty() {
        // hoạt hình: nhân vật trong video chiếm nửa dưới, mờ dần lên trên
        let b64 = base64::engine::general_purpose::STANDARD.encode(&hero.frame);
        let fy = top - 90.0;
        defs += &format!(
            r##"<linearGradient id="fade" x1="0" y1="0" x2="0" y2="1"><stop offset="0.8" stop-color="{bg}" stop-opacity="0"/><stop offset="1" stop-color="{bg}" stop-opacity="0.85"/></linearGradient><linearGradient id="fmg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity="0"/><stop offset="0.2" stop-color="#fff" stop-opacity="1"/></linearGradient><mask id="fm" maskUnits="userSpaceOnUse" x="0" y="0" width="{W}" height="{H}"><rect x="0" y="{fy:.0}" width="{W}" height="{fh:.0}" fill="url(#fmg)"/></mask>"##,
            bg = pl.bg1,
            fh = H as f32 - fy
        );
        // mép trên của khung hình mờ dần vào nền (mask), không thành đường cắt cứng
        body += &format!(
            r##"<image href="data:image/jpeg;base64,{b64}" x="0" y="{fy:.0}" width="{W}" height="{:.0}" preserveAspectRatio="xMidYMid slice" mask="url(#fm)"/><rect x="0" y="{fy:.0}" width="{W}" height="{:.0}" fill="url(#fade)"/>"##,
            H as f32 - fy,
            H as f32 - fy
        );
    } else {
        let gs = room.min(760.0);
        body += &format!(
            r##"<circle cx="{cx}" cy="{hy:.0}" r="{:.0}" fill="{}" fill-opacity="{}" filter="url(#glow)"/>"##,
            gs * 0.5,
            pl.glow,
            if pl.light { 0.9 } else { 0.55 }
        );
        // bóng đổ dưới sàn
        body += &format!(
            r##"<ellipse cx="{cx}" cy="{:.0}" rx="{:.0}" ry="36" fill="#000" fill-opacity="{}" filter="url(#soft)"/>"##,
            hy + gs * 0.46,
            gs * 0.42,
            if pl.light { 0.18 } else { 0.45 }
        );
        let main = hero.emoji.first();
        let second = hero.emoji.get(1);
        let tile = |x: f32, y: f32, s: f32, href: &str| -> String {
            let r = s * 0.24;
            let pad = s * 0.19;
            format!(
                r##"<g filter="url(#drop)"><rect x="{:.0}" y="{:.0}" width="{s:.0}" height="{s:.0}" rx="{r:.0}" fill="url(#tile)" stroke="#ffffff" stroke-width="4"/></g><defs><clipPath id="tc{k}"><rect x="{:.0}" y="{:.0}" width="{:.0}" height="{:.0}" rx="{:.0}"/></clipPath></defs><image href="{href}" x="{:.0}" y="{:.0}" width="{:.0}" height="{:.0}" clip-path="url(#tc{k})"/>"##,
                x - s / 2.0,
                y - s / 2.0,
                x - s / 2.0 + pad,
                y - s / 2.0 + pad,
                s - pad * 2.0,
                s - pad * 2.0,
                r * 0.5,
                x - s / 2.0 + pad,
                y - s / 2.0 + pad,
                s - pad * 2.0,
                s - pad * 2.0,
                k = (x as i32)
            )
        };
        let emoji = |x: f32, y: f32, s: f32, rot: f32, href: &str| -> String {
            format!(
                r##"<g filter="url(#drop)" transform="rotate({rot} {x:.0} {y:.0})"><image href="{href}" x="{:.0}" y="{:.0}" width="{s:.0}" height="{s:.0}"/></g>"##,
                x - s / 2.0,
                y - s / 2.0
            )
        };
        let big = room.min(700.0);
        match (&hero.tile, main, second) {
            (Some(t), Some(m), _) => {
                body += &emoji(cx + 150.0, hy - big * 0.04, big * 0.86, 8.0, m);
                body += &tile(cx - 210.0, hy + big * 0.16, big * 0.56, t);
            }
            (Some(t), None, _) => body += &tile(cx, hy, big * 0.72, t),
            (None, Some(m), Some(s2)) => {
                body += &emoji(cx + 110.0, hy - big * 0.05, big * 0.9, 6.0, m);
                body += &emoji(cx - 230.0, hy + big * 0.2, big * 0.5, -10.0, s2);
            }
            (None, Some(m), None) => body += &emoji(cx, hy, big * 0.95, 0.0, m),
            (None, None, _) => {}
        }
        let sc = if pl.light { pl.hi0 } else { "#ffffff" };
        body += &sparkle(cx - 380.0, hy - big * 0.36, 34.0, sc, 0.9);
        body += &sparkle(cx + 400.0, hy + big * 0.3, 26.0, sc, 0.8);
        body += &sparkle(cx + 330.0, hy - big * 0.46, 18.0, pl.hi1, 0.9);
        body += &sparkle(cx - 300.0, hy + big * 0.42, 16.0, pl.hi1, 0.8);
    }
    body += &text;
    if !handle.trim().is_empty() {
        body += &format!(
            r##"<text x="{cx}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="40" font-weight="800" fill="{}" fill-opacity="0.85">{}</text>"##,
            H - 90,
            pl.text,
            esc(handle.trim())
        );
    }
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{W}" height="{H}" viewBox="0 0 {W} {H}" font-family="{FONT}, Arial, sans-serif"><defs>{defs}</defs>{body}</svg>"#
    )
}

impl Engine {
    /// Thiết kế ảnh bìa: AI viết tít, chọn hình, chọn màu (lưu thumb.json, dựng lại vẫn giữ). AI lỗi thì dùng mặc định.
    async fn thumb_design(&self, p: &Project) -> Design {
        let dir = p.dir(&self.data_dir);
        let mut d = match load_design(&dir) {
            Some(d) => d,
            None => {
                let d = match self.ask_thumb_design(p).await {
                    Ok(d) => d,
                    Err(e) => {
                        tracing::warn!("AI chưa thiết kế được ảnh bìa, dùng mẫu mặc định: {e:#}");
                        let (line1, line2) = split_headline(&plain_headline(p));
                        Design {
                            line1,
                            line2,
                            ..Default::default()
                        }
                    }
                };
                let mut d = sanitize(d, &p.id);
                // người que vẽ trên nền giấy trắng: dùng bảng màu sáng cho liền
                if p.template == "stick_story" {
                    d.theme = "sky".into();
                }
                if d.kicker.is_empty() {
                    d.kicker = strip_symbols(&default_kicker(p)).to_uppercase();
                }
                if d.emoji.is_empty() {
                    d.emoji = default_emoji(&p.template)
                        .iter()
                        .map(|s| s.to_string())
                        .collect();
                }
                let _ = std::fs::write(
                    dir.join("thumb.json"),
                    serde_json::to_string_pretty(&d).unwrap_or_default(),
                );
                d
            }
        };
        // loạt video: nhãn trên cùng là tên loạt + số tập
        if let (Some(sid), Some(ep)) = (p.series.as_deref(), p.episode) {
            if let Some(s) = crate::series::get(&self.data_dir, sid) {
                let t = if p.language == "en" { "EP" } else { "TẬP" };
                d.kicker = clip_chars(
                    &strip_symbols(&format!("{} · {t} {ep}", s.name)).to_uppercase(),
                    30,
                );
            }
        }
        // chữ người dùng sửa tay
        if let Some(t) = p.thumb_text.as_deref().filter(|t| !t.trim().is_empty()) {
            let (a, b) = split_headline(&strip_symbols(t));
            d.line1 = a.to_uppercase();
            d.line2 = b.to_uppercase();
        }
        d
    }

    async fn ask_thumb_design(&self, p: &Project) -> Result<Design> {
        if !self.llm.available() {
            return Err(anyhow!("chưa cấu hình AI"));
        }
        let s = p.script.clone().unwrap_or_default();
        let en = p.language == "en";
        let now = chrono::Local::now();
        let date = if en {
            now.format("%B %Y").to_string()
        } else {
            format!("tháng {}/{}", now.format("%-m"), now.format("%Y"))
        };
        let first: Vec<String> = s.scenes.iter().take(3).map(|x| x.text.clone()).collect();
        let repo = p
            .repo
            .as_ref()
            .map(|r| format!("Repo GitHub: {} ({} sao)", r.full_name, r.stars))
            .unwrap_or_default();
        let system = format!(
            "Bạn là designer ảnh bìa video ngắn viral (YouTube Shorts, Reels, TikTok) cho kênh công nghệ. Ảnh bìa dọc gồm: nhãn vàng nhỏ trên cùng, tít 2 dòng chữ rất to (dòng 2 tô màu phát sáng), hình minh hoạ 3D ở giữa.\n\
- kicker: nhãn nhỏ IN HOA, tối đa 22 ký tự, nói lý do phải xem. Ví dụ: \"MIỄN PHÍ · MÃ NGUỒN MỞ\", \"90% DEV MẮC LỖI NÀY\", \"DÂN IT PHẢI BIẾT\", \"GIẢI THÍCH TRONG 60S\". {news}\n\
- line1: 1–3 từ, tối đa 12 ký tự, IN HOA (vd \"AI TRÊN\", \"LM STUDIO\", \"ĐỪNG DÙNG\").\n\
- line2: từ khoá đắt nhất, 1–2 từ, tối đa 11 ký tự, IN HOA (vd \"ĐIỆN THOẠI\", \"BIONIC\", \"GIT PUSH\").\n\
line1 + line2 đọc liền thành cụm gây tò mò, đúng nội dung video, không giật tít sai sự thật, không dùng dấu chấm than, không emoji. Đúng chính tả, dùng từ có trong tiêu đề / nội dung. Các ví dụ chỉ để học cách viết, KHÔNG chép nguyên.\n\
- brand: tên hãng / sản phẩm chính nếu có logo nổi tiếng (google, openai, github, python, docker, apple, microsoft, meta, nvidia, anthropic…), viết thường. Brand phải là chính chủ đề video (video về Python → python, về Docker → docker), không chọn một hãng AI chỉ vì có liên quan; không có thì \"\".\n\
- emoji: 1–2 tên biểu tượng 3D hợp nội dung, chọn ĐÚNG tên trong danh sách: {list}\n\
- theme: night (xanh đêm) | sky (nền sáng xanh trời) | grape (tím) | sunset (cam) | mint (xanh lá). Nên chọn \"{suggest}\" cho video này (để các video không trùng màu), trừ khi thật sự không hợp chủ đề.\n\
Ngôn ngữ chữ trên ảnh: {lang}.",
            news = if matches!(p.template.as_str(), "it_news" | "ai_tool" | "repo_review" | "repo_list") {
                format!("Tin / công cụ / repo mới thì có thể ghi \"MỚI · {}\".", date.to_uppercase())
            } else {
                "Không ghi MỚI hay ngày tháng (nội dung này không phải tin mới).".to_string()
            },
            list = EMOJI.join(", "),
            lang = if en { "English" } else { "Tiếng Việt" },
            suggest = THEMES[hash(&p.id) % THEMES.len()],
        );
        let user = format!(
            "Hôm nay: {date}\nThể loại: {}\nTiêu đề video: {}\nChủ đề: {}\n{repo}\nMở đầu video: {}\nHashtag: {}",
            p.template,
            s.title,
            clip_chars(&p.topic, 600),
            first.join(" / "),
            s.hashtags.join(" ")
        );
        let (v, _) = self
            .llm
            .ask_json(Ask {
                model: &self.cfg.models.writer,
                system: &system,
                user,
                effort: "low",
                schema: Some(json!({"type": "object", "additionalProperties": false,
                    "required": ["kicker", "line1", "line2", "brand", "emoji", "theme"],
                    "properties": {
                        "kicker": {"type": "string"}, "line1": {"type": "string"}, "line2": {"type": "string"},
                        "brand": {"type": "string"}, "emoji": {"type": "array", "items": {"type": "string"}},
                        "theme": {"type": "string", "enum": THEMES}
                    }})),
                tools: None,
            })
            .await?;
        Ok(serde_json::from_value(v)?)
    }

    /// Tải hình minh hoạ cho ảnh bìa
    async fn thumb_hero(&self, p: &Project, d: &Design) -> Hero {
        let dir = self.data_dir.join("icons").join("thumb");
        let mut h = Hero::default();
        // hoạt hình 3D / người que: lấy nhân vật trong video
        if matches!(
            p.template.as_str(),
            "toon3d" | "stick_story" | "drama_story"
        ) {
            h.frame = self.thumb_frame(p).await;
            if !h.frame.is_empty() {
                return h;
            }
        }
        for e in &d.emoji {
            if let Some(s) = emoji_svg(&self.http, e, &dir).await {
                h.emoji.push(svg_uri(&s));
            }
        }
        // avatar repo, không có thì logo hãng
        if let Some(r) = &p.repo {
            let a = match r.avatar.split_once(";base64,") {
                Some((_, b)) if b.starts_with("/9j/") => format!("data:image/jpeg;base64,{b}"),
                Some((_, b)) if b.starts_with("iVBOR") => format!("data:image/png;base64,{b}"),
                _ => r.avatar.clone(),
            };
            if !a.is_empty() {
                h.tile = Some(a);
            }
        }
        if h.tile.is_none() && !d.brand.is_empty() {
            h.tile = brand_svg(&self.http, &d.brand, &dir)
                .await
                .map(|s| svg_uri(&s));
        }
        h
    }

    /// Khung hình rõ nét trong video (khoảng 1/3 video: đã qua hook, nhân vật thường rõ nhất)
    async fn thumb_frame(&self, p: &Project) -> Vec<u8> {
        let Some(v) = p.main_video() else {
            return vec![];
        };
        let Ok(ff) = crate::ffmpeg::Ff::new(&self.cfg.tools.ffmpeg, &self.data_dir) else {
            return vec![];
        };
        let t = if p.duration > 6.0 {
            p.duration * 0.33
        } else {
            1.0
        };
        let fp = p.dir(&self.data_dir).join("thumb-frame.jpg");
        // bỏ phần dưới khung hình (phụ đề) và mép trên (thanh tiến độ, nhãn)
        let args: Vec<String> = [
            "-y",
            "-ss",
            &format!("{t:.2}"),
            "-i",
            &v,
            "-frames:v",
            "1",
            "-vf",
            "crop=iw:ih*0.58:0:ih*0.08",
            "-q:v",
            "3",
            &fp.to_string_lossy(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let out = if ff.run(&args).await.is_ok() {
            std::fs::read(&fp).unwrap_or_default()
        } else {
            vec![]
        };
        let _ = std::fs::remove_file(&fp);
        out
    }

    /// Tạo (lại) ảnh bìa thumb.jpg trong thư mục dự án
    pub async fn make_thumbnail(&self, id: &str) -> Result<PathBuf> {
        let p = Project::load(&self.data_dir, id)?;
        let dir = p.dir(&self.data_dir);
        let ff = crate::ffmpeg::Ff::new(&self.cfg.tools.ffmpeg, &self.data_dir)?;
        let d = self.thumb_design(&p).await;
        let hero = self.thumb_hero(&p, &d).await;
        let svg = svg(&d, &hero, &self.cfg.channel.handle);
        let png = dir.join("thumb.png");
        let png2 = png.clone();
        tokio::task::spawn_blocking(move || render(&svg, &png2))
            .await
            .context("vẽ ảnh bìa lỗi")??;
        let jpg = dir.join("thumb.jpg");
        let args: Vec<String> = [
            "-y",
            "-i",
            &png.to_string_lossy(),
            "-q:v",
            "2",
            &jpg.to_string_lossy(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        ff.run(&args).await.context("không lưu được ảnh bìa")?;
        let _ = std::fs::remove_file(&png);
        Ok(jpg)
    }

    /// Ảnh bìa có sẵn, chưa có thì tạo
    pub async fn thumbnail(&self, p: &Project) -> Option<PathBuf> {
        let f = p.dir(&self.data_dir).join("thumb.jpg");
        if f.exists() {
            return Some(f);
        }
        match self.make_thumbnail(&p.id).await {
            Ok(f) => Some(f),
            Err(e) => {
                tracing::warn!("Không tạo được ảnh bìa: {e:#}");
                None
            }
        }
    }

    /// Bản video cho TikTok: thêm ảnh bìa làm 3 khung cuối (0.1 giây) để chọn làm ảnh bìa trong TikTok.
    /// Trả về (đường dẫn, mốc ảnh bìa tính bằng ms).
    pub async fn tiktok_video(
        &self,
        p: &Project,
        video: &std::path::Path,
        thumb: &std::path::Path,
    ) -> Result<(PathBuf, u64)> {
        let out = p.dir(&self.data_dir).join("tiktok.mp4");
        let ff = crate::ffmpeg::Ff::new(&self.cfg.tools.ffmpeg, &self.data_dir)?;
        let mut args: Vec<String> = [
            "-y", "-i", &video.to_string_lossy(), "-loop", "1", "-t", "0.1", "-i", &thumb.to_string_lossy(),
            "-filter_complex",
            "[0:v]fps=30,format=yuv420p,setsar=1[a];[1:v]scale=1080:1920,fps=30,format=yuv420p,setsar=1[b];[a][b]concat=n=2:v=1:a=0[v];[0:a]apad=pad_dur=0.1[au]",
            "-map", "[v]", "-map", "[au]",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        args.extend(ff.encoder_args(&self.cfg.video.encoder).await);
        args.extend(["-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart"].map(String::from));
        args.push(out.to_string_lossy().to_string());
        ff.run(&args)
            .await
            .context("không ghép được ảnh bìa vào video TikTok")?;
        Ok((out, (p.duration * 1000.0) as u64 + 50))
    }
}

impl Engine {
    /// Bản 2K (1440×2560) để đăng YouTube: phóng to bằng lanczos, bitrate cao. YouTube xếp video ≥1440p vào
    /// bộ nén VP9/AV1 nên chữ và hình nét hơn nhiều so với bản 1080p (nén AVC).
    pub async fn youtube_video(&self, p: &Project, video: &std::path::Path) -> Result<PathBuf> {
        let out = p.dir(&self.data_dir).join("youtube-2k.mp4");
        let fresh = std::fs::metadata(&out)
            .and_then(|o| Ok(o.modified()? >= std::fs::metadata(video)?.modified()?))
            .unwrap_or(false);
        if fresh {
            return Ok(out);
        }
        tracing::info!("YouTube: tạo bản 2K (1440×2560) cho nét hơn…");
        let ff = crate::ffmpeg::Ff::new(&self.cfg.tools.ffmpeg, &self.data_dir)?;
        let args: Vec<String> = [
            "-y",
            "-i",
            &video.to_string_lossy(),
            "-vf",
            "scale=1440:2560:flags=lanczos",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "16",
            "-profile:v",
            "high",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "copy",
            "-movflags",
            "+faststart",
            &out.to_string_lossy(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        ff.run(&args)
            .await
            .context("không tạo được bản 2K cho YouTube")?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_and_sanitizes_design() {
        assert_eq!(
            split_headline("AI trên|điện thoại"),
            ("AI trên".into(), "điện thoại".into())
        );
        assert_eq!(
            split_headline("Rust viết lại app nhanh"),
            ("Rust viết lại".into(), "app nhanh".into())
        );
        let d = sanitize(
            Design {
                line1: "ai trên 📱".into(),
                line2: "điện thoại".into(),
                emoji: vec![
                    "Mobile Phone".into(),
                    "nope".into(),
                    "robot".into(),
                    "fire".into(),
                ],
                theme: "rainbow".into(),
                brand: "Google!".into(),
                ..Default::default()
            },
            "x",
        );
        assert_eq!(d.line1, "AI TRÊN");
        assert_eq!(d.line2, "ĐIỆN THOẠI");
        assert_eq!(d.emoji, vec!["mobile-phone", "robot"]);
        assert!(THEMES.contains(&d.theme.as_str()));
        assert_eq!(d.brand, "google");
        assert!(fix_svg_size(
            r#"<svg xmlns="x" width="1em" height="0.98em" viewBox="0 0 32 32"><g/></svg>"#
        )
        .contains(r#"width="512" height="512""#));
    }

    #[test]
    fn strips_emoji_keeps_vietnamese() {
        assert_eq!(
            strip_symbols("Biến PDF thành|dữ liệu AI đọc được 📄"),
            "Biến PDF thành|dữ liệu AI đọc được"
        );
        assert_eq!(strip_symbols("Đừng — làm thế!"), "Đừng — làm thế!");
    }

    #[test]
    fn stars_format() {
        assert_eq!(fmt_stars(12345), "12.3k");
        assert_eq!(fmt_stars(2000), "2k");
        assert_eq!(fmt_stars(950), "950");
    }
}
