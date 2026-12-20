use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;

#[derive(Debug, Clone, Serialize)]
pub struct CaptureChange {
    pub changed: bool,
    pub hash: String,
    pub previous_hashes: Vec<String>,
}

pub struct CaptureHistory {
    per_window: std::collections::HashMap<String, VecDeque<String>>,
    depth: usize,
}

impl CaptureHistory {
    pub fn new(depth: usize) -> Self {
        Self { per_window: Default::default(), depth: depth.max(1) }
    }

    pub fn observe(&mut self, window_key: &str, capture: &str) -> CaptureChange {
        let mut hasher = Sha256::new();
        hasher.update(capture.as_bytes());
        let hash = format!("{:x}", hasher.finalize());
        let history = self.per_window.entry(window_key.to_string()).or_default();
        let previous_hashes = history.iter().cloned().collect();
        let changed = history.front().is_none_or(|latest| latest != &hash);
        if history.front().is_none_or(|latest| latest != &hash) {
            history.push_front(hash.clone());
            while history.len() > self.depth {
                history.pop_back();
            }
        }
        CaptureChange { changed, hash, previous_hashes }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CommandPreview {
    pub main_command: String,
    pub dry_run_command: Option<String>,
    pub rollback_commands: Vec<String>,
    pub diff_preview: Option<String>,
}

pub fn preview_command(command: &str) -> CommandPreview {
    let lower = command.to_ascii_lowercase();
    let (dry_run, rollback) = if lower.contains("iptables ") {
        (
            Some(command.replace(" -A ", " -C ").replace(" -I ", " -C ")),
            vec![command
                .replace(" -A ", " -D ")
                .replace(" -I ", " -D ")],
        )
    } else if lower.contains("firewall-cmd") {
        (Some(format!("{command} --timeout=1")), Vec::new())
    } else if lower.contains("ufw ") {
        (Some(format!("{command} --dry-run")), Vec::new())
    } else {
        (None, Vec::new())
    };
    CommandPreview {
        main_command: command.to_string(),
        dry_run_command: dry_run,
        rollback_commands: rollback,
        diff_preview: None,
    }
}

pub fn escalation_note(timestamp: &str, node: &str, symptom: &str, checks: &str, owner: &str) -> String {
    format!(
        "Timestamp: {timestamp}\nNode/IP: {node}\nObserved Symptom: {symptom}\nChecks Run: {checks}\nNext Owner: {owner}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_history_reports_change() {
        let mut history = CaptureHistory::new(3);
        assert!(history.observe("mail", "queue 412").changed);
        assert!(history.observe("mail", "queue 412").changed == false);
        assert!(history.observe("mail", "queue 0").changed);
    }

    #[test]
    fn builds_escalation_note() {
        assert!(escalation_note("2026-01-01", "10.0.0.1", "502", "dig", "NOC").contains("Next Owner"));
    }
}
