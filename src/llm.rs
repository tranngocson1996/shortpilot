//! Chuỗi nhà cung cấp AI: thử lần lượt các nhà miễn phí (API chuẩn OpenAI: Gemini, Groq,
//! OpenRouter, Ollama…), lỗi hoặc hết lượt thì chuyển nhà kế tiếp, cuối cùng mới tới Claude.
use crate::claude::{Ask, Claude};
use crate::config::LlmProvider;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Số tác vụ (Llm) đang dùng model trên máy. Về 0 là nhả RAM.
static LOCAL_USERS: AtomicUsize = AtomicUsize::new(0);
/// Tăng mỗi khi có tác vụ mới dùng model → lịch nhả cũ tự bỏ
static LOCAL_GEN: AtomicU64 = AtomicU64::new(0);
/// Model do ShortPilot nạp: (địa chỉ Ollama, hoặc rỗng nếu là LM Studio; tên model)
static LOADED: Mutex<Option<HashSet<(String, String)>>> = Mutex::new(None);
/// Không nạp và nhả model cùng lúc
static LOCAL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Chờ chừng này sau tác vụ cuối rồi mới nhả: làm tiếp ngay thì khỏi nạp lại
const RELEASE_AFTER: Duration = Duration::from_secs(30);
/// LM Studio tự nhả sau 15 phút không dùng (TTL); quá mốc này phải xem lại model còn không
const LMS_RECHECK: Duration = Duration::from_secs(14 * 60);
const LMS_CONTEXT: u64 = 16384;

fn remember_loaded(root: &str, model: &str) {
    LOADED
        .lock()
        .unwrap()
        .get_or_insert_with(HashSet::new)
        .insert((root.to_string(), model.to_string()));
}

pub struct Llm {
    claude: Claude,
    use_claude: bool,
    has_claude_key: bool,
    providers: Vec<LlmProvider>,
    http: reqwest::Client,
    /// danh sách model ứng viên theo thứ tự ưu tiên cho từng nhà (khi model = "auto")
    resolved: Mutex<HashMap<String, Vec<String>>>,
    /// model tạm bỏ qua tới thời điểm này (hết lượt: tới hết ngày; quá tải: 15 phút)
    bad_models: Mutex<HashMap<(String, String), chrono::DateTime<chrono::Local>>>,
    /// nhà đã hết lượt / lỗi xác thực hôm nay → bỏ qua tới hết ngày
    exhausted: Mutex<HashMap<String, chrono::NaiveDate>>,
    /// LM Studio: model đã nạp sẵn với ngữ cảnh 16K, kèm lần dùng gần nhất
    lms_loaded: Mutex<HashMap<String, Instant>>,
    /// tác vụ này có dùng model trên máy (đã tính vào LOCAL_USERS)
    uses_local: AtomicBool,
}

/// Mỗi tác vụ mở một Engine riêng; xong, lỗi hay bị huỷ thì Llm đều bị drop → hẹn nhả RAM ở đây
impl Drop for Llm {
    fn drop(&mut self) {
        if !self.uses_local.load(Ordering::SeqCst) {
            return;
        }
        if LOCAL_USERS.fetch_sub(1, Ordering::SeqCst) != 1 {
            return;
        }
        let gen = LOCAL_GEN.load(Ordering::SeqCst);
        // luồng riêng: lúc drop có thể không còn ở trong tokio
        std::thread::spawn(move || {
            std::thread::sleep(RELEASE_AFTER);
            if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                rt.block_on(release_local(gen));
            }
        });
    }
}

/// Nhả các model ShortPilot đã nạp, trừ khi từ lúc hẹn tới giờ đã có tác vụ khác dùng
async fn release_local(gen: u64) {
    let _lock = LOCAL_LOCK.lock().await;
    if LOCAL_USERS.load(Ordering::SeqCst) != 0 || LOCAL_GEN.load(Ordering::SeqCst) != gen {
        return;
    }
    let models = LOADED.lock().unwrap().take().unwrap_or_default();
    for (root, model) in models {
        if !root.is_empty() {
            let _ = reqwest::Client::new()
                .post(format!("{root}/api/generate"))
                .timeout(Duration::from_secs(20))
                .json(&json!({"model": model, "keep_alive": 0}))
                .send()
                .await;
            continue;
        }
        let list = lms_models().await;
        // app khác đang hỏi model này thì để yên, LM Studio tự nhả sau 15 phút
        for id in lms_idle_ids(&list, &model) {
            match run_lms(&["unload", &id], 60).await {
                Ok(_) => tracing::info!("LM Studio: xong việc, đã nhả RAM ({id})"),
                Err(e) => tracing::warn!("LM Studio: không nhả được RAM: {e:#}"),
            }
        }
    }
}

/// Model đang nạp trong LM Studio (`lms ps --json`); không đọc được thì coi như rỗng
async fn lms_models() -> Value {
    let text = run_lms(&["ps", "--json"], 30).await.unwrap_or_default();
    let start = text.find('[').unwrap_or(0);
    serde_json::Deserializer::from_str(&text[start..])
        .into_iter::<Value>()
        .next()
        .and_then(|v| v.ok())
        .unwrap_or(Value::Null)
}

