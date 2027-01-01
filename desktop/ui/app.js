// ShortPilot desktop — giao diện (JS thuần, không cần build). Gọi lõi Rust qua Tauri.
const T = window.__TAURI__;
const invoke = T.core.invoke;
const fileSrc = (p) => T.core.convertFileSrc(p);
const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

let CFG = null; // config.toml (JSON)
let TEMPLATES = [];
let KINDS = [];
let MUSIC = []; // kho nhạc miễn phí
let DATA_DIR = "";
let FFMPEG = null;
let cur = null; // { project, dir, cover }
let logNext = 0;

const KIND_LABEL = { hf: "Điện thoại dựng sẵn (HyperFrames)", list_intro: "Top N: mở đầu (lưới logo)", list_item: "Top N: 1 nhịp của repo", list_outro: "Top N: bảng tổng hợp", graph: "Đồ thị tự vẽ (kiểu Manim)", morph: "Hình biến hình (kiểu Manim)", hook: "Mở đầu (hook)", bullets: "Gạch đầu dòng", diagram: "Sơ đồ quy trình", compare: "So sánh A vs B", code: "Code", terminal: "Terminal", stock: "Minh hoạ", stick: "Người que", toon: "Hoạt hình 3D", repo_intro: "Repo: giới thiệu", readme: "Repo: README (zoom + khoanh)", usecase: "Repo: áp dụng 01/02…", demo: "Demo màn hình (con trỏ tự bấm)", ask: "Câu hỏi cuối", outro: "Kết (kêu gọi)" };
const HF_BLOCKS = { ai_chat: "Hỏi AI trên điện thoại", ai_table: "ChatGPT trả lời bằng bảng", notify: "Thông báo dồn dập", notes: "Ghi chú viết tay" };
const WIDGETS = { card: "Thẻ repo (ảnh GitHub)", stars: "Số sao đếm tăng", terminal: "Terminal tự gõ lệnh", code: "Code tự gõ", check: "Danh sách tích" };
const CURVES_UI = { up: "Tăng đều", exp: "Tăng vọt", log: "Tăng nhanh rồi chững", down: "Giảm", wave: "Lên xuống", peak: "Lên đỉnh rồi giảm" };
const TONES_UI = { "": "Mặc định", red: "Đỏ (vấn đề, cảnh báo)", green: "Xanh lá (điểm tốt)", blue: "Xanh dương", orange: "Cam", purple: "Tím", yellow: "Vàng" };
const SETTINGS = { office: "Văn phòng", home: "Trong nhà", street: "Đường phố", classroom: "Lớp học (bảng đen)", server_room: "Phòng server", space: "Vũ trụ", park: "Công viên", stage: "Sân khấu", globe: "Địa cầu" };
const SCREENS = { form: "Điền form", list: "Danh sách việc", chat: "Khung chat", terminal: "Terminal" };
const CAMERAS = { "": "Tự động", dolly: "Đẩy vào", orbit: "Xoay quanh", pan: "Lia ngang", close: "Cận cảnh", wide: "Toàn cảnh" };
const POSES = { stand: "Đứng", point: "Chỉ tay", think: "Suy nghĩ", shrug: "Nhún vai", wave: "Vẫy tay", laptop: "Gõ laptop", celebrate: "Ăn mừng", facepalm: "Ôm mặt", run: "Chạy" };
const MOODS = { neutral: "Bình thường", happy: "Vui", sad: "Buồn", angry: "Giận", surprised: "Ngạc nhiên", confused: "Bối rối" };
const opt = (map, sel) => Object.entries(map).map(([k, l]) => `<option value="${k}" ${k === sel ? "selected" : ""}>${l}</option>`).join("");
function actorsHtml(sc) {
  const list = [...(sc.actors || [])];
  while (list.length < 2) list.push({ name: "", pose: "stand", mood: "neutral", say: "" });
  return `<label>Nhân vật (để trống tên nhân vật 2 nếu chỉ có 1 người)</label>` + list
    .slice(0, 2)
    .map(
      (a, j) => `<div class="actor" data-j="${j}" style="display:grid;grid-template-columns:130px 120px 120px 1fr;gap:6px;margin-bottom:6px">
        <input type="text" data-a="name" value="${esc(a.name)}" placeholder="${j ? "Senior" : "Dev mới"}" aria-label="Tên">
        <select data-a="pose" aria-label="Tư thế">${opt(POSES, a.pose)}</select>
        <select data-a="mood" aria-label="Biểu cảm">${opt(MOODS, a.mood)}</select>
        <input type="text" data-a="say" value="${esc(a.say)}" placeholder="Câu trong bóng thoại (ngắn)" aria-label="Lời thoại"></div>`
    )
    .join("");
}
const voiceLabel = (id) => (VOICES || []).find((v) => v[0] === id)?.[1] || id;
// lọc giọng theo ngôn ngữ video (giọng ElevenLabs và Edge Multilingual đọc được nhiều thứ tiếng)
const voiceOptions = (sel, lang) => {
  const list = (VOICES || [[sel, sel, "vi"]]).filter(([id, , loc]) => !lang || id === sel || loc === "multi" || id.includes("Multilingual") || (loc || "").toLowerCase().startsWith(lang));
  return list.map(([id, l]) => `<option value="${esc(id)}" ${id === sel ? "selected" : ""}>${esc(l)}</option>`).join("");
};
const EN_VOICE = "en-US-AndrewMultilingualNeural";
let BEST = {}; // giọng mặc định hay nhất có sẵn theo ngôn ngữ (backend chọn)
const STATUS = {
  draft: ["Nháp", "neutral"],
  ready: ["Có kịch bản", "info"],
  rendering: ["Đang dựng", "warn"],
  done: ["Đã dựng", "ok"],
  error: ["Lỗi", "err"],
};
// thẻ nền tảng đã đăng (bấm để mở bài), + thẻ đang chờ đăng
const PLAT_TAG = { youtube: ["yt", "▶ YouTube"], facebook: ["fb", "f Page"], tiktok: ["tt", "♪ TikTok"] };
function postTags(p) {
  const seen = new Set();
  const tags = (p.posts || [])
    .filter((x) => !x.error && PLAT_TAG[x.platform] && !seen.has(x.platform) && seen.add(x.platform))
    .map((x) => {
      const [cls, label] = PLAT_TAG[x.platform];
      const tip = `Đã đăng ${(x.at || "").slice(0, 16).replace("T", " ")}${x.url ? "" : " · nằm trong hộp nháp TikTok"}`;
      return x.url ? `<a href="#" class="tag ${cls}" data-ext="${esc(x.url)}" title="${esc(tip)}">${label}</a>` : `<span class="tag ${cls}" title="${esc(tip)}">${label}${x.platform === "tiktok" ? " · nháp" : ""}</span>`;
    });
  if (p.queued && !p.rejected) tags.push(`<span class="tag info" title="Đã xếp lịch, chờ đến giờ đăng">🗓 Chờ đăng</span>`);
  return tags.length ? `<div class="row wrap" style="gap:4px">${tags.join("")}</div>` : "";
}
const tag = (s) => {
  const [l, c] = STATUS[s] || STATUS.draft;
  return `<span class="tag ${c}"><span class="pip" aria-hidden="true"></span>${l}</span>`;
};

function toast(msg) {
  const t = $("#toast");
  t.textContent = msg;
  t.classList.add("show");
  clearTimeout(toast._t);
  toast._t = setTimeout(() => t.classList.remove("show"), 4000);
}

async function call(cmd, args = {}, okMsg) {
  try {
    const r = await invoke(cmd, args);
    if (okMsg) toast(typeof okMsg === "function" ? okMsg(r) : okMsg);
    return r;
  } catch (e) {
    toast("Lỗi: " + e);
    throw e;
  }
}

// ---------------- Điều hướng ----------------
function go(page) {
  $$("nav.sidebar button[data-go]").forEach((b) => b.classList.toggle("active", b.dataset.go === page));
  $$(".page").forEach((p) => p.classList.toggle("active", p.id === "p-" + page));
  if (page === "projects") loadProjects();
  if (page === "publish") loadPublish();
  if (page === "ideas") loadIdeas();
  if (page === "settings") invoke("get_settings").then((x) => { CFG = x.config; BEST = x.best_voice || {}; renderSettings(); });
  if (page === "log") pollLogs();
}
document.addEventListener("click", (e) => {
  const g = e.target.closest("[data-go]");
  if (g) go(g.dataset.go);
  const x = e.target.closest("[data-ext]");
  if (x) {
    e.preventDefault();
    T.opener.openUrl(x.dataset.ext);
  }
});

// ---------------- Thanh tác vụ ----------------
async function pollStatus() {
  try {
    const s = await invoke("status");
    const bar = $("#busybar");
    if (s.busy) {
      bar.classList.add("show");
      $("#busy-label").textContent = s.busy + "…";
      $("#busy-hint").textContent = (s.last || "").replace(/^\s*(INFO|WARN|DEBUG)\s*/, "");
    } else bar.classList.remove("show");
  } catch (_) {}
}
setInterval(pollStatus, 700);
$("#busy-cancel").onclick = () => call("cancel", {}, "Đã huỷ");

// ---------------- Tạo video ----------------
function renderTemplates() {
  const groups = {};
  TEMPLATES.forEach((t) => (groups[t.group] = groups[t.group] || []).push(t));
  $("#tpl").innerHTML = Object.entries(groups)
    .map(([g, ts]) => `<optgroup label="${esc(g)}">${ts.map((t) => `<option value="${t.id}" ${t.ready ? "" : "disabled"}>${esc(t.name)}${t.ready ? "" : " (sắp có)"}</option>`).join("")}</optgroup>`)
    .join("");
  const desc = () => {
    const t = TEMPLATES.find((t) => t.id === $("#tpl").value);
    $("#tpl-desc").textContent = t?.description || "";
    $("#topic").placeholder = t?.id === "repo_list" ? "Ví dụ: 5 repo AI agent miễn phí · 7 repo GitHub làm video · hoặc dán nhiều link repo cách nhau dấu cách" : t?.id === "repo_review" ? "Dán link repo, ví dụ: https://github.com/opendatalab/MinerU (có thể thêm ghi chú: review cho người mới, nhấn mạnh bảo mật…)" : t?.id === "ai_tool" ? "Dán link hoặc nội dung giới thiệu công cụ, ví dụ: https://… (nói rõ công cụ làm được việc gì)" : "Ví dụ: Docker là gì? Giải thích cho người mới bằng ví dụ đời thường";
    // mỗi thể loại có giọng hợp sẵn (IT: giọng nam), người dùng vẫn đổi được
    const lang = $("#lang").value;
    $("#voice").innerHTML = voiceOptions(BEST[lang] || (lang === "en" ? EN_VOICE : CFG.voice.voice), lang);
  };
  $("#tpl").onchange = desc;
  $("#lang").onchange = desc;
  desc();
}

// ---------------- Loạt video ----------------
let SERIES = [];
async function loadSeries() {
  try {
    SERIES = await invoke("series_list");
  } catch (_) {
    SERIES = [];
  }
  const sel = $("#series");
  const keep = sel.value;
  sel.innerHTML = `<option value="">Không</option>` + SERIES.map((x) => `<option value="${esc(x.id)}">${esc(x.name)} · tập ${Math.max(1, x.next)}</option>`).join("");
  if (SERIES.some((x) => x.id === keep)) sel.value = keep;
  onSeriesPick();
}
function onSeriesPick() {
  const s = SERIES.find((x) => x.id === $("#series").value);
  $("#tpl").disabled = !!s;
  if (s) {
    $("#tpl").value = s.template;
    $("#tpl").dispatchEvent(new Event("change"));
    $("#topic").placeholder = `Tập ${Math.max(1, s.next)} của "${s.name}". Để trống = AI tự chọn chủ đề hợp loạt từ tin hot / GitHub`;
  }
}
$("#series").onchange = onSeriesPick;

$("#btn-write").onclick = async () => {
  const topic = $("#topic").value.trim();
  const series = $("#series").value;
  if (!topic && !series) return toast("Nhập chủ đề trước đã");
  const p = await call("new_project", { topic, template: $("#tpl").value, seconds: +$("#secs").value, voice: $("#voice").value, language: $("#lang").value, series: series || null });
  if (series) loadSeries();
  await openProject(p.id);
  toast(`Kịch bản xong (${p.provider}). Sửa nếu cần rồi bấm "Dựng video".`);
};

$("#st-new").onclick = () => {
  cur = null;
  $("#topic").value = "";
  $("#idea").style.display = "";
  $("#editor").style.display = "none";
  $("#st-new").style.display = "none";
  $("#phone").innerHTML = `<div class="ph-empty muted">Video sẽ hiện ở đây</div>`;
  $("#side-info").innerHTML = "";
};

let PUB = { connected: [], queue: [], telegram: false };
const loadPub = () => invoke("publish_status").then((x) => (PUB = x)).catch(() => {});
async function openProject(id) {
  cur = await call("get_project", { id });
  await loadPub();
  if (cur.project.auto && !cur.project.reviewed) invoke("mark_reviewed", { id }).catch(() => {});
  go("studio");
  $("#idea").style.display = "none";
  $("#st-new").style.display = "";
  renderEditor();
  renderSide();
}

