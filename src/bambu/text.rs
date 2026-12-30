//! Chữ tiếng Việt → mã âm của mô hình Bambu Breeze.
//! Viết lại bằng Rust từ Biubiu82/bambu-breeze và Cuongyd196/cit-voice-studio (Apache-2.0, xem NOTICE.md).
//! Mã âm phải trùng với bản Python, vì mô hình được huấn luyện với đúng cách tách này.
use fancy_regex::{Captures, Regex};
use sea_g2p_rs::{g2p::G2PEngine, lang::vi::Normalizer};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

const SPACE: i64 = 16;

fn re(p: &str) -> Regex {
    Regex::new(p).unwrap_or_else(|e| panic!("regex {p}: {e}"))
}

fn is_match(r: &Regex, s: &str) -> bool {
    r.is_match(s).unwrap_or(false)
}

// ---------------------------------------------------------------- luật trước khi chuẩn hoá

enum Rep {
    S(&'static str),
    F(fn(&Captures) -> String),
}
use Rep::{F, S};

struct Rule {
    re: Regex,
    rep: Rep,
    /// bỏ qua khi câu có công thức toán
    prose_only: bool,
}

fn rule(p: &str, rep: Rep) -> Rule {
    Rule {
        re: re(p),
        rep,
        prose_only: false,
    }
}

fn prose(p: &str, rep: Rep) -> Rule {
    Rule {
        prose_only: true,
        ..rule(p, rep)
    }
}

fn apply(rules: &[Rule], math: bool, text: String) -> String {
    rules
        .iter()
        .filter(|r| !(math && r.prose_only))
        .fold(text, |t, r| match &r.rep {
            S(s) => r.re.replace_all(&t, *s).into_owned(),
            F(f) => r.re.replace_all(&t, |c: &Captures| f(c)).into_owned(),
        })
}

fn g<'a>(c: &'a Captures, i: usize) -> &'a str {
    c.get(i).map_or("", |m| m.as_str())
}

const NUM: &str = r"\d{1,3}(?:\.\d{3})+|\d+(?:,\d+)?";
const MAG: &str = "(?:triệu|tỷ|tỉ|nghìn|ngàn|trăm|giờ|tiếng|phút|ngày|tháng|năm|cân|ký|kg|lít|mét|km|cốc|chén|bát)";

/// 1.500k → 1.500.000
fn thousands(c: &Captures) -> String {
    let s = g(c, 1).replace('.', "").replace(',', ".");
    let Ok(v) = s.parse::<f64>() else {
        return g(c, 0).to_string();
    };
    let v = v * 1000.0;
    if (v - v.round()).abs() < 1e-9 {
        let d = format!("{}", v.round() as i64);
        let mut out = String::new();
        for (i, ch) in d.chars().enumerate() {
            if i > 0 && (d.len() - i) % 3 == 0 {
                out.push('.');
            }
            out.push(ch);
        }
        out
    } else {
        format!("{v:.3}").trim_end_matches('0').replace('.', ",")
    }
}

/// Số điện thoại: đọc từng chữ số, giữ nhịp nghỉ giữa các nhóm
fn phone(c: &Captures) -> String {
    g(c, 0)
        .split(|x: char| x.is_whitespace() || x == '.')
        .filter(|x| !x.is_empty())
        .map(|x| x.chars().map(String::from).collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join(", ")
}

fn fraction(c: &Captures) -> String {
    let n = |i| g(c, i).parse::<u32>().unwrap_or(0);
    match (n(1), n(2)) {
        (1, 2) => "nửa ".into(),
        (a, b) => format!("{a} phần {b} "),
    }
}

fn half(c: &Captures) -> String {
    match (g(c, 2), g(c, 3)) {
        ("1", "2") => format!("{} nửa", g(c, 1)),
        (a, b) => format!("{} {a} phần {b}", g(c, 1)),
    }
}

fn roman(c: &Captures) -> String {
    const R: [(&str, u32); 18] = [
        ("II", 2),
        ("III", 3),
        ("IV", 4),
        ("VI", 6),
        ("VII", 7),
        ("VIII", 8),
        ("IX", 9),
        ("XI", 11),
        ("XII", 12),
        ("XIII", 13),
        ("XIV", 14),
        ("XV", 15),
        ("XVI", 16),
        ("XVII", 17),
        ("XVIII", 18),
        ("XIX", 19),
        ("XX", 20),
        ("XXI", 21),
    ];
    let s = g(c, 1);
    R.iter()
        .find(|(k, _)| *k == s)
        .map_or(s.to_string(), |(_, v)| v.to_string())
}

fn letter(c: char) -> &'static str {
    match c {
        'a' => "a",
        'b' => "bê",
        'c' => "xê",
        'd' | 'đ' => "đê",
        'e' => "e",
        'f' => "ép",
        'g' => "giê",
        'h' => "hát",
        'i' | 'y' => "i",
        'j' => "gi",
        'k' => "ca",
        'l' => "lờ",
        'm' => "mờ",
        'n' => "nờ",
        'o' => "ô",
        'p' => "pê",
        'q' => "quy",
        'r' => "rờ",
        's' => "ét",
        't' => "tê",
        'u' => "u",
        'v' => "vê",
        'w' => "vê kép",
        'x' => "ích",
        _ => "dét",
    }
}