fn lms_is(m: &Value, model: &str) -> bool {
    m["identifier"] == model || m["modelKey"] == model
}

/// Model đã nạp sẵn với ngữ cảnh đủ lớn → dùng luôn, khỏi nạp lại
fn lms_ready(list: &Value, model: &str) -> bool {
    list.as_array().into_iter().flatten().any(|m| {
        m["identifier"] == model && m["contextLength"].as_u64().unwrap_or(0) >= LMS_CONTEXT
    })
}

fn lms_idle_ids(list: &Value, model: &str) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|m| {
            lms_is(m, model) && m["status"] == "idle" && m["queued"].as_u64().unwrap_or(0) == 0
        })
        .filter_map(|m| m["identifier"].as_str().map(String::from))
        .collect()
}

pub struct Answer {
    pub text: String,
    pub provider: String,
}

enum Fail {
    /// chuyển sang nhà khác
    Next(String),
    /// nhà này hết lượt hôm nay
    Exhausted(String),
    /// riêng model này hết lượt → thử model khác cùng nhà
    ModelQuota(String),
    /// model đang quá tải (503) → tạm bỏ qua 15 phút, thử model khác cùng nhà
    ModelBusy(String),
    /// yêu cầu quá dài so với giới hạn → rút gọn theo tỉ lệ rồi gửi lại
    TooLarge(f32),
}

/// "Limit 8000, Requested 10121" → tỉ lệ cần rút gọn
fn shrink_ratio(msg: &str) -> f32 {
    let num_after = |key: &str| -> Option<f32> {
        let i = msg.find(key)? + key.len();
        let digits: String = msg[i..]
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(|c| c.is_ascii_digit())
            .collect();
        digits.parse().ok()
    };
    match (num_after("Limit"), num_after("Requested")) {
        (Some(l), Some(r)) if r > 0.0 => (l * 0.8 / r).clamp(0.2, 0.9),
        _ => 0.6,
    }
}

fn truncate_chars(s: &str, ratio: f32) -> String {
    if ratio >= 0.999 {
        return s.to_string();
    }
    let n = (s.chars().count() as f32 * ratio) as usize;
    s.chars().take(n).collect()
}

/// Ollama chạy trên máy (cổng 11434) — dùng API riêng để đặt cửa sổ ngữ cảnh lớn
fn is_ollama(base_url: &str) -> bool {
    base_url.contains(":11434") || base_url.to_lowercase().contains("ollama")
}

/// LM Studio chạy trên máy (cổng 1234)
fn is_lmstudio(base_url: &str) -> bool {
    let l = base_url.to_lowercase();
    l.contains(":1234") || l.contains("lmstudio") || l.contains("lm-studio")
}

/// Chạy model trên máy (không giới hạn lượt, nhưng chậm hơn) → cho thời gian chờ dài hơn
fn is_local(base_url: &str) -> bool {
    is_ollama(base_url)
        || is_lmstudio(base_url)
        || base_url.contains("localhost")
        || base_url.contains("127.0.0.1")
}

/// Đường dẫn CLI `lms` của LM Studio (có sau khi mở LM Studio lần đầu)
fn lms_cli() -> Option<std::path::PathBuf> {
    let bin = dirs::home_dir()?.join(".lmstudio").join("bin");
    let p = bin.join(if cfg!(windows) { "lms.exe" } else { "lms" });
    p.exists().then_some(p)
}

async fn run_lms(args: &[&str], secs: u64) -> Result<String> {
    let cli =
        lms_cli().ok_or_else(|| anyhow!("không thấy lệnh lms (mở LM Studio một lần để cài)"))?;
    let mut cmd = tokio::process::Command::new(cli);
    cmd.args(args);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: không bật cửa sổ đen trên Windows
    let out = tokio::time::timeout(Duration::from_secs(secs), cmd.output())
        .await
        .map_err(|_| anyhow!("lms {} quá lâu", args.join(" ")))??;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if !out.status.success() {
        bail!("lms {}: {}", args.join(" "), text.trim());
    }
    Ok(text)
}

fn ollama_root(base_url: &str) -> String {
    base_url
        .trim_end_matches('/')
        .trim_end_matches("/v1")
        .to_string()
}

fn gemini_version(id: &str) -> Option<Vec<u32>> {
    // đúng dạng "gemini-<số>-flash", không hậu tố
    let v = id.strip_prefix("gemini-")?.strip_suffix("-flash")?;
    v.split('.').map(|x| x.parse().ok()).collect()
}

fn strip_think(s: &str) -> String {
    // một số model (Qwen, DeepSeek…) trả kèm <think>…</think>
    let mut out = s.to_string();
    while let (Some(a), Some(b)) = (out.find("<think>"), out.find("</think>")) {
        if b < a {
            break;
        }
        out.replace_range(a..b + "</think>".len(), "");
    }
    out.trim().to_string()
}