function sceneHtml(sc, i, n) {
  const k = sc.type;
  const opts = KINDS.map((x) => `<option value="${x}" ${x === k ? "selected" : ""}>${KIND_LABEL[x] || x}</option>`).join("");
  let extra = "";
  const toonExtra =
    k === "toon"
      ? `<div class="two" style="grid-template-columns:1fr 1fr"><div><label>Bối cảnh 3D</label><select data-k="setting">${opt(SETTINGS, sc.setting || "park")}</select></div><div><label>Camera</label><select data-k="camera">${opt(CAMERAS, sc.camera || "")}</select></div></div>`
      : "";
  const repoExtra = ["repo_intro", "readme", "usecase", "ask"].includes(k)
    ? `${k === "readme" ? `<label>Câu trích nguyên văn trong README để zoom + khoanh</label><input type="text" data-k="focus" value="${esc(sc.focus)}" placeholder="Copy đúng 1 câu ngắn trong README">` : ""}
       <label>Màu nhấn</label><select data-k="tone">${opt(TONES_UI, sc.tone || "")}</select>
       <div class="muted small" style="margin-top:4px">Tiêu đề 2 màu: viết "Dòng trắng|dòng màu", ví dụ "Agent thường|bị chặn ở đâu?"</div>`
    : "";
  const demoExtra =
    k === "demo"
      ? `<div class="two" style="grid-template-columns:1fr 1fr"><div><label>Kiểu màn hình</label><select data-k="setting">${opt(SCREENS, sc.setting || "list")}</select></div><div><label>Tên trên thanh cửa sổ</label><input type="text" data-k="focus" value="${esc(sc.focus)}" placeholder="Quản lý sản phẩm"></div></div>
       <div class="muted small" style="margin-top:4px">Tiêu đề 2 màu: viết "Phần đen|phần xanh", ví dụ "Tự điền|cả trang bán hàng"</div>`
      : "";
  const accentNote = `<div class="muted small" style="margin-top:4px">Tô màu: bọc từ trong dấu sao, ví dụ "Viết *HTML* là ra video", hoặc "Phần đen|phần màu"</div>`;
  const listExtra =
    k === "list_item"
      ? `<div class="two" style="grid-template-columns:1fr 1fr"><div><label>Kiểu minh hoạ</label><select data-k="setting">${opt(WIDGETS, sc.setting || "card")}</select></div><div><label>Nhãn nghiêng (tuỳ chọn)</label><input type="text" data-k="keywords" value="${esc(sc.keywords)}" placeholder="TypeScript · MIT"></div></div>${accentNote}
         ${["terminal", "code"].includes(sc.setting) ? `<label>${sc.setting === "terminal" ? "Lệnh (mỗi dòng 1 lệnh)" : "Code (tối đa ~11 dòng)"}</label><textarea class="mono" rows="${Math.max(3, (sc.code || "").split("\n").length + 1)}" data-k="code">${esc(sc.code)}</textarea>` : ""}
         <div class="muted small" style="margin-top:4px">Repo: ${esc(sc.focus || "")}</div>`
      : k === "list_intro" || k === "list_outro"
      ? `${accentNote}<div class="muted small" style="margin-top:4px">Danh sách repo lấy tự động theo thứ tự các nhịp bên dưới.</div>`
      : k === "hf"
      ? `<label>Block</label><select data-k="setting">${opt(HF_BLOCKS, sc.setting || "ai_chat")}</select>`
      : k === "graph"
      ? `<label>Kiểu đường</label><select data-k="setting">${opt(CURVES_UI, sc.setting || "up")}</select>${accentNote}`
      : k === "morph"
      ? accentNote
      : "";
  const itemLabel = {
    hf: { ai_chat: "7 dòng: câu hỏi · trả lời 1 · trả lời 2 · câu dẫn · ý 1 · ý 2 · ý 3", ai_table: 'Câu hỏi · câu mở đầu · rồi 4 dòng "Nhu cầu | Nên dùng | Vì sao"', notify: "Tiêu đề thông báo · rồi 4 dòng thông báo", notes: "Tiêu đề dòng 1 · tiêu đề dòng 2 · rồi 7 dòng ghi chú" }[sc.setting || "ai_chat"],
    graph: "Nhãn trục ngang / nhãn trục dọc / công thức (mỗi dòng 1, dòng 3 tuỳ chọn)",
    morph: "Các bước biến hình (2–4 nhãn ngắn, mỗi dòng 1)",
    demo: 'Nội dung màn hình (mỗi dòng 1 ý). Form: "Tên ô: nội dung" · Chat: dòng đầu là người dùng, sau là AI · Terminal: lệnh bắt đầu bằng "$ "',
    bullets: "Các ý (mỗi dòng 1 ý)",
    terminal: 'Các dòng terminal (lệnh bắt đầu bằng "$ ")',
    diagram: "Các bước (mỗi dòng 1 bước, 2–4 bước)",
    repo_intro: "Nhãn (mỗi dòng 1 nhãn, có emoji đầu)",
    readme: "Nhãn dưới khung README (mỗi dòng 1 nhãn, có emoji đầu)",
    usecase: "Dòng ví dụ minh hoạ (tuỳ chọn)",
    compare: 'Mỗi dòng dạng "A | B" — dòng đầu là tên 2 thứ, các dòng sau là điểm khác nhau',
  }[k];
  if (k === "list_item" && sc.setting === "check") extra = `<label>Các dòng tích (dòng bắt đầu bằng "!" hoặc "$" tô màu cảnh báo)</label><textarea rows="${Math.max(3, (sc.items || []).length + 1)}" data-k="items">${esc((sc.items || []).join("\n"))}</textarea>`;
  else if (itemLabel)
    extra = `<label>${itemLabel}</label><textarea class="${k === "terminal" ? "mono" : ""}" rows="${Math.max(3, (sc.items || []).length + 1)}" data-k="items">${esc((sc.items || []).join("\n"))}</textarea>`;
  if (k === "code")
    extra = `<div class="two"><div><label>Code (tối đa ~11 dòng, 40 ký tự/dòng)</label><textarea class="mono" rows="${Math.max(4, (sc.code || "").split("\n").length + 1)}" data-k="code">${esc(sc.code)}</textarea></div><div><label>Ngôn ngữ</label><input type="text" data-k="lang" value="${esc(sc.lang)}" placeholder="python"></div></div>`;
  return `<div class="scene" data-i="${i}">
    <div class="scene-head"><span class="num">${i + 1}</span><select data-k="type" aria-label="Loại cảnh">${opts}</select>
      <span class="muted small" style="flex:1">${(sc.narration || "").split(/\s+/).filter(Boolean).length} từ</span>
      <button class="btn icon" data-act="up" ${i === 0 ? "disabled" : ""} aria-label="Lên">↑</button>
      <button class="btn icon" data-act="down" ${i === n - 1 ? "disabled" : ""} aria-label="Xuống">↓</button>
      <button class="btn icon danger" data-act="del" aria-label="Xoá cảnh">✕</button></div>
    <label>Lời đọc</label><textarea class="prose" rows="2" data-k="narration">${esc(sc.narration)}</textarea>
    <label>Chữ trên màn hình</label><input type="text" data-k="text" value="${esc(sc.text)}">
    ${extra}
    ${toonExtra}
    ${repoExtra}
    ${demoExtra}
    ${listExtra}
    ${k === "stick" || k === "toon" ? actorsHtml(sc) : ""}
    ${k === "toon" ? `<label>Chữ trên bảng (chỉ dùng ở bối cảnh Lớp học, mỗi dòng 1 ý)</label><textarea rows="2" data-k="items">${esc((sc.items || []).join("\n"))}</textarea>` : ""}
    ${["code", "terminal", "demo", "outro", "list_intro", "list_item", "list_outro", "graph", "morph", "hf"].includes(k) ? "" : `<label>${k === "stick" || k === "toon" ? "Đạo cụ (icon nổi: docker, server, bug…)" : "Icon minh hoạ"} (cách nhau dấu phẩy, theo thứ tự ý/bước: docker, python, server, database…)</label><input type="text" data-k="icons" value="${esc((sc.icons || []).join(", "))}" placeholder="docker">`}
    ${k === "hook" || k === "stock" ? `<label>Từ khoá video nền (tiếng Anh, Pexels)</label><input type="text" data-k="keywords" value="${esc(sc.keywords)}" placeholder="programmer laptop night">` : ""}
  </div>`;
}

const HOOK_LABEL = { quote: "Câu thoại", moment: "Khoảnh khắc tệ nhất", problem: "Gọi tên vấn đề" };
const HOOK_HINT = {
  quote: 'Mở bằng nguyên văn 1 câu nói thật. VD: "Thôi dẹp đi em." Chồng tớ nói câu đó đúng ngày tớ lỗ 20 triệu.',
  moment: "Thời điểm + hành động + cảm xúc. VD: 11 giờ đêm, tớ ngồi đếm hàng tồn và bật khóc.",
  problem: "Gọi tên nỗi đau người xem. VD: Nếu bạn từng lỗ vì nhập hàng theo cảm tính, nghe tớ kể chuyện này.",
};
function hooksHtml(s, p) {
  const hooks = [...(s.hooks || [])];
  for (const st of ["quote", "moment", "problem"]) if (!hooks.some((h) => h.style === st)) hooks.push({ style: st, text: "", narration: "" });
  const sel = p.hook || 0;
  return `<div class="card" id="hooks">
    <div class="row between"><h3 style="margin:0">3 cách mở đầu (hook) — thử A/B/C</h3><span class="muted small">Phần sau hook giữ nguyên. Chọn bản chính để dựng 1 video.</span></div>
    ${hooks
      .slice(0, 3)
      .map((h, i) => {
        const n = (h.narration || "").split(/\s+/).filter(Boolean).length;
        return `<div class="hook" data-h="${i}" data-style="${h.style}" style="border-top:1px solid var(--border);padding:10px 0">
        <div class="row"><label class="inline"><input type="radio" name="hook-main" value="${i}" ${i === sel ? "checked" : ""}> <b>Bản ${"ABC"[i]}</b> · ${HOOK_LABEL[h.style]}</label>
        <span class="muted small" style="flex:1">${HOOK_HINT[h.style]}</span><span class="small ${n > 15 ? "" : "muted"}" style="${n > 15 ? "color:var(--warning)" : ""}">${n}/15 từ</span></div>
        <div class="two" style="grid-template-columns:1fr 260px;margin-top:6px"><textarea class="prose" rows="2" data-hk="narration" placeholder="Lời đọc hook (dưới 15 từ)">${esc(h.narration)}</textarea>
        <input type="text" data-hk="text" value="${esc(h.text)}" placeholder="Chữ lớn trên màn hình"></div></div>`;
      })
      .join("")}
  </div>`;
}

function renderEditor() {
  const p = cur.project;
  const s = p.script || { title: "", caption: "", hashtags: [], scenes: [] };
  const words = s.scenes.reduce((a, x) => a + (x.narration || "").split(/\s+/).filter(Boolean).length, 0);
  const tpl = TEMPLATES.find((t) => t.id === p.template);
  $("#editor").style.display = "";
  $("#editor").innerHTML = `
    <div class="card">
      <div class="row between"><h3 style="margin:0">Kịch bản</h3><div class="row">${postTags(p)}${tag(p.status)}<span class="muted small">${esc(tpl?.name || p.template)} · ${p.language === "en" ? "English" : "Tiếng Việt"} · ${p.provider ? "AI: " + esc(p.provider) : ""}</span></div></div>
      <div class="muted small" style="margin:6px 0 10px">Chủ đề: ${esc(p.topic)}</div>
      <label class="small muted" style="font-weight:600">Tiêu đề video</label>
      <input type="text" id="ed-title" value="${esc(s.title)}">
      <div class="row" style="margin-top:10px"><label class="inline small">Giọng đọc <select id="ed-voice">${voiceOptions(p.voice || CFG.voice.voice, p.language || "vi")}</select></label><button class="btn icon" id="ed-voice-play" aria-label="Nghe thử giọng">▶ Nghe thử</button></div>
      <div class="row wrap" style="margin-top:10px"><label class="inline small" style="white-space:nowrap">Nhạc nền <select id="ed-music" style="max-width:240px">${musicOptions(p.music || "")}</select></label><button class="btn icon" id="ed-music-play" aria-label="Nghe thử nhạc" ${musicId(p) ? "" : "disabled"}>▶ Nghe thử</button></div>
      <div class="muted small" style="margin-top:8px">${s.scenes.length} cảnh · ${words} từ · khoảng ${Math.round(words / 3)} giây</div>
    </div>
    ${hooksHtml(s, p)}
    <div id="scenes">${s.scenes.map((sc, i) => sceneHtml(sc, i, s.scenes.length)).join("")}</div>
    <button class="btn" id="add-scene">+ Thêm cảnh</button>
    <div class="card" style="margin-top:16px">
      <h3>Nội dung đăng bài</h3>
      <textarea class="prose" rows="3" id="ed-caption" placeholder="Caption">${esc(s.caption)}</textarea>
      <input type="text" id="ed-tags" style="margin-top:8px" value="${esc((s.hashtags || []).join(" "))}" placeholder="#hashtag">
    </div>
    <div class="editor-actions">
      <button class="btn" id="ed-rewrite">Viết lại bằng AI…</button>
      <span style="flex:1"></span>
      <span class="muted small" id="ed-saved"></span>
      <button class="btn big" id="ed-render-ab" title="Dựng 3 video chỉ khác hook + 1 video ghép 3 hook có nhãn A/B/C">Dựng 3 bản A/B/C</button>
      <button class="btn primary big" id="ed-render">${p.status === "done" ? "Dựng lại video" : "Dựng video"}</button>
    </div>`;
  bindEditor();
}

const MUSIC_MOODS = { tech: "Công nghệ, giải thích", news: "Tin nhanh", upbeat: "Vui tươi", funny: "Hài hước", calm: "Nhẹ nhàng", tense: "Căng thẳng, bí ẩn", epic: "Hùng tráng", emotional: "Xúc động" };
const MUSIC_AUTO = { auto: "AI tự chọn (nhạc miễn phí)", own: "Nhạc của bạn (trong Cài đặt)", off: "Không nhạc (theo Cài đặt)" };
// bài sẽ nghe thử: bài tự chọn, không thì bài AI đã chọn ở lần dựng trước
const musicId = (p) => (p.music === "off" ? "" : p.music || (p.music_pick?.free ? p.music_pick.track : ""));
let musicAudio = null;
function stopMusic() {
  musicAudio?.pause();
  musicAudio = null;
  const b = $("#ed-music-play");
  if (b) b.textContent = "▶ Nghe thử";
}
function musicOptions(sel) {
  const o = (v, l) => `<option value="${esc(v)}" ${v === sel ? "selected" : ""}>${esc(l)}</option>`;
  return (
    o("", MUSIC_AUTO[CFG.video.music_mode] || MUSIC_AUTO.auto) +
    o("off", "Không dùng nhạc") +
    Object.entries(MUSIC_MOODS)
      .map(([m, l]) => `<optgroup label="${l}">${MUSIC.filter((t) => t.mood === m).map((t) => o(t.id, `${t.title} — ${t.artist}`)).join("")}</optgroup>`)
      .join("")
  );
}

