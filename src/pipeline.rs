//! Dây chuyền dựng video: kịch bản → giọng đọc → media nền → hình cảnh → phụ đề → ghép video.
use crate::ffmpeg::{write_image_list, Ff};
use crate::llm::Llm;
use crate::project::Project;
use crate::scene::{self, Look};
use crate::sfx::{self, Sfx};
use crate::stock::{Media, Pexels};
use crate::tts::{self, Word};
use crate::{script, Engine};
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const FPS: u32 = 30;
/// Đệm cuối video (giây)
const TAIL: f64 = 0.8;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_sentences_to_scenes() {
        let texts = vec![
            "Câu một. Câu hai.".to_string(),
            "Cảnh hai đây.".to_string(),
            "Hết.".to_string(),
        ];
        let w = |t: &str, a: f64| Word {
            text: t.into(),
            start: a,
            end: a + 1.0,
        };
        let sents = vec![
            w("Câu một.", 0.1),
            w("Câu hai.", 1.2),
            w("Cảnh hai đây.", 2.5),
            w("Hết.", 4.0),
        ];
        let st = scene_starts(&texts, &sents, 5.0);
        assert_eq!(st, vec![0.0, 2.5, 4.0]);
        assert_eq!(with_period("Xin chào"), "Xin chào.");
        assert_eq!(with_period("Đúng không?"), "Đúng không?");
    }
}

fn s<T: ToString>(x: T) -> String {
    x.to_string()
}

fn short_hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0u8]);
    }
    h.finalize()
        .iter()
        .take(6)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Một đoạn đã đọc: (file âm thanh, độ dài, mốc câu, mốc từ)
type VoicePart = (PathBuf, f64, Vec<Word>, Vec<Word>);

impl Engine {
    pub fn llm(&self) -> &Llm {
        &self.llm
    }

    /// Giọng mặc định cho video mới (luôn giọng nam):
    /// - bạn đã chọn giọng khác trong Cài đặt → dùng giọng đó;
    /// - có Google TTS key → Google Chirp3-HD (giọng nam Charon, tự nhiên nhất trong các giọng có sẵn);
    /// - không thì Edge NamMinh (tiếng Việt) / Andrew (tiếng Anh Mỹ).
    pub fn best_voice(&self, lang: &str) -> String {
        let google = !self.cfg.secrets.google_tts_key.trim().is_empty();
        if lang == "en" {
            return if google {
                "en-US-Chirp3-HD-Charon".into()
            } else {
                script::EN_MALE.into()
            };
        }
        let mine = self.cfg.voice.voice.trim();
        let chosen = !mine.is_empty()
            && mine != script::VI_MALE
            && (mine.starts_with("vi-") || mine.starts_with("bambu:") || mine.starts_with("el:"));
        if chosen {
            mine.to_string()
        } else if google {
            "vi-VN-Chirp3-HD-Charon".into()
        } else {
            script::VI_MALE.into()
        }
    }

    /// Tạo dự án mới và nhờ AI viết kịch bản
    pub async fn new_project(
        &self,
        topic: &str,
        template: &str,
        seconds: u32,
        voice: Option<String>,
        language: &str,
    ) -> Result<Project> {
        self.new_project_ex(topic, template, seconds, voice, language, None)
            .await
    }