fn sub_digits(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '₀'..='₉' => char::from(b'0' + (c as u32 - '₀' as u32) as u8),
            _ => c,
        })
        .collect()
}

/// H₂SO₄ → hát 2 ét ô 4; chỉ khi mọi phần là ký hiệu nguyên tố
fn chem(c: &Captures) -> String {
    const ELEM: &str = " H He Li Be B C N O F Ne Na Mg Al Si P S Cl Ar K Ca Sc Ti V Cr Mn Fe Co Ni Cu Zn Ga Ge As Se Br Kr Rb Sr Ag Sn I Ba Pt Au Hg Pb U ";
    static PART: LazyLock<Regex> = LazyLock::new(|| re("([A-Z][a-z]?)([0-9₀-₉]*)"));
    let tok = g(c, 1);
    let parts: Vec<(String, String)> = PART
        .captures_iter(tok)
        .flatten()
        .map(|m| (g(&m, 1).to_string(), g(&m, 2).to_string()))
        .collect();
    let formula = parts
        .iter()
        .all(|(a, b)| ELEM.contains(&format!(" {a} ")) && b.chars().count() <= 2)
        && parts.iter().any(|(a, b)| !b.is_empty() || a.len() == 2);
    if !formula {
        return tok.to_string();
    }
    let mut out: Vec<String> = vec![];
    for (a, b) in &parts {
        out.extend(a.to_lowercase().chars().map(|x| letter(x).to_string()));
        if !b.is_empty() {
            out.push(sub_digits(b));
        }
    }
    out.join(" ")
}

/// RTX 3060 → RTX ba không sáu không
fn model(c: &Captures) -> String {
    const NOT: [&str; 14] = [
        "USD", "VND", "VNĐ", "EUR", "GBP", "JPY", "GDP", "CPI", "TP", "QL", "TL", "KM", "COVID",
        "SEA",
    ];
    const DIG: [&str; 10] = [
        "không", "một", "hai", "ba", "bốn", "năm", "sáu", "bảy", "tám", "chín",
    ];
    if NOT.contains(&g(c, 1)) {
        return g(c, 0).to_string();
    }
    let d: Vec<&str> = g(c, 2)
        .chars()
        .filter_map(|x| x.to_digit(10))
        .map(|x| DIG[x as usize])
        .collect();
    format!("{} {}", g(c, 1), d.join(" "))
}

fn dollars(c: &Captures) -> String {
    let m = match g(c, 2) {
        "K" => "nghìn",
        "M" => "triệu",
        _ => "tỷ",
    };
    format!("{} {m} đô la", g(c, 1))
}

fn weekday(c: &Captures) -> String {
    let d = match g(c, 1) {
        "2" => "hai",
        "3" => "ba",
        "4" => "tư",
        "5" => "năm",
        "6" => "sáu",
        _ => "bảy",
    };
    format!("thứ {d}")
}

/// Tên viết tắt ngành IT mà bộ chuẩn hoá đọc lạ tai (CLI → "xê lờ i"): đánh vần kiểu tiếng Anh
static IT: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?<![\w<>/.-])(CLI|SSH|VPS|MCP|IDE|URL|GGUF|PR|AWS|HTTPS|PDF|YAML|PHP|GUI|RAG)(?![\w<>/-])(?!\.\w)",
    )
});

fn it_name(c: &Captures) -> String {
    match g(c, 1) {
        w @ ("GUI" | "RAG" | "YAML") => format!("<en>{}</en>", w.to_lowercase()),
        w => format!(
            "<en>{}</en>",
            w.to_lowercase()
                .chars()
                .map(String::from)
                .collect::<Vec<_>>()
                .join(" ")
        ),
    }
}