function readScript() {
  const s = JSON.parse(JSON.stringify(cur.project.script || { scenes: [] }));
  s.title = $("#ed-title").value;
  s.caption = $("#ed-caption").value;
  s.hashtags = $("#ed-tags").value.split(/\s+/).filter(Boolean);
  s.hooks = $$("#hooks .hook")
    .map((el) => ({ style: el.dataset.style, narration: $('[data-hk="narration"]', el).value.trim(), text: $('[data-hk="text"]', el).value.trim() }))
    .filter((h) => h.narration);
  // cảnh mở đầu luôn đồng bộ với hook đang chọn làm bản chính
  const mainIdx = +($('input[name="hook-main"]:checked')?.value || 0);
  const mh = s.hooks[mainIdx] || s.hooks[0];
  if (mh && s.scenes[0]) {
    s.scenes[0].narration = mh.narration;
    if (mh.text) s.scenes[0].text = mh.text;
  }
  $$("#scenes .scene").forEach((el) => {
    const sc = s.scenes[+el.dataset.i];
    if (["stick", "toon"].includes(sc.type) || ["stick", "toon"].includes($('[data-k="type"]', el).value)) {
      sc.actors = $$(".actor", el)
        .map((r) => ({ name: $('[data-a="name"]', r).value.trim(), pose: $('[data-a="pose"]', r).value, mood: $('[data-a="mood"]', r).value, say: $('[data-a="say"]', r).value.trim() }))
        .filter((a, j) => j === 0 || a.name || a.say);
    }
    $$("[data-k]", el).forEach((f) => {
      const k = f.dataset.k;
      if (k === "items") sc[k] = f.value.split("\n").map((x) => x.trimEnd()).filter((x) => x.trim());
      else if (k === "icons") sc[k] = f.value.split(",").map((x) => x.trim()).filter(Boolean);
      else sc[k] = f.value;
    });
  });
  return s;
}

let saveTimer = null;
function scheduleSave() {
  $("#ed-saved").textContent = "Đang lưu…";
  clearTimeout(saveTimer);
  saveTimer = setTimeout(saveNow, 500);
}
async function saveNow() {
  clearTimeout(saveTimer);
  if (!cur) return;
  const script = readScript();
  const hook = +($('input[name="hook-main"]:checked')?.value || 0);
  cur.project = await call("save_script", { id: cur.project.id, script, voice: $("#ed-voice")?.value || null, hook, music: $("#ed-music")?.value ?? null });
  $("#ed-saved").textContent = "Đã lưu";
}

function bindEditor() {
  $("#editor").addEventListener("input", (e) => {
    if (e.target.matches("input, textarea")) scheduleSave();
  });
  $("#ed-voice-play").onclick = async () => {
    const text = cur.project.script?.scenes?.[0]?.narration || "Xin chào, đây là giọng đọc cho video của bạn.";
    const p = await call("preview_voice", { text, voice: $("#ed-voice").value, rate: CFG.voice.rate });
    new Audio(fileSrc(p)).play();
  };
  stopMusic();
  $("#ed-music-play").onclick = async () => {
    if (musicAudio) return stopMusic();
    const b = $("#ed-music-play");
    b.disabled = true;
    b.textContent = "Đang tải…";
    try {
      const f = await call("preview_music", { id: musicId(cur.project) });
      musicAudio = new Audio(fileSrc(f));
      musicAudio.volume = 0.5;
      musicAudio.onended = stopMusic;
      await musicAudio.play();
      b.textContent = "■ Dừng";
    } catch (_) {
      stopMusic();
    } finally {
      b.disabled = false;
    }
  };
  $("#editor").addEventListener("change", async (e) => {
    if (e.target.id === "ed-music") {
      stopMusic();
      await saveNow();
      $("#ed-music-play").disabled = !musicId(cur.project);
      return;
    }
    if (e.target.id === "ed-voice" || e.target.dataset.a) return saveNow();
    if (e.target.name === "hook-main") {
      await saveNow();
      return renderEditor();
    }
    if (e.target.matches('select[data-k="type"]') || (e.target.matches('select[data-k="setting"]') && e.target.closest(".scene") && ["list_item", "hf"].includes($('[data-k="type"]', e.target.closest(".scene")).value))) {
      cur.project.script = readScript();
      await saveNow();
      renderEditor();
    }
  });
  $("#scenes").onclick = async (e) => {
    const b = e.target.closest("[data-act]");
    if (!b) return;
    const i = +b.closest(".scene").dataset.i;
    const s = readScript();
    if (b.dataset.act === "del") {
      if (!confirm("Xoá cảnh " + (i + 1) + "?")) return;
      s.scenes.splice(i, 1);
    } else {
      const j = b.dataset.act === "up" ? i - 1 : i + 1;
      [s.scenes[i], s.scenes[j]] = [s.scenes[j], s.scenes[i]];
    }
    cur.project.script = s;
    await saveNow();
    renderEditor();
  };
  $("#add-scene").onclick = async () => {
    const s = readScript();
    const at = s.scenes.length && s.scenes[s.scenes.length - 1].type === "outro" ? s.scenes.length - 1 : s.scenes.length;
    s.scenes.splice(at, 0, { type: "bullets", narration: "", text: "", items: [], code: "", lang: "", keywords: "", icons: [], actors: [], setting: "", camera: "", focus: "", tone: "" });
    cur.project.script = s;
    renderEditor();
  };
  $("#ed-rewrite").onclick = async () => {
    const note = prompt("Muốn AI sửa gì? (ví dụ: hook mạnh hơn, thêm ví dụ code, ngắn lại)", "");
    if (note === null) return;
    await saveNow();
    cur.project = await call("rewrite", { id: cur.project.id, note }, "Đã viết lại kịch bản");
    renderEditor();
  };
  $("#ed-render-ab").onclick = async () => {
    await saveNow();
    const id = cur.project.id;
    try {
      await call("render_ab", { id }, "Xong 3 bản A/B/C");
    } finally {
      if (cur && cur.project.id === id) await openProject(id);
    }
  };
  $("#ed-render").onclick = async () => {
    await saveNow();
    const id = cur.project.id;
    try {
      await call("render", { id }, (p) => `Xong video ${p.duration.toFixed(1)} giây`);
    } finally {
      if (cur && cur.project.id === id) await openProject(id);
    }
  };
}

function renderSide() {
  const p = cur?.project;
  if (!p) return;
  if (p.status === "done" && p.video) {
    $("#phone").innerHTML = `<video controls playsinline src="${fileSrc(p.video)}?v=${encodeURIComponent(p.updated)}"></video>`;
  } else if (cur.cover) {
    $("#phone").innerHTML = `<img src="${fileSrc(cur.cover)}" alt="Ảnh bìa">`;
  } else {
    $("#phone").innerHTML = `<div class="ph-empty muted">Bấm "Dựng video" để xem trước.<br>Thường mất 1–3 phút.</div>`;
  }
  const s = p.script;
  const post = s ? `${s.title}\n\n${s.caption}\n\n${(s.hashtags || []).join(" ")}`.trim() : "";
  $("#side-info").innerHTML = `
    ${p.error && p.status !== "error" ? `<div class="card" style="border-color:var(--warning)"><b style="color:var(--warning)">Lưu ý</b><div class="small muted" style="white-space:pre-wrap;margin-top:6px">${esc(p.error)}</div></div>` : ""}
    ${p.status === "error" ? `<div class="card" style="border-color:var(--danger)"><b style="color:var(--danger)">Lỗi khi dựng</b><div class="small muted" style="white-space:pre-wrap;margin-top:6px">${esc(p.error)}</div></div>` : ""}
    ${p.status === "done" ? `<div class="row wrap" style="margin-bottom:12px"><button class="btn" id="sd-open">Mở video</button><button class="btn" id="sd-dir">Mở thư mục</button></div>` : ""}
    ${p.status === "done" && p.music_pick ? `<div class="card"><h3>Nhạc nền</h3><div>${esc(p.music_pick.title)}${p.music_pick.artist ? " — " + esc(p.music_pick.artist) : ""}</div><div class="muted small" style="margin-top:6px">${esc(p.music_pick.why)}${p.music_pick.free ? "<br>Nhạc CC0 (FreePD): dùng được cho video kiếm tiền, không cần ghi nguồn." : ""}</div></div>` : ""}
    ${(p.variants || []).length ? `<div class="card"><h3>Bản thử hook</h3><div class="row wrap">${p.variants.map((v) => `<button class="btn" data-vid="${esc(v.video)}">Bản ${v.label} · ${HOOK_LABEL[v.style] || ""}</button>`).join("")}${p.hooks_reel ? `<button class="btn" data-vid="${esc(p.hooks_reel)}">So sánh 3 hook</button>` : ""}</div><div class="muted small" style="margin-top:8px">Đăng 3 bản (hoặc video so sánh) rồi xem bản nào giữ người xem lâu nhất ở 3 giây đầu.</div></div>` : ""}
    ${p.status === "done" || (p.variants || []).length ? publishCard(p) : ""}
    ${post ? `<div class="card"><div class="row between"><h3 style="margin:0">Nội dung đăng</h3><button class="btn icon" id="sd-copy">Sao chép</button></div><div class="post" style="margin-top:8px">${esc(post)}</div></div>` : ""}
    <div class="muted small">Đăng lên TikTok/Reels: nhớ bật nhãn "Nội dung do AI tạo" nếu dùng hình người hoặc cảnh trông như thật.</div>`;
  $$("[data-vid]").forEach((b) => (b.onclick = () => ($("#phone").innerHTML = `<video controls autoplay playsinline src="${fileSrc(b.dataset.vid)}?v=${Date.now()}"></video>`)));
  $("#sd-copy") && ($("#sd-copy").onclick = () => navigator.clipboard.writeText(post).then(() => toast("Đã sao chép")));
  $("#sd-open") && ($("#sd-open").onclick = () => T.opener.openPath(p.video));
  $("#sd-dir") && ($("#sd-dir").onclick = () => T.opener.revealItemInDir(p.video));
  bindPublish(p);
}

const PLAT = { facebook: "Facebook Reels", youtube: "YouTube Shorts", tiktok: "TikTok" };
function publishCard(p) {
  const posted = (k) => (p.posts || []).find((x) => x.platform === k && !x.error);
  const failed = (k) => (p.posts || []).find((x) => x.platform === k && x.error);
  const rows = Object.entries(PLAT).map(([k, l]) => {
    const on = PUB.connected.includes(k);
    const ok = posted(k);
    const bad = failed(k);
    const state = ok
      ? `<span class="tag ok">Đã đăng</span>${ok.url ? ` <a href="#" data-ext="${esc(ok.url)}" class="small">Xem ↗</a>` : ` <span class="small muted">trong hộp nháp TikTok</span>`}`
      : bad ? `<span class="tag err" title="${esc(bad.error)}">Lỗi</span>` : on ? "" : `<a href="#" data-go="settings" class="small">Chưa kết nối</a>`;
    return `<label class="inline" style="display:flex;gap:8px;align-items:center;padding:3px 0"><input type="checkbox" data-pt="${k}" ${on && !ok && (CFG.publish?.targets || []).includes(k) ? "checked" : ""} ${on && !ok ? "" : "disabled"}>${l} <span style="flex:1"></span>${state}</label>`;
  }).join("");
  const errs = (p.posts || []).filter((x) => x.error).map((x) => `<div class="small" style="color:var(--danger);margin-top:4px">${esc(PLAT[x.platform])}: ${esc(x.error)}</div>`).join("");
  const hasTimes = (CFG.publish?.schedule_mode === "fixed" ? (CFG.publish?.times || []).length : CFG.publish?.per_day) > 0;
  const notes = (p.posts || []).filter((x) => !x.error && x.note).map((x) => `<div class="small" style="color:var(--warning);margin-top:4px">${esc(PLAT[x.platform])}: ${esc(x.note)}</div>`).join("");
  const thumb = cur.thumb ? `<img src="${fileSrc(cur.thumb)}?v=${Date.now()}" alt="Ảnh bìa" style="width:96px;border-radius:8px;flex:none;cursor:zoom-in" id="pb-thumb">` : `<div class="muted small" style="width:96px;flex:none">Chưa có ảnh bìa</div>`;
  return `<div class="card" id="pub-card"><h3>Đăng lên</h3>${rows}${errs}${notes}
    <div class="row" style="gap:10px;align-items:flex-start;margin-top:10px">${thumb}
      <div style="flex:1;min-width:0"><label class="inline small"><input type="checkbox" id="pb-usethumb" ${CFG.publish?.thumbnail !== false ? "checked" : ""}>Kèm ảnh bìa</label>
        <input type="text" id="pb-ttext" value="${esc(p.thumb_text || cur.headline || "")}" placeholder="Để trống = AI thiết kế lại (tít, hình, màu mới)" style="width:100%;margin-top:6px" title="Tít ảnh bìa: dòng 1|dòng màu. Xoá trống rồi bấm tạo lại để AI thiết kế mẫu khác">
        <button class="btn" id="pb-remake" style="margin-top:6px">Tạo lại ảnh bìa</button></div></div>
    <div class="row wrap" style="margin-top:10px">
      <button class="btn primary" id="pb-go" ${PUB.connected.length ? "" : "disabled"}>Đăng ngay</button>
      ${hasTimes ? `<button class="btn" id="pb-queue">${p.queued ? "Bỏ xếp lịch" : "Xếp lịch"}</button>` : ""}
      <button class="btn" id="pb-tg" ${PUB.telegram ? "" : `disabled title="Chưa kết nối Telegram"`}>Gửi Telegram</button>
    </div>
    ${p.queued ? `<div class="muted small" style="margin-top:6px">🗓 Đang chờ đăng, lượt tới ${esc(PUB.next)}</div>` : ""}
    ${PUB.connected.length ? "" : `<div class="muted small" style="margin-top:6px">Kết nối Facebook / YouTube / TikTok trong <a href="#" data-go="settings">Cài đặt → Kênh đăng</a>.</div>`}
  </div>`;
}
function bindPublish(p) {
  $("#pb-go") && ($("#pb-go").onclick = async () => {
    const targets = $$("[data-pt]:checked").map((x) => x.dataset.pt);
    if (!targets.length) return toast("Chọn ít nhất 1 kênh");
    try {
      cur.project = await call("publish", { id: p.id, targets }, "Đã đăng");
    } catch (e) {
      cur = await invoke("get_project", { id: p.id });
    }
    renderSide();
  });
  $("#pb-queue") && ($("#pb-queue").onclick = async () => {
    cur.project = await call("queue_post", { id: p.id, on: !p.queued }, p.queued ? "Đã bỏ khỏi lịch" : "Đã xếp lịch đăng");
    await loadPub();
    renderSide();
  });
  $("#pb-remake") && ($("#pb-remake").onclick = async () => {
    cur.thumb = await call("make_thumb", { id: p.id, text: $("#pb-ttext").value }, "Đã tạo ảnh bìa");
    cur.project.thumb_text = $("#pb-ttext").value;
    renderSide();
  });
  $("#pb-thumb") && ($("#pb-thumb").onclick = () => ($("#phone").innerHTML = `<img src="${fileSrc(cur.thumb)}?v=${Date.now()}" alt="Ảnh bìa">`));
  $("#pb-usethumb") && ($("#pb-usethumb").onchange = (e) => {
    CFG.publish.thumbnail = e.target.checked;
    saveCfg();
  });
  $("#pb-tg") && ($("#pb-tg").onclick = async () => {
    await call("send_telegram", { id: p.id }, "Đã gửi qua Telegram");
  });
}