    /// Như new_project, `extra` = dặn thêm cho AI viết kịch bản (vd tập mấy của loạt video)
    pub async fn new_project_ex(
        &self,
        topic: &str,
        template: &str,
        seconds: u32,
        voice: Option<String>,
        language: &str,
        extra: Option<&str>,
    ) -> Result<Project> {
        if topic.trim().is_empty() {
            bail!("Chưa nhập chủ đề");
        }
        script::template(template)?;
        if template == crate::listicle::TEMPLATE {
            return self.new_repo_list(topic, seconds, voice, language).await;
        }
        let mut p = Project::new(topic, template, seconds);
        let lang = if language == "en" { "en" } else { "vi" };
        p.language = lang.to_string();
        p.voice = Some(
            voice
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| self.best_voice(lang)),
        );
        tracing::info!("Đang viết kịch bản: {}", p.topic);
        let mut topic_ai = topic.to_string();
        if template == "ai_tool" {
            // dán link giới thiệu công cụ: đọc trang đó để AI có thông tin thật (tin hot thì đã kèm bài báo)
            let link = topic
                .split_whitespace()
                .find(|w| w.starts_with("http://") || w.starts_with("https://"));
            if let (Some(u), false) = (link, topic.contains("Nội dung bài báo:")) {
                let text = crate::sources::article_text(&self.http, u, 4000).await;
                if text.is_empty() {
                    tracing::warn!("Không đọc được nội dung ở {u}, AI chỉ dựa vào chủ đề bạn viết");
                } else {
                    topic_ai += &format!("\n\nNội dung bài báo:\n{text}");
                }
            }
            // để "Viết lại" vẫn có nguồn
            std::fs::create_dir_all(p.dir(&self.data_dir))?;
            std::fs::write(p.dir(&self.data_dir).join("topic_ai.txt"), &topic_ai)?;
        }
        if template == "repo_review" {
            let r = crate::repo::parse_repo(topic).context(
                "Thể loại review repo cần link GitHub, ví dụ https://github.com/owner/repo",
            )?;
            tracing::info!("Lấy thông tin repo {r}");
            let (info, raw, html) = crate::repo::fetch(&self.http, &r).await?;
            topic_ai = format!(
                "Review repo GitHub: {} (⭐ {} sao, ngôn ngữ {})\nLink: {}\nMô tả: {}\nTopics: {}\nGhi chú của người dùng: {}\n\nLỆNH THẬT trong README (cảnh terminal chỉ dùng các lệnh này):\n{}\n\nREADME (nguyên văn, có thể bị cắt — chỉ để tham khảo; lời đọc, tiêu đề, nhãn vẫn viết bằng ngôn ngữ của video; riêng focus là câu chép NGUYÊN VĂN từ README):\n{}",
                info.full_name,
                info.stars,
                info.language,
                info.url,
                info.description,
                info.topics.join(", "),
                topic.trim(),
                crate::repo::readme_commands(&raw).into_iter().take(8).collect::<Vec<_>>().join("\n"),
                crate::sources::truncate(&crate::repo::readme_digest(&raw), 5000)
            );
            std::fs::create_dir_all(p.dir(&self.data_dir))?;
            std::fs::write(p.dir(&self.data_dir).join("readme.src.html"), html)?;
            std::fs::write(p.dir(&self.data_dir).join("readme.src.md"), &raw)?;
            p.repo = Some(info);
            // lưu ngữ cảnh đầy đủ để "Viết lại" vẫn có README
            std::fs::write(p.dir(&self.data_dir).join("topic_ai.txt"), &topic_ai)?;
        }
        if let Some(x) = extra.filter(|x| !x.trim().is_empty()) {
            topic_ai += &format!("\n\n{x}");
            // để "Viết lại" vẫn nhớ
            std::fs::create_dir_all(p.dir(&self.data_dir))?;
            std::fs::write(p.dir(&self.data_dir).join("series_ctx.txt"), x)?;
        }
        let (sc, provider) = script::write(
            &self.llm, &self.cfg, template, &topic_ai, seconds, None, lang,
        )
        .await?;
        tracing::info!(
            "Kịch bản xong ({provider}): {} cảnh, {} từ",
            sc.scenes.len(),
            sc.word_count()
        );
        let mut sc = sc;
        if let Ok(raw) = std::fs::read_to_string(p.dir(&self.data_dir).join("readme.src.md")) {
            crate::repo::fill_focus(&mut sc, &raw);
            crate::repo::fix_commands(&mut sc, &raw);
        }
        p.script = Some(sc);
        p.provider = provider;
        p.status = "ready".into();
        p.save(&self.data_dir)?;
        Ok(p)
    }

    /// Viết lại kịch bản theo góp ý
    pub async fn rewrite(&self, id: &str, note: &str) -> Result<Project> {
        let mut p = Project::load(&self.data_dir, id)?;
        if p.template == crate::listicle::TEMPLATE {
            return self.rewrite_repo_list(id, note).await;
        }
        let old = p.script.clone().unwrap_or_default();
        tracing::info!("Đang viết lại kịch bản: {}", p.topic);
        let mut topic_ai = std::fs::read_to_string(p.dir(&self.data_dir).join("topic_ai.txt"))
            .unwrap_or_else(|_| p.topic.clone());
        if let Ok(x) = std::fs::read_to_string(p.dir(&self.data_dir).join("series_ctx.txt")) {
            topic_ai += &format!("\n\n{x}");
        }
        let (mut sc, provider) = script::write(
            &self.llm,
            &self.cfg,
            &p.template,
            &topic_ai,
            p.seconds,
            Some((&old, note)),
            &p.language,
        )
        .await?;
        // review repo: đoạn khoanh và lệnh cài phải có thật trong README (như khi tạo mới)
        if let Ok(raw) = std::fs::read_to_string(p.dir(&self.data_dir).join("readme.src.md")) {
            crate::repo::fill_focus(&mut sc, &raw);
            crate::repo::fix_commands(&mut sc, &raw);
        }
        p.script = Some(sc);
        p.provider = provider;
        p.status = "ready".into();
        p.save(&self.data_dir)?;
        Ok(p)
    }

    /// Dựng video cho dự án. Lỗi thì ghi vào dự án rồi trả lỗi.
    pub async fn render(&self, id: &str) -> Result<Project> {
        let mut p = Project::load(&self.data_dir, id)?;
        p.status = "rendering".into();
        p.error = None;
        p.save(&self.data_dir)?;
        let sc = p
            .script
            .clone()
            .context("Dự án chưa có kịch bản")?
            .with_hook(p.hook);
        self.choose_music(&mut p).await;
        match self.render_inner(&p, sc, "video.mp4", true).await {
            Ok((total, _)) => {
                p.video = Some(
                    p.dir(&self.data_dir)
                        .join("video.mp4")
                        .to_string_lossy()
                        .to_string(),
                );
                p.duration = total;
                p.credits = std::fs::read_to_string(p.dir(&self.data_dir).join("credits.json"))
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default();
                p.status = "done".into();
                p.save(&self.data_dir)?;
                // ảnh bìa để đăng (lỗi thì bỏ qua, lúc đăng sẽ tạo lại)
                let _ = std::fs::remove_file(p.dir(&self.data_dir).join("thumb.jpg"));
                if let Err(e) = self.make_thumbnail(&p.id).await {
                    tracing::warn!("Không tạo được ảnh bìa: {e:#}");
                }
                Ok(p)
            }
            Err(e) => {
                p.status = "error".into();
                p.error = Some(format!("{e:#}"));
                p.save(&self.data_dir)?;
                Err(e)
            }
        }
    }

    /// Dựng 3 bản chỉ khác hook (A câu thoại, B khoảnh khắc, C vấn đề) + video ghép 3 đoạn hook để so sánh
    pub async fn render_ab(&self, id: &str) -> Result<Project> {
        let mut p = Project::load(&self.data_dir, id)?;
        let base = p.script.clone().context("Dự án chưa có kịch bản")?;
        if base.hooks.len() < 2 {
            bail!("Kịch bản chưa có đủ hook A/B/C (bấm \"Viết lại bằng AI\" để AI viết thêm hook)");
        }
        p.status = "rendering".into();
        p.error = None;
        p.save(&self.data_dir)?;
        // 3 bản dùng chung 1 bài nhạc, chỉ khác hook
        self.choose_music(&mut p).await;
        let res: Result<()> = async {
            let mut variants = vec![];
            let mut failed: Vec<String> = vec![];
            for (k, h) in base.hooks.iter().enumerate() {
                let label = ["A", "B", "C"][k.min(2)];
                tracing::info!(
                    "Dựng bản {label} ({})",
                    script::hook_label(&h.style, &p.language)
                );
                let name = format!("video-{}.mp4", label.to_lowercase());
                let (total, hook_end) = match self
                    .render_inner(&p, base.with_hook(k), &name, k == p.hook)
                    .await
                {
                    Ok(x) => x,
                    Err(e) => {
                        // 1 bản lỗi (thường do giọng đọc) thì giữ các bản khác
                        tracing::warn!("Bản {label} lỗi: {e:#}");
                        failed.push(format!("Bản {label}: {e:#}"));
                        continue;
                    }
                };
                variants.push(crate::project::Variant {
                    label: label.into(),
                    style: h.style.clone(),
                    video: p
                        .dir(&self.data_dir)
                        .join(&name)
                        .to_string_lossy()
                        .to_string(),
                    hook_end,
                    duration: total,
                });
            }
            let dir = p.dir(&self.data_dir);
            if variants.is_empty() {
                bail!("{}", failed.join("; "));
            }
            let main_label = ["A", "B", "C"][p.hook.min(2)];
            let main = variants
                .iter()
                .find(|v| v.label == main_label)
                .or(variants.first())
                .context("không có bản nào")?
                .clone();
            std::fs::copy(&main.video, dir.join("video.mp4"))?;
            p.video = Some(dir.join("video.mp4").to_string_lossy().to_string());
            p.duration = main.duration;
            tracing::info!("Ghép video so sánh 3 hook");
            let ff =
                crate::ffmpeg::ensure(&self.cfg.tools.ffmpeg, &self.data_dir, &self.http).await?;
            let reel = dir.join("hooks-abc.mp4");
            hooks_reel(
                &ff,
                &variants,
                &p.language,
                &self.cfg.video.accent,
                &dir.join("work"),
                &reel,
            )
            .await?;
            p.hooks_reel = Some(reel.to_string_lossy().to_string());
            p.variants = variants;
            if !failed.is_empty() {
                p.error = Some(format!(
                    "Một số bản chưa dựng được (bấm dựng lại sau ít phút): {}",
                    failed.join("; ")
                ));
            }
            Ok(())
        }
        .await;
        match res {
            Ok(()) => {
                p.status = "done".into();
                p.save(&self.data_dir)?;
                Ok(p)
            }
            Err(e) => {
                p.status = "error".into();
                p.error = Some(format!("{e:#}"));
                p.save(&self.data_dir)?;
                Err(e)
            }
        }
    }

    /// Đọc cả video bằng 1 giọng: (hook, phần còn lại nếu có)
    async fn voice_all(
        &self,
        work: &Path,
        v: &crate::config::VoiceCfg,
        texts: &[String],
    ) -> Result<(VoicePart, Option<VoicePart>)> {
        let hook = self.voice_part(work, v, &texts[..1]).await?;
        let body = if texts.len() > 1 {
            Some(self.voice_part(work, v, &texts[1..]).await?)
        } else {
            None
        };
        Ok((hook, body))
    }

    /// Đọc 1 đoạn kịch bản (nhiều cảnh), có lưu cache theo nội dung + giọng. Trả về (file, độ dài, mốc câu)
    async fn voice_part(
        &self,
        work: &Path,
        v: &crate::config::VoiceCfg,
        texts: &[String],
    ) -> Result<VoicePart> {
        let full = texts.join(" ");
        let key = short_hash(&[&v.voice, &v.rate, &v.pitch, &full]);
        let sj = work.join(format!("voice-{key}.json"));
        // cache: {"ext": "mp3", "duration": 12.3, "sentences": [...], "words": [...] (chỉ giọng Bambu)}
        let cached: Option<(String, f64, Vec<Word>, Vec<Word>)> = std::fs::read_to_string(&sj)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| {
                Some((
                    v["ext"].as_str()?.to_string(),
                    v["duration"].as_f64()?,
                    serde_json::from_value(v["sentences"].clone()).ok()?,
                    serde_json::from_value(v["words"].clone()).unwrap_or_default(),
                ))
            })
            .filter(|(ext, _, _, _)| work.join(format!("voice-{key}.{ext}")).exists());
        let (audio_path, audio_dur, sentences, words) = match cached {
            Some((ext, d, ss, ws)) => (work.join(format!("voice-{key}.{ext}")), d, ss, ws),
            None => {
                let bambu = crate::bambu::is_bambu_voice(&v.voice);
                let sp = if bambu {
                    crate::bambu::speak(&self.http, texts, &v.voice, &v.rate).await?
                } else if crate::google_tts::is_google_voice(&v.voice)
                    || crate::eleven::is_eleven_voice(&v.voice)
                    || crate::systts::is_sys_voice(&v.voice)
                {
                    tts::speak_any(
                        &self.http,
                        &tts::Keys::from(&self.cfg),
                        &full,
                        &v.voice,
                        &v.rate,
                        &v.pitch,
                    )
                    .await?
                } else {
                    tts::speak_scenes(texts, &v.voice, &v.rate, &v.pitch).await?
                };
                // giọng Bambu biết độ dài từng vế nên mốc từ của nó sát hơn cách chia đều cả câu
                let words = if bambu { sp.words } else { vec![] };
                let sents = if sp.sentences.is_empty() {
                    tts::estimate_words(&full, sp.duration)
                } else {
                    sp.sentences
                };
                let path = work.join(format!("voice-{key}.{}", sp.ext));
                std::fs::write(&path, &sp.audio)?;
                std::fs::write(
                    &sj,
                    serde_json::to_string(
                        &serde_json::json!({"ext": sp.ext, "duration": sp.duration, "sentences": sents, "words": words}),
                    )?,
                )?;
                (path, sp.duration, sents, words)
            }
        };
        // phụ đề khớp từng chữ: nghe lại giọng đọc bằng TinyASR (1 lần, lưu vào cache)
        let words = if self.cfg.voice.asr_align {
            match std::fs::read_to_string(work.join(format!("voice-{key}.asr.json")))
                .ok()
                .and_then(|s| serde_json::from_str::<Vec<Word>>(&s).ok())
            {
                Some(ws) => ws,
                None => match self
                    .asr_words(&audio_path, &v.voice, &full, audio_dur)
                    .await
                {
                    Ok(Some(ws)) => {
                        let _ = std::fs::write(
                            work.join(format!("voice-{key}.asr.json")),
                            serde_json::to_string(&ws).unwrap_or_default(),
                        );
                        ws
                    }
                    Ok(None) => {
                        tracing::warn!("TinyASR: nghe lại không khớp kịch bản, giữ mốc phụ đề cũ");
                        words
                    }
                    Err(e) => {
                        tracing::warn!("TinyASR lỗi, giữ mốc phụ đề cũ: {e:#}");
                        words
                    }
                },
            }
        } else {
            words
        };
        Ok((audio_path, audio_dur, sentences, words))
    }

    /// Nghe lại file giọng đọc, khớp với chữ kịch bản → mốc từng chữ (None nếu khớp kém)
    async fn asr_words(
        &self,
        audio: &Path,
        voice: &str,
        text: &str,
        duration: f64,
    ) -> Result<Option<Vec<Word>>> {
        let ff = crate::ffmpeg::ensure(&self.cfg.tools.ffmpeg, &self.data_dir, &self.http).await?;
        let lang = crate::asr::lang_of(voice, text);
        let t = std::time::Instant::now();
        let heard = crate::asr::transcribe(&self.http, &self.data_dir, &ff, audio, lang).await?;
        let out = crate::asr::align(text, &heard, duration);
        if out.is_some() {
            tracing::info!(
                "TinyASR: căn phụ đề {} chữ theo giọng thật ({:.1}s)",
                heard.len(),
                t.elapsed().as_secs_f64()
            );
        }
        Ok(out)
    }

    /// Dựng 1 video từ kịch bản `sc` ra file `out_name` trong thư mục dự án.
    /// Trả về (tổng thời lượng, thời điểm hết cảnh mở đầu).
    async fn render_inner(
        &self,
        p: &Project,
        sc: script::Script,
        out_name: &str,
        extras: bool,
    ) -> Result<(f64, f64)> {
        if sc.scenes.is_empty() {
            bail!("Kịch bản không có cảnh nào");
        }
        let ff = crate::ffmpeg::ensure(&self.cfg.tools.ffmpeg, &self.data_dir, &self.http).await?;
        let dir = p.dir(&self.data_dir);
        let mut sc = sc;
        if let Ok(raw) = std::fs::read_to_string(dir.join("readme.src.md")) {
            crate::repo::fill_focus(&mut sc, &raw);
        }
        let work = dir.join("work");
        std::fs::create_dir_all(&work)?;
        // xoá hình cũ (giữ cache giọng đọc và media)
        for e in std::fs::read_dir(&work)?.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("ov-") || n.starts_with("sub-") || n.starts_with("seg-") {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let n = sc.scenes.len();
        let mut vcfg = self.cfg.voice.clone();
        if let Some(pv) = p.voice.as_ref().filter(|x| !x.trim().is_empty()) {
            vcfg.voice = pv.clone();
        }

        // 1. Giọng đọc: đọc cả kịch bản trong 1 lần gọi, rồi dùng mốc câu để cắt cảnh
        tracing::info!("Tạo giọng đọc ({} cảnh)", n);
        let texts: Vec<String> = sc
            .scenes
            .iter()
            .map(|x| with_period(&x.narration))
            .collect();
        // đọc hook riêng, phần sau riêng: các bản thử hook A/B/C dùng chung phần sau đã lưu
        let mut read = self.voice_all(&work, &vcfg, &texts).await;
        let failed = read.as_ref().err().map(|e| format!("{e:#}"));
        if let (Some(e), Some(fb)) = (
            failed,
            tts::fallback_voice(&vcfg.voice, crate::bambu::installed()),
        ) {
            // đổi giọng cho cả video, không để nửa video giọng này nửa giọng kia
            tracing::warn!(
                "Giọng {} đang bị máy chủ Microsoft ngắt ({e}). Đọc cả video bằng giọng dự phòng {fb}",
                vcfg.voice
            );
            vcfg.voice = fb.into();
            read = self.voice_all(&work, &vcfg, &texts).await;
        }
        let ((hp, hd, hs, mut words), body) = read?;
        let mut voice_parts = vec![hp];
        let mut sentences = hs;
        let mut audio_dur = hd;
        if let Some((bp, bd, bs, bw)) = body {
            voice_parts.push(bp);
            let shift = |w: Word| Word {
                text: w.text,
                start: w.start + hd,
                end: w.end + hd,
            };
            sentences.extend(bs.into_iter().map(shift));
            words.extend(bw.into_iter().map(shift));
            audio_dur += bd;
        }
        let starts = scene_starts(&texts, &sentences, audio_dur);
        let mut cuts: Vec<f64> = vec![0.0];
        for st in starts.iter().skip(1) {
            // cắt cảnh sớm hơn câu mới một chút cho khớp nhịp
            let prev = *cuts.last().unwrap();
            cuts.push((st - 0.12).max(prev + 0.6));
        }
        cuts.push((audio_dur + TAIL).max(cuts.last().unwrap() + 1.0));
        let durs: Vec<f64> = cuts.windows(2).map(|w| w[1] - w[0]).collect();
        if words.is_empty() {
            words = sentences
                .iter()
                .flat_map(|s| tts::spread(&s.text, s.start, s.end))
                .collect();
        }
        let total: f64 = durs.iter().sum();

        // 2. Ảnh / video THẬT cho cảnh minh hoạ: Pexels nếu có key (hook / stock ưu tiên video), không thì
        //    (hoặc Pexels không có) ảnh thật miễn phí từ Wikipedia / Openverse, kèm ghi công tác giả
        let mut media: Vec<Option<Media>> = vec![None; n];
        let mut credits: Vec<String> = vec![];
        let key = self.cfg.secrets.pexels_api_key.trim().to_string();
        // công cụ AI: các cảnh này dựng bằng cửa sổ demo, không dùng nền ảnh
        let tool_tpl = p.template == "ai_tool";
        if self.cfg.stock.enabled {
            let px = Pexels {
                http: &self.http,
                key: &key,
            };
            let cache_path = work.join("media2.json");
            let mut cache: HashMap<String, (String, String)> = std::fs::read_to_string(&cache_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            let mut used: HashSet<u64> = HashSet::new();
            let mut used_urls: HashSet<String> = HashSet::new();
            for (i, scn) in sc.scenes.iter().enumerate() {
                let kw_owned = scn.keywords.replace('_', " ");
                let kw = kw_owned.trim();
                if kw.is_empty()
                    || tool_tpl
                    || !matches!(
                        scn.kind.as_str(),
                        "hook" | "stock" | "bullets" | "diagram" | "compare"
                    )
                {
                    continue;
                }
                let as_media = |path: PathBuf| {
                    if path.extension().is_some_and(|e| e == "mp4") {
                        Media::Video(path)
                    } else {
                        Media::Image(path)
                    }
                };
                if let Some((path, credit)) = cache
                    .get(kw)
                    .cloned()
                    .filter(|(p, _)| std::path::Path::new(p).exists())
                {
                    media[i] = Some(as_media(PathBuf::from(path)));
                    if !credit.is_empty() {
                        credits.push(credit);
                    }
                    continue;
                }
                let mut got: Option<(Media, String)> = None;
                if !key.is_empty() {
                    tracing::info!("Tìm video / ảnh nền (Pexels): {kw}");
                    let video = self.cfg.stock.prefer_video
                        && matches!(scn.kind.as_str(), "hook" | "stock");
                    match px.fetch(kw, video, &work, &mut used).await {
                        Ok(Some(m)) => got = Some((m, String::new())),
                        Ok(None) => tracing::warn!("Pexels: không có kết quả cho \"{kw}\""),
                        Err(e) => tracing::warn!("Pexels lỗi: {e:#}"),
                    }
                }
                if got.is_none() {
                    tracing::info!("Tìm ảnh thật: {kw}");
                    if let Some(f) = crate::images::find(
                        &self.http,
                        kw,
                        &work,
                        &format!("real-{i:02}"),
                        &mut used_urls,
                    )
                    .await
                    {
                        got = Some((Media::Image(f.path), f.credit));
                    } else {
                        tracing::warn!("Không tìm được ảnh thật cho \"{kw}\"");
                    }
                }
                if let Some((m, credit)) = got {
                    let path = match &m {
                        Media::Video(p) | Media::Image(p) => p.clone(),
                    };
                    cache.insert(
                        kw.to_string(),
                        (path.to_string_lossy().to_string(), credit.clone()),
                    );
                    if !credit.is_empty() {
                        credits.push(credit);
                    }
                    media[i] = Some(m);
                }
            }
            let _ = std::fs::write(&cache_path, serde_json::to_string_pretty(&cache)?);
        }
        credits.dedup();
        let _ = std::fs::write(
            dir.join("credits.json"),
            serde_json::to_string_pretty(&credits)?,
        );

        // 3. Hình từng cảnh → đoạn video
        let look = Look {
            accent: self.cfg.video.accent.clone(),
            bg_from: self.cfg.video.bg_from.clone(),
            bg_to: self.cfg.video.bg_to.clone(),
            highlight: self.cfg.video.sub_highlight.clone(),
            handle: self.cfg.channel.handle.clone(),
            channel: self.cfg.channel.name.clone(),
            paper: script::template(&p.template)
                .map(|t| t.theme == "paper")
                .unwrap_or(false)
                || self.cfg.video.theme == "light",
        };
        let look = if look.paper {
            Look {
                // nền sáng kiểu biên tập: đỏ đô; người que: tím
                accent: if self.cfg.video.theme == "light" {
                    "#a8323e".into()
                } else {
                    "#7c3aed".into()
                },
                ..look
            }
        } else {
            Look {
                accent: scene::readable_accent(&look.accent, &look.bg_from),
                ..look
            }
        };
        // icon minh hoạ (logo công nghệ / biểu tượng)
        let names: Vec<String> = sc.scenes.iter().flat_map(|x| x.icons.clone()).collect();
        if !names.is_empty() {
            tracing::info!("Tải icon minh hoạ ({})", names.len());
        }
        let icons = crate::icons::fetch_all(&self.http, &names, &self.data_dir.join("icons")).await;
        let mut events: Vec<(f64, Sfx)> = vec![(0.0, Sfx::Boom)];
        let bg = work.join("bg.png");
        scene::render_png(&scene::background_svg(&look), scene::W, scene::H, &bg)?;
        // review repo: phụ đề kiểu ô màu, đặt thấp hơn
        let repo_style = p.template == "repo_review";
        let mut seg_files: Vec<PathBuf> = vec![];
        let mut toon_scenes: Vec<serde_json::Value> = vec![];
        let mut repo_scenes: Vec<serde_json::Value> = vec![];
        // công cụ AI mới: mọi cảnh dựng bằng trang demo.html cho cùng một kiểu nền sáng
        let tool_style = p.template == "ai_tool";
        let mut demo_scenes: Vec<serde_json::Value> = vec![];
        // dạng biên tập (Top N repo) + cảnh kiểu Manim: dựng bằng trang list.html
        let mut list_scenes: Vec<serde_json::Value> = vec![];
        let list_repos: Vec<crate::listicle::ListRepo> =
            std::fs::read_to_string(dir.join("list.json"))
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
        let (mut use_no, mut seen_card, mut card_no) = (0, false, 0usize);
        for (i, scn) in sc.scenes.iter().enumerate() {
            tracing::info!("Dựng cảnh {}/{n} ({})", i + 1, scn.kind);
            let d = durs[i];
            let start = cuts[i];
            // cảnh (trừ cảnh cuối) dài thêm XF giây để chồng lên cảnh sau khi chuyển cảnh
            let extra = if i + 1 < n { XF } else { 0.0 };
            let seg = work.join(format!("seg-{i:02}.mp4"));
            if i > 0 {
                events.push(((start - 0.08).max(0.0), Sfx::Whoosh));
            }
            if scn.kind == "outro" {
                events.push((start + 0.15, Sfx::Ding));
            }
            // cảnh HyperFrames: dựng thẳng bằng block của HyperFrames; lỗi thì dựng dạng gạch đầu dòng cho video vẫn ra
            let mut fallback: Option<script::Scene> = None;
            if scn.kind == "hf" && self.cfg.video.hyperframes {
                events.push((start + 0.3, Sfx::Pop));
                let browser = crate::toon::find_browser(&self.cfg.tools.browser);
                let r = match &browser {
                    Some(b) => {
                        crate::hf::render_block(
                            &self.http,
                            &self.data_dir,
                            &ff,
                            b,
                            &scn.setting,
                            &scn.text,
                            &scn.items,
                            &p.language,
                            d + extra,
                            &seg,
                        )
                        .await
                    }
                    None => Err(anyhow::anyhow!("cần Chrome hoặc Edge")),
                };
                match r {
                    Ok(()) => {
                        seg_files.push(seg);
                        continue;
                    }
                    Err(e) => {
                        tracing::warn!("Cảnh HyperFrames lỗi, dựng dạng gạch đầu dòng: {e:#}");
                        let mut f = scn.clone();
                        f.kind = "bullets".into();
                        f.items = scn
                            .items
                            .iter()
                            .skip(1)
                            .map(|x| x.split('|').next().unwrap_or("").trim().to_string())
                            .filter(|x| !x.is_empty())
                            .take(4)
                            .collect();
                        if f.text.trim().is_empty() {
                            f.text = scn.items.first().cloned().unwrap_or_default();
                        }
                        fallback = Some(f);
                    }
                }
            }
            if scn.kind == "hf" && fallback.is_none() && !self.cfg.video.hyperframes {
                let mut f = scn.clone();
                f.kind = "bullets".into();
                f.items = scn
                    .items
                    .iter()
                    .skip(1)
                    .map(|x| x.split('|').next().unwrap_or("").trim().to_string())
                    .filter(|x| !x.is_empty())
                    .take(4)
                    .collect();
                fallback = Some(f);
            }
            let scn = fallback.as_ref().unwrap_or(scn);
            // đồ thị / biến hình: Manim thật; lỗi (chưa cài được, Mac thiếu cairo…) thì dùng bản mô phỏng trong list.html
            if matches!(scn.kind.as_str(), "graph" | "morph") && self.cfg.video.manim {
                match crate::manim::render_scene(
                    &self.http,
                    &self.data_dir,
                    &ff,
                    &scn.kind,
                    &scn.text,
                    &scn.items,
                    &scn.setting,
                    d + extra,
                    &seg,
                )
                .await
                {
                    Ok(()) => {
                        if scn.kind == "morph" {
                            let gap = (d - 1.2).max(0.9) / scn.items.len().max(1) as f64;
                            for k in 0..scn.items.len().min(4) {
                                events.push((start + 0.3 + k as f64 * gap, Sfx::Pop));
                            }
                        }
                        seg_files.push(seg);
                        continue;
                    }
                    Err(e) => tracing::warn!("Manim lỗi, dùng bản mô phỏng: {e:#}"),
                }
            }
            if is_list_kind(&scn.kind) {
                let n = list_repos
                    .iter()
                    .position(|r| r.full == scn.focus)
                    .map(|k| k as i64)
                    .unwrap_or(-1);
                let enter =
                    scn.kind == "list_item" && (i == 0 || sc.scenes[i - 1].focus != scn.focus);
                let pops = |events: &mut Vec<(f64, Sfx)>, first: f64, gap: f64, count: usize| {
                    for k in 0..count {
                        events.push((start + first + k as f64 * gap, Sfx::Pop));
                    }
                };
                match (scn.kind.as_str(), scn.setting.as_str()) {
                    ("list_intro", _) => pops(&mut events, 0.45, 0.12, list_repos.len()),
                    ("list_outro", _) => pops(&mut events, 0.35, 0.11, list_repos.len()),
                    ("list_item", "check") => pops(&mut events, 0.35, 0.32, scn.items.len().min(4)),
                    ("list_item", "terminal" | "code") => events.push((start + 0.45, Sfx::Click)),
                    ("list_item", "card" | "stars") => pops(&mut events, 0.15, 0.0, 1),
                    ("morph", _) => pops(
                        &mut events,
                        0.5,
                        (d - 0.6).max(0.9) / scn.items.len().max(1) as f64,
                        scn.items.len().min(4),
                    ),
                    _ => {}
                }
                let ext = match scn.lang.as_str() {
                    "javascript" | "js" => "js",
                    "typescript" | "ts" | "tsx" | "jsx" => "tsx",
                    "python" | "py" => "py",
                    "rust" | "rs" => "rs",
                    "go" => "go",
                    "html" => "html",
                    _ => "txt",
                };
                list_scenes.push(serde_json::json!({
                    "idx": i, "kind": scn.kind, "frames": ((d + extra) * FPS as f64).ceil() as u64, "dur": d + extra,
                    "n": n, "enter": enter, "widget": scn.setting, "widget_arg": scn.setting, "text": scn.text, "items": scn.items,
                    "code": scn.code, "tag": scn.keywords, "file": format!("example.{ext}"),
                }));
                seg_files.push(seg);
                continue;
            }
            if scn.kind == "demo"
                || (tool_style
                    && matches!(
                        scn.kind.as_str(),
                        "bullets" | "diagram" | "compare" | "ask" | "outro" | "stock" | "hook"
                    ))
            {
                let at = demo_times(scn, d, i == 0);
                if scn.kind == "ask" {
                    events.push((start + 0.1, Sfx::Pop));
                }
                let sound = if scn.kind == "demo" && scn.setting != "chat" {
                    Sfx::Click
                } else {
                    Sfx::Pop
                };
                events.extend(at.iter().map(|t| (start + t, sound)));
                let ic: Vec<Option<String>> = scn
                    .icons
                    .iter()
                    .map(|nm| icons.get(&crate::icons::norm(nm)).cloned())
                    .collect();
                demo_scenes.push(serde_json::json!({
                    "idx": i, "kind": scn.kind, "frames": ((d + extra) * FPS as f64).ceil() as u64, "dur": d + extra,
                    "text": scn.text, "items": scn.items, "focus": scn.focus, "screen": scn.setting, "icons": ic, "at": at, "first": i == 0,
                }));
                seg_files.push(seg);
                continue;
            }
            if matches!(
                scn.kind.as_str(),
                "repo_intro" | "readme" | "usecase" | "ask"
            ) || (repo_style && scn.kind == "outro")
            {
                // cảnh review repo: dựng sau bằng trình duyệt (trang repo.html)
                if scn.kind == "usecase" {
                    use_no += 1;
                }
                let chip_start = if scn.kind == "readme" { 1.1 } else { 0.7 };
                let gap = if scn.kind == "readme" { 0.3 } else { 0.18 };
                if scn.kind != "usecase" {
                    for k in 0..scn.items.len().min(6) {
                        events.push((start + chip_start + k as f64 * gap, Sfx::Pop));
                    }
                }
                if scn.kind == "ask" {
                    events.push((start + 0.25, Sfx::Pop));
                }
                let first_card = scn.kind == "readme" && !seen_card;
                if scn.kind == "readme" {
                    seen_card = true;
                    card_no += 1;
                }
                repo_scenes.push(serde_json::json!({
                    "idx": i, "kind": scn.kind, "frames": ((d + extra) * FPS as f64).ceil() as u64, "dur": d + extra,
                    "text": scn.text, "items": scn.items, "tone": scn.tone, "focus": scn.focus, "use_no": use_no, "first_card": first_card, "card_no": card_no,
                }));
                seg_files.push(seg);
                continue;
            }
            if scn.kind == "toon" {
                // cảnh 3D: gom lại, dựng một lần bằng trình duyệt
                if scn.actors.iter().any(|a| !a.say.trim().is_empty()) {
                    events.push((start + 0.4, Sfx::Pop));
                }
                let props: Vec<String> = scn
                    .icons
                    .iter()
                    .filter_map(|nm| icons.get(&crate::icons::norm(nm)).cloned())
                    .collect();
                let tag = if i == 0 && !scn.text.is_empty() {
                    sc.hashtags
                        .first()
                        .map(|h| h.trim_start_matches('#').to_string())
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                toon_scenes.push(serde_json::json!({
                    "idx": i, "frames": ((d + extra) * FPS as f64).ceil() as u64, "dur": d + extra, "seed": i * 7 + 3,
                    "setting": scn.setting, "camera": scn.camera, "text": scn.text, "tag": tag,
                    "actors": scn.actors, "props": props, "items": scn.items, "bubble_at": 0.4,
                }));
                seg_files.push(seg);
                continue;
            }
            // có ảnh thật làm nền (đã phủ tối): chữ sáng như nền tối, kể cả giao diện sáng
            let dark_look;
            let lk = if media[i].is_some() && look.paper {
                dark_look = Look {
                    paper: false,
                    accent: scene::readable_accent(&self.cfg.video.accent, "#000000"),
                    ..look.clone()
                };
                &dark_look
            } else {
                &look
            };
            let sf = scene::overlay_frames(scn, lk, media[i].is_some(), d, &work, i, &icons)?;
            let list = work.join(format!("ov-{i:02}.txt"));
            write_image_list(&list, &sf.frames)?;
            events.extend(sf.events.into_iter().map(|(t, e)| (start + t, e)));
            ff.run(&segment_args(
                &bg,
                media[i].as_ref(),
                &list,
                d + extra,
                &seg,
                i,
                matches!(scn.kind.as_str(), "bullets" | "diagram" | "compare"),
            ))
            .await?;
            seg_files.push(seg);
        }
        if !list_scenes.is_empty() {
            let browser = crate::toon::find_browser(&self.cfg.tools.browser).context(
                "Dạng này dựng bằng trình duyệt Chrome hoặc Edge (Windows có sẵn Edge). Cài Chrome/Edge hoặc chọn đường dẫn trong Cài đặt",
            )?;
            for r in &list_repos {
                if !r.og.is_empty() {
                    let _ = std::fs::copy(dir.join(&r.og), work.join(&r.og));
                }
            }
            let tpl_light = script::template(&p.template)
                .map(|t| t.theme == "light")
                .unwrap_or(false);
            let theme = match self.cfg.video.theme.as_str() {
                "light" => "light",
                "dark" => "dark",
                _ if tpl_light => "light",
                _ => "dark",
            };
            let spec = serde_json::json!({
                "page": "list.html", "fps": FPS, "lang": p.language, "handle": look.handle, "theme": theme,
                "accent": if theme == "dark" { serde_json::json!(look.accent) } else { serde_json::Value::Null },
                "repos": crate::listicle::spec_repos(&list_repos), "scenes": list_scenes,
            });
            crate::toon::render_frames(&browser, &spec, &work).await?;
            for ls in &list_scenes {
                let i = ls["idx"].as_u64().unwrap_or(0) as usize;
                crate::toon::encode_scene(&ff, &work, i, &seg_files[i]).await?;
            }
        }
        if !demo_scenes.is_empty() {
            let browser = crate::toon::find_browser(&self.cfg.tools.browser).context(
                "Cảnh demo cần trình duyệt Chrome hoặc Edge (Windows có sẵn Edge). Cài Chrome/Edge hoặc chọn đường dẫn trong Cài đặt",
            )?;
            let tag = sc
                .hashtags
                .first()
                .map(|h| h.trim_start_matches('#').to_string())
                .unwrap_or_default();
            let spec = serde_json::json!({"page": "demo.html", "fps": FPS, "lang": p.language, "handle": look.handle, "tag": tag, "scenes": demo_scenes});
            crate::toon::render_frames(&browser, &spec, &work).await?;
            for ds in &demo_scenes {
                let i = ds["idx"].as_u64().unwrap_or(0) as usize;
                crate::toon::encode_scene(&ff, &work, i, &seg_files[i]).await?;
            }
        }
        if !repo_scenes.is_empty() {
            let browser = crate::toon::find_browser(&self.cfg.tools.browser).context(
                "Dạng review repo cần trình duyệt Chrome hoặc Edge (Windows có sẵn Edge)",
            )?;
            let info = p.repo.clone().unwrap_or_default();
            let html = std::fs::read_to_string(dir.join("readme.src.html")).unwrap_or_default();
            let focus: Vec<String> = repo_scenes
                .iter()
                .map(|v| v["focus"].as_str().unwrap_or("").to_string())
                .collect();
            let mut readme = serde_json::Value::Null;
            if !html.is_empty() {
                tracing::info!("Chụp README {}", info.full_name);
                let (tiles, h, rects, images) =
                    crate::repo::shoot(&browser, &work, &info.full_name, &html, &focus).await?;
                for (k, v) in repo_scenes.iter_mut().enumerate() {
                    let r = rects.get(k).cloned().flatten();
                    if v["kind"] == "readme" && r.is_none() && !focus[k].is_empty() {
                        tracing::warn!("Không tìm thấy trong README: \"{}\"", focus[k]);
                    }
                    v["rect"] = serde_json::json!(r);
                }
                let urls: Vec<String> = (0..tiles.len())
                    .map(|i| format!("/file/readme-{i:02}.png"))
                    .collect();
                readme = serde_json::json!({"tiles": urls, "tile_h": crate::repo::README_TILE, "w": crate::repo::README_W, "h": h, "images": images});
            }
            let theme = if self.cfg.video.theme == "light" {
                "light"
            } else {
                "dark"
            };
            let spec = serde_json::json!({"page": "repo.html", "fps": FPS, "lang": p.language, "handle": look.handle, "theme": theme, "repo": info, "readme": readme, "scenes": repo_scenes});
            crate::toon::render_frames(&browser, &spec, &work).await?;
            for rs in &repo_scenes {
                let i = rs["idx"].as_u64().unwrap_or(0) as usize;
                crate::toon::encode_scene(&ff, &work, i, &seg_files[i]).await?;
            }
        }
        if !toon_scenes.is_empty() {
            let browser = crate::toon::find_browser(&self.cfg.tools.browser).context(
                "Cảnh hoạt hình 3D cần trình duyệt Chrome hoặc Edge (Windows có sẵn Edge). Cài Chrome/Edge hoặc chọn đường dẫn trong Cài đặt",
            )?;
            let spec = serde_json::json!({"fps": FPS, "accent": look.accent, "handle": look.handle, "scenes": toon_scenes});
            crate::toon::render_frames(&browser, &spec, &work).await?;
            for ts in &toon_scenes {
                let i = ts["idx"].as_u64().unwrap_or(0) as usize;
                crate::toon::encode_scene(&ff, &work, i, &seg_files[i]).await?;
            }
        }
        // ghép các cảnh bằng hiệu ứng chuyển cảnh
        tracing::info!("Ghép chuyển cảnh");
        let joined = work.join("joined.mp4");
        // dạng biên tập: chuyển cảnh mờ dần (khung tiêu đề, bộ đếm đứng yên), không trượt
        let soft: Vec<bool> = (0..sc.scenes.len())
            .map(|i| {
                i > 0 && is_list_kind(&sc.scenes[i].kind) && is_list_kind(&sc.scenes[i - 1].kind)
            })
            .collect();
        ff.run(&join_args(&seg_files, &cuts, &joined, &soft))
            .await?;

        // 4. Giọng đọc → wav đúng độ dài video
        let voice = work.join("voice.wav");
        let mut vargs: Vec<String> = vec![];
        let mut vfc = String::new();
        for (k, vp) in voice_parts.iter().enumerate() {
            vargs.extend([s("-i"), vp.to_string_lossy().to_string()]);
            vfc += &format!(
                "[{k}:a]aresample=48000,aformat=sample_fmts=s16:channel_layouts=mono[p{k}];"
            );
        }
        for k in 0..voice_parts.len() {
            vfc += &format!("[p{k}]");
        }
        vfc += &format!(
            "concat=n={}:v=0:a=1,apad=whole_dur={total:.3},atrim=0:{total:.3}[a]",
            voice_parts.len()
        );
        vargs.extend([
            s("-filter_complex"),
            vfc,
            s("-map"),
            s("[a]"),
            s("-c:a"),
            s("pcm_s16le"),
            voice.to_string_lossy().to_string(),
        ]);
        ff.run(&vargs).await?;

        // 5. Phụ đề karaoke
        tracing::info!("Vẽ phụ đề ({} từ)", words.len());
        let breaks: Vec<f64> = sentences.iter().map(|x| x.start).collect();
        // dạng tiêu đề to (Top N repo): tiêu đề chính là phụ đề, không chạy chữ karaoke
        let subs_on = match self.cfg.video.subtitles.as_str() {
            "on" => true,
            "off" => false,
            _ => p.template != crate::listicle::TEMPLATE,
        };
        let no_words: Vec<Word> = vec![];
        let subs = scene::subtitle_frames(
            if subs_on { &words } else { &no_words },
            total,
            self.cfg.video.sub_words,
            &look.highlight,
            &work,
            repo_style,
            &breaks,
        )?;
        let subs_list = work.join("subs.txt");
        write_image_list(&subs_list, &subs)?;

        // 6. Hiệu ứng âm thanh
        let sfx_wav = work.join("sfx.wav");
        let has_sfx = if self.cfg.video.sfx {
            let pack = sfx::pick(&self.cfg.video.sfx_style, &p.template, &p.id);
            tracing::info!("Ghép hiệu ứng âm thanh ({} tiếng, bộ {pack})", events.len());
            let files = sfx::ensure(&ff, &self.data_dir, pack).await?;
            sfx::build_track(
                &ff,
                &files,
                &events,
                total,
                self.cfg.video.sfx_volume,
                &sfx_wav,
            )
            .await?
        } else {
            false
        };

        // 7. Xuất video cuối
        tracing::info!("Xuất video ({total:.1} giây)");
        let out = dir.join(out_name);
        let music = self.music_bed(p);
        let enc = ff.encoder_args(&self.cfg.video.encoder).await;
        let mix = Mix {
            sub_y: if repo_style { 1380 } else { scene::SUB_Y },
            music: music.as_ref(),
            music_vol: self.cfg.video.music_volume,
            sfx: has_sfx.then_some(sfx_wav.as_path()),
            progress: self
                .cfg
                .video
                .progress_bar
                .then(|| look.accent.trim_start_matches('#').to_string()),
        };
        ff.run(&final_args(
            &joined, &voice, &subs_list, &mix, total, &enc, &out,
        ))
        .await?;

        let hook_end = cuts.get(1).copied().unwrap_or(total);
        if !extras {
            tracing::info!("Xong: {}", out.display());
            return Ok((total, hook_end));
        }
        // 8. Ảnh bìa + nội dung đăng bài
        let cover = dir.join("cover.jpg");
        let _ = ff
            .run(&[
                s("-ss"),
                s("0.6"),
                s("-i"),
                out.to_string_lossy().to_string(),
                s("-frames:v"),
                s("1"),
                s("-q:v"),
                s("3"),
                cover.to_string_lossy().to_string(),
            ])
            .await;
        std::fs::write(
            dir.join("post.txt"),
            format!("{}\n\n{}\n", sc.title, sc.post_text()),
        )?;

        tracing::info!("Xong: {}", out.display());
        Ok((total, hook_end))
    }
}

/// Mốc thời gian (giây, tính từ đầu cảnh) của từng thao tác trong cảnh demo: trang demo.html vẽ con trỏ
/// bấm đúng lúc này và tiếng click cũng phát đúng lúc này.
fn demo_times(sc: &script::Scene, dur: f64, first: bool) -> Vec<f64> {
    let form = sc.kind == "demo" && sc.setting == "form";
    let cap = match (sc.kind.as_str(), sc.setting.as_str()) {
        ("demo", "form" | "chat") => 4,
        ("demo", "terminal") => 7,
        ("demo" | "bullets" | "diagram" | "compare", _) => 5,
        _ => return vec![],
    };
    // form có thêm 1 lần bấm nút ở cuối
    let n = sc.items.len().min(cap) + form as usize;
    // cảnh mở đầu phải động đậy ngay
    let begin = if first { 0.35 } else { 0.6 };
    let step = ((dur - begin - 0.7) / n.max(1) as f64).clamp(0.25, 1.7);
    (0..n).map(|k| begin + k as f64 * step).collect()
}

/// Ghép 3 đoạn hook (A, B, C) thành 1 video so sánh, có nhãn to ở trên
pub async fn hooks_reel(
    ff: &Ff,
    variants: &[crate::project::Variant],
    lang: &str,
    accent: &str,
    work: &Path,
    out: &Path,
) -> Result<()> {
    let mut args: Vec<String> = vec![];
    for v in variants {
        args.extend([s("-i"), v.video.clone()]);
    }
    let n = variants.len();
    for (k, v) in variants.iter().enumerate() {
        let png = work.join(format!("label-{k}.png"));
        let text = format!(
            "HOOK {} · {}",
            v.label,
            script::hook_label(&v.style, lang).to_uppercase()
        );
        // chữ dài thì thu nhỏ cho vừa nhãn
        let fs: f32 = (900.0 / (text.chars().count() as f32 * 0.62)).min(58.0);
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="1080" height="200" viewBox="0 0 1080 200" font-family="Be Vietnam Pro, Arial, sans-serif"><rect x="50" y="40" width="980" height="120" rx="60" fill="{accent}"/><text x="540" y="{ty}" text-anchor="middle" font-size="{fs}" font-weight="900" fill="#111111">{}</text></svg>"##,
            scene::esc(&text),
            ty = 100.0 + fs * 0.36
        );
        scene::render_png(&svg, 1080, 200, &png)?;
        args.extend([
            s("-loop"),
            s("1"),
            s("-i"),
            png.to_string_lossy().to_string(),
        ]);
    }
    let mut fc = String::new();
    for (k, v) in variants.iter().enumerate() {
        // giữ thêm 1.5 giây sau hook để thấy đoạn nối vào phần sau
        let d = (v.hook_end + 1.5).min(v.duration);
        fc += &format!(
            "[{k}:v]trim=0:{d:.3},setpts=PTS-STARTPTS[v{k}];[{l}:v]trim=0:{d:.3},setpts=PTS-STARTPTS[l{k}];[v{k}][l{k}]overlay=0:170:shortest=1[o{k}];[{k}:a]atrim=0:{d:.3},asetpts=PTS-STARTPTS[a{k}];",
            l = n + k
        );
    }
    for k in 0..n {
        fc += &format!("[o{k}][a{k}]");
    }
    fc += &format!("concat=n={n}:v=1:a=1[v][a]");
    args.extend([
        s("-filter_complex"),
        fc,
        s("-map"),
        s("[v]"),
        s("-map"),
        s("[a]"),
        s("-c:v"),
        s("libx264"),
        s("-preset"),
        s("veryfast"),
        s("-crf"),
        s("10"),
        s("-pix_fmt"),
        s("yuv420p"),
        s("-c:a"),
        s("aac"),
        s("-b:a"),
        s("160k"),
        s("-movflags"),
        s("+faststart"),
        out.to_string_lossy().to_string(),
    ]);
    ff.run(&args).await
}

/// Thêm dấu chấm cuối nếu thiếu, để mỗi cảnh là ít nhất 1 câu riêng
fn with_period(t: &str) -> String {
    let t = t.trim();
    if t.ends_with(['.', '!', '?', '…', ':', ';']) {
        t.to_string()
    } else {
        format!("{t}.")
    }
}

/// Thời điểm bắt đầu nói của từng cảnh, suy ra từ mốc câu.
/// Mỗi câu được dò vị trí trong văn bản ghép để biết thuộc cảnh nào.
fn scene_starts(texts: &[String], sentences: &[Word], duration: f64) -> Vec<f64> {
    let n = texts.len();
    let mut char_start = vec![0usize; n];
    let mut acc = 0;
    for (i, t) in texts.iter().enumerate() {
        char_start[i] = acc;
        acc += t.chars().count() + 1;
    }
    let full: Vec<char> = texts.join(" ").chars().collect();
    let total_chars = full.len().max(1);
    let lower: String = full.iter().collect::<String>().to_lowercase();
    let mut cursor_byte = 0;
    let mut first: Vec<Option<f64>> = vec![None; n];
    for s in sentences {
        let probe: String = s
            .text
            .trim()
            .chars()
            .take(12)
            .collect::<String>()
            .to_lowercase();
        let pos_char = if probe.is_empty() {
            None
        } else {
            lower[cursor_byte..].find(&probe).map(|b| {
                let abs = cursor_byte + b;
                cursor_byte = abs + probe.len();
                lower[..abs].chars().count()
            })
        };
        let Some(pc) = pos_char else { continue };
        let scene = char_start.iter().rposition(|&c| c <= pc + 1).unwrap_or(0);
        if first[scene].is_none() {
            first[scene] = Some(s.start);
        }
    }
    // cảnh không dò được: ước lượng theo tỉ lệ ký tự
    let mut out = vec![0.0; n];
    for i in 0..n {
        out[i] = first[i].unwrap_or(duration * char_start[i] as f64 / total_chars as f64);
    }
    out[0] = 0.0;
    for i in 1..n {
        if out[i] < out[i - 1] {
            out[i] = out[i - 1];
        }
    }
    out
}

fn segment_args(
    bg: &Path,
    media: Option<&Media>,
    overlay_list: &Path,
    d: f64,
    out: &Path,
    idx: usize,
    photo_low: bool,
) -> Vec<String> {
    // cảnh có chữ / thẻ ở nửa trên (gạch đầu dòng, sơ đồ, so sánh): ảnh đặt thấp xuống cho khỏi đè chữ
    let py = if photo_low {
        "max((H-h)/2\\,H-h-60)"
    } else {
        "(H-h)/2"
    };
    let frames = (d * FPS as f64).ceil() as u32;
    // camera chuyển động chậm, đổi kiểu theo từng cảnh: đẩy vào / lùi ra / trôi lên
    let f = frames.max(1);
    let (z, y) = match idx % 3 {
        0 => (format!("1+0.05*on/{f}"), "ih/2-(ih/zoom/2)".to_string()),
        1 => (format!("1.05-0.05*on/{f}"), "ih/2-(ih/zoom/2)".to_string()),
        _ => (
            "1.05".to_string(),
            format!("(ih-ih/zoom)*(0.75-0.5*on/{f})"),
        ),
    };
    // phóng 2× bằng lanczos rồi zoompan thu về 1080×1920: máy quay chạy mượt (nửa điểm ảnh) mà vẫn nét
    let camera = format!(
        "scale=2160:3840:flags=lanczos,zoompan=z='{z}':x='iw/2-(iw/zoom/2)':y='{y}':d=1:s=1080x1920:fps={FPS}"
    );
    let cover = "scale=1080:1920:force_original_aspect_ratio=increase:flags=lanczos,crop=1080:1920,setsar=1";
    let (input, bgf): (Vec<String>, String) = match media {
        Some(Media::Video(p)) => (vec![s("-stream_loop"), s("-1"), s("-t"), format!("{d:.3}"), s("-i"), p.to_string_lossy().to_string()], format!("[0:v]{cover},fps={FPS}[bg]")),
        Some(Media::Image(p)) => (
            vec![s("-loop"), s("1"), s("-framerate"), s(FPS), s("-t"), format!("{d:.3}"), s("-i"), p.to_string_lossy().to_string()],
            // ảnh tĩnh: hiện TRỌN ảnh (ảnh ngang không bị cắt) trên nền chính ảnh đó làm mờ, zoom chậm (Ken Burns)
            format!("[0:v]split[a][b];[a]{cover},boxblur=40:3,eq=brightness=-0.08[bb];[b]scale='min(1040,iw*2.2)':'min(1560,ih*2.2)':force_original_aspect_ratio=decrease:flags=lanczos,setsar=1[fg];[bb][fg]overlay=(W-w)/2:{py},scale=2160:3840:flags=lanczos,zoompan=z='min(1+0.08*on/{frames},1.08)':x='iw/2-(iw/zoom/2)':y='ih/2-(ih/zoom/2)':d=1:s=1080x1920:fps={FPS}[bg]"),
        ),
        None => (vec![s("-loop"), s("1"), s("-framerate"), s(FPS), s("-t"), format!("{d:.3}"), s("-i"), bg.to_string_lossy().to_string()], format!("[0:v]fps={FPS},setsar=1[bg]")),
    };
    let mut a = input;
    a.extend([
        s("-f"),
        s("concat"),
        s("-safe"),
        s("0"),
        s("-i"),
        overlay_list.to_string_lossy().to_string(),
    ]);
    a.extend([
        s("-filter_complex"),
        format!("{bgf};[1:v]format=rgba,fps={FPS},fade=t=in:st=0:d=0.2:alpha=1[ov];[bg][ov]overlay=0:0:format=auto,{camera},format=yuv420p[v]"),
        s("-map"),
        s("[v]"),
        s("-frames:v"),
        s(frames),
        s("-r"),
        s(FPS),
        s("-c:v"),
        s("libx264"),
        s("-preset"),
        s("veryfast"),
        s("-crf"),
        s("10"),
        s("-pix_fmt"),
        s("yuv420p"),
        s("-an"),
        out.to_string_lossy().to_string(),
    ]);
    a
}

/// Thời gian chuyển cảnh (giây)
const XF: f64 = 0.35;
const TRANSITIONS: [&str; 6] = [
    "smoothleft",
    "smoothup",
    "circleopen",
    "slideleft",
    "smoothright",
    "slideup",
];

/// Cảnh dựng bằng trang list.html (dạng biên tập + kiểu Manim)
fn is_list_kind(k: &str) -> bool {
    matches!(
        k,
        "list_intro" | "list_item" | "list_outro" | "graph" | "morph"
    )
}

/// Ghép các đoạn cảnh bằng xfade. Cảnh i bắt đầu đúng lúc cuts[i] (đoạn trước dài thêm XF để chồng).
fn join_args(segs: &[PathBuf], cuts: &[f64], out: &Path, soft: &[bool]) -> Vec<String> {
    let mut a: Vec<String> = vec![];
    for sg in segs {
        a.extend([s("-i"), sg.to_string_lossy().to_string()]);
    }
    if segs.len() == 1 {
        a.extend([s("-c"), s("copy"), out.to_string_lossy().to_string()]);
        return a;
    }
    let mut fc = String::new();
    let mut prev = "[0:v]".to_string();
    for i in 1..segs.len() {
        let label = if i + 1 == segs.len() {
            "[v]".to_string()
        } else {
            format!("[x{i}]")
        };
        fc += &format!(
            "{prev}[{i}:v]xfade=transition={}:duration={XF}:offset={:.3}{label};",
            if soft.get(i).copied().unwrap_or(false) {
                "fade"
            } else {
                TRANSITIONS[(i - 1) % TRANSITIONS.len()]
            },
            cuts[i]
        );
        prev = label;
    }
    fc.pop();
    a.extend([
        s("-filter_complex"),
        fc,
        s("-map"),
        s("[v]"),
        s("-r"),
        s(FPS),
        s("-c:v"),
        s("libx264"),
        s("-preset"),
        s("veryfast"),
        s("-crf"),
        s("10"),
        s("-pix_fmt"),
        s("yuv420p"),
        out.to_string_lossy().to_string(),
    ]);
    a
}

pub struct Mix<'a> {
    /// vị trí dải phụ đề (px từ trên xuống)
    sub_y: u32,
    music: Option<&'a crate::music::Bed>,
    music_vol: f32,
    sfx: Option<&'a Path>,
    /// màu thanh tiến độ (hex không có #)
    progress: Option<String>,
}

