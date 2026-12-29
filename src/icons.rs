//! Icon minh hoạ cho cảnh: logo công nghệ (Simple Icons, CC0) và biểu tượng chung (Lucide, ISC).
//! Tải 1 lần rồi lưu ở <thư mục dữ liệu>/icons.
use base64::Engine as _;
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

/// Biểu tượng chung (Lucide) gợi ý cho AI. Tên khác vẫn thử tải được.
pub const GENERIC: &[&str] = &[
    "server",
    "database",
    "cloud",
    "laptop",
    "monitor",
    "smartphone",
    "user",
    "users",
    "file",
    "file-code",
    "folder",
    "package",
    "box",
    "container",
    "layers",
    "cpu",
    "hard-drive",
    "network",
    "globe",
    "wifi",
    "lock",
    "unlock",
    "shield",
    "key",
    "bug",
    "wrench",
    "settings",
    "terminal",
    "code",
    "git-branch",
    "git-merge",
    "rocket",
    "zap",
    "clock",
    "timer",
    "check",
    "x",
    "triangle-alert",
    "thumbs-up",
    "lightbulb",
    "brain",
    "bot",
    "search",
    "mail",
    "message-circle",
    "shopping-cart",
    "credit-card",
    "dollar-sign",
    "chart-bar",
    "trending-up",
    "download",
    "upload",
    "refresh-cw",
    "arrow-right",
    "link",
    "image",
    "video",
    "music",
    "book-open",
    "graduation-cap",
    "briefcase",
    "house",
    "building",
    "truck",
    "ship",
    "anchor",
    "recycle",
    "trash-2",
    "copy",
    "save",
    "play",
    "eye",
    "heart",
    "star",
    "flame",
    "gift",
    "puzzle",
    "workflow",
    "scale",
    "gauge",
    "memory-stick",
];

/// Chuẩn hoá tên: "Node.js" → "node.js", "Git Branch" → "git-branch"
pub fn norm(name: &str) -> String {
    name.trim().to_lowercase().replace(' ', "-")
}

fn brand_slug(n: &str) -> String {
    n.replace(['-', ' '], "")
        .replace('.', "dot")
        .replace('+', "plus")
        .replace('#', "sharp")
}

fn file_key(n: &str) -> String {
    n.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Tải icon (đã cache thì đọc file). Trả về nội dung SVG đã tô màu sẵn.
pub async fn get(http: &reqwest::Client, name: &str, dir: &Path) -> Option<String> {
    let n = norm(name);
    if n.is_empty() {
        return None;
    }
    let _ = std::fs::create_dir_all(dir);
    let cache = dir.join(format!("{}.svg", file_key(&n)));
    let miss = dir.join(format!("{}.miss", file_key(&n)));
    if let Ok(s) = std::fs::read_to_string(&cache) {
        return Some(s);
    }
    if miss.exists() {
        return None;
    }
    let lucide = format!("https://cdn.jsdelivr.net/npm/lucide-static@latest/icons/{n}.svg");
    let brand = format!("https://cdn.simpleicons.org/{}", brand_slug(&n));
    // tên trong danh sách chung → Lucide trước; còn lại thử logo thương hiệu trước
    let urls = if GENERIC.contains(&n.as_str()) {
        [lucide, brand]
    } else {
        [brand, lucide]
    };
    for url in urls {
        let Ok(resp) = http.get(&url).timeout(Duration::from_secs(15)).send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(svg) = resp.text().await else { continue };
        if !svg.contains("<svg") {
            continue;
        }
        // Lucide vẽ bằng nét currentColor → tô màu tím đậm cho hợp ô nền trắng
        let svg = svg.replace("currentColor", "#4c1d95");
        let _ = std::fs::write(&cache, &svg);
        return Some(svg);
    }
    tracing::warn!("Không tìm thấy icon \"{name}\"");
    let _ = std::fs::write(&miss, "");
    None
}

/// Tải nhiều icon, trả về tên → data URI
pub async fn fetch_all(
    http: &reqwest::Client,
    names: &[String],
    dir: &Path,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for n in names {
        let key = norm(n);
        if key.is_empty() || out.contains_key(&key) {
            continue;
        }
        if let Some(svg) = get(http, n, dir).await {
            out.insert(
                key,
                format!(
                    "data:image/svg+xml;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(svg)
                ),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(norm(" Git Branch "), "git-branch");
        assert_eq!(brand_slug("node.js"), "nodedotjs");
        assert_eq!(brand_slug("c#"), "csharp");
    }
}