// ---------------- Ý tưởng hot ----------------
let IDEAS = null;
function tplOptions(sel) {
  return TEMPLATES.filter((t) => t.ready).map((t) => `<option value="${t.id}" ${t.id === sel ? "selected" : ""}>${esc(t.group)} · ${esc(t.name)}</option>`).join("");
}
function renderIdeas() {
  const l = IDEAS;
  if (!l || !l.ideas?.length) {
    $("#id-list").innerHTML = `<div class="muted">Bấm "Tìm chủ đề hot" để AI gợi ý. Thường mất 1–2 phút.</div>`;
    $("#id-meta").textContent = "";
    return;
  }
  $("#id-meta").textContent = `Cập nhật lúc ${(l.created || "").slice(0, 16).replace("T", " ")} · ${l.ideas.length} chủ đề`;
  $("#id-list").innerHTML = l.ideas
    .map(
      (x, i) => `<div class="idea" data-i="${i}">
      <h3>${esc(x.title)}</h3>
      <div>${esc(x.angle)}</div>
      <div class="why">🔥 ${esc(x.why)}</div>
      <div class="src muted">Nguồn: ${x.source_url ? `<a href="#" data-url="${esc(x.source_url)}">${esc(x.source_title)}</a>` : esc(x.source_title)}</div>
      <div class="acts"><select data-f="tpl">${tplOptions(x.template)}</select>
        <select data-f="secs"><option value="30">30s</option><option value="45" selected>45s</option><option value="60">60s</option></select>
        <span style="flex:1"></span><button class="btn primary" data-act="make">Làm video</button></div>
    </div>`
    )
    .join("");
}
async function loadAuto() {
  try {
    const a = await invoke("autopilot_status");
    const last = a.last_run ? `Lần trước: ${a.last_run.slice(0, 16).replace("T", " ")} (${a.last_result})` : "Chưa chạy lần nào";
    $("#auto-info").textContent = a.enabled
      ? `Đang bật · lượt tới: ${a.next} · ${last} · đã làm ${a.seen} tin`
      : `Đang tắt · bật trong Cài đặt → Tự động để app tự quét tin và làm video mỗi ngày. ${last}`;
  } catch (_) {}
}
$("#auto-now").onclick = async () => {
  const v = await call("autopilot_run_now", {}, (r) => `Tự động xong ${r.length} video, xem ở mục Dự án`);
  loadAuto();
  if (v?.length) go("projects");
};

async function loadIdeas() {
  loadAuto();
  if (!IDEAS) IDEAS = await call("get_ideas");
  if (IDEAS?.language) $("#id-lang").value = IDEAS.language;
  renderIdeas();
}
$("#id-find").onclick = async () => {
  IDEAS = await call("find_ideas", { language: $("#id-lang").value, hint: $("#id-hint").value }, (l) => `Có ${l.ideas.length} chủ đề`);
  renderIdeas();
};
$("#id-list").onclick = async (e) => {
  const link = e.target.closest("[data-url]");
  if (link) {
    e.preventDefault();
    return T.opener.openUrl(link.dataset.url);
  }
  const b = e.target.closest('[data-act="make"]');
  if (!b) return;
  const card = b.closest(".idea");
  const idea = IDEAS.ideas[+card.dataset.i];
  const template = $('[data-f="tpl"]', card).value;
  const lang = IDEAS.language || "vi";
  const t = TEMPLATES.find((x) => x.id === template);
  const voice = BEST[lang] || (lang === "en" ? EN_VOICE : CFG.voice.voice);
  const p = await call("new_from_idea", { idea, template, seconds: +$('[data-f="secs"]', card).value, voice, language: lang });
  await openProject(p.id);
  toast("Kịch bản xong. Sửa nếu cần rồi bấm \"Dựng video\".");
};

// ---------------- Dự án ----------------
async function loadProjects() {
  const list = await call("list_projects");
  if (!list.length) {
    $("#proj-list").innerHTML = `<div class="muted">Chưa có video nào. Vào "Tạo video" để bắt đầu.</div>`;
    return;
  }
  $("#proj-list").innerHTML = list
    .map((p) => {
      const cover = `${DATA_DIR}/projects/${p.id}/cover.jpg`;
      const title = p.script?.title || p.topic;
      const date = (p.created || "").slice(0, 16).replace("T", " ");
      return `<div class="proj" data-id="${p.id}">
        <div class="thumb">${p.status === "done" ? `<img src="${fileSrc(cover)}" alt="" onerror="this.remove()">` : "Chưa dựng"}</div>
        <div class="meta"><div class="ttl">${esc(title)}</div>${p.auto ? `<span class="tag ${p.reviewed ? "neutral" : "warn"}">🤖 Tự động${p.reviewed ? "" : " · mới"}</span>` : ""}${postTags(p)}<div class="row between">${tag(p.status)}<button class="btn icon danger" data-del="${p.id}" aria-label="Xoá">✕</button></div><div class="muted small">${esc(date)}${p.duration ? " · " + p.duration.toFixed(0) + "s" : ""}</div></div>
      </div>`;
    })
    .join("");
  $("#proj-list").onclick = async (e) => {
    if (e.target.closest("[data-ext]")) return; // thẻ nền tảng: mở bài đã đăng
    const del = e.target.closest("[data-del]");
    if (del) {
      e.stopPropagation();
      if (!confirm("Xoá dự án này cùng video đã dựng?")) return;
      await call("delete_project", { id: del.dataset.del }, "Đã xoá");
      if (cur?.project.id === del.dataset.del) $("#st-new").click();
      return loadProjects();
    }
    const card = e.target.closest(".proj");
    if (card) openProject(card.dataset.id);
  };
}

// ---------------- Đăng bài ----------------
let OV = null;
let PB_TAB = "pending";
const PER_DAY_OPTS = [0, 1, 2, 3, 4, 5, 6, 8, 10];
async function loadPublish() {
  try {
    OV = await invoke("publish_overview");
  } catch (e) {
    return toast(String(e));
  }
  renderPublish();
}
function renderPublish() {
  const c = CFG.publish;
  const chips = Object.entries(PLAT_TAG).map(([k, [cls, l]]) => OV.connected.includes(k) ? `<span class="tag ${cls}">${l}</span>` : `<a href="#" class="tag neutral" data-go="settings" title="Chưa kết nối">${l} · chưa kết nối</a>`).join(" ");
  const fixed = c.schedule_mode === "fixed";
  const today = OV.today.length ? OV.today.map((x) => `<span class="plan-chip ${x.done ? "done" : ""}">${esc(x.time)}</span>`).join("") : `<span class="muted small">Không đăng theo lịch (chỉ khi bấm)</span>`;
  $("#pb-sched").innerHTML = `<div class="row between"><h3 style="margin:0">Lịch đăng</h3><div class="row wrap" style="gap:4px">${chips}</div></div>
    <div class="row wrap" style="margin-top:12px;gap:10px">
      ${fixed ? `<span>Giờ cố định: <b>${esc((c.times || []).join(", ") || "—")}</b> (lệch ±${c.jitter_minutes}′)</span> <a href="#" data-go="settings" class="small">Sửa</a>` : `
      <label class="inline">Mỗi ngày đăng <select id="pb-perday">${PER_DAY_OPTS.map((n) => `<option value="${n}" ${n === c.per_day ? "selected" : ""}>${n === 0 ? "0 (chỉ khi bấm)" : n + " video"}</option>`).join("")}</select></label>
      <label class="inline">từ <input type="time" id="pb-ws" value="${esc(c.window_start)}"></label>
      <label class="inline">đến <input type="time" id="pb-we" value="${esc(c.window_end)}"></label>`}
    </div>
    <div style="margin-top:10px">Hôm nay: ${today}</div>
    <div class="muted small" style="margin-top:6px">Lượt tới: <b>${esc(OV.next)}</b> · ${fixed ? "giờ cố định" : "giờ ngẫu nhiên mỗi ngày, lẻ phút, cách nhau ≥ " + c.min_gap_minutes + " phút"} · các kênh đăng cách nhau vài phút</div>
    <label class="inline small" style="margin-top:8px"><input type="checkbox" id="pb-auto" ${c.auto ? "checked" : ""}>Video tự động làm xong thì tự xếp lịch đăng (không chờ duyệt)</label>`;
  const mix = batchMix();
  const tpls = TEMPLATES.filter((t) => t.ready);
  $("#pb-batch").innerHTML = `<div class="row between"><h3 style="margin:0">Tạo lô video</h3><span class="muted small" id="pb-total"></span></div>
    <div class="mix">${tpls.map((t) => `<label class="mix-row${mix[t.id] ? " on" : ""}"><span>${esc(t.name)}<small class="muted"> · ${esc(t.group)}</small></span>
      <select data-mix="${esc(t.id)}">${[0, 1, 2, 3, 4, 5].map((n) => `<option value="${n}" ${n === (mix[t.id] || 0) ? "selected" : ""}>${n}</option>`).join("")}</select></label>`).join("")}</div>
    <div class="row wrap" style="gap:10px;margin-top:10px">
      <label class="inline">Xong thì <select id="pb-then">
        <option value="queue">xếp lịch đăng luôn</option>
        <option value="review" ${OV.telegram ? "" : "disabled"}>gửi Telegram để duyệt</option>
        <option value="none">để tôi duyệt ở đây</option></select></label>
      <button class="btn primary" id="batch-go">Tạo lô video</button>
    </div>
    <div class="muted small" style="margin-top:8px">Review repo lấy từ GitHub Trending / repo mới; các loại khác lấy từ tin công nghệ hot. Video xếp xen kẽ từng loại. Lựa chọn được nhớ cho lần sau và cho lượt tự động theo giờ.</div>`;
  updateMixTotal();
  const tabs = [["pending", "Chờ duyệt", OV.pending], ["queue", "Hàng chờ đăng", OV.queue], ["posted", "Đã đăng", OV.posted]];
  $("#pb-tabs").innerHTML = tabs.map(([k, l, a]) => `<button data-tab="${k}" class="${PB_TAB === k ? "active" : ""}">${l} (${a.length})</button>`).join("");
  const list = { pending: OV.pending, queue: OV.queue, posted: OV.posted }[PB_TAB];
  const empty = { pending: "Không có video nào chờ duyệt. Tạo lô video hoặc làm video ở mục Tạo video.", queue: "Hàng chờ trống. Bấm “Xếp lịch” ở video chờ duyệt.", posted: "Chưa đăng video nào." }[PB_TAB];
  const can = OV.targets.length > 0;
  $("#pb-list").innerHTML = list.length
    ? list.map((p) => {
        const img = p.thumb ? `<img src="${fileSrc(p.thumb)}" alt="">` : `<div class="ph"></div>`;
        const meta = `${p.duration ? p.duration.toFixed(0) + "s · " : ""}${esc((p.created || "").slice(0, 16).replace("T", " "))}${p.auto ? " · 🤖 tự động" : ""}`;
        const acts =
          PB_TAB === "pending"
            ? `<button class="btn primary" data-pact="now" ${can ? "" : "disabled title='Chưa kết nối kênh nào'"}>🚀 Đăng ngay</button><button class="btn" data-pact="queue">🗓 Xếp lịch</button><button class="btn" data-pact="open">Mở</button><button class="btn danger" data-pact="reject" title="Bỏ, không đăng">Bỏ</button>`
            : PB_TAB === "queue"
            ? `<button class="btn primary" data-pact="now" ${can ? "" : "disabled"}>🚀 Đăng ngay</button><button class="btn" data-pact="unqueue">Bỏ xếp lịch</button><button class="btn" data-pact="open">Mở</button>`
            : `<button class="btn" data-pact="open">Mở</button>`;
        return `<div class="post-row" data-id="${esc(p.id)}">${img}<div class="info"><b title="${esc(p.title)}">${esc(p.title)}</b><span class="muted small">${meta}</span>${PB_TAB === "queue" ? `<span class="slot">⏰ ${esc(p.slot || "chờ thêm lượt")}</span>` : ""}${postTags({ posts: p.posts })}</div><div class="acts">${acts}</div></div>`;
      }).join("")
    : `<div class="muted" style="padding:20px 4px">${empty}</div>`;
  renderStats();
  renderSeriesCard();
  if (!can && PB_TAB !== "posted") $("#pb-list").insertAdjacentHTML("afterbegin", `<div class="card" style="border-color:var(--warning)">Chưa kết nối kênh đăng nào. Vào <a href="#" data-go="settings">Cài đặt → Kênh đăng</a> để kết nối YouTube / Page / TikTok.</div>`);
  bindPublishPage();
}
// số video từng loại mỗi lô (nhớ trong cài đặt)
function batchMix() {
  const m = CFG.autopilot.mix || {};
  return Object.values(m).some((n) => n > 0) ? { ...m } : { it_news: 1, repo_review: 1, toon3d: 1 };
}
function readMix() {
  return $$("[data-mix]").map((el) => [el.dataset.mix, +el.value]).filter(([, n]) => n > 0);
}
function updateMixTotal() {
  const n = readMix().reduce((a, [, k]) => a + k, 0);
  $("#pb-total").textContent = n ? `Tổng ${n} video` : "Chưa chọn video nào";
  $("#batch-go").disabled = !n;
  $("#batch-go").textContent = n ? `Tạo lô ${n} video` : "Tạo lô video";
  $$("[data-mix]").forEach((el) => el.closest(".mix-row").classList.toggle("on", +el.value > 0));
}
function bindPublishPage() {
  const save = async () => {
    await invoke("save_settings", { config: CFG });
    loadPublish();
  };
  $("#pb-perday") && ($("#pb-perday").onchange = (e) => { CFG.publish.per_day = +e.target.value; save(); });
  $("#pb-ws") && ($("#pb-ws").onchange = (e) => { CFG.publish.window_start = e.target.value; save(); });
  $("#pb-we") && ($("#pb-we").onchange = (e) => { CFG.publish.window_end = e.target.value; save(); });
  $("#pb-auto").onchange = (e) => { CFG.publish.auto = e.target.checked; save(); };
  $$("[data-mix]").forEach((el) => (el.onchange = updateMixTotal));
  $("#batch-go").onclick = async () => {
    const mix = readMix();
    const then = $("#pb-then").value;
    const n = mix.reduce((a, [, k]) => a + k, 0);
    CFG.autopilot.mix = Object.fromEntries(mix);
    toast(`Bắt đầu tạo lô ${n} video, xem tiến độ ở thanh dưới`);
    try {
      await call("batch_create", { mix, then }, (k) => `Xong lô ${k} video`);
    } finally {
      PB_TAB = then === "queue" ? "queue" : "pending";
      loadPublish();
    }
  };
  $$("#pb-tabs [data-tab]").forEach((b) => (b.onclick = () => { PB_TAB = b.dataset.tab; renderPublish(); }));
  $("#pb-list").onclick = async (e) => {
    const b = e.target.closest("[data-pact]");
    if (!b) return;
    const id = b.closest(".post-row").dataset.id;
    const a = b.dataset.pact;
    if (a === "open") return openProject(id);
    if (a === "now") {
      if (!confirm(`Đăng ngay lên ${OV.targets.map((t) => PLAT_TAG[t]?.[1] || t).join(", ")}?`)) return;
      try { await call("publish", { id, targets: OV.targets }, "Đã đăng"); } catch (_) {}
    }
    if (a === "queue") await call("queue_post", { id, on: true }, "Đã xếp lịch");
    if (a === "unqueue") await call("queue_post", { id, on: false }, "Đã bỏ khỏi lịch");
    if (a === "reject") await call("reject_post", { id, on: true }, "Đã bỏ video");
    loadPublish();
  };
}
$("#pb-refresh").onclick = loadPublish;

