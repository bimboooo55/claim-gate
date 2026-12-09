use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use anyhow::Result;
use serde_json::Value;

use crate::claims::Evidence;

const EDIT_TOOLS: &[&str] = &["Edit", "Write", "MultiEdit", "NotebookEdit", "edit_file", "write_file"];
const RUN_TOOLS: &[&str] = &["Bash", "run_command"];

#[derive(Debug, Clone)]
pub struct ParsedTurn {
    pub assistant_text: String,
    pub evidence: Evidence,
}

pub fn parse_transcript_file(path: &Path) -> Result<(String, Evidence)> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut records = Vec::new();
    for line in reader.lines() {
        let Ok(raw) = line else {
            continue;
        };
        if raw.trim().is_empty() {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            records.push(val);
        }
    }
    Ok(extract_latest(&records))
}

pub fn parse_all_turns(path: &Path) -> Result<Vec<ParsedTurn>> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut records = Vec::new();
    for line in reader.lines() {
        let Ok(raw) = line else {
            continue;
        };
        if raw.trim().is_empty() {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            records.push(val);
        }
    }

    let mut turns = Vec::new();
    for i in 1..records.len() {
        if !is_human_prompt(&records[i]) {
            continue;
        }
        if let Some(turn) = build_turn_at(&records[..i]) {
            turns.push(turn);
        }
    }
    if let Some(turn) = build_turn_at(&records) {
        turns.push(turn);
    }
    Ok(turns)
}

fn build_turn_at(slice: &[Value]) -> Option<ParsedTurn> {
    let (assistant_text, evidence) = extract_latest(slice);
    if assistant_text.trim().is_empty() {
        return None;
    }
    Some(ParsedTurn {
        assistant_text,
        evidence,
    })
}

pub fn extract_latest(records: &[Value]) -> (String, Evidence) {
    let mut assistant_text = String::new();
    for rec in records.iter().rev() {
        if rec.get("type").and_then(Value::as_str) == Some("assistant") {
            let text = extract_assistant_text(rec);
            if !text.trim().is_empty() {
                assistant_text = text;
                break;
            }
        }
    }

    let mut prompt_indices = Vec::new();
    for (idx, rec) in records.iter().enumerate() {
        if is_human_prompt(rec) {
            prompt_indices.push(idx);
        }
    }

    let last_prompt_idx = prompt_indices.last().copied().unwrap_or(0);
    let recent_start_idx = if prompt_indices.len() >= 3 {
        prompt_indices[prompt_indices.len() - 3]
    } else {
        0
    };

    let mut ev = Evidence::default();
    if let Some(p) = records.get(last_prompt_idx) {
        ev.user_prompt_text = extract_prompt_text(p);
    }

    let mut last_edit_idx: Option<usize> = None;
    let mut last_run_idx: Option<usize> = None;

    for (idx, rec) in records.iter().enumerate() {
        if rec.get("type").and_then(Value::as_str) == Some("assistant") {
            for tool_name in extract_tool_uses(rec) {
                ev.total_tool_runs += 1;
                if idx >= last_prompt_idx {
                    ev.tool_runs_in_turn += 1;
                    if EDIT_TOOLS.contains(&tool_name.as_str()) {
                        last_edit_idx = Some(idx);
                    }
                    if RUN_TOOLS.contains(&tool_name.as_str()) {
                        last_run_idx = Some(idx);
                    }
                }
            }
        }
        let tool_out = extract_tool_results(rec);
        if !tool_out.is_empty() {
            if idx >= recent_start_idx {
                if !ev.recent_tool_text.is_empty() {
                    ev.recent_tool_text.push('\n');
                }
                ev.recent_tool_text.push_str(&tool_out);
            } else {
                if !ev.older_tool_text.is_empty() {
                    ev.older_tool_text.push('\n');
                }
                ev.older_tool_text.push_str(&tool_out);
            }
        }
    }

    if let Some(edit_i) = last_edit_idx {
        ev.edited_without_post_run = last_run_idx.map_or(true, |run_i| run_i < edit_i);
    }

    (assistant_text, ev)
}

fn is_human_prompt(rec: &Value) -> bool {
    if rec.get("type").and_then(Value::as_str) != Some("user") {
        return false;
    }
    let Some(content) = rec.get("message").and_then(|m| m.get("content")) else {
        return false;
    };
    if let Some(s) = content.as_str() {
        return !s.trim().is_empty();
    }
    if let Some(arr) = content.as_array() {
        let has_text = arr
            .iter()
            .any(|b| b.get("type").and_then(Value::as_str) == Some("text"));
        let has_tool_result = arr
            .iter()
            .any(|b| b.get("type").and_then(Value::as_str) == Some("tool_result"));
        return has_text && !has_tool_result;
    }
    false
}

fn extract_prompt_text(rec: &Value) -> String {
    let Some(content) = rec.get("message").and_then(|m| m.get("content")) else {
        return String::new();
    };
    if let Some(s) = content.as_str() {
        return s.to_string();
    }
    if let Some(arr) = content.as_array() {
        return arr
            .iter()
            .filter_map(|b| {
                if b.get("type").and_then(Value::as_str) == Some("text") {
                    b.get("text").and_then(Value::as_str)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    String::new()
}

fn extract_assistant_text(rec: &Value) -> String {
    let Some(content) = rec.get("message").and_then(|m| m.get("content")) else {
        return String::new();
    };
    if let Some(s) = content.as_str() {
        return s.to_string();
    }
    if let Some(arr) = content.as_array() {
        return arr
            .iter()
            .filter_map(|b| {
                if b.get("type").and_then(Value::as_str) == Some("text") {
                    b.get("text").and_then(Value::as_str)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    String::new()
}

fn extract_tool_uses(rec: &Value) -> Vec<String> {
    let Some(arr) = rec
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|b| {
            if b.get("type").and_then(Value::as_str) == Some("tool_use") {
                b.get("name").and_then(Value::as_str).map(ToString::to_string)
            } else {
                None
            }
        })
        .collect()
}

fn extract_tool_results(rec: &Value) -> String {
    let Some(arr) = rec
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
    else {
        return String::new();
    };
    let mut parts = Vec::new();
    for b in arr {
        if b.get("type").and_then(Value::as_str) != Some("tool_result") {
            continue;
        }
        if let Some(c) = b.get("content") {
            if let Some(s) = c.as_str() {
                parts.push(s.to_string());
            } else if let Some(inner) = c.as_array() {
                for item in inner {
                    if let Some(t) = item.get("text").and_then(Value::as_str) {
                        parts.push(t.to_string());
                    }
                }
            }
        }
    }
    parts.join("\n")
}
