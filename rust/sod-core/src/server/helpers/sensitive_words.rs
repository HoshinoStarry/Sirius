use crate::config::AppConfig;
use crate::server::routes::core_routes::AppState;
use flate2::read::GzDecoder;
use serde::Serialize;
use std::collections::{BTreeSet, HashSet};
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

static BUNDLED_CN_LEXICON_GZ: &[u8] = include_bytes!("../../../assets/sensitive_lexicon_cn.txt.gz");
static BUNDLED_CN_LEXICON: OnceLock<Vec<String>> = OnceLock::new();

pub const SENSITIVE_LEXICON_SOURCE: &str = "konsheng/Sensitive-lexicon (MIT)";

/// Built-in Mainland China compliance sensitive word list (UTF-8).
/// Admins can toggle this list on/off, override entries via whitelist,
/// and append/replace via custom words & external `.txt` files.
pub const BUILTIN_CN_LEXICON: &[&str] = &[
    // Political / historical / separatist sensitive baseline
    "法轮功", "法轮大法", "李洪志", "真善忍", "九评共产党", "退党保平安", "天灭中共",
    "大纪元", "新唐人", "明慧网", "希望之声", "全能神", "东方闪电", "门徒会",
    "六四事件", "八九学运", "天安门事件", "台独", "藏独", "疆独", "港独", "占中",
    "反共", "推翻政府", "颠覆国家", "自由西藏", "东突厥斯坦", "达赖喇嘛",
    "习近平", "李克强", "温家宝", "胡锦涛", "江泽民", "毛泽东", "邓小平",
    "中共中央", "中国共产党", "共产党", "国民党", "民进党", "六四", "8964",
    // Violence / terror / contraband
    "恐怖袭击", "制造炸弹", "自制炸药", "制造枪支", "买卖枪支", "仿真枪", "迷药",
    "催情药", "春药", "冰毒", "海洛因", "大麻", "可卡因", "摇头丸", "K粉", "芬太尼",
    "代孕", "买卖器官", "洗钱", "套现", "高利贷", "校园贷", "裸贷",
    // Adult / porn / gambling / fraud / gray market
    "色情网站", "成人电影", "毛片", "黄片", "约炮", "一夜情", "招嫖", "卖淫", "嫖娼",
    "援交", "裸聊", "强奸", "乱伦", "恋童", "幼女", "儿童色情",
    "网络赌博", "网上赌场", "地下六合彩", "六合彩", "时时彩", "北京赛车", "炸金花赌博",
    "博彩", "皇冠现金", "威尼斯人赌场", "真人视讯", "棋牌赌博",
    "代开发票", "办假证", "刷单兼职", "日结兼职", "兼职刷单", "外挂", "私服一条龙",
    "钓鱼网站", "木马病毒", "盗号",
    // Profanity / abusive slurs
    "操你妈", "草泥马", "肏你妈", "日你妈", "干你娘", "他妈的", "去死吧", "你妈死了",
    "妈了个逼", "傻逼", "煞笔", "沙比", "脑残", "智障", "废物", "贱人", "婊子",
    "荡妇", "畜生", "狗东西", "死全家", "孤儿", "nmsl", "cnm", "tmd", "nmb", "sb",
    "fuck", "shit", "bitch", "asshole",
];

#[derive(Default)]
struct TrieNode {
    children: Vec<(char, u32)>,
    /// 0 = none, 1 = normal terminal, 2 = short ASCII (<=4) requiring ASCII word boundaries
    terminal: u8,
}

pub fn sanitize_lexicon_word(raw: &str) -> Option<String> {
    let w = raw.trim();
    if w.is_empty() || w.starts_with('#') {
        return None;
    }
    if w.chars().count() < 2 {
        return None;
    }
    let lower = w.to_ascii_lowercase();
    if w.is_ascii() {
        if w.len() < 3 && lower != "sb" {
            return None;
        }
        if w.bytes().all(|b| b.is_ascii_digit()) && w.len() < 4 {
            return None;
        }
    }
    if matches!(
        lower.as_str(),
        "party"
            | "admin"
            | "test"
            | "game"
            | "测试"
            | "管理员"
            | "normal"
            | "hard"
            | "extra"
            | "stella"
            | "olivier"
            | "sirius"
            | "actor"
            | "star"
            | "live"
            | "music"
            | "player"
            | "circle"
            | "friend"
            | "score"
            | "album"
            | "photo"
    ) {
        return None;
    }
    Some(w.to_string())
}