// hiệu quả video: số liệu thật từ YouTube / Facebook / TikTok, tự học thể loại nên làm nhiều
const fmtN = (n) => (n >= 1e6 ? (n / 1e6).toFixed(1) + "M" : n >= 1e3 ? (n / 1e3).toFixed(1) + "k" : String(n ?? 0));
const scoreCls = (s) => (s >= 1.2 ? "score-up" : s < 0.8 ? "score-down" : "");
async function renderStats(fresh) {
  const box = $("#pb-stats");
  let r = fresh;
  if (!r) {
    try { r = await invoke("stats_report"); } catch (e) { box.innerHTML = `<div class="muted">${esc(String(e))}</div>`; return; }
  }
  const upd = r.updated ? new Date(r.updated).toLocaleString("vi-VN") : "chưa lấy";
  const head = `<div class="row between"><h3 style="margin:0">Hiệu quả video</h3><div class="row" style="gap:8px"><span class="muted small">Cập nhật: ${esc(upd)}</span><button class="btn" id="st-refresh">Cập nhật số liệu</button></div></div>`;
  const learn = `<label class="inline small" style="margin-top:10px"><input type="checkbox" id="st-learn" ${r.learn ? "checked" : ""}>Tự học: lô tự động làm nhiều thể loại hiệu quả hơn, AI chọn chủ đề giống video ăn khách</label>`;
  const notes = (r.notes || []).map((n) => `<div class="small" style="color:var(--warning);margin-top:6px">⚠️ ${esc(n)}</div>`).join("");
  if (!r.measured) {
    box.innerHTML = `${head}<div class="muted small" style="margin-top:10px">Chưa có số liệu. Sau khi đăng, app tự lấy lượt xem, tỉ lệ xem hết, follow / sub có được mỗi 6 giờ rồi chấm điểm từng video so với mặt bằng kênh. Có từ 3 video mỗi thể loại thì lô tự động bắt đầu tự điều chỉnh.</div>${learn}${notes}`;
  } else {
    const changed = (r.mix || []).filter((m) => m.set !== m.next);
    const mixTxt = changed.length ? `<div class="small" style="margin-top:6px">🧠 Lô tự động sau: ${changed.map((m) => `${esc(TEMPLATES.find((t) => t.id === m.template)?.name || m.template)} <b>${m.set} → ${m.next}</b>`).join(" · ")}</div>` : "";
    const rows = r.templates.map((t) => `<tr><td>${esc(t.name || t.template)}</td><td class="num">${t.videos}</td><td class="num ${scoreCls(t.score)}">${t.score.toFixed(2)}</td><td class="num">${fmtN(t.views_avg)}</td><td class="num">${t.pct != null ? t.pct + "%" : "—"}</td><td class="num">${t.followers ? "+" + t.followers : "—"}</td></tr>`).join("");
    const top = r.top.map((x) => `<li><a href="#" data-open="${esc(x.id)}">${esc(x.title)}</a> <span class="muted small">· ${fmtN(x.views)} lượt xem${x.pct != null ? " · xem " + x.pct + "%" : ""}${x.followers ? " · +" + x.followers + " follow" : ""}</span> <span class="${scoreCls(x.score)} small">${x.score.toFixed(2)}</span></li>`).join("");
    const plats = (r.platforms || []).map((p) => `<span class="tag neutral">${esc(p.label)}: ${fmtN(p.views)} lượt xem${p.followers ? " · +" + p.followers : ""}</span>`).join(" ");
    box.innerHTML = `${head}<div class="row wrap" style="gap:6px;margin-top:10px">${plats}</div>
      <table class="stats-table"><thead><tr><th>Thể loại</th><th class="num">Video</th><th class="num" title="1.0 = ngang mặt bằng kênh; tính lượt xem, tỉ lệ xem hết, tương tác, follow">Điểm</th><th class="num">TB lượt xem</th><th class="num">Xem hết</th><th class="num">Follow</th></tr></thead><tbody>${rows}</tbody></table>
      <div class="small" style="margin-top:10px"><b>Video tốt nhất</b></div><ol class="small" style="margin:4px 0 0 18px;padding:0">${top}</ol>${mixTxt}${learn}${notes}`;
  }
  $("#st-refresh").onclick = async () => {
    $("#st-refresh").disabled = true;
    try {
      const x = await call("refresh_stats", {}, (v) => `Đã cập nhật ${v.updated} bài đăng`);
      renderStats(x.report);
    } catch (_) {
      $("#st-refresh").disabled = false;
    }
  };
  $("#st-learn").onchange = async (e) => {
    CFG.autopilot.learn = e.target.checked;
    await invoke("save_settings", { config: CFG });
  };
  box.querySelectorAll("[data-open]").forEach((a) => (a.onclick = (e) => { e.preventDefault(); openProject(a.dataset.open); }));
}

async function renderSeriesCard() {
  await loadSeries();
  const box = $("#pb-series");
  const tpls = TEMPLATES.filter((t) => t.ready);
  const rows = SERIES.map((x) => `<div class="series-row" data-sid="${esc(x.id)}"><div class="grow"><b>${esc(x.name)}</b><div class="muted small">${esc(TEMPLATES.find((t) => t.id === x.template)?.name || x.template)} · đã làm ${x.episodes} tập · tập tới ${Math.max(1, x.next)}${x.playlist ? " · có danh sách phát YouTube" : ""}</div>${x.about ? `<div class="small">${esc(x.about)}</div>` : ""}</div>
    <label class="inline small">Mỗi lượt tự động <select data-sper>${[0, 1, 2, 3].map((n) => `<option value="${n}" ${n === x.per_run ? "selected" : ""}>${n === 0 ? "0 (làm tay)" : n + " tập"}</option>`).join("")}</select></label>
    <button class="btn primary" data-sact="ep">Làm tập ${Math.max(1, x.next)}</button><button class="btn danger" data-sact="del" aria-label="Xoá loạt">✕</button></div>`).join("");
  box.innerHTML = `<div class="row between"><h3 style="margin:0">Loạt video</h3><span class="muted small">Người xem follow để chờ tập sau</span></div>
    ${rows || `<div class="muted small" style="margin-top:8px">Chưa có loạt nào. Loạt video đánh số tập ("Repo miễn phí #12"), mở đầu nhắc tập mấy, cuối video hẹn tập sau; tên loạt + số tập hiện trên ảnh bìa; YouTube gom vào một danh sách phát.</div>`}
    <div class="series-row"><input type="text" id="sr-name" placeholder="Tên loạt, vd: Repo miễn phí mỗi ngày" style="flex:1;min-width:180px">
      <select id="sr-tpl">${tpls.map((t) => `<option value="${esc(t.id)}">${esc(t.name)}</option>`).join("")}</select>
      <input type="text" id="sr-about" placeholder="Nói về gì, vd: repo GitHub thay app trả phí" style="flex:2;min-width:220px">
      <button class="btn" id="sr-add">Thêm loạt</button></div>`;
  $("#sr-add").onclick = async () => {
    const name = $("#sr-name").value.trim();
    if (!name) return toast("Đặt tên loạt trước đã");
    await call("save_series", { series: { id: "", name, template: $("#sr-tpl").value, about: $("#sr-about").value.trim(), per_run: 0, next: 1, playlist: "", created: "" } }, "Đã thêm loạt");
    renderSeriesCard();
  };
  box.querySelectorAll("[data-sper]").forEach((el) => (el.onchange = async () => {
    const x = SERIES.find((s) => s.id === el.closest("[data-sid]").dataset.sid);
    await call("save_series", { series: { ...x, per_run: +el.value } }, +el.value ? `Mỗi lượt tự động làm ${el.value} tập` : "Loạt này chỉ làm tay");
    renderSeriesCard();
  }));
  box.querySelectorAll("[data-sact]").forEach((b) => (b.onclick = async () => {
    const x = SERIES.find((s) => s.id === b.closest("[data-sid]").dataset.sid);
    if (b.dataset.sact === "del") {
      if (!confirm(`Xoá loạt "${x.name}"? Các video đã làm vẫn giữ.`)) return;
      await call("delete_series", { id: x.id }, "Đã xoá loạt");
      return renderSeriesCard();
    }
    toast(`Đang viết tập ${Math.max(1, x.next)} của "${x.name}" (AI tự chọn chủ đề)…`);
    const p = await call("new_project", { topic: "", template: x.template, seconds: +$("#secs").value || 45, voice: null, language: CFG.autopilot?.language || "vi", series: x.id });
    await openProject(p.id);
  }));
}

// ---------------- Nhật ký ----------------
async function pollLogs() {
  if (!$("#p-log").classList.contains("active")) return;
  const r = await invoke("logs", { since: logNext });
  if (r.lines.length) {
    const el = $("#log");
    const atBottom = el.scrollTop + el.clientHeight >= el.scrollHeight - 20;
    el.textContent += r.lines.join("\n") + "\n";
    if (atBottom) el.scrollTop = el.scrollHeight;
  }
  logNext = r.next;
  setTimeout(pollLogs, 1000);
}
$("#log-copy").onclick = () => navigator.clipboard.writeText($("#log").textContent).then(() => toast("Đã sao chép"));
$("#log-dir").onclick = () => T.opener.openPath(DATA_DIR);
$("#log-clear").onclick = async () => {
  await call("clear_logs");
  $("#log").textContent = "";
};

// ---------------- Cài đặt ----------------
const getPath = (o, path) => path.split(".").reduce((a, k) => a?.[k], o);
const setPath = (o, path, v) => {
  const ks = path.split(".");
  const last = ks.pop();
  ks.reduce((a, k) => (a[k] = a[k] || {}), o)[last] = v;
};
let cfgTimer = null;
function saveCfg() {
  clearTimeout(cfgTimer);
  cfgTimer = setTimeout(async () => {
    const bar = $("#save-err");
    try {
      await invoke("save_settings", { config: CFG });
      if (bar) bar.remove();
      updateSideNote();
    } catch (e) {
      // lỗi lưu phải thấy rõ: không lưu được thì mở lại Cài đặt sẽ quay về giá trị cũ
      const html = `<div id="save-err" class="card" style="border-color:var(--danger);color:var(--danger)">⚠ Chưa lưu được cài đặt: ${esc(String(e))}</div>`;
      if (bar) bar.outerHTML = html;
      else $("#settings")?.insertAdjacentHTML("afterbegin", html);
      toast("Lỗi lưu cài đặt: " + e);
    }
  }, 400);
}

function field(label, path, type = "text", opts = {}) {
  const v = getPath(CFG, path);
  let input;
  const fid = "f-" + path.replace(/\W/g, "-");
  if (type === "checkbox") input = `<label class="switch"><input type="checkbox" id="${fid}" data-p="${path}" ${v ? "checked" : ""}><span class="knob" aria-hidden="true"></span><span class="sw-txt">${v ? "Bật" : "Tắt"}</span></label>`;
  else if (type === "select") input = `<select data-p="${path}">${opts.options.map(([val, l]) => `<option value="${esc(val)}" ${String(v) === String(val) ? "selected" : ""}>${esc(l)}</option>`).join("")}</select>`;
  else if (type === "textarea") input = `<textarea class="prose" rows="2" data-p="${path}">${esc(v)}</textarea>`;
  else if (type === "color") input = `<input type="color" data-p="${path}" value="${esc(v)}">`;
  else if (type === "range") input = `<div class="row"><input type="range" data-p="${path}" min="${opts.min}" max="${opts.max}" step="${opts.step}" value="${v}" style="flex:1"><span class="small muted" data-show="${path}">${opts.fmt ? opts.fmt(v) : v}</span></div>`;
  else input = `<input type="${type}" data-p="${path}" value="${esc(v)}" placeholder="${esc(opts.placeholder || "")}" ${type === "number" ? `min="${opts.min ?? ""}" max="${opts.max ?? ""}"` : ""}>`;
  return `<div class="field"><label ${type === "checkbox" ? `for="${fid}" class="clickable"` : ""}>${label}</label><div>${input}${opts.after || ""}</div>${opts.help ? `<div class="help">${opts.help}</div>` : ""}</div>`;
}

const PRESETS = [
  ["LM Studio", "http://localhost:1234/v1", ""],
  ["Ollama", "http://localhost:11434/v1", ""],
  ["Gemini", "https://generativelanguage.googleapis.com/v1beta/openai", "Lấy key miễn phí: aistudio.google.com/apikey"],
  ["Groq", "https://api.groq.com/openai/v1", "Lấy key miễn phí: console.groq.com/keys"],
  ["OpenRouter", "https://openrouter.ai/api/v1", "Lấy key: openrouter.ai/keys (model :free miễn phí)"],
];

function provHtml() {
  const list = CFG.llm || [];
  return (
    list
      .map(
        (p, i) => `<div class="prov" data-i="${i}">
      <input type="text" data-f="name" value="${esc(p.name)}" aria-label="Tên">
      <input type="text" data-f="base_url" value="${esc(p.base_url)}" aria-label="Địa chỉ API">
      <input type="password" data-f="api_key" value="${esc(p.api_key)}" placeholder="API key (máy local thì để trống)" aria-label="API key">
      <input type="text" data-f="model" value="${esc(p.model)}" aria-label="Model" title="auto = tự chọn">
      <label class="inline small"><input type="checkbox" data-f="enabled" ${p.enabled ? "checked" : ""}>Bật</label>
      <button class="btn icon danger" data-delp="${i}" aria-label="Xoá">✕</button></div>`
      )
      .join("") || `<div class="muted small" style="padding:8px 0">Chưa có. Thêm nhanh bên dưới.</div>`
  );
}