static SET60: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    vec![
        rule(r"\[\d{1,3}\]", S("")),
        rule(r"\bTCN\b", S("trước Công nguyên")),
        rule(r"\bSCN\b", S("sau Công nguyên")),
        rule(r"\btr\.\s?(?=\d)", S("trang ")),
        rule(r"\bTX\.?\s+(?=[A-ZĐ])", S("thị xã ")),
        rule(r"\bTP\.\s+(?=[A-ZĐ])", S("thành phố ")),
        rule(r"\s?‰", S(" phần nghìn")),
        rule(r"(\d)\s*~\s*(?=\d)", S("${1} đến ")),
        rule(r"(?i)\b(tăng|giảm|lên|xuống)\s+[+]\s?(?=\d)", S("${1} ")),
        rule(r"(?i)\b(tăng|giảm)\s+[-−]\s?(?=\d)", S("${1} ")),
        rule(
            r"(?<![\w.])[vV](\d+(?:\.\d+)+)\b",
            F(|c| format!("vê {}", g(c, 1).replace('.', " chấm "))),
        ),
        rule(r"\b([A-Z]{2,5}) (\d{3,4})\b(?![.,]\d)", F(model)),
        rule(&format!(r"\$\s?({NUM})\s?(K|M|B)\b"), F(dollars)),
        rule(
            r"\bT([2-7])(?=\s*[,\s]\s*\d{1,2}/\d{1,2}|\s+(?:đến|tới|và|-|–))",
            F(weekday),
        ),
        rule(
            r"(?i)\b(thứ (?:hai|ba|tư|năm|sáu|bảy)|chủ nhật)\s*,\s*(\d{1,2})/(\d{1,2})(?![/\d])",
            S("${1}, ngày ${2}/${3}"),
        ),
        rule(r"\b(\d{1,2})[hH]00\b", S("${1} giờ")),
        rule(r"(?i)\bhashtag\s+#(?=\w)", S("hashtag ")),
        rule(
            r"(?i)\b(tỷ số|tỉ số|thắng|thua|hòa|hoà)([^.,;!?\d]{0,20}?)(\d{1,2})\s*:\s*(\d{1,2})\b",
            S("${1}${2}${3} ${4}"),
        ),
        rule(r"(?<![\w])((?:[A-Z][a-z]?[0-9₀-₉]*){2,})(?![\w])", F(chem)),
        rule(r"\bKon\s+(Tum|Plông|Rẫy)\b", S("Con ${1}")),
        rule(r"(?i)\bPlei\s?ku\b", S("Plây Cu")),
        rule(r"\bKrông\b", S("Cờ Rông")),
        rule(r"\bEa\s+(?=[A-ZĐ])", S("Ê A ")),
    ]
});

static MATH_SIG: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"\b[Pp]hân số\b|\b[a-zA-Z]'\(|[=≥≤≠√∑∫\^⁰¹²³⁴⁵⁶⁷⁸⁹₀₁₂₃₄₅₆₇₈₉]|\b[a-zA-Z]\([a-zA-Z0-9]\)|[a-zA-Z]\s*[+×÷*/]\s*[a-zA-Z0-9]|\d\s*[+×÷*]\s*\d",
    )
});

fn log_base(c: &Captures) -> String {
    format!(
        "lô ga cơ số {} của {}",
        sub_digits(g(c, 1)).trim_start_matches('_'),
        g(c, 2)
    )
}

fn superscript(c: &Captures) -> String {
    let d: String = g(c, 0)
        .chars()
        .map(|x| match x {
            '¹' => '1',
            '⁰' => '0',
            _ => char::from(b'0' + (x as u32 - '⁰' as u32) as u8),
        })
        .collect();
    format!("^{d}")
}

static MATH: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    const FUNC: &str = "(?:sin|cos|tan|tg|cot|cotg|ln|lg|exp)";
    vec![
        rule(
            r"\blog[_ ]?([₀-₉]+|_?\d+|_?[a-z])\s*\(?\s*([\w.,]+)\s*\)?",
            F(log_base),
        ),
        rule(r"\blog\b", S("lô ga")),
        rule(r"\bln\b", S("lô ga nê pe")),
        rule(
            "([a-zA-Z])([₀-₉]+)",
            F(|c| format!("{} {}", g(c, 1), sub_digits(g(c, 2)))),
        ),
        rule("[⁰¹⁴-⁹]+", F(superscript)),
        rule(
            r"(?<![\w])([a-zA-Z])'\(([a-zA-Z0-9])\)",
            S("${1} phẩy của ${2}"),
        ),
        rule(r"(?<![\w])([a-zA-Z])\(([a-zA-Z0-9])\)", S("${1} của ${2}")),
        rule(
            &format!(r"\b({FUNC})\s*\(([^()]{{1,12}})\)"),
            S("${1} ${2}"),
        ),
        rule(&format!(r"\b({FUNC})\s*(?=[\w(])"), S("${1} ")),
        rule(r"(?<![\w.,])(\d+)([a-zA-Z])(?![a-zA-Z])", S("${1} ${2}")),
        rule(r"(?<=[\w)²³])\s+[-−–]\s+(?=[\w(√])", S(" trừ ")),
        rule(r"(?<=[=(+×÷,])\s*[-−]\s*(?=[\w√])", S(" âm ")),
        rule(r"\.\.\.|…", S(" ba chấm ")),
        rule(r"√\s*\(?([\w.,]+)\)?", S("căn bậc hai của ${1}")),
        rule(
            r"(?<![\w/])(\d{1,3})/(\d{1,3})(?![/\d])",
            S("${1} phần ${2}"),
        ),
        rule(r"\)\s*\(", S(") nhân (")),
    ]
});

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    vec![
        rule(r"\bsố\s*#\s?", S("số ")),
        rule(r"(?<![\w])(\d+),(\d+)\s?tr(?![\w])", S("${1},${2} triệu")),
        rule(r"(?<![\w.,])(\d+),(\d{3})(?![\d.,])", S("${1} phẩy ${2}")),
        rule(
            r"\b(?:0\d{2,3}|1[89]00)[\s.]?\d{3,4}(?:[\s.]?\d{3,4})?\b",
            F(phone),
        ),
        prose(
            r"(?i)\b(tỷ số|tỉ số|thắng|thua|hòa|hoà)([^.,;!?\d]{0,20}?)(\d{1,2})\s*[-–]\s*(\d{1,2})\b",
            S("${1}${2}${3} ${4}"),
        ),
        rule(r"\bU\s?(\d)(\d)\b", S("U ${1} ${2}")),
        rule(
            r"\b(đến|từ|trước|sau|hết|tới|vào|hạn)\s+(\d{1,2})/(\d{1,2})(?![/\d])",
            S("${1} ngày ${2}/${3}"),
        ),
        prose(
            r"\b(khoảng|gần|chừng|chiếm|còn|tới|chỉ|là|có)\s+(\d{1,2})/(\d{1,2})(?![/\d])(?!\s*(?:năm|\d))",
            F(half),
        ),
        rule(r"\bQL\s?(?=\d)", S("quốc lộ ")),
        rule(r"\bTL\s?(?=\d)", S("tỉnh lộ ")),
        rule(r"\bSG\b", S("Sài Gòn")),
        rule(
            r"(?<=[A-ZÀ-Ỹa-zà-ỹ] )(XVIII|VIII|XIII|XVII|III|VII|XII|XIV|XVI|XIX|XXI|II|IV|VI|IX|XI|XV|XX)\b",
            F(roman),
        ),
        rule(&format!(r"(?<![\w.,])({NUM})\s?[kK](?![\w])"), F(thousands)),
        prose(r"(?<![\w.,])(\d+)\s?[xX](?![\w\d])", S("${1} lần")),
        rule(r"#\s?(\d+)", S("số ${1}")),
        rule(
            &format!(r"(?<![\w/])(\d{{1,2}})/(\d{{1,2}})\s+(?={MAG}(?![\w]))"),
            F(fraction),
        ),
        rule(r"\b[Qq]([1-4])\s?/\s?(\d{4})\b", S("quý ${1} năm ${2}")),
        rule(r"\b[Qq]([1-4])\b", S("quý ${1}")),
        rule(&format!(r"\$\s?({NUM})"), S("${1} đô la")),
        rule(r"(?<=\d)\s?(?:USD|usd)\b|\bUSD\b", S(" đô la")),
    ]
});

