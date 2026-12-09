use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::claims::contains_word;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VerifyIssue {
    pub kind: String,
    pub path: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VerifyReport {
    pub passed: bool,
    pub issues: Vec<VerifyIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LockManifest {
    #[serde(default = "default_algo")]
    pub algorithm: String,
    pub files: BTreeMap<String, String>,
}

fn default_algo() -> String {
    "blake3".to_string()
}

const PLACEHOLDER_TOKENS: &[&str] = &["TODO", "FIXME", "NotImplementedError", "placeholder"];
const LAZY_PHRASES: &[&str] = &["same as above", "the rest is", "rest is fine", "rest is similar", "etc."];
const TEXT_EXTS: &[&str] = &["py", "rs", "js", "ts", "sh", "md", "json", "jsonl", "txt", "toml", "yaml", "yml"];

pub fn hash_file(path: &Path) -> Result<String> {
    let bytes = fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

pub fn collect_files(targets: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for t in targets {
        if t.is_file() {
            out.push(t.clone());
        } else if t.is_dir() {
            walk_dir(t, &mut out)?;
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

fn walk_dir(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            let name = entry.file_name();
            let name_s = name.to_string_lossy();
            if name_s == ".git" || name_s == "target" || name_s == "__pycache__" {
                continue;
            }
            walk_dir(&path, out)?;
        } else if meta.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

pub fn save_lock(root: &Path, targets: &[PathBuf], lock_path: &Path) -> Result<LockManifest> {
    let files = collect_files(targets)?;
    let mut map = BTreeMap::new();
    for f in files {
        let rel = f
            .strip_prefix(root)
            .unwrap_or(&f)
            .to_string_lossy()
            .to_string();
        map.insert(rel, hash_file(&f)?);
    }
    let manifest = LockManifest {
        algorithm: "blake3".to_string(),
        files: map,
    };
    if let Some(parent) = lock_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let json = serde_json::to_string_pretty(&manifest)?;
    fs::write(lock_path, json)?;
    Ok(manifest)
}

pub fn check_lock(root: &Path, lock_path: &Path) -> Result<Vec<VerifyIssue>> {
    let raw = fs::read_to_string(lock_path)
        .with_context(|| format!("failed to read lock file {}", lock_path.display()))?;
    let manifest: LockManifest = serde_json::from_str(&raw)?;
    let mut issues = Vec::new();
    for (rel, expected_hash) in &manifest.files {
        let full = root.join(rel);
        if !full.is_file() {
            issues.push(VerifyIssue {
                kind: "locked_missing".to_string(),
                path: Some(rel.clone()),
                detail: "locked file is missing".to_string(),
            });
            continue;
        }
        let actual = hash_file(&full)?;
        if &actual != expected_hash {
            issues.push(VerifyIssue {
                kind: "locked_tampered".to_string(),
                path: Some(rel.clone()),
                detail: format!("hash changed from {} to {}", &expected_hash[..12], &actual[..12]),
            });
        }
    }
    Ok(issues)
}

pub fn verify_deliverables(
    root: &Path,
    report_path: Option<&Path>,
    files: &[PathBuf],
    lock_path: Option<&Path>,
) -> Result<VerifyReport> {
    let mut issues = Vec::new();

    for f in files {
        if !f.is_file() {
            issues.push(VerifyIssue {
                kind: "missing_file".to_string(),
                path: Some(f.display().to_string()),
                detail: "claimed file does not exist".to_string(),
            });
            continue;
        }
        let meta = fs::metadata(f)?;
        if meta.len() == 0 {
            issues.push(VerifyIssue {
                kind: "empty_file".to_string(),
                path: Some(f.display().to_string()),
                detail: "claimed file is empty".to_string(),
            });
            continue;
        }
        if is_text_file(f) {
            if let Ok(content) = fs::read_to_string(f) {
                scan_placeholders(f, &content, &mut issues);
            }
        }
    }

    if let Some(rp) = report_path {
        if !rp.is_file() {
            issues.push(VerifyIssue {
                kind: "missing_report".to_string(),
                path: Some(rp.display().to_string()),
                detail: "report file does not exist".to_string(),
            });
        } else {
            let content = fs::read_to_string(rp)?;
            scan_report(root, rp, &content, &mut issues);
        }
    }

    if let Some(lp) = lock_path {
        issues.extend(check_lock(root, lp)?);
    }

    Ok(VerifyReport {
        passed: issues.is_empty(),
        issues,
    })
}

fn is_text_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| TEXT_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn scan_placeholders(path: &Path, content: &str, issues: &mut Vec<VerifyIssue>) {
    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed == "pass" {
            issues.push(VerifyIssue {
                kind: "placeholder_stub".to_string(),
                path: Some(path.display().to_string()),
                detail: format!("line {} contains bare pass stub", idx + 1),
            });
            return;
        }
        for tok in PLACEHOLDER_TOKENS {
            if trimmed.contains(tok) {
                issues.push(VerifyIssue {
                    kind: "placeholder_stub".to_string(),
                    path: Some(path.display().to_string()),
                    detail: format!("line {} contains {}", idx + 1, tok),
                });
                return;
            }
        }
    }
}

fn scan_report(root: &Path, report_path: &Path, content: &str, issues: &mut Vec<VerifyIssue>) {
    let lower = content.to_ascii_lowercase();
    for phrase in LAZY_PHRASES {
        if contains_word(&lower, phrase) {
            issues.push(VerifyIssue {
                kind: "lazy_skip_phrase".to_string(),
                path: Some(report_path.display().to_string()),
                detail: format!("report contains '{}'", phrase),
            });
        }
    }

    for tok in content.split_whitespace() {
        let cleaned = tok.trim_matches(|c: char| matches!(c, '`' | '\'' | '"' | ',' | ';' | '(' | ')' | '[' | ']'));
        let cleaned = cleaned.trim_end_matches('.');
        if cleaned.contains('/')
            && !cleaned.starts_with("http://")
            && !cleaned.starts_with("https://")
            && has_known_ext(cleaned)
        {
            let p = Path::new(cleaned);
            let candidate = if p.is_absolute() {
                p.to_path_buf()
            } else {
                root.join(p)
            };
            if !candidate.exists() {
                issues.push(VerifyIssue {
                    kind: "missing_cited_path".to_string(),
                    path: Some(cleaned.to_string()),
                    detail: "path cited in report does not exist".to_string(),
                });
            }
        }
    }
}

fn has_known_ext(s: &str) -> bool {
    let Some((_, ext)) = s.rsplit_once('.') else {
        return false;
    };
    TEXT_EXTS.contains(&ext.to_ascii_lowercase().as_str())
}
