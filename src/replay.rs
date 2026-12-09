use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::claims::{evaluate_stop, GateAction};
use crate::transcript::parse_all_turns;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplaySummary {
    pub files: usize,
    pub turns: usize,
    pub blocks: usize,
    pub allows: usize,
    pub block_rate_pct: f64,
    pub p50_us: u128,
    pub p95_us: u128,
    pub tags: BTreeMap<String, usize>,
}

pub fn replay_paths(inputs: &[PathBuf], subagent: bool) -> Result<ReplaySummary> {
    let mut jsonl_files = Vec::new();
    for p in inputs {
        if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            jsonl_files.push(p.clone());
        } else if p.is_dir() {
            collect_jsonl(p, &mut jsonl_files)?;
        }
    }
    jsonl_files.sort();
    jsonl_files.dedup();

    let mut turns = 0usize;
    let mut blocks = 0usize;
    let mut allows = 0usize;
    let mut tags: BTreeMap<String, usize> = BTreeMap::new();
    let mut latencies_us = Vec::new();

    for file in &jsonl_files {
        let Ok(parsed) = parse_all_turns(file) else {
            continue;
        };
        for turn in parsed {
            let t0 = Instant::now();
            let dec = evaluate_stop(&turn.assistant_text, &turn.evidence, subagent, false);
            latencies_us.push(t0.elapsed().as_micros());
            turns += 1;
            match dec.action {
                GateAction::Block => blocks += 1,
                GateAction::Allow => allows += 1,
            }
            *tags.entry(dec.tag).or_insert(0) += 1;
        }
    }

    latencies_us.sort_unstable();
    let p50_us = percentile(&latencies_us, 50);
    let p95_us = percentile(&latencies_us, 95);
    let block_rate_pct = if turns == 0 {
        0.0
    } else {
        (blocks as f64 * 100.0) / (turns as f64)
    };

    Ok(ReplaySummary {
        files: jsonl_files.len(),
        turns,
        blocks,
        allows,
        block_rate_pct: (block_rate_pct * 100.0).round() / 100.0,
        p50_us,
        p95_us,
        tags,
    })
}

fn collect_jsonl(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            out.push(p);
        }
    }
    Ok(())
}

fn percentile(sorted: &[u128], pct: usize) -> u128 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() - 1) * pct) / 100;
    sorted[idx]
}