fn pre_rules(text: &str) -> String {
    static WS: LazyLock<Regex> = LazyLock::new(|| re(r"[ \t]+"));
    let mut t = apply(&SET60, false, text.to_string());
    let math = is_match(&MATH_SIG, &t);
    if math {
        t = apply(&MATH, false, t);
    }
    t = apply(&RULES, math, t);
    WS.replace_all(&t, " ").into_owned()
}

// ---------------------------------------------------------------- tiếng Việt hợp lệ

const RIMES: &str = " a ai ao au ay am an ang anh ap at ac ach ă ăm ăn ăng ăp ăt ăc â âu ây âm ân âng âp ât âc e eo em en eng ep et ec ê êu êm ên ênh êp êt êch i iu im in inh ip it ich ia iêu iêm iên iêng iêp iêt iêc y yêu yêm yên yêng yêt o oi om on ong op ot oc oa oai oao oay oam oan oang oanh oap oat oac oach oe oen oet oeo oă oăm oăn oăng oăc oăt oong ooc ô ôi ôm ôn ông ôp ôt ôc ơ ơi ơm ơn ơp ơt u ui um un ung up ut uc ua uai uay uây uân uât uê uên uênh uêch uy uya uyên uyêt uynh uych uyt uyu uơ uô uôi uôm uôn uông uôc uôt ư ưa ưi ưu ưng ưc ưt ưm ươ ươi ươm ươn ương ươp ươc ươt ươu ";

/// Âm đầu + vần + thanh có ghép thành tiếng Việt đúng không (tok viết thường, NFC)
pub fn valid_syllable(tok: &str) -> bool {
    let (mut checked, mut base) = (false, String::new());
    for ch in tok.nfd() {
        match ch {
            '\u{0301}' | '\u{0323}' => checked = true,
            '\u{0300}' | '\u{0309}' | '\u{0303}' => checked = false,
            _ => base.push(ch),
        }
    }
    let base: String = base.nfc().collect();
    const ONSETS: [&str; 28] = [
        "ngh", "ng", "nh", "ch", "tr", "th", "ph", "kh", "gh", "gi", "qu", "b", "c", "d", "đ", "g",
        "h", "k", "l", "m", "n", "p", "q", "r", "s", "t", "v", "x",
    ];
    let onset = ONSETS
        .iter()
        .find(|o| base.starts_with(**o))
        .copied()
        .unwrap_or("");
    let rime = base[onset.len()..].to_string();
    let mut cands = vec![(onset, rime.clone())];
    if onset == "gi" {
        cands.push(("g", format!("i{rime}")));
    }
    cands.iter().any(|(on, ri)| {
        if ri.is_empty() || !RIMES.contains(&format!(" {ri} ")) {
            return false;
        }
        let first = ri.chars().next().unwrap_or(' ');
        let front = "eêiy".contains(first);
        let bad = (["k", "gh", "ngh"].contains(on) && !"eêi".contains(first))
            || (["c", "g", "ng"].contains(on) && front && !(*on == "g" && onset == "gi"))
            || (*on == "qu" && "uo".contains(first))
            || ((ri.ends_with(['c', 'p', 't']) || ri.ends_with("ch")) && !checked);
        !bad
    })
}

