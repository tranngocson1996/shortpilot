//! Ảnh thật miễn phí, không cần API key, cho cảnh minh hoạ:
//! - Wikipedia: ảnh chính của bài viết (người, công ty, sản phẩm, địa danh…), chỉ lấy ảnh tự do (Wikimedia Commons)
//! - Wikimedia Commons: tìm ảnh theo từ khoá
//! - Openverse: ảnh Creative Commons (Flickr…) cho phép dùng thương mại và chỉnh sửa (ẩn danh ít lượt nên để cuối)
//! Mỗi ảnh kèm dòng ghi công (tác giả, giấy phép) để thêm vào mô tả bài đăng.
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

const UA: &str = "ShortPilot/0.2 (+https://github.com/tranngocson1996/shortpilot)";

pub struct Found {
    pub path: PathBuf,
    /// Ghi công, vd "Ảnh: Nguyễn A (CC BY-SA 4.0, Wikimedia Commons)"
    pub credit: String,
}

async fn get_json(http: &reqwest::Client, url: &str, query: &[(&str, &str)]) -> Option<Value> {
    for attempt in 0..2 {
        let r = http
            .get(url)
            .header("User-Agent", UA)
            .query(query)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .ok()?;
        if r.status().as_u16() == 429 || r.status().is_server_error() {
            if attempt == 0 {
                tokio::time::sleep(Duration::from_millis(1500)).await;
                continue;
            }
            return None;
        }
        return r.json().await.ok();
    }
    None
}

/// Tách từ (chữ thường, bỏ dấu câu)
fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

