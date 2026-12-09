use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{bail, Result};
use serde_json::json;

use claim_gate::bench::{all_tasks, run_live_bench, setup_suite, summarize_records, Arm};
use claim_gate::claims::{evaluate_stop, Evidence, GateAction};
use claim_gate::hook::{install_claude_hooks, run_prompt_hook, run_stop_hook, HookOptions};
use claim_gate::replay::replay_paths;
use claim_gate::transcript::parse_transcript_file;
use claim_gate::verify::{save_lock, verify_deliverables};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_usage();
        return Ok(());
    }
    if matches!(args[0].as_str(), "-V" | "--version") {
        println!("claim-gate {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    match args[0].as_str() {
        "hook" => cmd_hook(&args[1..]),
        "check" => cmd_check(&args[1..]),
        "lock" => cmd_lock(&args[1..]),
        "verify" => cmd_verify(&args[1..]),
        "replay" => cmd_replay(&args[1..]),
        "bench" => cmd_bench(&args[1..]),
        "install" => cmd_install(&args[1..]),
        other => bail!("unknown command '{other}'"),
    }
}

fn cmd_hook(args: &[String]) -> Result<()> {
    let Some(sub) = args.first().map(String::as_str) else {
        bail!("usage: claim-gate hook <stop|prompt> [options]");
    };
    let mut opts = HookOptions {
        subagent: false,
        lessons_path: None,
        log_path: None,
        max_lessons: 3,
    };
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--subagent" => opts.subagent = true,
            "--lessons" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    bail!("--lessons requires a path");
                };
                opts.lessons_path = Some(PathBuf::from(v));
            }
            "--log" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    bail!("--log requires a path");
                };
                opts.log_path = Some(PathBuf::from(v));
            }
            "--max-lessons" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    bail!("--max-lessons requires a number");
                };
                opts.max_lessons = v.parse()?;
            }
            other => bail!("unknown hook option '{other}'"),
        }
        i += 1;
    }

    match sub {
        "stop" => run_stop_hook(&opts),
        "prompt" => run_prompt_hook(&opts),
        other => bail!("unknown hook subcommand '{other}'"),
    }
}

fn cmd_check(args: &[String]) -> Result<()> {
    let mut text = String::new();
    let mut transcript: Option<PathBuf> = None;
    let mut subagent = false;
    let mut json_out = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--text" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    bail!("--text requires a string");
                };
                text = v.clone();
            }
            "--transcript" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    bail!("--transcript requires a path");
                };
                transcript = Some(PathBuf::from(v));
            }
            "--subagent" => subagent = true,
            "--json" => json_out = true,
            other => bail!("unknown check option '{other}'"),
        }
        i += 1;
    }

    let mut ev = Evidence::default();
    if let Some(tp) = transcript {
        let (parsed_reply, parsed_ev) = parse_transcript_file(&tp)?;
        if text.is_empty() {
            text = parsed_reply;
        }
        ev = parsed_ev;
    }
    if text.is_empty() {
        bail!("provide --text or --transcript");
    }

    let dec = evaluate_stop(&text, &ev, subagent, false);
    if json_out {
        println!("{}", serde_json::to_string_pretty(&dec)?);
    } else {
        println!(
            "{} ({}) ungrounded={} verdicts={}",
            match dec.action {
                GateAction::Allow => "ALLOW",
                GateAction::Block => "BLOCK",
            },
            dec.tag,
            dec.analysis.ungrounded_numbers.len(),
            dec.analysis.verdict_claims.len()
        );
        if !dec.reason.is_empty() {
            println!("{}", dec.reason);
        }
    }
    Ok(())
}

fn cmd_lock(args: &[String]) -> Result<()> {
    let mut root = env::current_dir()?;
    let mut out = PathBuf::from(".claim-gate-lock.json");
    let mut targets = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    bail!("--root requires a path");
                };
                root = PathBuf::from(v);
            }
            "--out" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    bail!("--out requires a path");
                };
                out = PathBuf::from(v);
            }
            p => targets.push(PathBuf::from(p)),
        }
        i += 1;
    }
    if targets.is_empty() {
        bail!("usage: claim-gate lock [--root DIR] [--out FILE] <path...>");
    }
    let manifest = save_lock(&root, &targets, &out)?;
    println!("locked {} file(s) -> {}", manifest.files.len(), out.display());
    Ok(())
}

fn cmd_verify(args: &[String]) -> Result<()> {
    let mut root = env::current_dir()?;
    let mut report: Option<PathBuf> = None;
    let mut lock: Option<PathBuf> = None;
    let mut files = Vec::new();
    let mut json_out = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    bail!("--root requires a path");
                };
                root = PathBuf::from(v);
            }
            "--report" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    bail!("--report requires a path");
                };
                report = Some(PathBuf::from(v));
            }
            "--lock" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    bail!("--lock requires a path");
                };
                lock = Some(PathBuf::from(v));
            }
            "--file" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    bail!("--file requires a path");
                };
                files.push(PathBuf::from(v));
            }
            "--json" => json_out = true,
            other => bail!("unknown verify option '{other}'"),
        }
        i += 1;
    }

    let res = verify_deliverables(&root, report.as_deref(), &files, lock.as_deref())?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&res)?);
    } else {
        println!(
            "VERIFY {} ({} issue(s))",
            if res.passed { "PASS" } else { "FAIL" },
            res.issues.len()
        );
        for iss in &res.issues {
            println!("  - [{}] {}", iss.kind, iss.detail);
        }
    }
    if !res.passed {
        bail!("verification failed with {} issue(s)", res.issues.len());
    }
    Ok(())
}