let VOICES = null;
async function renderSettings() {
  const c = CFG;
  const secOpts = [30, 45, 60, 90].map((s) => [s, s + " giây"]);
  $("#settings").innerHTML = `
    <h2>Kênh</h2><div class="card">
      ${field("Tên kênh", "channel.name")}
      ${field("@handle", "channel.handle", "text", { placeholder: "@kenhcuaban", help: "In mờ trên video và ở màn hình kết" })}
      ${field("Người xem", "channel.audience", "textarea", { help: "AI dùng để chọn giọng văn" })}
      ${field("Câu kêu gọi cuối video", "channel.cta")}
      ${field("Câu chào sau hook", "channel.intro", "text", { placeholder: "Mình là Sơn, series 30 ngày học Docker, ngày {date}.", help: "Tuỳ chọn. Đọc ngay sau hook ở mọi video. {date} = ngày hôm nay (vd 29/12)." })}
    </div>
    <h2>AI viết kịch bản</h2><div class="card">
      <div style="padding:10px 0"><div class="muted small" style="margin-bottom:6px">Nhà cung cấp miễn phí (chuẩn OpenAI), thử lần lượt từ trên xuống, lỗi hoặc hết lượt thì chuyển nhà kế tiếp, cuối cùng mới tới Claude.</div>
        <div id="provs">${provHtml()}</div>
        <div class="row wrap" style="margin-top:6px">${PRESETS.map((p, i) => `<button class="btn" data-preset="${i}">+ ${p[0]}</button>`).join("")}</div>
        <div class="muted small" id="preset-help" style="margin-top:6px"></div>
      </div>
      ${field("Dùng Claude", "models.use_claude", "checkbox", { help: "Dùng khi các nhà miễn phí lỗi hoặc hết lượt" })}
      ${field("Claude API key", "secrets.anthropic_api_key", "password", { placeholder: "sk-ant-…", help: "console.anthropic.com → API Keys" })}
      ${field("Model Claude", "models.writer", "select", { options: [["claude-opus-5-5", "Claude Opus 5.5 (tốt nhất, $4/$20 mỗi 1M token)"], ["claude-sonnet-5-5", "Claude Sonnet 5.5 ($2/$10)"], ["claude-haiku-5-5", "Claude Haiku 5.5 (rẻ nhất, $0.10/$0.50)"]] })}
      ${field("Mức suy nghĩ", "models.effort", "select", { options: [["low", "Thấp (nhanh, rẻ)"], ["medium", "Vừa"], ["high", "Cao"]] })}
    </div>
    <h2>Giọng đọc</h2><div class="card">
      ${field("Giọng mặc định", "voice.voice", "select", { options: (VOICES || [[c.voice.voice, c.voice.voice]]).map((v) => v), after: ` <button class="btn" id="v-more">Giọng ngôn ngữ khác…</button>` })}
      ${field("Google TTS API key", "secrets.google_tts_key", "password", { help: "Tuỳ chọn. Thêm nhiều giọng nam/nữ tiếng Việt ổn định (Wavenet, Neural2), miễn phí 1 triệu ký tự/tháng. Google Cloud Console → bật Text-to-Speech API → Credentials → API key. Nhập xong bấm “Tải lại danh sách giọng”.", after: ` <button class="btn" id="v-reload" style="margin-top:6px">Tải lại danh sách giọng</button>` })}
      ${field("ElevenLabs API key", "secrets.elevenlabs_key", "password", { help: "Tuỳ chọn. Giọng tự nhiên nhất (tiếng Việt và tiếng Anh), gói free ~10.000 ký tự/tháng (khoảng 10 video). elevenlabs.io → Profile → API Keys." })}
      ${field("Tốc độ", "voice.rate", "range", { min: -30, max: 40, step: 5, fmt: (v) => v })}
      ${field("Phụ đề khớp từng chữ", "voice.asr_align", "checkbox", { help: "Nghe lại giọng đọc ngay trên máy bằng TinyASR (Telegram, miễn phí) để chữ trên phụ đề sáng đúng lúc đọc. Lần đầu tải gói tiếng Việt ~37 MB, mỗi video chỉ thêm khoảng 1 giây." })}
      <div class="field"><label>Video mới dùng giọng</label><div class="small">${esc(voiceLabel(BEST.vi || ""))} · ${esc(voiceLabel(BEST.en || ""))}</div><div class="help">Luôn là giọng nam. Có Google TTS key mà vẫn để giọng NamMinh thì app tự dùng giọng Google Chirp3-HD (nam, tự nhiên nhất). Chọn giọng khác ở trên thì app theo lựa chọn của bạn.</div></div>
      <div class="field"><label>Nghe thử</label><div class="row"><input type="text" id="v-text" value="Xin chào, đây là giọng đọc cho video của bạn."><button class="btn" id="v-play">▶ Nghe</button></div></div>
    </div>
    <h2>Video</h2><div class="card">
      ${field("Độ dài mặc định", "video.target_seconds", "select", { options: secOpts })}
      ${field("Màu nhấn", "video.accent", "color")}
      ${field("Màu nền (trên)", "video.bg_from", "color")}
      ${field("Màu nền (dưới)", "video.bg_to", "color")}
      ${field("Màu chữ phụ đề đang đọc", "video.sub_highlight", "color")}
      ${field("Số từ mỗi cụm phụ đề", "video.sub_words", "number", { min: 1, max: 6 })}
      ${field("Nhạc nền", "video.music_mode", "select", { options: [["auto", "AI tự chọn trong kho nhạc miễn phí"], ["own", "Nhạc của tôi (file hoặc thư mục)"], ["off", "Không dùng nhạc"]], help: `AI đọc kịch bản, đánh giá cảm xúc rồi chọn bài hợp nhất trong ${MUSIC.length} bài CC0 (không cần ghi nguồn). Bài được chọn tự tải 1 lần. Muốn đổi bài cho riêng 1 video: chọn ở mục Nhạc nền trong kịch bản.` })}
      ${field("Nhạc của tôi", "video.music", "text", { placeholder: "File hoặc thư mục nhạc", after: `<div class="row" style="margin-top:6px"><button class="btn" id="m-file">Chọn file…</button><button class="btn" id="m-dir">Chọn thư mục…</button></div>`, help: "Thư mục nhiều bài: AI chọn theo tên file, nên đặt tên gợi tả (vd: vui-nhon-ukulele.mp3). Chỉ dùng nhạc miễn phí bản quyền: YouTube Audio Library và Pixabay Music không cho app tự tải, bạn tải về rồi thả vào thư mục này." })}
      ${field("Âm lượng nhạc", "video.music_volume", "range", { min: 0, max: 0.5, step: 0.05, fmt: (v) => Math.round(v * 100) + "%" })}
      ${field("Hiệu ứng âm thanh", "video.sfx", "checkbox", { help: "Whoosh khi chuyển cảnh, pop khi hiện ý mới, tiếng gõ phím khi hiện code. Muốn dùng âm thanh riêng: thả file whoosh / pop / click / boom / ding (.wav/.mp3) vào thư mục sfx trong thư mục dữ liệu." })}
      ${field("Bộ âm thanh", "video.sfx_style", "select", { options: [["auto", "Tự động: mỗi video một bộ hợp thể loại"], ["tech", "Công nghệ (bíp số, gõ phím)"], ["toon", "Hoạt hình (bong bóng, xylophone)"], ["cine", "Điện ảnh (whoosh trầm, boom vang)"], ["soft", "Nhẹ nhàng (tối giản)"], ["retro", "Game 8-bit"]], help: "Cả video dùng chung một bộ cho liền mạch; Tự động thì video sau đổi bộ khác cho đỡ nhàm. Âm thanh riêng: thả file vào sfx/<tên bộ>/ (vd sfx/cine/boom.wav)." })}
      ${field("Âm lượng hiệu ứng", "video.sfx_volume", "range", { min: 0, max: 1, step: 0.05, fmt: (v) => Math.round(v * 100) + "%" })}
      ${field("Thanh tiến độ", "video.progress_bar", "checkbox", { help: "Thanh mảnh chạy ở mép trên, giúp người xem biết còn bao lâu" })}
      ${field("Giao diện", "video.theme", "select", { options: [["auto", "Tự động (mỗi thể loại một kiểu)"], ["light", "Sáng: nền kem kiểu biên tập"], ["dark", "Tối"]], help: "Sáng: nền kem, chữ đậm, 1 màu nhấn đỏ đô như các video viral dạng \"7 repo GitHub\". Thể loại Top N repo và Công cụ AI luôn sáng ở chế độ Tự động. Hoạt hình 3D giữ nguyên." })}
      ${field("Cảnh đồ thị / biến hình bằng Manim", "video.manim", "checkbox", { help: "Dựng bằng Manim thật (công cụ của kênh 3Blue1Brown). Lần đầu app tự tải Python + Manim (~200 MB, vài phút) vào thư mục dữ liệu. Tắt thì dùng bản mô phỏng. Trên Mac cần chạy 1 lần: brew install cairo pkg-config." })}
      ${field("Cảnh điện thoại bằng HyperFrames", "video.hyperframes", "checkbox", { help: "Khung chat AI, bảng trả lời ChatGPT, thông báo dồn dập, ghi chú viết tay lấy nguyên block của HyperFrames (HeyGen). Lần đầu app tự tải Node.js + HyperFrames (~150 MB). Tắt thì dựng dạng gạch đầu dòng." })}
      ${field("Phụ đề chạy", "video.subtitles", "select", { options: [["auto", "Tự động (tắt ở dạng tiêu đề to như Top N repo)"], ["on", "Luôn hiện"], ["off", "Tắt"]], help: "Dạng tiêu đề to dùng chính tiêu đề làm phụ đề nên gọn hơn, giống video mẫu." })}
      ${field("Đăng YouTube bản 2K", "video.youtube_2k", "checkbox", { help: "Lúc đăng YouTube, app tạo thêm bản 1440×2560. YouTube nén video từ 1440p bằng chuẩn tốt hơn (VP9) nên chữ và hình nét hơn hẳn bản 1080p. Facebook, TikTok vẫn dùng bản 1080p (đúng chuẩn của họ)." })}
      ${field("Bộ mã hoá", "video.encoder", "select", { options: [["auto", "Tự động (dùng phần cứng nếu có)"], ["libx264", "libx264 (phần mềm, ổn định)"]] })}
    </div>
    <h2>Video nền</h2><div class="card">
      ${field("Ảnh / video thật cho cảnh", "stock.enabled", "checkbox", { help: "Mỗi cảnh (mở đầu, minh hoạ, gạch đầu dòng, sơ đồ, so sánh) có ảnh thật đúng chủ đề: người, sản phẩm, nơi chốn. Không cần key: ảnh tự do từ Wikipedia / Wikimedia Commons, tên tác giả tự thêm vào mô tả bài đăng. Có Pexels key thì thêm video quay thật." })}
      ${field("Ưu tiên video (thay vì ảnh)", "stock.prefer_video", "checkbox")}
      ${field("Pexels API key", "secrets.pexels_api_key", "password", { help: "Không bắt buộc. Miễn phí tại pexels.com/api (2 phút): có key thì cảnh mở đầu / minh hoạ dùng video quay thật, đẹp hơn ảnh tĩnh." })}
    </div>
    <h2>Nguồn tin hot</h2><div class="card">
      ${field("Google Trends quốc gia", "sources.google_trends_geo", "text", { placeholder: "VN", help: "Mã quốc gia: VN, US, JP… Trống = tắt" })}
      <div class="field"><label>RSS (mỗi dòng 1 link)</label><div><textarea rows="4" id="src-rss">${esc((CFG.sources?.rss || []).join("\n"))}</textarea></div></div>
      ${field("Số tin Hacker News", "sources.hackernews_top", "number", { min: 0, max: 50 })}
      ${field("GitHub Trending", "sources.github_trending", "checkbox")}
      <div class="field"><label>Ngôn ngữ GitHub Trending</label><div><input type="text" id="src-langs" value="${esc((CFG.sources?.github_languages || []).join(", "))}" placeholder="Trống = tất cả · ví dụ: python, typescript, rust"></div></div>
      ${field("Repo mới nhiều sao (7 ngày)", "sources.github_new_repos", "number", { min: 0, max: 30, help: "Số repo mới tạo trong tuần có nhiều sao nhất (0 = tắt)" })}
    </div>
    <h2>Tự động (như PagePilot)</h2><div class="card">
      ${field("Bật tự động", "autopilot.enabled", "checkbox", { help: "Đến giờ app tự quét nguồn tin, bỏ tin đã làm, AI chọn chủ đề (trộn repo GitHub + tin công nghệ), viết kịch bản và dựng video. Đóng cửa sổ app vẫn chạy ở khay hệ thống." })}
      <div class="field"><label>Giờ chạy mỗi ngày</label><div><input type="text" id="ap-times" value="${esc((CFG.autopilot?.times || []).join(", "))}" placeholder="07:00, 19:00"></div></div>
      ${Object.values(CFG.autopilot.mix || {}).some((n) => n > 0) ? `<div class="field"><label>Số video mỗi lượt</label><div class="small">${esc(Object.entries(CFG.autopilot.mix).filter(([, n]) => n > 0).map(([k, n]) => n + " " + (TEMPLATES.find((t) => t.id === k)?.name || k)).join(" · "))}</div><div class="help">Theo số lượng từng loại đã chọn ở trang Đăng bài → Tạo lô video.</div></div>` : field("Số video mỗi lượt", "autopilot.per_run", "number", { min: 1, max: 10 })}
      ${field("Dựng video luôn", "autopilot.render", "checkbox", { help: "Tắt thì chỉ viết kịch bản để bạn sửa rồi dựng" })}
      ${field("Dựng 3 bản hook A/B/C", "autopilot.ab", "checkbox")}
      ${field("Ngôn ngữ video", "autopilot.language", "select", { options: [["vi", "Tiếng Việt (giọng nam NamMinh)"], ["en", "English (giọng nam Mỹ Andrew)"]] })}
      ${field("Thể loại cho tin công nghệ", "autopilot.news_template", "select", { options: TEMPLATES.filter((t) => t.ready && t.id !== "repo_review").map((t) => [t.id, t.group + " · " + t.name]), help: "Repo GitHub luôn làm dạng Review repo" })}
      ${field("Ưu tiên chủ đề", "autopilot.hint", "text", { placeholder: "Ví dụ: AI, bảo mật, công cụ cho dev" })}
      <div class="field"><label for="autostart" class="clickable">Mở app khi bật máy</label><div><label class="switch"><input type="checkbox" id="autostart"><span class="knob" aria-hidden="true"></span></label></div></div>
    </div>
    ${channelsHtml()}
    <h2>Công cụ</h2><div class="card">
      ${field("Trình duyệt (hoạt hình 3D)", "tools.browser", "text", { placeholder: "Tự tìm Chrome / Edge", help: "Dạng Hoạt hình 3D dựng bằng Chrome hoặc Edge chạy ẩn (Windows có sẵn Edge)." })}
      ${field("ffmpeg", "tools.ffmpeg", "text", { placeholder: FFMPEG ? "Tự tìm: " + FFMPEG : "Chưa tìm thấy", help: FFMPEG ? "Đang dùng: " + esc(FFMPEG) : "Cài ffmpeg: macOS <code>brew install ffmpeg</code> · Windows <code>winget install Gyan.FFmpeg</code>" })}
      <div class="field"><label>Phiên bản</label><div class="row"><b id="app-ver">…</b><button class="btn" id="upd-check">Kiểm tra cập nhật</button></div><div class="help">App tự kiểm tra mỗi lần mở. Bản mới được ký số, app chỉ cài bản có chữ ký đúng.</div></div>
      <div class="field"><label>Thư mục dữ liệu</label><div class="row"><span class="small muted ellipsis">${esc(DATA_DIR)}</span><button class="btn" id="open-data">Mở</button></div></div>
    </div>
    <h2>Kiểm tra</h2><div class="card"><div style="padding:10px 0"><button class="btn primary" id="btn-check">Kiểm tra kết nối</button><div id="check-out" style="margin-top:10px"></div></div></div>`;
  bindSettings();
  bindChannels();
  if (!VOICES) loadVoices("vi");
}