/// Số từ khoá có mặt trong `text` (khớp nguyên từ, chấp nhận số nhiều "s")
fn hits(words: &[String], text: &[String]) -> usize {
    words
        .iter()
        .filter(|w| {
            text.iter()
                .any(|t| t == *w || *t == format!("{w}s") || **w == format!("{t}s"))
        })
        .count()
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Giấy phép file trên Commons: (tác giả, giấy phép) nếu là ảnh tự do
async fn commons_license(http: &reqwest::Client, file: &str) -> Option<(String, String)> {
    let meta = get_json(
        http,
        "https://commons.wikimedia.org/w/api.php",
        &[
            ("action", "query"),
            ("format", "json"),
            ("prop", "imageinfo"),
            ("iiprop", "extmetadata|size|mime|url"),
            ("iiurlwidth", "1920"),
            ("titles", &format!("File:{file}")),
        ],
    )
    .await?;
    let page = meta["query"]["pages"].as_object()?.values().next()?.clone();
    let m = &page["imageinfo"][0]["extmetadata"];
    let lic = m["LicenseShortName"]["value"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let nonfree = m["NonFree"]["value"].as_str().is_some_and(|v| v == "true")
        || lic.to_lowercase().contains("fair use")
        || lic.is_empty();
    if nonfree {
        return None;
    }
    let artist = strip_tags(m["Artist"]["value"].as_str().unwrap_or(""));
    let who = if artist.is_empty() {
        "Wikimedia Commons".to_string()
    } else {
        artist.chars().take(60).collect()
    };
    Some((who, lic))
}

/// Ảnh chính của bài Wikipedia `key` (chỉ ảnh tự do, bỏ logo vẽ / ảnh nhỏ)
async fn lead_image(http: &reqwest::Client, key: &str) -> Option<(String, String)> {
    let sum = get_json(
        http,
        &format!("https://en.wikipedia.org/api/rest_v1/page/summary/{key}"),
        &[],
    )
    .await?;
    let img = &sum["originalimage"];
    let src = img["source"].as_str()?.to_string();
    let (w, h) = (img["width"].as_u64()?, img["height"].as_u64()?);
    if w.max(h) < 700 || src.to_lowercase().contains(".svg") {
        return None;
    }
    // …/thumb/x/xy/Tên.jpg/3840px-Tên.jpg → tên file + bản 1920px (đủ nét, nhẹ)
    let path = src.split('?').next()?.to_string();
    let segs: Vec<&str> = path.split('/').collect();
    let file = if path.contains("/thumb/") && segs.len() >= 2 {
        segs[segs.len() - 2]
    } else {
        segs.last()?
    };
    let file = urlencoding_decode(file);
    let src = if path.contains("/thumb/") && w.max(h) > 1920 {
        let last = segs.last()?;
        match last.split_once("px-") {
            Some((_, rest)) => format!("{}/1920px-{rest}", segs[..segs.len() - 1].join("/")),
            None => path.clone(),
        }
    } else {
        path.clone()
    };
    let (who, lic) = commons_license(http, &file).await?;
    Some((src, format!("{who} ({lic}, Wikimedia Commons)")))
}

/// Wikipedia: bài trùng tên (người, sản phẩm, địa danh) trước, không có thì bài liên quan nhất (tìm toàn văn)
async fn wikipedia(http: &reqwest::Client, q: &str) -> Option<(String, String)> {
    let want: Vec<String> = tokens(q)
        .into_iter()
        .filter(|w| w.chars().count() > 2)
        .collect();
    if let Some(s) = get_json(
        http,
        "https://en.wikipedia.org/w/rest.php/v1/search/title",
        &[("q", q), ("limit", "1")],
    )
    .await
    {
        if let Some(key) = s["pages"][0]["key"].as_str() {
            // tên gần đúng hay lạc ("car interior" → "Carex interior"): tên bài phải chứa đủ từ khoá
            if hits(&want, &tokens(&key.replace('_', " "))) >= want.len() {
                if let Some(x) = lead_image(http, key).await {
                    return Some(x);
                }
            }
        }
    }
    let s = get_json(
        http,
        "https://en.wikipedia.org/w/rest.php/v1/search/page",
        &[("q", q), ("limit", "3")],
    )
    .await?;
    for p in s["pages"].as_array()? {
        if let Some(key) = p["key"].as_str() {
            if let Some(x) = lead_image(http, key).await {
                return Some(x);
            }
        }
    }
    None
}

/// Wikimedia Commons: tìm file ảnh theo từ khoá (toàn văn: tên file + mô tả)
async fn commons(
    http: &reqwest::Client,
    q: &str,
    used: &HashSet<String>,
) -> Option<(String, String)> {
    let s = get_json(
        http,
        "https://commons.wikimedia.org/w/rest.php/v1/search/page",
        &[("q", &format!("{q} filetype:bitmap")), ("limit", "8")],
    )
    .await
    .filter(|v| v["pages"].as_array().is_some_and(|a| !a.is_empty()))
    .or(get_json(
        http,
        "https://commons.wikimedia.org/w/rest.php/v1/search/page",
        &[("q", q), ("limit", "8")],
    )
    .await)?;
    let want: Vec<String> = tokens(q)
        .into_iter()
        .filter(|w| w.chars().count() > 2)
        .collect();
    for p in s["pages"].as_array()? {
        let key = p["key"].as_str().unwrap_or("");
        let Some(file) = key.strip_prefix("File:") else {
            continue;
        };
        let low = file.to_lowercase();
        if !(low.ends_with(".jpg")
            || low.ends_with(".jpeg")
            || low.ends_with(".png")
            || low.ends_with(".webp"))
        {
            continue;
        }
        // tên file phải có ít nhất 1 từ khoá (kết quả chỉ khớp phần mô tả hay lạc)
        if hits(&want, &tokens(file)) == 0 {
            continue;
        }
        let meta = get_json(
            http,
            "https://commons.wikimedia.org/w/api.php",
            &[
                ("action", "query"),
                ("format", "json"),
                ("prop", "imageinfo"),
                ("iiprop", "size|url"),
                ("iiurlwidth", "1920"),
                ("titles", key),
            ],
        )
        .await;
        let Some(meta) = meta else { continue };
        let Some(page) = meta["query"]["pages"]
            .as_object()
            .and_then(|o| o.values().next().cloned())
        else {
            continue;
        };
        let ii = &page["imageinfo"][0];
        let (w, h) = (
            ii["width"].as_u64().unwrap_or(0),
            ii["height"].as_u64().unwrap_or(0),
        );
        let url = ii["thumburl"]
            .as_str()
            .or(ii["url"].as_str())
            .unwrap_or("")
            .to_string();
        if url.is_empty() || used.contains(&url) || w.max(h) < 800 || w.min(h) < 450 {
            continue;
        }
        if let Some((who, lic)) = commons_license(http, file).await {
            return Some((url, format!("{who} ({lic}, Wikimedia Commons)")));
        }
    }
    None
}

fn urlencoding_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Ảnh Creative Commons cho phép dùng thương mại + chỉnh sửa (Openverse)
async fn openverse(
    http: &reqwest::Client,
    q: &str,
    used: &HashSet<String>,
) -> Option<(String, String)> {
    let v = get_json(
        http,
        "https://api.openverse.org/v1/images/",
        &[
            ("q", q),
            ("page_size", "20"),
            ("license_type", "commercial,modification"),
            ("mature", "false"),
        ],
    )
    .await?;
    // Openverse tìm cả theo chữ lẻ nên hay ra ảnh lạc đề: chỉ nhận ảnh có tiêu đề / nhãn chứa đủ từ khoá
    let words: Vec<String> = q
        .to_lowercase()
        .split_whitespace()
        .filter(|w| w.chars().count() > 2)
        .map(String::from)
        .collect();
    // ≤ 3 từ: phải đủ cả; dài hơn: thiếu tối đa 1 từ (tránh "traditional car engine" ra ảnh con ngựa)
    let need = if words.len() <= 3 {
        words.len().max(1)
    } else {
        words.len() - 1
    };
    let mut best: Option<(usize, &Value)> = None;
    for r in v["results"].as_array()? {
        let url = r["url"].as_str().unwrap_or("");
        let (w, h) = (
            r["width"].as_u64().unwrap_or(0),
            r["height"].as_u64().unwrap_or(0),
        );
        if url.is_empty() || used.contains(url) || w.max(h) < 800 || w.min(h) < 450 {
            continue;
        }
        let title = tokens(r["title"].as_str().unwrap_or(""));
        let mut text = title.clone();
        for t in r["tags"].as_array().into_iter().flatten() {
            text.extend(tokens(t["name"].as_str().unwrap_or("")));
        }
        let hit = hits(&words, &text);
        // nhãn do máy gắn hay sai: tiêu đề ảnh phải có ít nhất 1 từ khoá
        if hit >= need && hits(&words, &title) >= 1 && best.is_none_or(|(b, _)| hit > b) {
            best = Some((hit, r));
        }
    }
    if let Some((_, r)) = best {
        let url = r["url"].as_str().unwrap_or("");
        let lic = format!(
            "CC {} {}",
            r["license"].as_str().unwrap_or("").to_uppercase(),
            r["license_version"].as_str().unwrap_or("")
        );
        let who = r["creator"].as_str().unwrap_or("").trim();
        let src = r["source"].as_str().unwrap_or("Openverse");
        let who = if who.is_empty() {
            src.to_string()
        } else {
            who.chars().take(60).collect()
        };
        return Some((url.to_string(), format!("{who} ({}, {src})", lic.trim())));
    }
    None
}

async fn download(http: &reqwest::Client, url: &str, out: &Path) -> bool {
    let Ok(r) = http
        .get(url)
        .header("User-Agent", UA)
        .timeout(Duration::from_secs(30))
        .send()
        .await
    else {
        return false;
    };
    if !r.status().is_success() {
        return false;
    }
    let Ok(b) = r.bytes().await else { return false };
    // ảnh hỏng / trang lỗi
    if b.len() < 15_000
        || !(b.starts_with(&[0xFF, 0xD8]) || b.starts_with(b"\x89PNG") || b.starts_with(b"RIFF"))
    {
        return false;
    }
    std::fs::write(out, &b).is_ok()
}

/// Tìm + tải ảnh thật cho `query` vào `dir/name`. `used` = URL đã dùng trong video (tránh lặp ảnh).
pub async fn find(
    http: &reqwest::Client,
    query: &str,
    dir: &Path,
    name: &str,
    used: &mut HashSet<String>,
) -> Option<Found> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    // từ khoá dài tìm không ra thì rút gọn: 2 từ đầu, 2 từ cuối
    let w: Vec<&str> = q.split_whitespace().collect();
    let mut queries = vec![q.to_string()];
    if w.len() >= 3 {
        queries.push(w[..2].join(" "));
        queries.push(w[w.len() - 2..].join(" "));
    }
    let mut cands: Vec<(String, String)> = vec![];
    for q in &queries {
        // Wikipedia (ảnh chính bài viết, đúng chủ đề) → Commons (ảnh theo từ khoá) → Openverse
        // (ẩn danh chỉ được tìm vài lần mỗi ngày nên để cuối)
        // ảnh đã dùng ở cảnh khác trong video thì tìm tiếp nguồn sau (không lặp ảnh)
        cands.extend(wikipedia(http, q).await.filter(|(u, _)| !used.contains(u)));
        if cands.is_empty() {
            cands.extend(commons(http, q, used).await);
        }
        if cands.is_empty() {
            cands.extend(openverse(http, q, used).await);
        }
        if !cands.is_empty() {
            break;
        }
    }
    for (url, credit) in cands {
        if used.contains(&url) {
            continue;
        }
        let ext = if url.to_lowercase().contains(".png") {
            "png"
        } else {
            "jpg"
        };
        let path = dir.join(format!("{name}.{ext}"));
        if download(http, &url, &path).await {
            used.insert(url);
            return Some(Found {
                path,
                credit: format!("Ảnh: {credit}"),
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(strip_tags("<a href=\"x\">Nguyễn <b>A</b></a>"), "Nguyễn A");
        assert_eq!(
            urlencoding_decode("Sam_Altman_%28cropped%29.jpg"),
            "Sam_Altman_(cropped).jpg"
        );
        let w = tokens("car engine");
        assert_eq!(hits(&w, &tokens("Carthorse steam engines")), 1);
        assert_eq!(hits(&w, &tokens("Old cars, engine bay")), 2);
    }
}
