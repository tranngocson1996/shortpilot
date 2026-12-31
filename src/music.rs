//! Nhạc nền: AI đọc kịch bản, đánh giá không khí của nội dung rồi chọn bài hợp nhất.
//! Kho nhạc miễn phí là các bài CC0 (phạm vi công cộng) từ FreePD.com, bản lưu ở archive.org/details/freepd:
//! dùng được cho video kiếm tiền, không cần ghi nguồn. Bài nào được chọn mới tải (2–8 MB), tải 1 lần.
//! YouTube Audio Library và Pixabay không cho app tự tải nhạc: người dùng tải về 1 thư mục, AI chọn trong đó.
use crate::claude::Ask;
use crate::project::{MusicPick, Project};
use crate::script::Script;
use crate::Engine;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    /// Nhóm không khí, xem MOODS
    pub mood: String,
    /// Mô tả ngắn cho AI và người dùng
    pub desc: String,
    /// Đường dẫn trong kho lưu archive.org/details/freepd
    pub path: String,
    pub size: u64,
    pub sha256: String,
    /// Độ to đo được, để mọi bài vào video đều to như nhau
    pub lufs: f32,
    /// Giây bắt đầu lấy nhạc (bỏ đoạn dạo đầu quá nhỏ)
    pub start: f32,
}

/// Nhóm không khí và lúc nên dùng
pub const MOODS: [(&str, &str); 8] = [
    ("tech", "công nghệ, hướng dẫn, giải thích, review repo"),
    (
        "news",
        "tin ra mắt, cập nhật sản phẩm; KHÔNG dùng cho tin sự cố, tấn công",
    ),
    ("upbeat", "vui tươi, tích cực, mẹo hay, thành công"),
    ("funny", "hài, trêu đùa, tình huống dở khóc dở cười"),
    ("calm", "nhẹ, thư giãn, kể chuyện chậm"),
    ("tense", "căng thẳng, bí ẩn, bảo mật, sự cố, cảnh báo"),
    ("epic", "hùng tráng, lịch sử, vũ trụ, phát minh lớn"),
    ("emotional", "xúc động, buồn, truyền cảm hứng"),
];

/// Độ to chuẩn mà thanh "Âm lượng nhạc" tính theo
const REF_LUFS: f32 = -14.0;
const EXTS: [&str; 5] = ["mp3", "m4a", "wav", "aac", "ogg"];

pub fn library() -> &'static [Track] {
    static L: OnceLock<Vec<Track>> = OnceLock::new();
    L.get_or_init(|| serde_json::from_str(include_str!("music.json")).expect("music.json sai"))
}

fn find(id: &str) -> Option<&'static Track> {
    library().iter().find(|t| t.id == id)
}

/// Nhạc đưa vào khâu trộn: file, hệ số âm lượng, giây bắt đầu
pub struct Bed {
    pub file: PathBuf,
    pub gain: f32,
    pub start: f32,
}

fn free_path(data_dir: &Path, t: &Track) -> PathBuf {
    data_dir
        .join("music")
        .join("free")
        .join(format!("{}.mp3", t.id))
}

fn have(data_dir: &Path, t: &Track) -> bool {
    std::fs::metadata(free_path(data_dir, t)).is_ok_and(|m| m.len() == t.size)
}

