use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::claims::{evaluate_stop, Evidence, GateAction};
use crate::ledger::{format_prompt_context, load_lessons};
use crate::transcript::parse_transcript_file;

#[derive(Debug, Clone, Default)]
pub struct HookOptions {
    pub subagent: bool,
    pub lessons_path: Option<PathBuf>,
    pub log_path: Option<PathBuf>,
    pub max_lessons: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetryEntry {
    pub ts_ms: u128,
    pub event: String,
    pub action: String,
    pub tag: String,
    pub latency_us: u128,
    pub tool_runs_in_turn: usize,
    pub ungrounded_count: usize,
    pub verdict_count: usize,
}

pub fn run_stop_hook(opts: &HookOptions) -> Result<()> {
    if std::env::var("CLAIM_GATE_OFF").ok().as_deref() == Some("1") {
        return Ok(());
    }
    let start = Instant::now();
    let mut raw = String::new();
    io::stdin().read_to_string(&mut raw)?;
    if raw.trim().is_empty() {
        return Ok(());
    }
    let Ok(payload) = serde_json::from_str::<Value>(&raw) else {
        return Ok(());
    };

    let stop_hook_active = payload
        .get("stop_hook_active")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let transcript_key = if opts.subagent {
        payload
            .get("agent_transcript_path")
            .or_else(|| payload.get("transcript_path"))
    } else {
        payload.get("transcript_path")
    };

    let mut reply_text = payload
        .get("last_assistant_message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mut ev = Evidence::default();
    if let Some(tp) = transcript_key.and_then(Value::as_str) {
        let p = Path::new(tp);
        if p.is_file() {
            if let Ok((parsed_reply, parsed_ev)) = parse_transcript_file(p) {
                if reply_text.trim().is_empty() {
                    reply_text = parsed_reply;
                }
                ev = parsed_ev;
            }
        }
    } else if opts.subagent && reply_text.trim().is_empty() {
        return Ok(());
    }

    let decision = evaluate_stop(&reply_text, &ev, opts.subagent, stop_hook_active);
    let latency_us = start.elapsed().as_micros();

    if let Some(log_p) = &opts.log_path {
        let _ = append_telemetry(
            log_p,
            &TelemetryEntry {
                ts_ms: now_ms(),
                event: if opts.subagent {
                    "SubagentStop".to_string()
                } else {
                    "Stop".to_string()
                },
                action: match decision.action {
                    GateAction::Allow => "allow".to_string(),
                    GateAction::Block => "block".to_string(),
                },
                tag: decision.tag.clone(),
                latency_us,
                tool_runs_in_turn: ev.tool_runs_in_turn,
                ungrounded_count: decision.analysis.ungrounded_numbers.len(),
                verdict_count: decision.analysis.verdict_claims.len(),
            },
        );
    }

    if decision.action == GateAction::Block {
        let out = json!({
            "decision": "block",
            "reason": decision.reason,
        });
        println!("{out}");
    }
    Ok(())
}

pub fn run_prompt_hook(opts: &HookOptions) -> Result<()> {
    if std::env::var("CLAIM_GATE_OFF").ok().as_deref() == Some("1") {
        return Ok(());
    }
    let mut raw = String::new();
    io::stdin().read_to_string(&mut raw)?;
    if raw.trim().is_empty() {
        return Ok(());
    }
    let Ok(payload) = serde_json::from_str::<Value>(&raw) else {
        return Ok(());
    };
    let prompt = payload
        .get("prompt")
        .or_else(|| payload.get("user_prompt"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if prompt.trim().is_empty() {
        return Ok(());
    }
    let lessons = load_lessons(opts.lessons_path.as_deref())?;
    let limit = if opts.max_lessons == 0 {
        3
    } else {
        opts.max_lessons
    };
    if let Some(ctx) = format_prompt_context(prompt, &lessons, limit) {
        let out = json!({
            "hookSpecificOutput": {
                "hookEventName": "UserPromptSubmit",
                "additionalContext": ctx,
            }
        });
        println!("{out}");
    }
    Ok(())
}

pub fn install_claude_hooks(project_root: &Path, bin_path: &str) -> Result<PathBuf> {
    let settings_dir = project_root.join(".claude");
    fs::create_dir_all(&settings_dir)?;
    let settings_path = settings_dir.join("settings.local.json");

    let mut doc: Value = if settings_path.is_file() {
        serde_json::from_str(&fs::read_to_string(&settings_path)?)?
    } else {
        json!({})
    };

    let Some(obj) = doc.as_object_mut() else {
        anyhow::bail!("settings.local.json root is not an object");
    };
    let hooks = obj
        .entry("hooks")
        .or_insert_with(|| json!({}));
    let Some(hooks_obj) = hooks.as_object_mut() else {
        anyhow::bail!("hooks field is not an object");
    };

    upsert_hook(
        hooks_obj,
        "UserPromptSubmit",
        &format!("{bin_path} hook prompt"),
    );
    upsert_hook(hooks_obj, "Stop", &format!("{bin_path} hook stop"));
    upsert_hook(
        hooks_obj,
        "SubagentStop",
        &format!("{bin_path} hook stop --subagent"),
    );

    fs::write(&settings_path, serde_json::to_string_pretty(&doc)?)?;
    Ok(settings_path)
}

fn upsert_hook(hooks_obj: &mut serde_json::Map<String, Value>, event: &str, cmd: &str) {
    let entry = hooks_obj.entry(event).or_insert_with(|| json!([]));
    if let Some(arr) = entry.as_array_mut() {
        let exists = arr.iter().any(|item| {
            item.get("hooks")
                .and_then(Value::as_array)
                .map(|inner| {
                    inner
                        .iter()
                        .any(|h| h.get("command").and_then(Value::as_str) == Some(cmd))
                })
                .unwrap_or(false)
        });
        if !exists {
            arr.push(json!({
                "hooks": [
                    {
                        "type": "command",
                        "command": cmd
                    }
                ]
            }));
        }
    }
}

fn append_telemetry(path: &Path, entry: &TelemetryEntry) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    let line = serde_json::to_string(entry)?;
    writeln!(f, "{line}")?;
    Ok(())
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}