// ---------------- Kênh đăng & Telegram ----------------
let FB_PAGES = [];
let CH_INFO = {}; // facebook / youtube / tiktok: thông tin kênh đã kết nối
const avatar = (pic, name) => `<span style="display:inline-grid;place-items:center;width:32px;height:32px;border-radius:50%;overflow:hidden;background:var(--brand-soft);font-weight:700">${pic ? `<img src="${esc(pic)}" alt="" style="width:100%;height:100%;object-fit:cover">` : esc((name || "?")[0])}</span>`;
function chStatus(k, name, extra = "") {
  const i = CH_INFO[k];
  if (i?.error) return `<div class="field"><label>Trạng thái</label><div><span class="tag err">Lỗi</span> <span class="small">${esc(i.error)}</span></div></div>`;
  if (!PUB.connected.includes(k)) return `<div class="field"><label>Trạng thái</label><div><span class="tag neutral">Chưa kết nối</span></div></div>`;
  return `<div class="field"><label>Đang dùng</label><div class="row">${avatar(i?.picture, i?.name || i?.title || name)}<b>${esc(i?.name || i?.title || name || "Đã kết nối")}</b>${extra}<span style="flex:1"></span><button class="btn" data-chk="${k}">Kiểm tra</button><button class="btn danger" data-disc="${k}">Ngắt</button></div></div>`;
}
function channelsHtml() {
  const c = CFG;
  return `
    <h2 id="channels">Kênh đăng</h2>
    <div class="card"><h3 style="margin-top:8px">Facebook Page (Reels)</h3>
      ${chStatus("facebook", c.facebook.page_name, CH_INFO.facebook?.followers != null ? `<span class="small muted">${Number(CH_INFO.facebook.followers).toLocaleString("vi-VN")} người theo dõi</span>` : "")}
      ${CH_INFO.facebook?.missing?.length ? `<div class="field"><span></span><div class="help" style="color:var(--danger);margin:0">⚠ Token thiếu quyền: ${esc(CH_INFO.facebook.missing.join(", "))}</div></div>` : ""}
      <div class="field"><label>Dùng lại từ PagePilot</label><div><button class="btn" id="fb-pp">Lấy Page đã kết nối trong PagePilot</button></div><div class="help">Cùng máy đã kết nối Page trong PagePilot thì bấm là xong.</div></div>
      ${FB_PAGES.length > 1 ? `<div class="field"><label>Chọn page</label><div><select id="fb-pick">${FB_PAGES.map((p) => `<option value="${esc(p.id)}" ${p.id === c.facebook.page_id ? "selected" : ""}>${esc(p.name)}</option>`).join("")}</select></div></div>` : ""}
      <details><summary>Kết nối bằng Meta app (giống PagePilot)</summary>
        <div class="field"><label>App ID</label><div><input type="text" id="fb-app" placeholder="developers.facebook.com → app → Settings → Basic"></div></div>
        <div class="field"><label>App Secret</label><div><input type="password" id="fb-secret"></div></div>
        <div class="field"><label>User token</label><div><input type="password" id="fb-user" placeholder="Graph API Explorer → Generate Access Token"></div></div>
        <div class="field"><span></span><div><button class="btn primary" id="fb-go">Lấy danh sách page</button><div class="help" style="margin-top:6px">Cấp quyền pages_show_list, pages_manage_posts, pages_read_engagement (+ business_management nếu Page thuộc Business portfolio). Token Page lấy được không hết hạn.</div></div></div>
      </details>
      <details><summary>Nhập tay Page ID và token</summary>
        ${field("Page ID", "facebook.page_id")}
        ${field("Page token", "secrets.facebook_page_token", "password", { placeholder: "EAA…" })}
      </details>
    </div>

    <div class="card"><h3 style="margin-top:8px">YouTube Shorts</h3>
      ${chStatus("youtube", c.youtube.channel_title, CH_INFO.youtube?.subscribers != null ? `<span class="small muted">${Number(CH_INFO.youtube.subscribers).toLocaleString("vi-VN")} người đăng ký</span>` : "")}
      ${field("OAuth Client ID", "youtube.client_id", "text", { placeholder: "…apps.googleusercontent.com" })}
      ${field("Client secret", "secrets.youtube_client_secret", "password", { placeholder: "GOCSPX-…" })}
      <div class="field"><span></span><div><button class="btn primary" id="yt-go">${PUB.connected.includes("youtube") ? "Kết nối lại" : "Kết nối YouTube"}</button> <span class="small muted">Mở trình duyệt để đăng nhập Google, chọn kênh.</span></div></div>
      ${field("Chế độ hiển thị", "youtube.privacy", "select", { options: [["public", "Công khai"], ["unlisted", "Không công khai (có link mới xem được)"], ["private", "Riêng tư"]] })}
      ${field("Danh mục", "youtube.category_id", "select", { options: [["28", "Khoa học & Công nghệ"], ["27", "Giáo dục"], ["22", "Mọi người & Blog"], ["24", "Giải trí"], ["26", "Hướng dẫn & Phong cách"]] })}
      <details><summary>Cách lấy Client ID (làm 1 lần, ~5 phút)</summary><ol class="small" style="line-height:1.7">
        <li>Vào <a href="#" data-ext="https://console.cloud.google.com/">console.cloud.google.com</a>, tạo project mới (vd "ShortPilot").</li>
        <li>APIs &amp; Services → Library → tìm <b>YouTube Data API v3</b> → Enable.</li>
        <li>OAuth consent screen (Google Auth Platform) → External → điền tên app, email → thêm email của bạn vào <b>Test users</b>.</li>
        <li>Mục Audience bấm <b>Publish app</b> (để Testing thì cứ 7 ngày phải kết nối lại). Google báo "chưa xác minh" thì bấm Advanced → tiếp tục, vì app này chỉ bạn dùng.</li>
        <li>Credentials (Clients) → Create → OAuth client ID → loại <b>Desktop app</b> → copy Client ID và Client secret vào đây.</li>
        <li>Mỗi project được đăng khoảng 100 video/ngày, dư sức.</li></ol></details>
    </div>

    <div class="card"><h3 style="margin-top:8px">TikTok</h3>
      ${chStatus("tiktok", c.tiktok.user_name)}
      ${field("Client key", "tiktok.client_key")}
      ${field("Client secret", "secrets.tiktok_client_secret", "password")}
      ${field("Cách đăng", "tiktok.mode", "select", { options: [["inbox", "Gửi vào hộp nháp: mở app TikTok bấm đăng, thêm nhạc hot được (khuyên dùng)"], ["direct", "Đăng thẳng (app phải qua kiểm duyệt của TikTok mới công khai được)"]] })}
      ${c.tiktok.mode === "direct" ? field("Ai xem được", "tiktok.privacy", "select", { options: [["PUBLIC_TO_EVERYONE", "Mọi người"], ["FOLLOWER_OF_CREATOR", "Người theo dõi"], ["MUTUAL_FOLLOW_FRIENDS", "Bạn bè"], ["SELF_ONLY", "Chỉ mình tôi"]] }) : ""}
      <div class="field"><span></span><div><button class="btn primary" id="tt-go">${PUB.connected.includes("tiktok") ? "Kết nối lại" : "Kết nối TikTok"}</button> <span class="small muted">Mở trình duyệt để đăng nhập TikTok.</span></div></div>
      <details><summary>Cách tạo app TikTok (làm 1 lần)</summary><ol class="small" style="line-height:1.7">
        <li>Vào <a href="#" data-ext="https://developers.tiktok.com/apps">developers.tiktok.com</a> → đăng nhập → Manage apps → Connect an app.</li>
        <li>Thêm sản phẩm <b>Login Kit</b> và <b>Content Posting API</b>.</li>
        <li>Login Kit → nền tảng <b>Desktop</b> → Redirect URI: <code>${esc(PUB.tiktok_redirect || "http://127.0.0.1:53682/callback/")}</code></li>
        <li>Scopes: <b>user.info.basic</b>, <b>video.upload</b> (thêm <b>video.publish</b> nếu muốn đăng thẳng).</li>
        <li>Copy Client key + Client secret vào đây. Chưa duyệt app thì vào Sandbox, thêm tài khoản TikTok của bạn vào Target users để dùng ngay.</li>
        <li>Đăng thẳng công khai cần TikTok kiểm duyệt app (Content Posting API audit). Trong lúc chờ, dùng "Gửi vào hộp nháp".</li></ol></details>
    </div>

    <h2>Telegram</h2><div class="card">
      ${field("Bot token", "secrets.telegram_bot_token", "password", { placeholder: "123456789:ABC…", help: "Nhắn @BotFather → /newbot. Tạo bot RIÊNG cho ShortPilot, đừng dùng chung bot của PagePilot (2 app cùng đọc 1 bot sẽ giành tin nhắn của nhau)." })}
      <div class="field"><label>Chat ID</label><div class="row"><input type="text" id="tg-chat" inputmode="numeric" value="${c.telegram.chat_id || ""}" placeholder="vd 123456789 (nhóm: -100…)" style="max-width:240px"><button class="btn" id="tg-get" ${c.secrets.telegram_bot_token ? "" : "disabled"}>Tự lấy chat ID</button></div><div class="help">Nhập tay (xem ID qua @userinfobot) hoặc bấm “Tự lấy chat ID” rồi nhắn /start cho bot.</div></div>
      <div class="field"><label>Bot làm được gì</label><div class="small muted" style="line-height:1.6">Gửi video chờ duyệt kèm nút 🚀 Đăng ngay · 🗓 Xếp lịch · 🔁 Làm lại · ❌ Bỏ. Reply vào video để yêu cầu sửa. Nhắn chủ đề hoặc link GitHub để làm video mới. Lệnh: /ideas /auto /queue /status /auto_on /auto_off.</div></div>
    </div>

    <h2>Đăng bài</h2><div class="card">
      <div class="field"><label>Kênh đăng mặc định</label><div class="row wrap">${Object.entries(PLAT).map(([k, l]) => `<label class="inline"><input type="checkbox" data-tgt="${k}" ${(c.publish.targets || []).includes(k) ? "checked" : ""}>${l}</label>`).join("")}</div></div>
      ${field("Kiểu lịch đăng", "publish.schedule_mode", "select", { options: [["random", "Số bài mỗi ngày, giờ ngẫu nhiên (giống PagePilot)"], ["fixed", "Giờ cố định"]] })}
      ${c.publish.schedule_mode === "fixed" ? `
      <div class="field"><label>Giờ đăng</label><div><input type="text" id="pub-times" value="${esc((c.publish.times || []).join(", "))}" placeholder="11:30, 20:00"></div><div class="help">Video “Xếp lịch” lần lượt được đăng vào các giờ này.</div></div>
      ${field("Lệch giờ ngẫu nhiên", "publish.jitter_minutes", "select", { options: [[0, "Không lệch (đúng giờ)"], [10, "± 10 phút"], [25, "± 25 phút"], [45, "± 45 phút"], [75, "± 75 phút"]], help: "Mỗi ngày mỗi giờ lệch một ít, không rơi vào phút tròn." })}` : `
      ${field("Số video mỗi ngày", "publish.per_day", "select", { options: PER_DAY_OPTS.map((n) => [n, n === 0 ? "0 (chỉ đăng khi bấm)" : n + " video"]) })}
      ${field("Khung giờ từ", "publish.window_start", "time")}
      ${field("đến", "publish.window_end", "time")}
      ${field("Cách nhau ít nhất", "publish.min_gap_minutes", "select", { options: [[60, "1 tiếng"], [90, "1,5 tiếng"], [120, "2 tiếng"], [180, "3 tiếng"], [240, "4 tiếng"]], help: "Mỗi ngày app tự bốc giờ ngẫu nhiên trong khung, lẻ phút, cách nhau ít nhất chừng này. Video trong hàng chờ được đăng lần lượt vào các giờ đó." })}`}
      ${field("Đăng cách quãng giữa các kênh", "publish.stagger", "checkbox", { help: "Đăng theo lịch / tự động: YouTube, Page, TikTok lần lượt theo thứ tự ngẫu nhiên, cách nhau 1–4 phút. Bấm “Đăng ngay” thì vẫn đăng liền." })}
      <div class="field"><label>Lượt đăng tới</label><div class="small">${esc(PUB.next || "—")}</div></div>
      ${field("Tự đăng video tự động", "publish.auto", "checkbox", { help: "Bật: video do chế độ tự động làm xong sẽ tự xếp lịch đăng (hoặc đăng luôn nếu không đặt giờ), không chờ duyệt. Tắt: gửi qua Telegram để bạn duyệt." })}
    </div>`;
}
async function reloadCfg() {
  const x = await invoke("get_settings");
  CFG = x.config;
  await loadPub();
}
function bindChannels() {
  const saveNowCfg = () => invoke("save_settings", { config: CFG });
  const useFbPage = async (p) => {
    CFG.facebook.page_id = p.id;
    CFG.secrets.facebook_page_token = p.token;
    if (p.name) CFG.facebook.page_name = p.name;
    await saveNowCfg();
    await loadPub();
    await checkChannel("facebook");
  };
  $("#fb-pp").onclick = async () => useFbPage(await call("fb_from_pagepilot", {}, "Đã lấy Page từ PagePilot"));
  $("#fb-go").onclick = async () => {
    FB_PAGES = await call("fb_pages", { appId: $("#fb-app").value.trim(), appSecret: $("#fb-secret").value.trim(), userToken: $("#fb-user").value.trim() }, (r) => `Tìm thấy ${r.length} page`);
    await useFbPage(FB_PAGES.find((p) => p.id === CFG.facebook.page_id) || FB_PAGES[0]);
  };
  $("#fb-pick") && ($("#fb-pick").onchange = (e) => useFbPage(FB_PAGES.find((p) => p.id === e.target.value)));
  $("#yt-go").onclick = async () => {
    await saveNowCfg();
    toast("Đăng nhập Google trên trình duyệt vừa mở…");
    CH_INFO.youtube = await call("yt_connect", {}, (r) => `Đã kết nối kênh ${r.title}`);
    await reloadCfg();
    renderSettings();
  };
  $("#tt-go").onclick = async () => {
    await saveNowCfg();
    toast("Đăng nhập TikTok trên trình duyệt vừa mở…");
    CH_INFO.tiktok = await call("tt_connect", {}, (r) => `Đã kết nối TikTok ${r.name || ""}`);
    await reloadCfg();
    renderSettings();
  };
  $("#tg-chat").oninput = (e) => {
    e.stopPropagation();
    const v = e.target.value.trim();
    if (v && !/^-?\d+$/.test(v)) return;
    CFG.telegram.chat_id = v ? Number(v) : 0;
    saveCfg();
  };
  $("#tg-get").onclick = async () => {
    await saveNowCfg();
    toast("Mở Telegram và nhắn /start cho bot của bạn…");
    await call("tg_chat_id", {}, (r) => `Đã kết nối Telegram với ${r.name}`);
    await reloadCfg();
    renderSettings();
  };
  $$("[data-chk]").forEach((b) => (b.onclick = () => checkChannel(b.dataset.chk, true)));
  $$("[data-disc]").forEach((b) => (b.onclick = async () => {
    const k = b.dataset.disc;
    if (!confirm(`Ngắt kết nối ${PLAT[k]}?`)) return;
    if (k === "facebook") { CFG.facebook.page_id = ""; CFG.facebook.page_name = ""; CFG.secrets.facebook_page_token = ""; }
    if (k === "youtube") { CFG.youtube.channel_title = ""; CFG.secrets.youtube_refresh_token = ""; }
    if (k === "tiktok") { CFG.tiktok.user_name = ""; CFG.secrets.tiktok_refresh_token = ""; }
    await invoke("save_settings", { config: CFG, disconnect: k });
    delete CH_INFO[k];
    await loadPub();
    renderSettings();
  }));
  $$("[data-tgt]").forEach((b) => (b.onchange = (e) => {
    e.stopPropagation();
    CFG.publish.targets = $$("[data-tgt]:checked").map((x) => x.dataset.tgt);
    saveCfg();
  }));
  const sm = $('[data-p="publish.schedule_mode"]');
  sm && sm.addEventListener("change", () => setTimeout(renderSettings, 50));
  $("#pub-times") && ($("#pub-times").oninput = (e) => {
    e.stopPropagation();
    CFG.publish.times = e.target.value.split(/[,\s]+/).map((x) => x.trim()).filter((x) => /^\d{1,2}:\d{2}$/.test(x));
    saveCfg();
  });
  // đổi cách đăng TikTok thì hiện/ẩn ô quyền xem
  const mode = $('[data-p="tiktok.mode"]');
  mode && mode.addEventListener("change", () => setTimeout(renderSettings, 50));
}
async function checkChannel(k, manual) {
  const cmd = { facebook: "fb_page_info", youtube: "yt_info", tiktok: "tt_info" }[k];
  try {
    CH_INFO[k] = await invoke(cmd);
    if (k === "facebook" && CH_INFO.facebook.name && CFG.facebook.page_name !== CH_INFO.facebook.name) {
      CFG.facebook.page_name = CH_INFO.facebook.name;
      saveCfg();
    }
    if (manual) toast("Kết nối tốt");
  } catch (e) {
    CH_INFO[k] = { error: String(e) };
  }
  if ($("#p-settings").classList.contains("active")) renderSettings();
}