impl Track {
    fn url(&self) -> String {
        let path: String = self
            .path
            .bytes()
            .map(|b| match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect();
        format!("https://archive.org/download/freepd/{path}")
    }
}

/// Có file nhạc trên máy; chưa có thì tải và kiểm tra SHA-256
pub async fn ensure(http: &reqwest::Client, data_dir: &Path, t: &Track) -> Result<PathBuf> {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = LOCK.lock().await;
    let out = free_path(data_dir, t);
    if have(data_dir, t) {
        return Ok(out);
    }
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d)?;
    }
    tracing::info!(
        "Tải nhạc nền \"{}\" ({:.1} MB, chỉ tải 1 lần)",
        t.title,
        t.size as f64 / 1e6
    );
    let mut last = anyhow::anyhow!("chưa thử");
    for _ in 0..2 {
        let got: Result<Vec<u8>> = async {
            // archive.org có lúc rất chậm: chỉ bỏ khi 20 giây không nhận được gì
            let idle = Duration::from_secs(20);
            let req = http.get(t.url()).timeout(Duration::from_secs(240)).send();
            let mut r = tokio::time::timeout(idle, req)
                .await
                .context("máy chủ nhạc không trả lời")??
                .error_for_status()?;
            let mut b = Vec::with_capacity(t.size as usize);
            while let Some(c) = tokio::time::timeout(idle, r.chunk())
                .await
                .context("mạng đứng giữa chừng")??
            {
                b.extend_from_slice(&c);
            }
            Ok(b)
        }
        .await;
        match got {
            Ok(b) if hex(&Sha256::digest(&b)) == t.sha256 => {
                let part = out.with_extension("part");
                std::fs::write(&part, &b)?;
                std::fs::rename(&part, &out)?;
                return Ok(out);
            }
            Ok(_) => last = anyhow::anyhow!("file tải về không đúng (sai mã kiểm tra)"),
            Err(e) => last = e,
        }
    }
    Err(last).with_context(|| format!("không tải được nhạc \"{}\"", t.title))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// File nhạc trong thư mục của người dùng, xếp theo tên
fn own_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|f| {
            f.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| EXTS.contains(&e.to_lowercase().as_str()))
        })
        .collect();
    v.sort();
    v
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Đoán nhóm không khí khi không hỏi được AI
fn guess_mood(template: &str, sc: &Script) -> &'static str {
    let text = sc
        .scenes
        .iter()
        .map(|x| x.narration.as_str())
        .chain([sc.title.as_str()])
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let has = |ws: &[&str]| ws.iter().filter(|w| text.contains(**w)).count() >= 2;
    if has(&[
        "hack",
        "tấn công",
        "mã độc",
        "lộ dữ liệu",
        "lừa đảo",
        "bảo mật",
        "rò rỉ",
        "malware",
        "attack",
        "breach",
    ]) {
        return "tense";
    }
    match template {
        "it_news" => "news",
        "it_mistake" | "stick_story" => "funny",
        "it_tips" | "toon3d" | "ai_tool" => "upbeat",
        _ => "tech",
    }
}

/// Dấu vết kịch bản: đổi hook thì giữ bài cũ, đổi nội dung thì chọn lại
fn script_key(scope: &str, sc: &Script) -> String {
    let mut h = Sha256::new();
    h.update(scope.as_bytes());
    for x in sc.scenes.iter().skip(1) {
        h.update([0u8]);
        h.update(x.narration.as_bytes());
    }
    hex(&h.finalize()[..6])
}

const SYSTEM: &str = "Bạn là người làm nhạc cho video ngắn (TikTok, Reels, Shorts). Đọc kịch bản, đánh giá nội dung cần nhạc nền thế nào (cảm xúc chính, nhịp nhanh hay chậm, nghiêm túc hay vui) rồi chọn bài hợp nhất trong danh sách.\n\
- Nhạc chỉ làm nền cho giọng đọc: không chọn bài lấn át lời nói.\n\
- Chọn theo Ý CHÍNH và cảm xúc của cả video, không theo một từ lẻ. Chuyện sự cố, bảo mật, cảnh báo thì đừng dùng nhạc vui.\n\
- tracks: đúng 3 mã khác nhau, chép y nguyên từ danh sách, bài hợp nhất đứng đầu.\n\
- mood: không khí video cần, tối đa 12 từ, tiếng Việt.\n\
- reason: vì sao bài đầu hợp, 1 câu tiếng Việt dưới 25 từ.";

struct Choice {
    ids: Vec<String>,
    why: String,
}

