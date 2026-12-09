use std::fs;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::claims::contains_word;

pub const BUILTIN_LESSONS_TSV: &str = include_str!("../lessons/default.tsv");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Lesson {
    pub keywords: Vec<String>,
    pub text: String,
}

pub fn load_lessons(path: Option<&Path>) -> Result<Vec<Lesson>> {
    let raw = match path {
        Some(p) => fs::read_to_string(p)?,
        None => BUILTIN_LESSONS_TSV.to_string(),
    };
    Ok(parse_tsv(&raw))
}

pub fn parse_tsv(raw: &str) -> Vec<Lesson> {
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if idx == 0 && trimmed.to_ascii_lowercase().starts_with("keywords\t") {
            continue;
        }
        let Some((kw_part, text_part)) = trimmed.split_once('\t') else {
            continue;
        };
        let keywords: Vec<String> = kw_part
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let text = text_part.trim().to_string();
        if !keywords.is_empty() && !text.is_empty() {
            out.push(Lesson { keywords, text });
        }
    }
    out
}

pub fn match_lessons(prompt: &str, lessons: &[Lesson], limit: usize) -> Vec<Lesson> {
    let lower = prompt.to_ascii_lowercase();
    let mut scored: Vec<(usize, usize, &Lesson)> = Vec::new();
    for (idx, lesson) in lessons.iter().enumerate() {
        let hits = lesson
            .keywords
            .iter()
            .filter(|kw| contains_word(&lower, kw))
            .count();
        if hits > 0 {
            scored.push((hits, idx, lesson));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, _, l)| l.clone())
        .collect()
}

pub fn format_prompt_context(prompt: &str, lessons: &[Lesson], limit: usize) -> Option<String> {
    let matched = match_lessons(prompt, lessons, limit);
    if matched.is_empty() {
        return None;
    }
    let mut lines = vec![
        "verification reminder: ground every number, count, and verdict in tool output from this session; check full files instead of samples; if a value is missing after searching, state NOT SURE.".to_string(),
    ];
    for l in matched {
        lines.push(format!("- {}", l.text));
    }
    Some(lines.join("\n"))
}