// ---------------------------------------------------------------- từng từ

const EN_ONLY: [&str; 23] = [
    "aɪ", "aʊ", "oʊ", "eɪ", "ɔɪ", "ɚ", "ᵻ", "ɾ", "æ", "ʌ", "θ", "ð", "ʒ", "dʒ", "ɪ", "ʊ", "ɑː",
    "ɔː", "iː", "uː", "ɜː", "ɐ", "ɡ",
];
const ANCHOR: &str = "ở";

fn punct_row(s: &str) -> Option<i64> {
    Some(match s {
        ";" => 1,
        ":" => 2,
        "," => 3,
        "." => 4,
        "!" => 5,
        "?" => 6,
        "—" | "–" | "-" => 9,
        "…" => 10,
        "\"" | "“" | "”" | "'" | "‘" | "’" => 11,
        "(" => 12,
        ")" => 13,
        _ => return None,
    })
}

#[rustfmt::skip]
static PHONES: LazyLock<HashMap<&'static str, i64>> = LazyLock::new(|| {
    HashMap::from([
        ("m", 55), ("o", 57), ("t̪", 7), ("k", 53), ("əː", 8), ("n", 56), ("b", 44), ("aː", 26),
        ("w", 65), ("ɗ", 79), ("s", 61), ("a", 43), ("j", 52), ("ɹ", 123), ("t", 62), ("ə", 83),
        ("ɪ", 102), ("z", 68), ("ɔ", 76), ("l", 54), ("e-", 27), ("ɲ", 114), ("tʃ", 133), ("yə", 28),
        ("ɛ", 86), ("i", 51), ("h", 50), ("ŋ", 112), ("f", 48), ("e", 47), ("uə", 29), ("u", 63),
        ("c", 45), ("x", 66), ("y", 67), ("iɛ", 30), ("v", 64), ("p", 58), ("uː", 32), ("ɣ", 139),
        ("æ", 72), ("ɾ", 125), ("ʊ", 135), ("dʒ", 82), ("ɑː", 34), ("oʊ", 31), ("ɐ", 70), ("θ", 119),
        ("eɪ", 24), ("ɚ", 85), ("d", 46), ("ə1", 37), ("aɪ", 25), ("ʃ", 131), ("ɡ", 92), ("ɜː", 38),
        ("aʊ", 39), ("ᵻ", 177), ("ɔɪ", 41), ("iː", 40), ("ɔː", 49), ("ʌ", 138), ("ɪə", 73), ("ð", 81),
        ("e1", 74), ("ʔ", 148), ("n̩", 84), ("ʒ", 147), ("r", 60), ("ʐ", 88), ("iɛ1", 89), ("ç", 78),
        ("ɑ̃", 91), ("ɜ", 87), ("əʊ", 33), ("ɕ", 77), ("ɤ", 140), ("ɥ", 99), ("ɯ", 110), ("ɴ", 115),
        ("ɸ", 118), ("ɹ̩", 101), ("ɻ", 126), ("ɻ̩", 101), ("ʂ", 130), ("ʈʂ", 23),
    ])
});

#[derive(Clone, Copy, PartialEq, Debug)]
enum Lang {
    Vi,
    En,
    Punct,
}

#[derive(Clone)]
struct Word {
    text: String,
    phonemes: String,
    lang: Lang,
}

fn guess_lang(word: &str, phonemes: &str) -> Lang {
    static DIA: LazyLock<Regex> = LazyLock::new(|| {
        re("[àáảãạăằắẳẵặâầấẩẫậèéẻẽẹêềếểễệìíỉĩịòóỏõọôồốổỗộơờớởỡợùúủũụưừứửữựỳýỷỹỵđ]")
    });
    static SYL: LazyLock<Regex> = LazyLock::new(|| {
        re("^(?:ngh|ng|nh|ch|tr|th|ph|kh|gh|gi|qu|[bcdghklmnpqrstvx])?(?:[aeiouy]{1,3})(?:ng|nh|ch|[cmnpt]|[iyuo])?$")
    });
    let low = word.to_lowercase();
    if is_match(&DIA, &low) {
        Lang::Vi
    } else if EN_ONLY.iter().any(|u| phonemes.contains(u)) || !is_match(&SYL, &low) {
        Lang::En
    } else {
        Lang::Vi
    }
}