impl Engine {
    /// Hỏi AI chọn trong danh sách (mã, mô tả)
    async fn ask_music(
        &self,
        p: &Project,
        sc: &Script,
        list: &[(String, String)],
    ) -> Result<Choice> {
        let story: String = sc
            .scenes
            .iter()
            .map(|x| format!("- {}", x.narration.trim()))
            .collect::<Vec<_>>()
            .join("\n");
        let tracks: String = list
            .iter()
            .map(|(id, d)| format!("{id}: {d}"))
            .collect::<Vec<_>>()
            .join("\n");
        let kind = crate::script::template(&p.template)
            .map(|t| t.name)
            .unwrap_or("");
        let user = format!(
            "Thể loại: {kind}\nTiêu đề: {}\nLời đọc:\n{}\n\nDanh sách nhạc:\n{tracks}\n\nTrả về JSON.",
            sc.title,
            crate::sources::truncate(&story, 3500)
        );
        let ids: Vec<&String> = list.iter().map(|x| &x.0).collect();
        let schema = json!({"type": "object", "additionalProperties": false, "required": ["mood", "tracks", "reason"], "properties": {
            "mood": {"type": "string"},
            "tracks": {"type": "array", "items": {"type": "string", "enum": ids}},
            "reason": {"type": "string"}
        }});
        let ask = self.llm.ask_json(Ask {
            model: &self.cfg.models.writer,
            system: SYSTEM,
            user,
            effort: "low",
            schema: Some(schema),
            tools: None,
        });
        // chọn nhạc không được làm treo cả việc dựng video
        let (v, _) = tokio::time::timeout(Duration::from_secs(240), ask)
            .await
            .context("AI trả lời quá lâu")??;
        let mut ids: Vec<String> = vec![];
        for x in v["tracks"].as_array().into_iter().flatten() {
            let id = x.as_str().unwrap_or("").trim().to_string();
            if list.iter().any(|(k, _)| *k == id) && !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.is_empty() {
            bail!("AI chọn bài không có trong danh sách");
        }
        let part = |k: &str| {
            v[k].as_str()
                .unwrap_or("")
                .trim()
                .trim_end_matches('.')
                .to_string()
        };
        let why = [part("mood"), part("reason")]
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
            .join(". ");
        Ok(Choice { ids, why })
    }

    /// Chọn nhạc cho dự án, ghi vào `p.music_pick`. Nhạc lỗi thì video vẫn dựng, chỉ là không có nhạc.
    pub(crate) async fn choose_music(&self, p: &mut Project) {
        match self.pick(p).await {
            Ok(m) => {
                if let Some(m) = &m {
                    tracing::info!("Nhạc nền: {} — {}", m.title, m.why);
                }
                p.music_pick = m;
            }
            Err(e) => {
                tracing::warn!("Video sẽ không có nhạc nền: {e:#}");
                p.music_pick = None;
            }
        }
    }

    async fn pick(&self, p: &Project) -> Result<Option<MusicPick>> {
        let sc = p.script.clone().unwrap_or_default();
        let set = p.music.as_deref().unwrap_or("").trim();
        if set == "off" {
            return Ok(None);
        }
        if let Some(t) = find(set) {
            ensure(&self.http, &self.data_dir, t).await?;
            return Ok(Some(free_pick(t, "Bạn tự chọn bài này", String::new())));
        }
        match self.cfg.video.music_mode() {
            "off" => Ok(None),
            "own" => self.pick_own(p, &sc).await,
            _ => self.pick_free(p, &sc).await.map(Some),
        }
    }

    /// Nhạc riêng của người dùng: 1 file, hoặc thư mục để AI chọn theo tên file
    async fn pick_own(&self, p: &Project, sc: &Script) -> Result<Option<MusicPick>> {
        let set = self.cfg.video.music.trim();
        if set.is_empty() {
            return Ok(None);
        }
        let path = PathBuf::from(set);
        let own = |f: &Path, why: &str, key: String| MusicPick {
            track: f.to_string_lossy().to_string(),
            title: stem(f),
            artist: String::new(),
            free: false,
            why: why.to_string(),
            key,
        };
        if path.is_file() {
            return Ok(Some(own(
                &path,
                "File bạn chọn trong Cài đặt",
                String::new(),
            )));
        }
        if !path.is_dir() {
            bail!("không thấy {set}");
        }
        let mut files = own_files(&path);
        if files.is_empty() {
            bail!("thư mục {set} không có file nhạc nào");
        }
        let key = script_key(set, sc);
        if let Some(old) = &p.music_pick {
            if old.key == key && Path::new(&old.track).is_file() {
                return Ok(Some(old.clone()));
            }
        }
        if files.len() == 1 {
            return Ok(Some(own(&files[0], "Bài duy nhất trong thư mục", key)));
        }
        // thư mục quá nhiều bài: lấy ngẫu nhiên 60 bài cho model nhỏ đọc nổi
        while files.len() > 60 {
            files.swap_remove(rand::random::<usize>() % files.len());
        }
        let list: Vec<(String, String)> = files
            .iter()
            .enumerate()
            .map(|(i, f)| (format!("f{}", i + 1), stem(f)))
            .collect();
        tracing::info!(
            "AI đang chọn nhạc trong thư mục của bạn ({} bài)",
            list.len()
        );
        let (i, why) = match self.ask_music(p, sc, &list).await {
            Ok(c) => (
                list.iter().position(|x| x.0 == c.ids[0]).unwrap_or(0),
                c.why,
            ),
            Err(e) => {
                tracing::warn!("AI chưa chọn được nhạc, lấy ngẫu nhiên: {e:#}");
                (
                    rand::random::<usize>() % files.len(),
                    "Chọn ngẫu nhiên (AI không trả lời)".to_string(),
                )
            }
        };
        Ok(Some(own(&files[i], &why, key)))
    }

    /// Kho nhạc miễn phí (CC0)
    async fn pick_free(&self, p: &Project, sc: &Script) -> Result<MusicPick> {
        let key = script_key("free", sc);
        if let Some(old) = &p.music_pick {
            if old.key == key {
                if let Some(t) = find(&old.track) {
                    if ensure(&self.http, &self.data_dir, t).await.is_ok() {
                        return Ok(old.clone());
                    }
                }
            }
        }
        // các video gần đây đã dùng bài nào thì tránh, cho kênh đỡ lặp
        let recent: Vec<String> = Project::list(&self.data_dir)
            .into_iter()
            .filter(|x| x.id != p.id)
            .filter_map(|x| x.music_pick)
            .filter(|m| m.free)
            .map(|m| m.track)
            .take(5)
            .collect();
        let list: Vec<(String, String)> = library()
            .iter()
            .filter(|t| !recent.contains(&t.id))
            .map(|t| {
                let when = MOODS.iter().find(|m| m.0 == t.mood).map_or("", |m| m.1);
                (t.id.clone(), format!("{}. Dùng cho: {when}", t.desc))
            })
            .collect();
        tracing::info!("AI đang chọn nhạc nền hợp nội dung");
        let c = match self.ask_music(p, sc, &list).await {
            Ok(c) => c,
            Err(e) => {
                let mood = guess_mood(&p.template, sc);
                tracing::warn!("AI chưa chọn được nhạc, chọn theo thể loại ({mood}): {e:#}");
                let of = |any: bool| -> Vec<String> {
                    library()
                        .iter()
                        .filter(|t| t.mood == mood && (any || !recent.contains(&t.id)))
                        .map(|t| t.id.clone())
                        .collect()
                };
                let mut ids = of(false);
                if ids.is_empty() {
                    ids = of(true);
                }
                let n = ids.len().max(1);
                ids.rotate_left(rand::random::<usize>() % n);
                Choice {
                    ids,
                    why: "Chọn theo thể loại video (AI không trả lời)".into(),
                }
            }
        };
        for (i, t) in c.ids.iter().filter_map(|id| find(id)).take(3).enumerate() {
            match ensure(&self.http, &self.data_dir, t).await {
                Ok(_) if i == 0 => return Ok(free_pick(t, &c.why, key)),
                Ok(_) => {
                    let why = "Bài thay thế (bài hợp nhất chưa tải được)";
                    return Ok(free_pick(t, why, String::new()));
                }
                Err(e) => tracing::warn!("{e:#}"),
            }
        }
        // mất mạng: dùng bài đã có sẵn trên máy, cùng nhóm nếu được
        let mood = c.ids.first().and_then(|id| find(id)).map(|t| &t.mood);
        let ready: Vec<&Track> = library()
            .iter()
            .filter(|t| have(&self.data_dir, t))
            .collect();
        let t = ready
            .iter()
            .find(|t| Some(&t.mood) == mood)
            .or(ready.first())
            .context("chưa tải được bài nào, kiểm tra mạng rồi dựng lại")?;
        Ok(free_pick(
            t,
            "Bài có sẵn trên máy (chưa tải được bài hợp nhất)",
            String::new(),
        ))
    }

    /// File nhạc để trộn, theo bài đã chọn
    pub(crate) fn music_bed(&self, p: &Project) -> Option<Bed> {
        let m = p.music_pick.as_ref()?;
        if !m.free {
            return Some(Bed {
                file: PathBuf::from(&m.track),
                gain: 1.0,
                start: 0.0,
            });
        }
        let t = find(&m.track)?;
        Some(Bed {
            file: free_path(&self.data_dir, t),
            gain: gain(t.lufs),
            start: t.start,
        })
    }
}

fn free_pick(t: &Track, why: &str, key: String) -> MusicPick {
    MusicPick {
        track: t.id.clone(),
        title: t.title.clone(),
        artist: t.artist.clone(),
        free: true,
        why: why.to_string(),
        key,
    }
}

fn gain(lufs: f32) -> f32 {
    10f32.powf((REF_LUFS - lufs) / 20.0).clamp(0.3, 4.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::Scene;
    use std::collections::HashSet;

    fn sc(texts: &[&str]) -> Script {
        Script {
            scenes: texts
                .iter()
                .map(|t| Scene {
                    narration: t.to_string(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn library_is_usable() {
        let l = library();
        let ids: HashSet<&str> = l.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids.len(), l.len(), "trùng mã");
        for t in l {
            assert!(MOODS.iter().any(|m| m.0 == t.mood), "{}", t.id);
            assert_eq!(t.sha256.len(), 64);
            assert!(t.id != "off" && !t.artist.is_empty() && !t.desc.is_empty());
        }
        // tránh 5 bài gần nhất thì nhóm nào cũng còn bài để chọn dự phòng
        for (m, _) in MOODS {
            assert!(l.iter().filter(|t| t.mood == m).count() >= 3, "{m}");
        }
    }

    #[test]
    fn url_escapes_special_names() {
        let mut t = library()[0].clone();
        t.path = "misc/I Guess What I'm.mp3".into();
        assert_eq!(
            t.url(),
            "https://archive.org/download/freepd/misc/I%20Guess%20What%20I%27m.mp3"
        );
    }

    #[test]
    fn same_story_keeps_track() {
        let a = script_key("free", &sc(&["hook A", "thân bài"]));
        assert_eq!(a, script_key("free", &sc(&["hook B", "thân bài"])));
        assert_ne!(a, script_key("free", &sc(&["hook A", "thân bài khác"])));
        assert_ne!(a, script_key("D:/nhac", &sc(&["hook A", "thân bài"])));
    }

    #[test]
    fn mood_without_ai() {
        let bad = sc(&["Hacker tấn công máy chủ", "mã độc lan khắp nơi"]);
        assert_eq!(guess_mood("it_tips", &bad), "tense");
        assert_eq!(guess_mood("it_news", &sc(&["Apple ra máy mới"])), "news");
    }

    #[test]
    fn loudness_is_evened_out() {
        assert!((gain(-14.0) - 1.0).abs() < 0.001);
        assert!((gain(-20.0) - 1.995).abs() < 0.01);
    }
}