/// Lấy object JSON đầu tiên trong câu trả lời (model hay bọc trong ```json … ```)
pub fn extract_json(s: &str) -> Result<Value> {
    let s = strip_think(s);
    let start = s.find('{').ok_or_else(|| anyhow!("không thấy JSON"))?;
    let end = s.rfind('}').ok_or_else(|| anyhow!("JSON không đóng"))?;
    let raw = &s[start..=end];
    match serde_json::from_str(raw) {
        Ok(v) => Ok(v),
        // model nhỏ hay để lọt xuống dòng/tab thật trong chuỗi → mã hoá lại rồi thử lần nữa
        Err(e) => serde_json::from_str(&repair_json(raw)).map_err(|_| anyhow!(e)),
    }
}

/// Mã hoá ký tự điều khiển (xuống dòng, tab) nằm trong chuỗi JSON
fn repair_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let mut in_str = false;
    let mut esc = false;
    for c in s.chars() {
        if in_str {
            if esc {
                esc = false;
                out.push(c);
                continue;
            }
            match c {
                '\\' => {
                    esc = true;
                    out.push(c);
                }
                '"' => {
                    in_str = false;
                    out.push(c);
                }
                '\n' => out.push_str("\\n"),
                '\r' => {}
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => {}
                c => out.push(c),
            }
        } else {
            if c == '"' {
                in_str = true;
            }
            out.push(c);
        }
    }
    out
}

fn schema_ok(v: &Value, schema: &Value) -> bool {
    schema["required"]
        .as_array()
        .map(|req| {
            req.iter()
                .filter_map(|k| k.as_str())
                .all(|k| !v[k].is_null())
        })
        .unwrap_or(true)
}

/// Danh sách model ứng viên theo thứ tự ưu tiên (thử lần lượt khi model trước hết lượt)
fn pick_models(base_url: &str, ids: &[String]) -> Vec<String> {
    const SKIP: [&str; 20] = [
        "embed",
        "tts",
        "audio",
        "whisper",
        "image",
        "vision-preview",
        "guard",
        "live",
        "moderation",
        "transcribe",
        "8b",
        "nano",
        "1b",
        "omni",
        "customtools",
        "banana",
        "orpheus",
        "playai",
        "compound",
        "coder",
    ];
    let clean: Vec<String> = ids
        .iter()
        .map(|m| m.trim_start_matches("models/").to_string())
        .collect();
    let usable: Vec<String> = clean
        .iter()
        .filter(|m| !SKIP.iter().any(|k| m.to_lowercase().contains(k)))
        .cloned()
        .collect();
    let mut out: Vec<String> = vec![];
    let mut push = |m: &str| {
        if !out.iter().any(|x| x == m) {
            out.push(m.to_string());
        }
    };
    if base_url.contains("generativelanguage") {
        // tên "-latest" luôn trỏ bản flash miễn phí hiện hành; sau đó tới bản số cao nhất
        if usable.iter().any(|m| m == "gemini-flash-latest") {
            push("gemini-flash-latest");
        }
        let mut versioned: Vec<(Vec<u32>, &String)> = usable
            .iter()
            .filter_map(|m| gemini_version(m).map(|v| (v, m)))
            .collect();
        versioned.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, m) in versioned.iter().take(3) {
            push(m);
        }
        if usable.iter().any(|m| m == "gemini-flash-lite-latest") {
            push("gemini-flash-lite-latest");
        }
    } else if base_url.contains("openrouter") {
        let free: Vec<&String> = usable.iter().filter(|m| m.ends_with(":free")).collect();
        for good in [
            "deepseek",
            "qwen",
            "llama-3.3-70b",
            "gemini",
            "gpt-oss",
            "mistral",
        ] {
            for m in free.iter().filter(|m| m.contains(good)) {
                push(m);
            }
        }
        for m in &free {
            push(m);
        }
    } else if is_lmstudio(base_url) {
        for pref in [
            "gemma-4", "gemma4", "gemma-3", "gemma3", "qwen3", "qwen2.5", "llama",
        ] {
            for m in usable.iter().filter(|m| m.to_lowercase().contains(pref)) {
                push(m);
            }
        }
    } else if is_ollama(base_url) {
        // máy 24 GB: Gemma 4 12B / Qwen ≤ 14B là vừa; ưu tiên Gemma (tiếng Việt tốt)
        for pref in ["gemma4", "gemma3", "qwen3", "qwen2.5", "llama"] {
            for m in usable.iter().filter(|m| m.starts_with(pref)) {
                push(m);
            }
        }
    } else if base_url.contains("groq") {
        for pref in ["llama-3.3-70b", "gpt-oss-120b", "qwen", "70b", "llama"] {
            for m in usable
                .iter()
                .filter(|m| m.contains(pref) && !m.contains("lite"))
            {
                push(m);
            }
        }
    }
    for m in usable.iter().filter(|m| !m.contains("lite")) {
        push(m);
    }
    out.truncate(4);
    out
}

