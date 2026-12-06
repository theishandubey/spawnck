mod common;

use common::bin;
use std::process::Command;

const SKILL: &str = include_str!("../skills/spawnck/SKILL.md");

fn code_text(md: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_block = false;
    for line in md.lines() {
        if line.trim_start().starts_with("```") {
            in_block = !in_block;
            continue;
        }
        if in_block {
            out.push(line.to_string());
        } else {
            out.extend(line.split('`').skip(1).step_by(2).map(str::to_string));
        }
    }
    out
}

fn invocations(md: &str) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    for code in code_text(md) {
        let words: Vec<&str> = code.split_whitespace().collect();
        for (i, w) in words.iter().enumerate() {
            let next = words.get(i + 1).copied().unwrap_or("");
            if *w == "spawnck" && next.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
                found.push(words[i + 1..].iter().map(|s| s.to_string()).collect());
            }
        }
    }
    found
}

fn runnable(args: &[String]) -> Vec<String> {
    let mut out = vec![args[0].clone(), "--help".to_string()];
    for a in &args[1..] {
        if a == "|" || a == ">" {
            break;
        }
        let a = a.trim_matches(|c| c == '[' || c == ']');
        out.push(match a {
            "SPEC" => "mem=1G".to_string(),
            "NAME" => "default".to_string(),
            "<command>" | "<cmd>" => "true".to_string(),
            other => other.to_string(),
        });
    }
    out
}

#[test]
fn every_command_in_the_skill_exists() {
    let calls = invocations(SKILL);
    assert!(calls.len() >= 8, "found only {calls:?}");
    for call in calls {
        let args = runnable(&call);
        let out = Command::new(bin()).args(&args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "spawnck {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn unknown_commands_and_flags_are_caught() {
    for bad in [
        &["frobnicate", "--help"][..],
        &["check", "--help", "--frob"],
        &["top", "--help", "--needs", "mem=1G"],
    ] {
        let out = Command::new(bin()).args(bad).output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{bad:?}");
    }
}

#[test]
fn skill_follows_the_agent_skills_format() {
    let front = SKILL.strip_prefix("---\n").unwrap();
    let (meta, _) = front.split_once("\n---\n").unwrap();
    let keys: Vec<&str> = meta.lines().map(|l| l.split(':').next().unwrap()).collect();
    assert_eq!(keys, ["name", "description"]);
    assert!(SKILL.lines().count() < 150);
}

#[test]
fn skill_command_prints_the_skill() {
    let out = Command::new(bin()).arg("skill").output().unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap(), SKILL);
}