/// Tách IPA thành từng âm; dấu trọng âm và số chỉ thanh đứng riêng
fn units(syllable: &str) -> Vec<String> {
    const MULTI: [&str; 17] = [
        "tʃ", "dʒ", "t̪", "e-", "iɛ", "uə", "yə", "ɨə", "eɪ", "aɪ", "aʊ", "oʊ", "ɔɪ", "əʊ", "eə",
        "ɪə", "ʊə",
    ];
    let s: String = syllable.nfc().collect();
    let (mut rest, mut out) = (s.as_str(), vec![]);
    while let Some(c) = rest.chars().next() {
        if "ˈˌ2456".contains(c) {
            out.push(c.to_string());
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let mut n = MULTI
            .iter()
            .find(|m| rest.starts_with(**m))
            .map_or(c.len_utf8(), |m| m.len());
        while let Some(x) = rest[n..].chars().next() {
            if !(is_combining_mark(x) || x == 'ː' || x == '1') {
                break;
            }
            n += x.len_utf8();
        }
        out.push(rest[..n].to_string());
        rest = &rest[n..];
    }
    out
}

fn is_vowel(c: char) -> bool {
    "aeiouyɑɐɒæɛɜəɚɪʊʌɔɨɯøœɤᵻ".contains(c)
}

/// Mã các tiếng Việt: thanh điệu là 1 mã đứng ngay sau nguyên âm cuối của tiếng
fn vi_rows(phonemes: &str, unknown: &mut bool) -> Vec<i64> {
    const TONES: [i64; 9] = [0, 144, 145, 146, 149, 150, 151, 152, 153];
    let mut phones: Vec<(String, usize)> = vec![];
    for syl in phonemes.split_whitespace() {
        let (mut tone, mut us) = (1, vec![]);
        for u in units(syl) {
            match u.as_str() {
                "2" => tone = 2,
                "4" => tone = 4,
                "5" => tone = 5,
                "6" => tone = 6,
                "ɜ" => tone = 3, // sea-g2p ghi thanh sắc bằng "ɜ"
                "ˈ" | "ˌ" => {}
                _ => us.push(u),
            }
        }
        if us
            .last()
            .is_some_and(|x| ["p", "t", "t̪", "c", "k"].contains(&x.as_str()))
        {
            tone = match tone {
                3 => 7,
                6 => 8,
                t => t,
            };
        }
        phones.extend(us.into_iter().map(|u| (u, tone)));
    }
    let all = phones.len();
    phones.retain(|(u, _)| PHONES.contains_key(u.as_str()));
    *unknown |= phones.len() != all;
    let last = phones
        .iter()
        .rposition(|(u, _)| u.nfd().next().is_some_and(is_vowel) || u.contains('\u{0329}'));
    let mut rows = vec![];
    for (k, (u, tone)) in phones.iter().enumerate() {
        rows.push(PHONES[u.as_str()]);
        if Some(k) == last {
            rows.push(TONES[*tone]);
        }
    }
    rows
}

fn en_rows(phonemes: &str, unknown: &mut bool) -> Vec<i64> {
    let mut rows = vec![];
    for syl in phonemes.split_whitespace() {
        let mut stress = None;
        for u in units(syl) {
            match u.as_str() {
                "ˈ" => stress = Some(156),
                "ˌ" => stress = Some(157),
                "2" | "4" | "5" | "6" => {}
                _ => {
                    let stressed = u.chars().next().is_some_and(is_vowel);
                    match PHONES.get(u.as_str()) {
                        Some(r) => {
                            if stressed {
                                rows.extend(stress);
                            }
                            rows.push(*r);
                        }
                        None => *unknown = true,
                    }
                    if stressed {
                        stress = None;
                    }
                }
            }
        }
    }
    rows
}

fn rows(words: &[Word]) -> (Vec<i64>, bool) {
    let (mut out, mut unknown) = (vec![], false);
    for w in words {
        match w.lang {
            Lang::Punct => {
                if out.last() == Some(&SPACE) {
                    out.pop();
                }
                out.extend(punct_row(&w.text));
            }
            Lang::Vi => out.extend(vi_rows(&w.phonemes, &mut unknown)),
            Lang::En => out.extend(en_rows(&w.phonemes, &mut unknown)),
        }
        out.push(SPACE);
    }
    while out.last() == Some(&SPACE) {
        out.pop();
    }
    (out, unknown)
}

/// Từ có chữ cái ngoài bảng chữ Việt thì bỏ hết dấu ("Chişinău" → "Chisinau")
fn fold_foreign(text: &str) -> String {
    static LETTERS: LazyLock<HashSet<char>> = LazyLock::new(|| {
        let mut s: HashSet<char> = HashSet::from(['đ']);
        for v in "aăâeêioôơuưy".chars() {
            for t in [
                "", "\u{0300}", "\u{0301}", "\u{0303}", "\u{0309}", "\u{0323}",
            ] {
                s.extend(format!("{v}{t}").nfc());
            }
        }
        s
    });
    static W: LazyLock<Regex> = LazyLock::new(|| re(r"\w+"));
    let text: String = text.nfc().collect();
    W.replace_all(&text, |c: &Captures| {
        let w = g(c, 0);
        let native = w.chars().all(|x| {
            x.is_ascii() || !x.is_alphabetic() || x.to_lowercase().all(|l| LETTERS.contains(&l))
        });
        if native {
            return w.to_string();
        }
        let mut s = String::new();
        for x in w.chars() {
            match x {
                'ø' | 'Ø' => s.push('o'),
                'æ' | 'Æ' => s.push_str("ae"),
                'ß' => s.push_str("ss"),
                'ł' | 'Ł' => s.push('l'),
                'œ' | 'Œ' => s.push_str("oe"),
                'đ' | 'Đ' => s.push('d'),
                _ => s.push(x),
            }
        }
        s.nfkd().filter(|x| !is_combining_mark(*x)).collect()
    })
    .into_owned()
}

/// Bộ đổi chữ → mã âm (giữ từ điển phát âm đã mở)
pub struct Front {
    g2p: G2PEngine,
    norm: Normalizer,
    anchor: String,
}

impl Front {
    pub fn new(dict: &str) -> std::io::Result<Self> {
        let g2p = G2PEngine::new(dict)?;
        let anchor = g2p.phonemize(ANCHOR).trim().to_string();
        Ok(Self {
            norm: Normalizer::new("vi", Some(dict)),
            g2p,
            anchor,
        })
    }

    pub fn normalize(&self, text: &str) -> String {
        static FAN: LazyLock<Regex> =
            LazyLock::new(|| re(r"(?i)(?<!\w)(?:fansipan|fanxipan|phanxipan|phan-xi-păng)(?!\w)"));
        let t = pre_rules(text);
        let t = FAN.replace_all(&t, "phan xi păng");
        self.norm.normalize(&t, false)
    }

    /// Cách đọc kiểu Việt của một tiếng không dấu ("sang", "bay")
    fn vi_reading(&self, token: &str) -> Option<String> {
        static MARKS: LazyLock<Regex> = LazyLock::new(|| re("[2456]|ɜ(?!ː)"));
        if token.starts_with('p') && !token.starts_with("ph") {
            // sea-g2p không có âm đầu p-
            let ph = self.vi_reading(&format!("b{}", &token[1..]))?;
            return ph.strip_prefix('b').map(|x| format!("p{x}"));
        }
        let out = self.g2p.phonemize(&format!("{ANCHOR} {token}"));
        let parts: Vec<&str> = out.split_whitespace().collect();
        if parts.len() != 2 || parts[0] != self.anchor {
            return None;
        }
        let ph = MARKS.replace_all(parts[1], "").into_owned();
        (!EN_ONLY.iter().any(|u| ph.contains(u))).then_some(ph)
    }

    fn words(&self, text: &str) -> Vec<Word> {
        static WORD: LazyLock<Regex> =
            LazyLock::new(|| re(r#"[^\W_]+(?:['’][^\W_]+)*|[,.!?;:…—–()"“”‘’-]"#));
        let norm = self.normalize(text);
        let (mut words, mut spans): (Vec<Word>, Vec<bool>) = (vec![], vec![]);
        let (mut rest, mut inside) = (norm.as_str(), false);
        while !rest.is_empty() {
            let tag = if inside { "</en>" } else { "<en>" };
            let (part, next) = rest.split_once(tag).unwrap_or((rest, ""));
            for m in WORD.find_iter(part).flatten() {
                let t = m.as_str();
                let (phonemes, lang) = if punct_row(t).is_some() {
                    (String::new(), Lang::Punct)
                } else {
                    let ph = self.g2p.phonemize(t).trim().to_string();
                    let l = guess_lang(t, &ph);
                    (ph, l)
                };
                words.push(Word {
                    text: t.to_string(),
                    phonemes,
                    lang,
                });
                spans.push(inside);
            }
            rest = next;
            inside = !inside;
        }
        (0..words.len())
            .map(|i| {
                let w = &words[i];
                let low = w.text.to_lowercase();
                match reads_vi(&words, &spans, i)
                    .then(|| self.vi_reading(&low))
                    .flatten()
                {
                    Some(ph) if !ph.is_empty() => Word {
                        text: w.text.clone(),
                        phonemes: ph,
                        lang: Lang::Vi,
                    },
                    _ => w.clone(),
                }
            })
            .collect()
    }

    fn codes(&self, text: &str) -> Vec<i64> {
        let (mut r, unknown) = rows(&self.words(text));
        if unknown {
            r = rows(&self.words(&fold_foreign(text))).0;
        }
        if r.iter().any(|x| *x > SPACE || *x == 7 || *x == 8) {
            r
        } else {
            vec![]
        }
    }

    /// Mã âm của `text`; rỗng nếu không có gì để đọc
    pub fn encode(&self, text: &str) -> Vec<i64> {
        let t = IT.replace_all(text, |c: &Captures| it_name(c));
        self.codes(&t)
    }

    /// Giống bản Python (không có từ điển IT), dùng để đối chiếu
    pub fn encode_plain(&self, text: &str) -> Vec<i64> {
        self.codes(text)
    }
}

/// sea-g2p đọc "bay", "sang" đứng riêng theo tiếng Anh; trong câu tiếng Việt thì sai
fn reads_vi(words: &[Word], spans: &[bool], i: usize) -> bool {
    const GUARDED: [&str; 8] = ["the", "by", "buy", "my", "sun", "bin", "to", "pay"];
    let w = &words[i];
    let low = w.text.to_lowercase();
    if w.lang != Lang::En
        || spans[i]
        || !w.text.chars().all(|c| c.is_ascii_alphabetic())
        || !valid_syllable(&low)
    {
        return false;
    }
    if w.text.len() > 1 && !GUARDED.contains(&low.as_str()) {
        return true;
    }
    let english = |j: usize| {
        words.get(j).is_some_and(|x| {
            x.lang != Lang::Punct
                && (spans[j] || (x.lang == Lang::En && !valid_syllable(&x.text.to_lowercase())))
        })
    };
    !(i.checked_sub(1).is_some_and(english) || english(i + 1))
}

// ---------------------------------------------------------------- chia câu

/// Khoảng nghỉ tối thiểu (giây) sau một đoạn
pub const GAP_PART: f64 = 0.30;
pub const GAP_SENTENCE: f64 = 0.50;
pub const GAP_PARA: f64 = 0.70;

fn close(p: &str) -> String {
    match p.chars().last() {
        Some(c) if ".!?…,;:\"'”’)".contains(c) => p.to_string(),
        _ => format!("{p}."),
    }
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Chia văn bản thành (đoạn đọc một lượt, khoảng nghỉ sau nó). Câu dưới 5 từ đọc chung với câu bên cạnh.
pub fn split(text: &str) -> Vec<(String, f64)> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\[[^\]\n]*\]|<(?:laugh|breath|sigh)>"));
    static WRAP: LazyLock<Regex> = LazyLock::new(|| re(r"(?<=[,;])[ \t]*\n[ \t]*(?=\S)"));
    static END: LazyLock<Regex> = LazyLock::new(|| re(r"(?<=[.!?…])\s+|\n+"));
    static ABBR: LazyLock<Regex> =
        LazyLock::new(|| re(r"(?:^|\s)(?:[A-ZĐ][A-Za-z]{0,3}|[a-z]{1,2})\.$"));
    const MAX: usize = 400;

    let text: String = text.nfc().collect();
    let text = TAG.replace_all(&text, " ").trim().to_string();
    let text = WRAP.replace_all(&text, " ").into_owned();
    let (mut pieces, mut start) = (vec![], 0);
    for m in END.find_iter(&text).flatten() {
        let newline = m.as_str().contains('\n');
        let tail: String = {
            let t: Vec<char> = text[..m.start()].chars().rev().take(8).collect();
            t.into_iter().rev().collect()
        };
        if !newline && is_match(&ABBR, &tail) {
            continue;
        }
        let gap = if newline { GAP_PARA } else { GAP_SENTENCE };
        pieces.push((&text[start..m.start()], gap));
        start = m.end();
    }
    pieces.push((&text[start..], GAP_PARA));

    let mut out: Vec<(String, f64)> = vec![];
    let mut carry = String::new();
    for (piece, gap) in pieces {
        let mut piece = squash(&format!("{carry} {piece}"));
        if piece.split_whitespace().count() < 5 {
            carry = if piece.is_empty() {
                piece
            } else {
                close(&piece)
            };
            continue;
        }
        carry.clear();
        while piece.chars().count() > MAX {
            let head: String = piece.chars().take(MAX).collect();
            let Some(cut) = head
                .rfind(',')
                .or_else(|| head.rfind(' '))
                .filter(|c| *c > 0)
            else {
                break;
            };
            out.push((piece[..=cut].trim().to_string(), GAP_PART));
            piece = piece[cut + 1..].trim().to_string();
        }
        if !piece.is_empty() {
            out.push((close(&piece), gap));
        }
    }
    if !carry.is_empty() {
        match out.last_mut() {
            Some(l) => *l = (format!("{} {carry}", l.0), GAP_PARA),
            None => out.push((carry, GAP_PARA)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syllables() {
        for (w, ok) in [
            ("bay", true),
            ("internet", false),
            ("at", false),
            ("cá", true),
            ("gì", true),
            ("mát", true),
        ] {
            assert_eq!(valid_syllable(w), ok, "{w}");
        }
    }

    #[test]
    fn prenormalize() {
        assert_eq!(pre_rules("giá 1.500k"), "giá 1.500.000");
        assert_eq!(pre_rules("nhanh hơn 3x"), "nhanh hơn 3 lần");
        assert_eq!(pre_rules("card RTX 3060"), "card RTX ba không sáu không");
        assert_eq!(pre_rules("bản v2.0"), "bản vê 2 chấm 0");
        assert_eq!(
            IT.replace_all("bản CLI, file a.PDF", |c: &Captures| it_name(c)),
            "bản <en>c l i</en>, file a.PDF"
        );
    }

    #[test]
    fn splits_sentences() {
        let s = split("Đúng rồi. Hôm nay mình thử một công cụ mới. Hay lắm!");
        assert_eq!(s.len(), 1);
        assert_eq!(
            s[0].0,
            "Đúng rồi. Hôm nay mình thử một công cụ mới. Hay lắm!"
        );
    }
}