impl Llm {
    pub fn new(claude_key: String, use_claude: bool, providers: Vec<LlmProvider>) -> Self {
        // model quá tải hay treo kết nối → chờ tối đa 150s rồi coi như quá tải, đổi model khác
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(150))
            .build()
            .unwrap();
        Self {
            has_claude_key: !claude_key.is_empty(),
            claude: Claude::new(claude_key),
            use_claude,
            providers: providers
                .into_iter()
                .filter(|p| p.enabled && !p.base_url.trim().is_empty())
                .collect(),
            http,
            resolved: Mutex::new(HashMap::new()),
            bad_models: Mutex::new(HashMap::new()),
            exhausted: Mutex::new(HashMap::new()),
            lms_loaded: Mutex::new(HashMap::new()),
            uses_local: AtomicBool::new(false),
        }
    }

    /// Có ít nhất 1 nguồn AI dùng được
    pub fn available(&self) -> bool {
        !self.providers.is_empty() || (self.use_claude && self.has_claude_key)
    }

    fn is_exhausted(&self, name: &str) -> bool {
        let today = chrono::Local::now().date_naive();
        self.exhausted
            .lock()
            .unwrap()
            .get(name)
            .is_some_and(|d| *d == today)
    }

    fn mark_exhausted(&self, name: &str, why: &str) {
        tracing::warn!("{name}: {why} — chuyển nhà khác tới hết hôm nay");
        self.exhausted
            .lock()
            .unwrap()
            .insert(name.to_string(), chrono::Local::now().date_naive());
    }

    pub async fn list_models(&self, p: &LlmProvider) -> Result<Vec<String>> {
        if is_lmstudio(&p.base_url) {
            let _ = run_lms(&["server", "start"], 60).await;
        }
        if is_ollama(&p.base_url) {
            let v: Value = self
                .http
                .get(format!("{}/api/tags", ollama_root(&p.base_url)))
                .timeout(Duration::from_secs(10))
                .send()
                .await?
                .json()
                .await?;
            let names: Vec<String> = v["models"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .filter_map(|m| m["name"].as_str().map(String::from))
                .collect();
            if names.is_empty() {
                bail!("Ollama chưa có model nào — chạy: ollama pull gemma4:12b");
            }
            return Ok(names);
        }
        let mut rb = self
            .http
            .get(format!("{}/models", p.base_url.trim_end_matches('/')))
            .timeout(Duration::from_secs(30));
        if !p.api_key.is_empty() {
            rb = rb.bearer_auth(&p.api_key);
        }
        let resp = rb.send().await?;
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            bail!(
                "HTTP {status}: {}",
                v["error"]["message"].as_str().unwrap_or("")
            );
        }
        let arr = v["data"]
            .as_array()
            .or(v["models"].as_array())
            .cloned()
            .unwrap_or_default();
        Ok(arr
            .iter()
            .filter_map(|m| m["id"].as_str().or(m["name"].as_str()).map(String::from))
            .collect())
    }

    fn model_bad(&self, provider: &str, model: &str) -> bool {
        let now = chrono::Local::now();
        self.bad_models
            .lock()
            .unwrap()
            .get(&(provider.to_string(), model.to_string()))
            .is_some_and(|until| *until > now)
    }

    fn mark_model_bad(&self, provider: &str, model: &str) {
        let tomorrow = chrono::Local::now()
            .date_naive()
            .succ_opt()
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let until = tomorrow
            .and_local_timezone(chrono::Local)
            .earliest()
            .unwrap_or_else(chrono::Local::now);
        self.bad_models
            .lock()
            .unwrap()
            .insert((provider.to_string(), model.to_string()), until);
    }

    fn mark_model_busy(&self, provider: &str, model: &str) {
        let until = chrono::Local::now() + chrono::Duration::minutes(15);
        self.bad_models
            .lock()
            .unwrap()
            .insert((provider.to_string(), model.to_string()), until);
    }

    /// Mọi model ứng viên của nhà này đều đang bị tạm bỏ qua → khỏi gọi
    fn provider_blocked(&self, p: &LlmProvider) -> bool {
        let list = self.resolved.lock().unwrap().get(&p.name).cloned();
        list.is_some_and(|l| !l.is_empty() && l.iter().all(|m| self.model_bad(&p.name, m)))
    }

    /// Model dùng lúc này: model cố định, hoặc ứng viên đầu tiên chưa hết lượt
    async fn model_for(&self, p: &LlmProvider) -> Result<String> {
        if p.model.trim() != "auto" && !p.model.trim().is_empty() {
            return Ok(p.model.trim().to_string());
        }
        let cached = self.resolved.lock().unwrap().get(&p.name).cloned();
        let list = match cached {
            Some(l) => l,
            None => {
                let ids = self.list_models(p).await?;
                let l = pick_models(&p.base_url, &ids);
                if l.is_empty() {
                    bail!("không có model dùng được");
                }
                tracing::info!("{}: model ứng viên {:?}", p.name, l);
                self.resolved
                    .lock()
                    .unwrap()
                    .insert(p.name.clone(), l.clone());
                l
            }
        };
        list.into_iter()
            .find(|m| !self.model_bad(&p.name, m))
            .ok_or_else(|| anyhow!("mọi model đều hết lượt"))
    }

    async fn call_openai(
        &self,
        p: &LlmProvider,
        a: &Ask<'_>,
        shrink: f32,
    ) -> std::result::Result<(String, String), Fail> {
        let model = self.model_for(p).await.map_err(|e| {
            let msg = format!("{e:#}");
            if msg.contains("Connection refused") || msg.contains("chưa có model") {
                Fail::Exhausted(if msg.contains("chưa có model") {
                    msg
                } else {
                    "chưa chạy trên máy này".into()
                })
            } else {
                Fail::Next(format!("không chọn được model: {msg}"))
            }
        })?;
        let mut system = truncate_chars(a.system, shrink);
        let user = truncate_chars(&a.user, shrink);
        if let Some(schema) = &a.schema {
            system += &format!(
                "\n\nCHỈ trả về MỘT object JSON hợp lệ, không markdown, không giải thích, đúng schema sau:\n{}",
                serde_json::to_string(schema).unwrap_or_default()
            );
        }
        if is_ollama(&p.base_url) {
            return self
                .call_ollama(p, &model, &system, &user, a.schema.is_some())
                .await;
        }
        if is_lmstudio(&p.base_url) {
            self.ensure_lmstudio_loaded(p, &model).await;
        }
        let mut use_format = a.schema.is_some();
        let url = format!("{}/chat/completions", p.base_url.trim_end_matches('/'));
        let timeout = Duration::from_secs(if is_local(&p.base_url) { 600 } else { 150 });
        let mut attempt = 0;
        loop {
            attempt += 1;
            let mut body = json!({
                "model": model,
                "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
                "max_tokens": 8192,
            });
            if use_format {
                body["response_format"] = match (&a.schema, is_lmstudio(&p.base_url)) {
                    // LM Studio: ép đúng khuôn bằng grammar → JSON luôn hợp lệ
                    (Some(schema), true) => {
                        json!({"type": "json_schema", "json_schema": {"name": "output", "strict": true, "schema": schema}})
                    }
                    _ => json!({"type": "json_object"}),
                };
            }
            if is_local(&p.base_url) {
                // model local (Gemma 4, Qwen…) mặc định "suy nghĩ ngầm" rất dài → chậm gấp ~5 lần, có khi trả lời rỗng
                body["reasoning_effort"] = json!("none");
            }
            let mut rb = self.http.post(&url).timeout(timeout).json(&body);
            if !p.api_key.is_empty() {
                rb = rb.bearer_auth(&p.api_key);
            }
            let resp = match rb.send().await {
                Ok(r) => r,
                Err(e) if e.is_timeout() => {
                    tracing::warn!("{}: {model} trả lời quá lâu", p.name);
                    return Err(Fail::ModelBusy(model));
                }
                Err(e) if attempt < 2 => {
                    tracing::warn!("{}: lỗi mạng {e}, thử lại", p.name);
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    continue;
                }
                Err(e) => return Err(Fail::Next(format!("lỗi mạng: {e}"))),
            };
            let status = resp.status().as_u16();
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|h| h.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());
            let text = resp.text().await.unwrap_or_default();
            if (200..300).contains(&status) {
                let v: Value = serde_json::from_str(&text)
                    .map_err(|e| Fail::Next(format!("phản hồi lạ: {e}")))?;
                let content = v["choices"][0]["message"]["content"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                if content.trim().is_empty() {
                    return Err(Fail::Next("trả lời rỗng".into()));
                }
                return Ok((strip_think(&content), model));
            }
            let low = text.to_lowercase();
            match status {
                413 => return Err(Fail::TooLarge(shrink_ratio(&text))),
                400 | 429
                    if [
                        "too large",
                        "context length",
                        "maximum context",
                        "reduce the length",
                        "too many tokens",
                    ]
                    .iter()
                    .any(|k| low.contains(k)) =>
                {
                    return Err(Fail::TooLarge(shrink_ratio(&text)))
                }
                429 if [
                    "quota",
                    "per day",
                    "daily",
                    "exhausted",
                    "billing",
                    "credits",
                ]
                .iter()
                .any(|k| low.contains(k)) =>
                {
                    return Err(Fail::ModelQuota(model))
                }
                429 if attempt < 3 => {
                    let wait = retry_after.unwrap_or(15).min(45);
                    tracing::warn!("{}: bị giới hạn tốc độ, chờ {wait}s", p.name);
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                }
                401 | 403 => {
                    return Err(Fail::Exhausted(format!("key không hợp lệ (HTTP {status})")))
                }
                402 => return Err(Fail::Exhausted("hết credit".into())),
                400 if (low.contains("does not support") || low.contains("not supported"))
                    && !low.contains("response_format") =>
                {
                    return Err(Fail::ModelQuota(model))
                }
                400 if use_format => {
                    // model không hỗ trợ response_format → bỏ đi, giữ hướng dẫn JSON trong prompt
                    use_format = false;
                }
                404 => {
                    self.resolved.lock().unwrap().remove(&p.name);
                    return Err(Fail::Next(format!("không có model {model}")));
                }
                s if s >= 500 && attempt < 2 => tokio::time::sleep(Duration::from_secs(5)).await,
                503 | 529 => return Err(Fail::ModelBusy(model)),
                _ => {
                    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    return Err(Fail::Next(format!(
                        "HTTP {status}: {}",
                        one_line.chars().take(200).collect::<String>()
                    )));
                }
            }
        }
    }

    /// LM Studio nạp model theo yêu cầu với ngữ cảnh mặc định ~4K → tự nạp trước bằng `lms` với 16K
    async fn ensure_lmstudio_loaded(&self, p: &LlmProvider, model: &str) {
        let key = format!("{}|{model}", p.name);
        self.use_local();
        let fresh = || {
            let mut l = self.lms_loaded.lock().unwrap();
            match l.get_mut(&key) {
                Some(t) if t.elapsed() < LMS_RECHECK => {
                    *t = Instant::now();
                    true
                }
                _ => false,
            }
        };
        if fresh() {
            return;
        }
        let _lock = LOCAL_LOCK.lock().await;
        // lượt hỏi khác vừa nạp xong trong lúc chờ
        if fresh() {
            return;
        }
        // máy vừa khởi động lại thì máy chủ LM Studio chưa chạy → bật (đã chạy thì lệnh này không làm gì)
        let _ = run_lms(&["server", "start"], 60).await;
        if lms_ready(&lms_models().await, model) {
            self.lms_loaded.lock().unwrap().insert(key, Instant::now());
            return;
        }
        let _ = run_lms(&["unload", "--all"], 60).await;
        // ghi trước khi nạp: bị huỷ giữa chừng thì vẫn nhả được
        remember_loaded("", model);
        // --ttl 900: không dùng 15 phút thì LM Studio tự nhả RAM (lưới an toàn nếu ShortPilot bị tắt ngang)
        match run_lms(
            &[
                "load",
                model,
                "--context-length",
                &LMS_CONTEXT.to_string(),
                "--ttl",
                "900",
                "--yes",
            ],
            300,
        )
        .await
        {
            Ok(_) => tracing::info!("LM Studio: đã nạp {model} (ngữ cảnh 16K)"),
            Err(e) => {
                tracing::warn!("LM Studio: không nạp sẵn được {model}, dùng nạp tự động: {e:#}")
            }
        }
        self.lms_loaded.lock().unwrap().insert(key, Instant::now());
    }

    /// Ghi nhận tác vụ này đang dùng model trên máy (tới khi Llm bị drop)
    fn use_local(&self) {
        if !self.uses_local.swap(true, Ordering::SeqCst) {
            LOCAL_GEN.fetch_add(1, Ordering::SeqCst);
            LOCAL_USERS.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Gọi Ollama bằng API riêng: đặt num_ctx 16K (mặc định chỉ ~4K, sẽ cắt mất hướng dẫn)
    async fn call_ollama(
        &self,
        p: &LlmProvider,
        model: &str,
        system: &str,
        user: &str,
        json_mode: bool,
    ) -> std::result::Result<(String, String), Fail> {
        self.use_local();
        {
            // đang nhả dở thì chờ xong rồi mới hỏi
            let _lock = LOCAL_LOCK.lock().await;
            remember_loaded(&ollama_root(&p.base_url), model);
        }
        let mut body = json!({
            "model": model,
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
            "stream": false,
            "options": {"num_ctx": 16384, "temperature": 0.7},
            "think": false,
            "keep_alive": "10m",
        });
        if json_mode {
            body["format"] = json!("json");
        }
        // máy yếu có thể chậm: cho tối đa 10 phút mỗi lượt
        let resp = self
            .http
            .post(format!("{}/api/chat", ollama_root(&p.base_url)))
            .timeout(Duration::from_secs(600))
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                if e.is_connect() {
                    Fail::Exhausted(
                        "Ollama chưa chạy (mở app Ollama hoặc `brew services start ollama`)".into(),
                    )
                } else {
                    Fail::Next(format!("Ollama: {e}"))
                }
            })?;
        let status = resp.status();
        let v: Value = resp
            .json()
            .await
            .map_err(|e| Fail::Next(format!("phản hồi lạ: {e}")))?;
        if !status.is_success() {
            return Err(Fail::Next(format!(
                "Ollama HTTP {status}: {}",
                v["error"].as_str().unwrap_or("")
            )));
        }
        let content = v["message"]["content"].as_str().unwrap_or("").to_string();
        if content.trim().is_empty() {
            return Err(Fail::Next("trả lời rỗng".into()));
        }
        Ok((strip_think(&content), model.to_string()))
    }

    /// Hỏi theo chuỗi nhà cung cấp. `a.tools` (web_fetch…) chỉ Claude hỗ trợ.
    pub async fn ask(&self, a: Ask<'_>) -> Result<Answer> {
        let mut errors = vec![];
        if a.tools.is_none() {
            for p in &self.providers {
                if self.is_exhausted(&p.name) || self.provider_blocked(p) {
                    continue;
                }
                let mut shrink = 1.0f32;
                let mut json_fails = 0;
                for _try in 0..6 {
                    match self.call_openai(p, &a, shrink).await {
                        Ok((text, model)) => {
                            tracing::debug!("{}: trả lời bằng {model}", p.name);
                            if let Some(schema) = &a.schema {
                                match extract_json(&text) {
                                    Ok(v) if schema_ok(&v, schema) => {
                                        return Ok(Answer {
                                            text: v.to_string(),
                                            provider: p.name.clone(),
                                        });
                                    }
                                    _ => {
                                        json_fails += 1;
                                        tracing::warn!("{}: JSON sai định dạng, thử lại", p.name);
                                        errors.push(format!("{}: JSON sai", p.name));
                                        if json_fails >= 2 {
                                            break;
                                        }
                                        continue;
                                    }
                                }
                            }
                            return Ok(Answer {
                                text,
                                provider: p.name.clone(),
                            });
                        }
                        Err(Fail::Exhausted(why)) => {
                            self.mark_exhausted(&p.name, &why);
                            errors.push(format!("{}: {why}", p.name));
                            break;
                        }
                        Err(Fail::ModelQuota(model)) => {
                            self.mark_model_bad(&p.name, &model);
                            if p.model.trim() != "auto" && !p.model.trim().is_empty() {
                                self.mark_exhausted(&p.name, "hết lượt miễn phí");
                                errors.push(format!("{}: hết lượt miễn phí", p.name));
                                break;
                            }
                            tracing::warn!("{}: model {model} hết lượt, thử model khác", p.name);
                            errors.push(format!("{}/{model}: hết lượt", p.name));
                        }
                        Err(Fail::ModelBusy(model)) => {
                            self.mark_model_busy(&p.name, &model);
                            tracing::warn!(
                                "{}: model {model} đang quá tải, thử model khác",
                                p.name
                            );
                            errors.push(format!("{}/{model}: quá tải", p.name));
                            if p.model.trim() != "auto" && !p.model.trim().is_empty() {
                                break;
                            }
                        }
                        Err(Fail::TooLarge(r)) => {
                            if shrink < 0.3 {
                                errors.push(format!("{}: yêu cầu quá dài", p.name));
                                break;
                            }
                            shrink *= r;
                            tracing::warn!(
                                "{}: yêu cầu quá dài, rút gọn còn {:.0}% rồi gửi lại",
                                p.name,
                                shrink * 100.0
                            );
                        }
                        Err(Fail::Next(why)) => {
                            tracing::warn!("{}: {why}", p.name);
                            errors.push(format!("{}: {why}", p.name));
                            break;
                        }
                    }
                }
            }
        }
        if self.use_claude && self.has_claude_key {
            let text = self.claude.ask(a).await?;
            return Ok(Answer {
                text,
                provider: "Claude".into(),
            });
        }
        if errors.is_empty() {
            bail!(
                "Chưa cấu hình nhà cung cấp AI nào (thêm key Gemini/Groq/OpenRouter hoặc Claude)"
            );
        }
        bail!("Mọi nhà cung cấp AI đều lỗi: {}", errors.join("; "))
    }

    pub async fn ask_json(&self, a: Ask<'_>) -> Result<(Value, String)> {
        let ans = self.ask(a).await?;
        let v = extract_json(&ans.text)
            .map_err(|e| anyhow!("JSON không hợp lệ từ {}: {e}", ans.provider))?;
        Ok((v, ans.provider))
    }

    /// Kiểm tra từng nhà: in tên, model, trạng thái
    pub async fn test_all(&self) -> Vec<(String, String)> {
        let mut out = vec![];
        for p in &self.providers {
            let a = Ask {
                model: "",
                system: "Trả lời đúng 1 từ.",
                user: "Nói: OK".into(),
                effort: "low",
                schema: None,
                tools: None,
            };
            let mut line = String::new();
            for _ in 0..4 {
                match self.call_openai(p, &a, 1.0).await {
                    Ok((t, m)) => {
                        line = format!("✅ {m} → {}", t.chars().take(20).collect::<String>());
                        break;
                    }
                    Err(Fail::ModelQuota(m)) => {
                        self.mark_model_bad(&p.name, &m);
                        line = format!("❌ {m} hết lượt");
                    }
                    Err(Fail::Exhausted(w)) | Err(Fail::Next(w)) => {
                        line = format!("❌ {w}");
                        break;
                    }
                    Err(Fail::ModelBusy(m)) => {
                        self.mark_model_busy(&p.name, &m);
                        line = format!("❌ {m} quá tải");
                    }
                    Err(Fail::TooLarge(_)) => {
                        line = "❌ yêu cầu quá dài".into();
                        break;
                    }
                }
            }
            out.push((p.name.clone(), line));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lms_reuse_and_release() {
        let m = |id: &str, ctx: u64, st: &str| json!({"identifier": id, "modelKey": "gemma", "contextLength": ctx, "status": st, "queued": 0});
        // đủ ngữ cảnh mới dùng lại
        assert!(lms_ready(&json!([m("gemma", 16384, "idle")]), "gemma"));
        assert!(!lms_ready(&json!([m("gemma", 4096, "idle")]), "gemma"));
        assert!(!lms_ready(&json!([m("gemma", 16384, "idle")]), "qwen"));
        assert!(!lms_ready(&Value::Null, "gemma"));
        // chỉ nhả đúng model của mình và khi đang rảnh
        let list = json!([m("gemma", 16384, "idle"), m("gemma:2", 4096, "generating")]);
        assert_eq!(lms_idle_ids(&list, "gemma"), vec!["gemma"]);
        assert!(lms_idle_ids(&list, "qwen").is_empty());
    }

    #[test]
    fn counts_local_users_once() {
        let new = || Llm::new(String::new(), false, vec![]);
        let before = LOCAL_USERS.load(Ordering::SeqCst);
        let (a, b, idle) = (new(), new(), new());
        a.use_local();
        a.use_local();
        b.use_local();
        assert_eq!(LOCAL_USERS.load(Ordering::SeqCst), before + 2);
        drop(idle);
        drop(a);
        assert_eq!(LOCAL_USERS.load(Ordering::SeqCst), before + 1);
        drop(b);
        assert_eq!(LOCAL_USERS.load(Ordering::SeqCst), before);
    }

    #[test]
    fn repairs_raw_newlines_in_strings() {
        let raw = "{\"post\": \"Dòng 1\nDòng 2 có \\\"ngoặc\\\"\", \"image_title\": \"A\"}";
        let v = extract_json(raw).unwrap();
        assert_eq!(v["post"], "Dòng 1\nDòng 2 có \"ngoặc\"");
    }

    #[test]
    fn json_from_fenced_and_think() {
        let v =
            extract_json("<think>hmm {x}</think>\n```json\n{\"score\": 85, \"fixes\": \"a\"}\n```")
                .unwrap();
        assert_eq!(v["score"], 85);
    }

    #[test]
    fn picks_gemini_flash_stable() {
        let ids: Vec<String> = [
            "models/gemini-2.0-flash",
            "models/gemini-2.5-flash",
            "models/gemini-2.5-flash-lite",
            "models/gemini-3-flash-preview",
            "models/text-embedding-004",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            pick_models(
                "https://generativelanguage.googleapis.com/v1beta/openai",
                &ids
            )[0],
            "gemini-2.5-flash"
        );
    }

    #[test]
    fn picks_openrouter_free() {
        let ids: Vec<String> = [
            "openai/gpt-5",
            "deepseek/deepseek-chat:free",
            "meta-llama/llama-3.3-70b-instruct:free",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            pick_models("https://openrouter.ai/api/v1", &ids)[0],
            "deepseek/deepseek-chat:free"
        );
    }

    #[test]
    fn gemini_real_list_prefers_latest_alias_not_omni() {
        let ids: Vec<String> = [
            "gemini-flash-latest",
            "gemini-2.5-flash",
            "gemini-3.5-flash",
            "gemini-3.7-flash",
            "gemini-3.8-flash",
            "gemini-omni-1.2-flash",
            "gemini-3-flash-preview",
            "gemini-3.8-flash-tts",
            "gemini-flash-lite-latest",
            "gemini-3.1-flash-lite",
        ]
        .iter()
        .map(|s| format!("models/{s}"))
        .collect();
        let l = pick_models(
            "https://generativelanguage.googleapis.com/v1beta/openai",
            &ids,
        );
        assert_eq!(
            l,
            vec![
                "gemini-flash-latest",
                "gemini-3.8-flash",
                "gemini-3.7-flash",
                "gemini-3.5-flash"
            ]
        );
    }

    #[test]
    fn ollama_prefers_gemma4_and_skips_non_chat() {
        let ids: Vec<String> = ["qwen2.5:14b", "gemma4:12b", "nomic-embed-text:latest"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            pick_models("http://localhost:11434/v1", &ids)[0],
            "gemma4:12b"
        );
        let groq: Vec<String> = ["canopylabs/orpheus-v1-english", "openai/gpt-oss-120b"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(!pick_models("https://api.groq.com/openai/v1", &groq)
            .iter()
            .any(|m| m.contains("orpheus")));
    }

    #[test]
    fn lmstudio_prefers_gemma4_skips_embeddings() {
        let ids: Vec<String> = [
            "text-embedding-nomic-embed-text-v1.5",
            "qwen/qwen3-14b",
            "google/gemma-4-12b",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let l = pick_models("http://localhost:1234/v1", &ids);
        assert_eq!(l[0], "google/gemma-4-12b");
        assert!(!l.iter().any(|m| m.contains("embed")));
    }

    #[test]
    fn shrink_from_groq_message() {
        let r = shrink_ratio("Limit 8000, Requested 10121, please reduce");
        assert!((r - 0.632).abs() < 0.01, "{r}");
    }
}