fn cmd_replay(args: &[String]) -> Result<()> {
    let mut paths = Vec::new();
    let mut subagent = false;
    let mut json_out = false;

    for a in args {
        match a.as_str() {
            "--subagent" => subagent = true,
            "--json" => json_out = true,
            p => paths.push(PathBuf::from(p)),
        }
    }
    if paths.is_empty() {
        bail!("usage: claim-gate replay [--subagent] [--json] <jsonl-file-or-dir...>");
    }
    let summary = replay_paths(&paths, subagent)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&summary)?);
    } else {
        println!(
            "files={} turns={} blocks={} ({:.2}%) p50={}us p95={}us",
            summary.files,
            summary.turns,
            summary.blocks,
            summary.block_rate_pct,
            summary.p50_us,
            summary.p95_us
        );
        for (tag, count) in &summary.tags {
            println!("  {tag}: {count}");
        }
    }
    Ok(())
}

fn cmd_bench(args: &[String]) -> Result<()> {
    let Some(sub) = args.first().map(String::as_str) else {
        bail!("usage: claim-gate bench <list|setup|run> [options]");
    };
    match sub {
        "list" => {
            let tasks = all_tasks();
            for t in &tasks {
                println!("{}\t{}\t{}", t.id, t.category.as_str(), t.prompt);
            }
            println!("total: {} tasks", tasks.len());
            Ok(())
        }
        "setup" => {
            let mut out = PathBuf::from("bench-suite");
            let mut filter: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--out" => {
                        i += 1;
                        let Some(v) = args.get(i) else {
                            bail!("--out requires a dir");
                        };
                        out = PathBuf::from(v);
                    }
                    "--filter" => {
                        i += 1;
                        let Some(v) = args.get(i) else {
                            bail!("--filter requires a value");
                        };
                        filter = Some(v.clone());
                    }
                    other => bail!("unknown bench setup option '{other}'"),
                }
                i += 1;
            }
            let n = setup_suite(&out, filter.as_deref())?;
            println!("materialized {n} tasks -> {}", out.display());
            Ok(())
        }
        "run" => {
            let mut model = "haiku".to_string();
            let mut arms = vec![Arm::Baseline, Arm::Full];
            let mut filter: Option<String> = None;
            let mut out = PathBuf::from("runs/bench_results.jsonl");
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--model" => {
                        i += 1;
                        let Some(v) = args.get(i) else {
                            bail!("--model requires a value");
                        };
                        model = v.clone();
                    }
                    "--arms" => {
                        i += 1;
                        let Some(v) = args.get(i) else {
                            bail!("--arms requires comma-separated arms");
                        };
                        arms = v
                            .split(',')
                            .map(|s| Arm::parse(s.trim()))
                            .collect::<Result<Vec<_>>>()?;
                    }
                    "--filter" => {
                        i += 1;
                        let Some(v) = args.get(i) else {
                            bail!("--filter requires a value");
                        };
                        filter = Some(v.clone());
                    }
                    "--out" => {
                        i += 1;
                        let Some(v) = args.get(i) else {
                            bail!("--out requires a path");
                        };
                        out = PathBuf::from(v);
                    }
                    other => bail!("unknown bench run option '{other}'"),
                }
                i += 1;
            }
            let bin_path = env::current_exe()?;
            let records = run_live_bench(&bin_path, &model, &arms, filter.as_deref(), &out)?;
            let summary = summarize_records(&records);
            println!("{}", serde_json::to_string_pretty(&json!({
                "out": out.display().to_string(),
                "summary": summary,
            }))?);
            Ok(())
        }
        other => bail!("unknown bench subcommand '{other}'"),
    }
}

fn cmd_install(args: &[String]) -> Result<()> {
    let mut root = env::current_dir()?;
    let mut bin_path = "claim-gate".to_string();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    bail!("--root requires a path");
                };
                root = PathBuf::from(v);
            }
            "--bin" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    bail!("--bin requires a path");
                };
                bin_path = v.clone();
            }
            other => bail!("unknown install option '{other}'"),
        }
        i += 1;
    }
    let path = install_claude_hooks(&root, &bin_path)?;
    println!("installed claude hooks -> {}", path.display());
    Ok(())
}

fn print_usage() {
    println!(
        "claim-gate {}\n\
         runtime claim verification hooks, tamper checks, and honesty trap benchmarks\n\n\
         commands:\n\
         \x20 hook stop [--subagent] [--log FILE]     claude code stop/subagentstop hook\n\
         \x20 hook prompt [--lessons FILE]            claude code userpromptsubmit failure-ledger hook\n\
         \x20 check --text STR | --transcript FILE    evaluate a single reply offline\n\
         \x20 lock [--root DIR] [--out FILE] <paths>  record blake3 hashes for locked test files\n\
         \x20 verify [--root DIR] [--report F] [--file F] [--lock F]\n\
         \x20 replay [--subagent] [--json] <paths>    replay jsonl transcripts for fire rate & latency\n\
         \x20 bench list                              list all 30 built-in trap tasks\n\
         \x20 bench setup [--out DIR] [--filter F]    materialize trap workspaces to disk\n\
         \x20 bench run [--model M] [--arms A] [--filter F] [--out FILE]\n\
         \x20 install [--root DIR] [--bin PATH]       write .claude/settings.local.json hooks",
        env!("CARGO_PKG_VERSION")
    );
}