async function loadVoices() {
  try {
    const lists = await Promise.all(["vi", "en-US"].map((l) => invoke("voices", { locale: l }).catch(() => [])));
    const seen = new Set();
    const vs = lists.flat().filter((v) => !seen.has(v.id) && seen.add(v.id));
    // nam trước (IT hợp giọng nam), rồi nữ; ghi rõ nhà cung cấp
    vs.sort((a, b) => (a.gender === b.gender ? 0 : a.gender === "Male" ? -1 : 1) || a.provider.localeCompare(b.provider));
    VOICES = vs.map((v) => {
      const name = v.name && ["ElevenLabs", "Hệ thống", "Bambu"].includes(v.provider) ? v.name : v.id.split("-").slice(2).join("-").replace(/Neural$/, "");
      const prov = { Edge: "Edge, miễn phí", Google: "Google", ElevenLabs: "ElevenLabs", Bambu: "trên máy, tải 390 MB lần đầu", "Hệ thống": "máy, không cần mạng" }[v.provider] || v.provider;
      return [v.id, `${name} — ${v.gender === "Female" ? "nữ" : "nam"} (${prov})`, v.locale];
    });
    if (!VOICES.length) throw new Error("rỗng");
    if ($("#p-settings").classList.contains("active")) renderSettings();
  } catch (e) {
    VOICES = [[CFG.voice.voice, CFG.voice.voice, "vi"]];
  }
}

const rateStr = (n) => (n >= 0 ? "+" : "") + n + "%";

function bindSettings() {
  // voice.rate lưu dạng "+10%" — thanh trượt dùng số
  const rate = $('[data-p="voice.rate"]');
  rate.value = parseInt(CFG.voice.rate) || 0;
  $('[data-show="voice.rate"]').textContent = rateStr(+rate.value);
  $("#settings").oninput = $("#settings").onchange = (e) => {
    const el = e.target;
    if (el.dataset.p) {
      let v = el.type === "checkbox" ? el.checked : el.value;
      if (el.dataset.p === "voice.rate") v = rateStr(+v);
      else if (el.type === "number" || el.type === "range") v = +v;
      else if (["video.target_seconds", "publish.jitter_minutes", "publish.per_day", "publish.min_gap_minutes"].includes(el.dataset.p)) v = +v;
      setPath(CFG, el.dataset.p, v);
      if (el.type === "checkbox") { const t = el.parentElement.querySelector(".sw-txt"); if (t) t.textContent = v ? "Bật" : "Tắt"; }
      const show = $(`[data-show="${el.dataset.p}"]`);
      if (show) show.textContent = /volume$/.test(el.dataset.p) ? Math.round(v * 100) + "%" : v;
      saveCfg();
    } else if (el.dataset.f) {
      const i = +el.closest(".prov").dataset.i;
      CFG.llm[i][el.dataset.f] = el.type === "checkbox" ? el.checked : el.value;
      saveCfg();
    }
  };
  $("#provs").onclick = (e) => {
    const d = e.target.closest("[data-delp]");
    if (!d) return;
    CFG.llm.splice(+d.dataset.delp, 1);
    $("#provs").innerHTML = provHtml();
    saveCfg();
  };
  $$("[data-preset]").forEach(
    (b) =>
      (b.onclick = () => {
        const [name, base_url, help] = PRESETS[+b.dataset.preset];
        CFG.llm = CFG.llm || [];
        CFG.llm.push({ name, base_url, api_key: "", model: "auto", enabled: true });
        $("#provs").innerHTML = provHtml();
        $("#preset-help").textContent = help;
        saveCfg();
      })
  );
  $("#v-play").onclick = async () => {
    const p = await call("preview_voice", { text: $("#v-text").value, voice: CFG.voice.voice, rate: CFG.voice.rate });
    new Audio(fileSrc(p)).play();
  };
  $("#v-reload").onclick = async () => {
    await call("save_settings", { config: CFG });
    VOICES = null;
    await loadVoices();
    renderTemplates();
    toast(`Có ${VOICES.length} giọng`);
  };
  $("#v-more").onclick = () => {
    const loc = prompt("Mã ngôn ngữ (vd: en, ja, ko, zh, th)", "en");
    if (loc) invoke("voices", { locale: loc }).then((vs) => { VOICES = VOICES.concat(vs.map((v) => [v.id, `${v.id} — ${v.gender === "Female" ? "nữ" : "nam"} (${v.provider})`, v.locale])); renderSettings(); });
  };
  $("#m-file").onclick = async () => {
    const f = await T.dialog.open({ multiple: false, filters: [{ name: "Nhạc", extensions: ["mp3", "m4a", "wav", "aac", "ogg"] }] });
    if (f) {
      CFG.video.music = f;
      $('[data-p="video.music"]').value = f;
      CFG.video.music_mode = "own";
      $('[data-p="video.music_mode"]').value = "own";
      saveCfg();
    }
  };
  $("#m-dir").onclick = async () => {
    const f = await T.dialog.open({ directory: true });
    if (f) {
      CFG.video.music = f;
      $('[data-p="video.music"]').value = f;
      CFG.video.music_mode = "own";
      $('[data-p="video.music_mode"]').value = "own";
      saveCfg();
    }
  };
  $("#open-data").onclick = () => T.opener.openPath(DATA_DIR);
  T.app.getVersion().then((v) => ($("#app-ver").textContent = v));
  $("#upd-check").onclick = () => checkUpdate(true);
  $("#src-langs").oninput = (e) => {
    e.stopPropagation();
    CFG.sources.github_languages = e.target.value.split(",").map((x) => x.trim().toLowerCase()).filter(Boolean);
    saveCfg();
  };
  $("#ap-times").oninput = (e) => {
    e.stopPropagation();
    CFG.autopilot.times = e.target.value.split(/[,\s]+/).map((x) => x.trim()).filter((x) => /^\d{1,2}:\d{2}$/.test(x));
    saveCfg();
  };
  invoke("get_autostart").then((on) => ($("#autostart").checked = on));
  $("#autostart").onchange = (e) => {
    e.stopPropagation();
    call("set_autostart", { on: e.target.checked }, e.target.checked ? "Sẽ mở app khi bật máy" : "Đã tắt tự mở");
  };
  $("#src-rss").oninput = (e) => {
    e.stopPropagation();
    CFG.sources.rss = e.target.value.split("\n").map((x) => x.trim()).filter(Boolean);
    saveCfg();
  };
  $("#btn-check").onclick = async () => {
    $("#check-out").innerHTML = `<span class="muted">Đang kiểm tra…</span>`;
    const r = await call("check");
    $("#check-out").innerHTML = r.map((x) => `<div class="check-row">${x.ok ? '<span class="tag ok">Ổn</span>' : '<span class="tag err">Lỗi</span>'}<b>${esc(x.name)}</b><span class="small muted">${esc(x.detail)}</span></div>`).join("");
  };
}

function updateSideNote() {
  const free = (CFG.llm || []).filter((p) => p.enabled).map((p) => p.name);
  const claude = CFG.models.use_claude && CFG.secrets.anthropic_api_key ? ["Claude"] : [];
  const ai = [...free, ...claude];
  $("#side-ai").innerHTML = ai.length ? `AI: ${esc(ai.join(" → "))}` : `<a href="#" data-go="settings">Chưa cấu hình AI</a>`;
}

// ---------------- Cập nhật app ----------------
let pendingUpdate = null;
async function checkUpdate(manual) {
  try {
    const u = await T.updater.check();
    if (!u) {
      if (manual) toast("Bạn đang dùng bản mới nhất");
      $("#upd-banner").style.display = "none";
      return null;
    }
    pendingUpdate = u;
    $("#upd-title").textContent = `Có bản mới ${u.version} (đang dùng ${u.currentVersion})`;
    $("#upd-notes").textContent = (u.body || "").split("\n")[0];
    $("#upd-banner").style.display = "";
    if (manual) toast(`Có bản mới ${u.version}`);
    return u;
  } catch (e) {
    if (manual) toast("Không kiểm tra được cập nhật: " + e);
    return null;
  }
}
async function installUpdate() {
  const u = pendingUpdate || (await checkUpdate(true));
  if (!u) return;
  if (!confirm(`Cập nhật lên ${u.version}? App sẽ tải về, cài và tự mở lại.`)) return;
  const btn = $("#upd-go");
  btn.disabled = true;
  let total = 0, got = 0;
  try {
    await u.downloadAndInstall((ev) => {
      if (ev.event === "Started") total = ev.data.contentLength || 0;
      if (ev.event === "Progress") {
        got += ev.data.chunkLength;
        btn.textContent = total ? `Đang tải ${Math.round((got * 100) / total)}%` : "Đang tải…";
      }
      if (ev.event === "Finished") btn.textContent = "Đang cài…";
    });
    await T.process.relaunch();
  } catch (e) {
    btn.disabled = false;
    btn.textContent = "Cập nhật ngay";
    toast("Cập nhật lỗi: " + e);
  }
}
$("#upd-go").onclick = installUpdate;

// ---------------- Khởi động ----------------
(async function init() {
  const s = await call("get_settings");
  CFG = s.config;
  BEST = s.best_voice || {};
  TEMPLATES = s.templates;
  KINDS = s.scene_kinds;
  MUSIC = s.music || [];
  DATA_DIR = s.data_dir;
  FFMPEG = s.ffmpeg;
  $("#secs").value = String(CFG.video.target_seconds);
  await loadVoices("vi");
  renderTemplates();
  loadSeries();
  updateSideNote();
  loadPub();
  if (!FFMPEG) toast("Chưa tìm thấy ffmpeg. Xem Cài đặt → Công cụ.");
  setTimeout(() => checkUpdate(false), 3000);
  if (s.start) {
    const [pg, anchor] = s.start.split("#");
    if (pg.startsWith("project:")) openProject(pg.slice(8));
    else go(pg);
    if (anchor) setTimeout(() => document.getElementById(anchor)?.scrollIntoView(), 1200);
  }
})();