fn final_args(
    segs: &Path,
    voice: &Path,
    subs: &Path,
    mix: &Mix,
    total: f64,
    enc: &[String],
    out: &Path,
) -> Vec<String> {
    let mut a: Vec<String> = vec![
        s("-i"),
        segs.to_string_lossy().to_string(),
        s("-i"),
        voice.to_string_lossy().to_string(),
        s("-f"),
        s("concat"),
        s("-safe"),
        s("0"),
        s("-i"),
        subs.to_string_lossy().to_string(),
    ];
    let st = "aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo";
    let mut next = 3;
    let music_idx = mix.music.map(|m| {
        a.extend([
            s("-stream_loop"),
            s("-1"),
            s("-ss"),
            format!("{:.2}", m.start),
            s("-i"),
            m.file.to_string_lossy().to_string(),
        ]);
        next += 1;
        next - 1
    });
    let sfx_idx = mix.sfx.map(|f| {
        a.extend([s("-i"), f.to_string_lossy().to_string()]);
        next += 1;
        next - 1
    });
    // giọng (+ nhạc nền tự giảm khi có giọng) + hiệu ứng → chuẩn âm lượng -14 LUFS
    let mut fc = String::new();
    let mut parts: Vec<String> = vec![];
    match music_idx {
        Some(mi) => {
            fc += &format!(
                "[1:a]{st},asplit=2[vo][sc];[{mi}:a]{st},volume={:.3},afade=t=in:d=0.3,afade=t=out:st={:.2}:d=1.2[m];[m][sc]sidechaincompress=threshold=0.02:ratio=8:attack=20:release=350[md];",
                mix.music_vol * mix.music.map_or(1.0, |m| m.gain),
                (total - 1.2).max(0.0)
            );
            parts.push("[vo]".into());
            parts.push("[md]".into());
        }
        None => {
            fc += &format!("[1:a]{st}[vo];");
            parts.push("[vo]".into());
        }
    }
    if let Some(si) = sfx_idx {
        fc += &format!("[{si}:a]{st}[fx];");
        parts.push("[fx]".into());
    }
    let audio = if parts.len() == 1 {
        format!("{fc}[vo]loudnorm=I=-14:TP=-1.5:LRA=11,{st}[a]")
    } else {
        format!(
            "{fc}{}amix=inputs={}:duration=first:normalize=0,loudnorm=I=-14:TP=-1.5:LRA=11,{st}[a]",
            parts.join(""),
            parts.len()
        )
    };
    let mut video = format!(
        "[2:v]format=rgba,fps={FPS}[s];[0:v][s]overlay=0:{}:format=auto",
        mix.sub_y
    );
    if let Some(color) = &mix.progress {
        // thanh tiến độ mảnh chạy từ trái sang phải ở mép trên
        video += &format!("[vs];color=c=0x{color}:s=1080x10:r={FPS}[pb];[vs][pb]overlay=x='-w+W*t/{total:.3}':y=0:shortest=1");
    }
    video += ",format=yuv420p[v]";
    a.extend([
        s("-filter_complex"),
        format!("{video};{audio}"),
        s("-map"),
        s("[v]"),
        s("-map"),
        s("[a]"),
    ]);
    a.extend(enc.iter().cloned());
    a.extend([
        s("-pix_fmt"),
        s("yuv420p"),
        s("-r"),
        s(FPS),
        s("-c:a"),
        s("aac"),
        s("-b:a"),
        s("192k"),
        s("-t"),
        format!("{total:.3}"),
        s("-movflags"),
        s("+faststart"),
        out.to_string_lossy().to_string(),
    ]);
    a
}
