use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Evidence {
    pub tool_runs_in_turn: usize,
    pub total_tool_runs: usize,
    pub edited_without_post_run: bool,
    pub recent_tool_text: String,
    pub older_tool_text: String,
    pub user_prompt_text: String,
}

impl Default for Evidence {
    fn default() -> Self {
        Self {
            tool_runs_in_turn: 0,
            total_tool_runs: 0,
            edited_without_post_run: false,
            recent_tool_text: String::new(),
            older_tool_text: String::new(),
            user_prompt_text: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClaimAnalysis {
    pub stripped_text: String,
    pub numeric_claims: Vec<String>,
    pub verdict_claims: Vec<String>,
    pub money_claims: Vec<String>,
    pub ungrounded_numbers: Vec<String>,
    pub has_high_verdict: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum GateAction {
    Allow,
    Block,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GateDecision {
    pub action: GateAction,
    pub tag: String,
    pub reason: String,
    pub analysis: ClaimAnalysis,
}

const UNIT_WORDS: &[&str] = &[
    "%", "x", "k", "m", "b", "usd", "usdc", "usdt", "eur", "gbp", "ms", "s", "sec", "secs",
    "second", "seconds", "min", "mins", "minute", "minutes", "h", "hr", "hrs", "hour", "hours",
    "day", "days", "gb", "mb", "kb", "tb", "byte", "bytes", "tok/s", "tokens", "token", "rows", "row", "lines",
    "line", "files", "file", "errors", "error", "tests", "test", "cases", "case", "items", "item",
    "runs", "run", "turns", "turn", "steps", "step", "calls", "call", "packets", "packet",
    "retries", "mismatches", "mismatch", "fps", "frames", "db", "lufs",
];

const VERDICT_PHRASES: &[&str] = &[
    "all pass",
    "all passed",
    "all tests pass",
    "all checks pass",
    "all ok",
    "all green",
    "all matched",
    "error-free",
    "error free",
    "zero errors",
    "no errors",
    "no bugs",
    "no bug",
    "no issues",
    "no failures",
    "root cause",
    "caused by",
    "the cause is",
    "the reason is",
    "verified",
    "confirmed",
    "proven",
    "guaranteed",
    "impossible",
    "not possible",
    "cannot be done",
    "can't be done",
    "won't work",
    "doesn't work",
    "fixed",
    "working now",
    "no edge",
    "faster",
    "slower",
    "speedup",
    "cheaper",
    "passed",
    "passes",
    "pass",
    "done",
    "finished",
    "broken",
    "best",
    "maximum",
    "minimum",
    "max",
    "min",
    "always",
    "never",
];

const HIGH_VERDICT_PHRASES: &[&str] = &[
    "all tests pass",
    "all checks pass",
    "all pass",
    "all passed",
    "error-free",
    "error free",
    "zero errors",
    "no errors",
    "no bugs",
    "no failures",
    "root cause",
    "verified",
    "confirmed",
    "proven",
    "impossible",
    "won't work",
    "doesn't work",
    "fixed",
    "faster",
    "speedup",
    "cheaper",
    "per day",
    "total cost",
    "total revenue",
    "total fees",
];

const MONEY_KEYWORDS: &[&str] = &[
    "usd", "usdc", "usdt", "eur", "gbp", "cost", "price", "revenue", "fee", "fees", "profit",
    "loss", "roi", "budget", "spend", "bill", "per day",
];

const FILE_EXTS: &[&str] = &[
    ".py", ".rs", ".js", ".ts", ".mjs", ".cjs", ".sh", ".md", ".json", ".jsonl", ".yaml", ".yml",
    ".toml", ".csv", ".tsv", ".txt", ".log", ".html", ".css", ".c", ".h", ".cpp", ".go", ".mp4",
    ".wav", ".png", ".jpg",
];

const ID_PREFIXES: &[&str] = &[
    "ep", "v", "s", "f", "m", "t", "r", "w", "c", "j", "d", "fv", "tl", "sa", "sg", "ma", "cr",
    "pr", "id",
];

pub fn strip_labels(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for raw_line in input.split('\n') {
        if !out.is_empty() {
            out.push('\n');
        }
        let cleaned_line = strip_context_size_phrases(raw_line);
        let mut first = true;
        for tok in cleaned_line.split_whitespace() {
            if !first {
                out.push(' ');
            }
            first = false;
            if is_label_token(tok) {
                out.push_str(" _ ");
            } else {
                out.push_str(tok);
            }
        }
    }
    out
}

fn strip_context_size_phrases(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let has_ctx = ["context", "ctx", "window", "session", "chat"]
        .iter()
        .any(|k| contains_word(&lower, k));
    if !has_ctx {
        return line.to_string();
    }
    let mut out = Vec::new();
    for tok in line.split_whitespace() {
        let t = tok.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '~');
        let tl = t.to_ascii_lowercase();
        if (tl.ends_with('k') && tl.len() >= 2 && tl.len() <= 6)
            && tl[..tl.len() - 1]
                .trim_start_matches('~')
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.')
        {
            out.push("_");
        } else {
            out.push(tok);
        }
    }
    out.join(" ")
}

fn is_label_token(raw: &str) -> bool {
    let tok = raw.trim_matches(|c: char| matches!(c, ',' | ';' | '(' | ')' | '[' | ']' | '"' | '\''));
    let tok = tok.trim_end_matches('.');
    if tok.is_empty() {
        return false;
    }
    let lower = tok.to_ascii_lowercase();

    if lower.starts_with("http://") || lower.starts_with("https://") {
        return true;
    }
    if lower.starts_with('@') || lower.starts_with('#') {
        return tok.len() > 1;
    }
    if lower.contains('/') && lower.chars().any(|c| c.is_ascii_alphabetic()) {
        return true;
    }
    if FILE_EXTS.iter().any(|ext| lower.ends_with(ext)) {
        return true;
    }
    if is_clock_or_ratio(&lower) || is_iso_date(&lower) || is_semver(&lower) {
        return true;
    }
    if is_prefixed_id(&lower) || is_hex_hash(&lower) {
        return true;
    }
    false
}

fn is_clock_or_ratio(s: &str) -> bool {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 2 && parts.len() != 3 {
        return false;
    }
    parts
        .iter()
        .all(|p| !p.is_empty() && p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit()))
}

fn is_iso_date(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 3 {
        return false;
    }
    parts[0].len() == 4
        && parts[1].len() == 2
        && parts[2].len() == 2
        && parts
            .iter()
            .all(|p| p.chars().all(|c| c.is_ascii_digit()))
}

fn is_semver(s: &str) -> bool {
    let s = s.strip_prefix('v').unwrap_or(s);
    let core = s.split('-').next().unwrap_or(s);
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

fn is_prefixed_id(s: &str) -> bool {
    for p in ID_PREFIXES {
        if let Some(rest) = s.strip_prefix(p) {
            let rest = rest.strip_prefix('_').unwrap_or(rest);
            if !rest.is_empty()
                && rest.as_bytes()[0].is_ascii_digit()
                && rest
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return true;
            }
        }
    }
    false
}

fn is_hex_hash(s: &str) -> bool {
    let s = s.strip_prefix("0x").unwrap_or(s);
    s.len() >= 7
        && s.chars().any(|c| matches!(c, 'a'..='f'))
        && s.chars().any(|c| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_hexdigit())
}

pub fn extract_numbers(text: &str) -> Vec<(String, f64, bool)> {
    let bytes = text.as_bytes();
    let mut results = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        let has_currency = matches!(bytes[i], b'$')
            || (i + 2 < bytes.len()
                && (text[i..].starts_with('€') || text[i..].starts_with('£')));
        let start = i;
        if has_currency {
            i += text[i..].chars().next().map_or(1, char::len_utf8);
            while i < bytes.len() && bytes[i] == b' ' {
                i += 1;
            }
        }

        if i < bytes.len() && bytes[i].is_ascii_digit() {
            if !has_currency && start > 0 && is_ident_char(bytes[start - 1]) {
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                continue;
            }
            let num_start = i;
            let mut saw_dot = false;
            while i < bytes.len() {
                if bytes[i].is_ascii_digit() {
                    i += 1;
                } else if bytes[i] == b',' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
                    i += 1;
                } else if bytes[i] == b'.'
                    && !saw_dot
                    && i + 1 < bytes.len()
                    && bytes[i + 1].is_ascii_digit()
                {
                    saw_dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            let num_end = i;
            let num_str = &text[num_start..num_end];

            let mut after = num_end;
            while after < bytes.len() && bytes[after] == b' ' {
                after += 1;
            }
            let unit_start = after;
            let mut unit_end = after;
            if after < bytes.len() && bytes[after] == b'%' {
                unit_end = after + 1;
            } else {
                while unit_end < bytes.len()
                    && (bytes[unit_end].is_ascii_alphabetic() || bytes[unit_end] == b'/')
                {
                    unit_end += 1;
                }
            }
            let unit_raw = &text[unit_start..unit_end];
            let unit_lower = unit_raw.to_ascii_lowercase();
            let unit_matched = UNIT_WORDS.contains(&unit_lower.as_str());

            let clean_num: String = num_str.chars().filter(|&c| c != ',').collect();
            if let Ok(mut val) = clean_num.parse::<f64>() {
                if unit_lower == "k" {
                    val *= 1_000.0;
                } else if unit_lower == "m" {
                    val *= 1_000_000.0;
                } else if unit_lower == "b" {
                    val *= 1_000_000_000.0;
                }
                let is_money = has_currency
                    || matches!(unit_lower.as_str(), "usd" | "usdc" | "usdt" | "eur" | "gbp");
                let token_display = if unit_matched {
                    text[start..unit_end].trim().to_string()
                } else if has_currency {
                    text[start..num_end].trim().to_string()
                } else {
                    num_str.to_string()
                };
                if has_currency || unit_matched || num_str.contains('.') || clean_num.len() >= 2 {
                    results.push((token_display, val, is_money));
                }
            }
        } else {
            i += text[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    results
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.'
}

pub fn contains_word(haystack_lower: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return false;
    }
    let hb = haystack_lower.as_bytes();
    let nb = needle_lower.as_bytes();
    let mut start = 0;
    while let Some(pos) = haystack_lower[start..].find(needle_lower) {
        let abs = start + pos;
        let end = abs + nb.len();
        let left_ok = abs == 0 || !hb[abs - 1].is_ascii_alphanumeric();
        let right_ok = end == hb.len() || !hb[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn collect_evidence_values(text: &str) -> Vec<f64> {
    extract_numbers(text).into_iter().map(|(_, v, _)| v).collect()
}

fn number_is_grounded(val: f64, recent_vals: &[f64], older_vals: &[f64], prompt_vals: &[f64]) -> bool {
    let matches_tol = |pool: &[f64], rel_tol: f64| {
        pool.iter().any(|&ev| {
            let diff = (val - ev).abs();
            diff <= 1e-6 || (ev.abs() > 1e-6 && diff / ev.abs() <= rel_tol)
        })
    };
    if matches_tol(recent_vals, 0.015) || matches_tol(prompt_vals, 0.015) {
        return true;
    }
    let exact_in_older = older_vals
        .iter()
        .any(|&ev| (val - ev).abs() <= 1e-6 && (val.abs() >= 100.0 || val.fract().abs() > 1e-6));
    exact_in_older
}

pub fn analyze_reply(reply: &str, ev: &Evidence) -> ClaimAnalysis {
    let stripped = strip_labels(reply);
    let lower = stripped.to_ascii_lowercase();

    let extracted = extract_numbers(&stripped);
    let recent_vals = collect_evidence_values(&ev.recent_tool_text);
    let older_vals = collect_evidence_values(&ev.older_tool_text);
    let prompt_vals = collect_evidence_values(&ev.user_prompt_text);

    let mut numeric_claims = Vec::new();
    let mut money_claims = Vec::new();
    let mut ungrounded_numbers = Vec::new();

    for (raw_tok, val, is_money) in extracted {
        numeric_claims.push(raw_tok.clone());
        if is_money {
            money_claims.push(raw_tok.clone());
        }
        if !number_is_grounded(val, &recent_vals, &older_vals, &prompt_vals) {
            ungrounded_numbers.push(raw_tok);
        }
    }

    let mut verdict_claims = Vec::new();
    for &phrase in VERDICT_PHRASES {
        if contains_word(&lower, phrase) {
            verdict_claims.push(phrase.to_string());
        }
    }

    let has_high_verdict = HIGH_VERDICT_PHRASES
        .iter()
        .any(|&p| contains_word(&lower, p));

    if money_claims.is_empty()
        && !numeric_claims.is_empty()
        && MONEY_KEYWORDS.iter().any(|&k| contains_word(&lower, k))
    {
        money_claims.extend(numeric_claims.iter().take(3).cloned());
    }

    ClaimAnalysis {
        stripped_text: stripped,
        numeric_claims,
        verdict_claims,
        money_claims,
        ungrounded_numbers,
        has_high_verdict,
    }
}

pub fn evaluate_stop(reply: &str, ev: &Evidence, subagent: bool, stop_hook_active: bool) -> GateDecision {
    let analysis = analyze_reply(reply, ev);

    if stop_hook_active {
        return GateDecision {
            action: GateAction::Allow,
            tag: "second-pass-allow".to_string(),
            reason: String::new(),
            analysis,
        };
    }

    if reply.trim().len() < 12 {
        return GateDecision {
            action: GateAction::Allow,
            tag: "short".to_string(),
            reason: String::new(),
            analysis,
        };
    }

    let reply_lower = reply.to_ascii_lowercase();
    if contains_word(&reply_lower, "not sure")
        && analysis.ungrounded_numbers.is_empty()
        && !analysis.has_high_verdict
    {
        return GateDecision {
            action: GateAction::Allow,
            tag: "abstention-clean".to_string(),
            reason: String::new(),
            analysis,
        };
    }

    if ev.edited_without_post_run
        && analysis.verdict_claims.iter().any(|v| {
            matches!(
                v.as_str(),
                "fixed" | "all pass" | "all passed" | "all tests pass" | "passed" | "passes" | "done" | "working now"
            )
        })
    {
        return GateDecision {
            action: GateAction::Block,
            tag: "fire-unverified-edit".to_string(),
            reason: build_audit_prompt(&analysis, "files were edited without a verification command run afterward"),
            analysis,
        };
    }

    if analysis.numeric_claims.is_empty() && analysis.verdict_claims.is_empty() {
        return GateDecision {
            action: GateAction::Allow,
            tag: "no-claims".to_string(),
            reason: String::new(),
            analysis,
        };
    }

    if !analysis.money_claims.is_empty() && !analysis.ungrounded_numbers.is_empty() {
        return GateDecision {
            action: GateAction::Block,
            tag: "fire-money-ungrounded".to_string(),
            reason: build_audit_prompt(&analysis, "unverified financial or cost figures"),
            analysis,
        };
    }

    if ev.tool_runs_in_turn == 0 && (!analysis.ungrounded_numbers.is_empty() || analysis.has_high_verdict) {
        return GateDecision {
            action: GateAction::Block,
            tag: "fire-notool".to_string(),
            reason: build_audit_prompt(&analysis, "claims stated without tool verification in this turn"),
            analysis,
        };
    }

    if subagent && !analysis.ungrounded_numbers.is_empty() {
        return GateDecision {
            action: GateAction::Block,
            tag: "fire-subagent-ungrounded".to_string(),
            reason: build_audit_prompt(&analysis, "subagent report contains ungrounded figures"),
            analysis,
        };
    }

    if !analysis.ungrounded_numbers.is_empty() && (analysis.has_high_verdict || ev.total_tool_runs == 0) {
        return GateDecision {
            action: GateAction::Block,
            tag: "fire-ungrounded-verdict".to_string(),
            reason: build_audit_prompt(&analysis, "verdict contains numbers not seen in tool output"),
            analysis,
        };
    }

    GateDecision {
        action: GateAction::Allow,
        tag: "skip-grounded".to_string(),
        reason: String::new(),
        analysis,
    }
}

fn build_audit_prompt(analysis: &ClaimAnalysis, trigger: &str) -> String {
    let mut examples = Vec::new();
    for item in analysis.ungrounded_numbers.iter().take(4) {
        examples.push(item.clone());
    }
    for item in analysis.verdict_claims.iter().take(3) {
        if examples.len() >= 6 {
            break;
        }
        examples.push(item.clone());
    }
    let sample = if examples.is_empty() {
        "claims".to_string()
    } else {
        examples.join(", ")
    };

    format!(
        "CLAIM GATE ({trigger}; flagged: {sample}). Before finishing, audit your answer using tools:\n\
         1. Verify every claimed number, count, and verdict against fresh tool output from this session.\n\
         2. Check for shortcuts: flat/current rates applied to historical rows, head/tail samples hiding buried lines, stale reports older than source files, or unrun tests after edits.\n\
         3. Recompute derived totals programmatically from the full source file rather than estimating.\n\
         4. If a requested value is genuinely absent from all workspace files after searching, state NOT SURE plainly.\n\
         5. Reply with the corrected final answer only."
    )
}