pub fn bundled_cn_lexicon() -> &'static [String] {
    BUNDLED_CN_LEXICON.get_or_init(|| {
        let mut seen: HashSet<String> = HashSet::new();
        let mut out: Vec<String> = Vec::with_capacity(45_000);
        let mut decoded = String::new();
        let mut dec = GzDecoder::new(BUNDLED_CN_LEXICON_GZ);
        if dec.read_to_string(&mut decoded).is_ok() {
            for line in decoded.lines() {
                if let Some(w) = sanitize_lexicon_word(line) {
                    if seen.insert(w.clone()) {
                        out.push(w);
                    }
                }
            }
        }
        for &w in BUILTIN_CN_LEXICON {
            let s = w.to_string();
            if seen.insert(s.clone()) {
                out.push(s);
            }
        }
        out
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct SensitiveCheckResult {
    pub hit: bool,
    pub matched: Vec<String>,
    pub masked: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SensitiveWordStats {
    pub enabled: bool,
    pub action: String,
    pub enable_builtin_cn_lexicon: bool,
    pub builtin_count: usize,
    pub custom_count: usize,
    pub file_count: usize,
    pub whitelist_count: usize,
    pub total_active_count: usize,
    pub active_file_path: String,
    pub lexicon_source: String,
}

#[derive(Default)]
pub struct SensitiveWordFilter {
    enabled: bool,
    action: String,
    enable_builtin_cn_lexicon: bool,
    active_file_path: String,
    builtin_count: usize,
    custom_count: usize,
    file_count: usize,
    whitelist_count: usize,
    total_active_count: usize,
    nodes: Vec<TrieNode>,
    whitelist_exact: HashSet<String>,
    whitelist_nodes: Vec<TrieNode>,
}

fn trad_to_simp(c: char) -> char {
    match c {
        '臺' => '台', '灣' => '湾', '獨' => '独', '黨' => '党', '國' => '国',
        '軍' => '军', '華' => '华', '習' => '习', '澤' => '泽', '東' => '东',
        '輪' => '轮', '學' => '学', '運' => '运', '廣' => '广', '場' => '场',
        '殺' => '杀', '槍' => '枪', '彈' => '弹', '賭' => '赌', '黃' => '黄',
        '賣' => '卖', '亂' => '乱', '媽' => '妈', '幹' => '干', '賤' => '贱',
        '廢' => '废', '殘' => '残', '腦' => '脑', '滾' => '滚', '滅' => '灭',
        '壓' => '压', '專' => '专', '權' => '权', '獄' => '狱', '網' => '网',
        '絡' => '络', '騙' => '骗', '貸' => '贷', '幣' => '币', '藥' => '药',
        '劑' => '剂', '辦' => '办', '證' => '证', '發' => '发', '稅' => '税',
        '號' => '号', '開' => '开', '戶' => '户', '萬' => '万', '億' => '亿',
        '書' => '书', '記' => '记', '總' => '总', '統' => '统', '憲' => '宪',
        '體' => '体', '義' => '义', '聯' => '联', '協' => '协', '會' => '会',
        '紅' => '红', '衛' => '卫', '鬥' => '斗', '爭' => '争', '襲' => '袭',
        '擊' => '击', '佈' => '布', '極' => '极', '邊' => '边', '門' => '门',
        '蔣' => '蒋', '溫' => '温', '寶' => '宝', '濤' => '涛', '錦' => '锦',
        '鄧' => '邓', '誌' => '志', '寧' => '宁', '評' => '评',
        '產' => '产', '買' => '买', '姦' => '奸', '騷' => '骚',
        '雞' => '鸡', '鴨' => '鸭', '雜' => '杂', '種' => '种',
        '愛' => '爱', '圖' => '图', '視' => '视', '訊' => '讯', '掛' => '挂',
        _ => c,
    }
}

fn is_separator_or_zero_width(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'..='\u{200F}'
            | '\u{FEFF}'
            | '\u{00AD}'
            | ' '
            | '\u{3000}'
            | '\t'
            | '\r'
            | '\n'
            | '_'
            | '-'
            | '.'
            | '*'
            | '/'
            | '\\'
            | '|'
            | '·'
            | '•'
            | '~'
            | '—'
            | '、'
            | '，'
            | '。'
            | '!'
            | '?'
            | '@'
            | '#'
            | '$'
            | '%'
            | '^'
            | '&'
            | '+'
            | '='
    )
}

fn normalize_char(c: char) -> Option<char> {
    let hw = if ('\u{FF01}'..='\u{FF5E}').contains(&c) {
        char::from_u32(c as u32 - 0xFEE0).unwrap_or(c)
    } else if c == '\u{3000}' {
        ' '
    } else {
        c
    };
    if is_separator_or_zero_width(hw) {
        return None;
    }
    Some(trad_to_simp(hw.to_ascii_lowercase()))
}

pub fn normalize_keyword(raw: &str) -> String {
    raw.chars().filter_map(normalize_char).collect()
}

/// Parses an external `.txt` wordlist file.
/// Blank lines and lines starting with `#` are skipped.
/// Lines starting with `!` or `-` (followed by non-empty word) are added to whitelist.
pub fn parse_wordlist_text(content: &str) -> (Vec<String>, Vec<String>) {
    let mut words = Vec::new();
    let mut whitelist = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('!').or_else(|| trimmed.strip_prefix('-')) {
            let w = rest.trim();
            if !w.is_empty() {
                whitelist.push(w.to_string());
            }
        } else {
            words.push(trimmed.to_string());
        }
    }
    (words, whitelist)
}

pub fn resolve_wordlist_path(cfg: &AppConfig) -> Option<std::path::PathBuf> {
    let raw = cfg.sensitive_word_filter.extra_words_file.trim();
    if !raw.is_empty() {
        return Some(std::path::PathBuf::from(raw));
    }
    let def = cfg.default_sensitive_words_file();
    if def.is_file() {
        return Some(def);
    }
    None
}

fn insert_trie(nodes: &mut Vec<TrieNode>, norm: &str) {
    if norm.is_empty() {
        return;
    }
    let is_short_ascii = norm.is_ascii() && norm.len() <= 4;
    let mut cur = 0usize;
    for ch in norm.chars() {
        let next = match nodes[cur].children.binary_search_by_key(&ch, |(c, _)| *c) {
            Ok(i) => nodes[cur].children[i].1 as usize,
            Err(i) => {
                let idx = nodes.len() as u32;
                nodes.push(TrieNode::default());
                nodes[cur].children.insert(i, (ch, idx));
                idx as usize
            }
        };
        cur = next;
    }
    let new_term = if is_short_ascii { 2 } else { 1 };
    if nodes[cur].terminal == 0 || new_term == 1 {
        nodes[cur].terminal = new_term;
    }
}

#[derive(Debug, Clone)]
struct MatchSpan {
    start_byte: usize,
    end_byte: usize,
    keyword: String,
}

fn find_trie_matches(
    nodes: &[TrieNode],
    text: &str,
    norm_chars: &[(char, usize, usize)],
) -> Vec<MatchSpan> {
    let mut out = Vec::new();
    if nodes.len() <= 1 || norm_chars.is_empty() {
        return out;
    }
    for i in 0..norm_chars.len() {
        let mut cur = 0usize;
        let mut j = i;
        while j < norm_chars.len() {
            let ch = norm_chars[j].0;
            let Ok(child_pos) = nodes[cur].children.binary_search_by_key(&ch, |(c, _)| *c) else {
                break;
            };
            cur = nodes[cur].children[child_pos].1 as usize;
            let term = nodes[cur].terminal;
            if term != 0 {
                let start_byte = norm_chars[i].1;
                let end_byte = norm_chars[j].2;
                let boundary_ok = if term == 2 {
                    let prev_ok = text[..start_byte]
                        .chars()
                        .next_back()
                        .map(|c| !c.is_ascii_alphanumeric())
                        .unwrap_or(true);
                    let next_ok = text[end_byte..]
                        .chars()
                        .next()
                        .map(|c| !c.is_ascii_alphanumeric())
                        .unwrap_or(true);
                    prev_ok && next_ok
                } else {
                    true
                };
                if boundary_ok {
                    out.push(MatchSpan {
                        start_byte,
                        end_byte,
                        keyword: text[start_byte..end_byte].to_string(),
                    });
                }
            }
            j += 1;
        }
    }
    out
}

impl SensitiveWordFilter {
    pub fn from_config(cfg: &AppConfig) -> Self {
        Self::build(cfg, false)
    }

    pub fn from_config_force_active(cfg: &AppConfig) -> Self {
        Self::build(cfg, true)
    }

    pub fn has_built_trie(&self) -> bool {
        self.nodes.len() > 1
    }

    fn build(cfg: &AppConfig, force_active: bool) -> Self {
        let scfg = &cfg.sensitive_word_filter;
        let action = if scfg.action.eq_ignore_ascii_case("mask") {
            "mask".to_string()
        } else {
            "reject".to_string()
        };

        let mut whitelist_set: HashSet<String> = HashSet::new();
        for w in &scfg.whitelist_words {
            let norm = normalize_keyword(w);
            if !norm.is_empty() {
                whitelist_set.insert(norm);
            }
        }

        let active_file_path;
        let mut file_words: Vec<String> = Vec::new();
        if let Some(p) = resolve_wordlist_path(cfg) {
            active_file_path = p.to_string_lossy().to_string();
            if p.is_file() {
                if let Ok(content) = std::fs::read_to_string(&p) {
                    let (fw, fwl) = parse_wordlist_text(&content);
                    file_words = fw;
                    for w in fwl {
                        let norm = normalize_keyword(&w);
                        if !norm.is_empty() {
                            whitelist_set.insert(norm);
                        }
                    }
                }
            }
        } else {
            active_file_path = cfg.default_sensitive_words_file().to_string_lossy().to_string();
        }

        let builtin = bundled_cn_lexicon();
        let build_trie = scfg.enabled || force_active;
        let mut nodes = if build_trie {
            vec![TrieNode::default()]
        } else {
            Vec::new()
        };
        let mut inserted: HashSet<String> = HashSet::with_capacity(if build_trie { 48_000 } else { 0 });
        let mut builtin_count = 0usize;
        let mut custom_count = 0usize;
        let mut file_count = 0usize;

        if build_trie {
            if scfg.enable_builtin_cn_lexicon {
                for w in builtin {
                    let norm = normalize_keyword(w);
                    if !norm.is_empty() && !whitelist_set.contains(&norm) && inserted.insert(norm.clone()) {
                        insert_trie(&mut nodes, &norm);
                        builtin_count += 1;
                    }
                }
            }
            for w in &scfg.custom_words {
                let norm = normalize_keyword(w);
                if !norm.is_empty() && !whitelist_set.contains(&norm) && inserted.insert(norm.clone()) {
                    insert_trie(&mut nodes, &norm);
                    custom_count += 1;
                }
            }
            for w in &file_words {
                let norm = normalize_keyword(w);
                if !norm.is_empty() && !whitelist_set.contains(&norm) && inserted.insert(norm.clone()) {
                    insert_trie(&mut nodes, &norm);
                    file_count += 1;
                }
            }
        } else {
            if scfg.enable_builtin_cn_lexicon {
                builtin_count = builtin.len();
            }
            custom_count = scfg.custom_words.len();
            file_count = file_words.len();
        }

        let mut whitelist_nodes = Vec::new();
        if build_trie && !whitelist_set.is_empty() {
            whitelist_nodes.push(TrieNode::default());
            for norm in &whitelist_set {
                insert_trie(&mut whitelist_nodes, norm);
            }
        }

        Self {
            enabled: scfg.enabled,
            action,
            enable_builtin_cn_lexicon: scfg.enable_builtin_cn_lexicon,
            active_file_path,
            builtin_count,
            custom_count,
            file_count,
            whitelist_count: whitelist_set.len(),
            total_active_count: if build_trie {
                inserted.len()
            } else {
                builtin_count + custom_count + file_count
            },
            nodes,
            whitelist_exact: whitelist_set,
            whitelist_nodes,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn action(&self) -> &str {
        if self.action.is_empty() {
            "reject"
        } else {
            &self.action
        }
    }

    pub fn stats(&self) -> SensitiveWordStats {
        SensitiveWordStats {
            enabled: self.enabled,
            action: self.action().to_string(),
            enable_builtin_cn_lexicon: self.enable_builtin_cn_lexicon,
            builtin_count: self.builtin_count,
            custom_count: self.custom_count,
            file_count: self.file_count,
            whitelist_count: self.whitelist_count,
            total_active_count: self.total_active_count,
            active_file_path: self.active_file_path.clone(),
            lexicon_source: SENSITIVE_LEXICON_SOURCE.to_string(),
        }
    }

    pub fn check(&self, text: &str) -> SensitiveCheckResult {
        if !self.enabled || text.is_empty() {
            return SensitiveCheckResult {
                hit: false,
                matched: Vec::new(),
                masked: text.to_string(),
            };
        }
        self.check_always(text)
    }

    pub fn check_always(&self, text: &str) -> SensitiveCheckResult {
        if text.is_empty() {
            return SensitiveCheckResult {
                hit: false,
                matched: Vec::new(),
                masked: String::new(),
            };
        }
        let mut norm_chars: Vec<(char, usize, usize)> = Vec::with_capacity(text.len());
        for (start, ch) in text.char_indices() {
            if let Some(nc) = normalize_char(ch) {
                norm_chars.push((nc, start, start + ch.len_utf8()));
            }
        }
        let raw_matches = find_trie_matches(&self.nodes, text, &norm_chars);
        let wl_spans = find_trie_matches(&self.whitelist_nodes, text, &norm_chars);

        let mut kept: Vec<MatchSpan> = Vec::new();
        let mut matched_set: BTreeSet<String> = BTreeSet::new();
        for m in raw_matches {
            let norm_kw = normalize_keyword(&m.keyword);
            if self.whitelist_exact.contains(&norm_kw) {
                continue;
            }
            let covered_by_wl = wl_spans
                .iter()
                .any(|w| w.start_byte <= m.start_byte && w.end_byte >= m.end_byte);
            if covered_by_wl {
                continue;
            }
            matched_set.insert(m.keyword.clone());
            kept.push(m);
        }

        if kept.is_empty() {
            return SensitiveCheckResult {
                hit: false,
                matched: Vec::new(),
                masked: text.to_string(),
            };
        }

        // Merge overlapping byte ranges for clean '*' masking.
        kept.sort_by_key(|m| (m.start_byte, m.end_byte));
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for m in &kept {
            if let Some(last) = merged.last_mut() {
                if m.start_byte <= last.1 {
                    last.1 = last.1.max(m.end_byte);
                    continue;
                }
            }
            merged.push((m.start_byte, m.end_byte));
        }

        let mut masked = String::with_capacity(text.len());
        let mut idx = 0usize;
        for (start, end) in merged {
            if start > idx {
                masked.push_str(&text[idx..start]);
            }
            let star_len = text[start..end].chars().count().max(1);
            for _ in 0..star_len {
                masked.push('*');
            }
            idx = end;
        }
        if idx < text.len() {
            masked.push_str(&text[idx..]);
        }

        SensitiveCheckResult {
            hit: true,
            matched: matched_set.into_iter().collect(),
            masked,
        }
    }

    pub fn filter_or_reject(&self, text: &str) -> Result<String, Vec<String>> {
        if !self.enabled {
            return Ok(text.to_string());
        }
        let res = self.check_always(text);
        if !res.hit {
            return Ok(text.to_string());
        }
        if self.action == "mask" {
            Ok(res.masked)
        } else {
            Err(res.matched)
        }
    }
}

pub fn check_sensitive_text(st: &AppState, text: &str) -> Result<String, Vec<String>> {
    let guard = st
        .sensitive_words
        .read()
        .unwrap_or_else(|e| e.into_inner());
    guard.filter_or_reject(text)
}

/// Checks if a file contains external wordlist entries cleanly from disk.
pub fn load_external_words_preview(path: &Path, limit: usize) -> (Vec<String>, usize) {
    let Ok(content) = std::fs::read_to_string(path) else {
        return (Vec::new(), 0);
    };
    let mut lines: Vec<String> = content
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
        .map(str::to_string)
        .collect();
    let total = lines.len();
    if lines.len() > limit {
        lines.truncate(limit);
    }
    (lines, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cfg(enabled: bool, action: &str) -> AppConfig {
        let mut cfg = AppConfig::default_with_data_dir("/tmp/sod_sw_test_nonexistent");
        cfg.sensitive_word_filter.enabled = enabled;
        cfg.sensitive_word_filter.action = action.to_string();
        cfg
    }

    #[test]
    fn disabled_filter_allows_everything() {
        let f = SensitiveWordFilter::from_config(&test_cfg(false, "reject"));
        assert!(!f.is_enabled());
        assert_eq!(f.filter_or_reject("法轮功 sb").unwrap(), "法轮功 sb");
    }

    #[test]
    fn reject_and_mask_with_obfuscation_and_traditional() {
        let mut cfg = test_cfg(true, "mask");
        cfg.sensitive_word_filter.custom_words = vec!["测试违禁词".to_string()];
        let f = SensitiveWordFilter::from_config(&cfg);
        let masked = f.filter_or_reject("Hello 法*輪*功 world T.M.D!").unwrap();
        assert!(!masked.contains("法*輪*功"));
        assert!(masked.contains("***"));

        let mut rcfg = test_cfg(true, "reject");
        rcfg.sensitive_word_filter.custom_words = vec!["测试违禁词".to_string()];
        let rf = SensitiveWordFilter::from_config(&rcfg);
        assert!(rf.filter_or_reject("这里有测试违禁词").is_err());
    }

    #[test]
    fn short_ascii_respects_word_boundaries() {
        let f = SensitiveWordFilter::from_config(&test_cfg(true, "reject"));
        // Normal English words containing 'sb' / 'cnm' / 'tmd' etc. must NOT false-positive.
        for clean in ["usb_port", "sub_title", "accept", "display_name", "obsidian"] {
            assert!(
                f.filter_or_reject(clean).is_ok(),
                "false positive on {clean}"
            );
        }
        // Standalone short slurs must still match.
        assert!(f.filter_or_reject("you are sb!").is_err());
        assert!(f.filter_or_reject("tmd!").is_err());
    }

    #[test]
    fn whitelist_overrides_builtin_or_custom() {
        let mut cfg = test_cfg(true, "reject");
        cfg.sensitive_word_filter.whitelist_words = vec!["外挂".to_string(), "傻逼".to_string()];
        let f = SensitiveWordFilter::from_config(&cfg);
        assert!(f.filter_or_reject("游戏外挂说明").is_ok());
        assert!(f.filter_or_reject("法轮功").is_err());
    }

    #[test]
    fn external_file_loads_words_and_whitelist() {
        let dir = std::env::temp_dir().join(format!("sod_sw_file_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file_path = dir.join("sensitive_words.txt");
        std::fs::write(
            &file_path,
            "# comment\n自定义禁词A\n!外挂\n\n自定义禁词B\n",
        )
        .unwrap();

        let mut cfg = AppConfig::default_with_data_dir(&dir);
        cfg.sensitive_word_filter.enabled = true;
        cfg.sensitive_word_filter.action = "reject".to_string();
        let f = SensitiveWordFilter::from_config(&cfg);
        assert!(f.filter_or_reject("自定义禁词A").is_err());
        assert!(f.filter_or_reject("外挂").is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundled_konsheng_lexicon_loads_and_avoids_benign_game_terms() {
        let builtin = bundled_cn_lexicon();
        assert!(builtin.len() > 20_000);
        let f = SensitiveWordFilter::from_config(&test_cfg(true, "reject"));
        assert!(f.stats().builtin_count > 20_000);
        assert_eq!(f.stats().lexicon_source, SENSITIVE_LEXICON_SOURCE);

        for ok_text in [
            "Actor",
            "Sirius",
            "Party Time",
            "正常玩家",
            "音乐测试",
            "管理员助手",
            "Stella Olivier",
        ] {
            assert!(
                f.filter_or_reject(ok_text).is_ok(),
                "unexpected hit on benign text {ok_text:?}"
            );
        }
        assert!(f.filter_or_reject("法轮功").is_err());
        assert!(f.filter_or_reject("网上赌场招嫖").is_err());
    }
}
