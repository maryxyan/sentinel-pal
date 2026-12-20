use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncidentMatch {
    pub error_signature: String,
    pub host_tag: Option<String>,
    pub resolution: String,
    pub reply_template: Option<String>,
    pub updated_at: String,
}

pub fn default_database_path() -> Option<PathBuf> {
    dirs::data_local_dir().map(|root| root.join("sentinel-pal").join("history.db"))
}

pub struct IncidentMemory {
    connection: Connection,
}

impl IncidentMemory {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        if let Some(parent) = path.as_ref().parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        let connection = Connection::open(path)?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS incidents (
                id INTEGER PRIMARY KEY,
                error_signature TEXT NOT NULL,
                host_tag TEXT,
                resolution TEXT NOT NULL,
                reply_template TEXT,
                created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            );
            CREATE INDEX IF NOT EXISTS incidents_signature ON incidents(error_signature);
            CREATE INDEX IF NOT EXISTS incidents_host_tag ON incidents(host_tag);
            CREATE TABLE IF NOT EXISTS host_profiles (
                host_tag TEXT PRIMARY KEY,
                os_family TEXT,
                firewall_stack TEXT,
                escalation_rules TEXT,
                window_patterns TEXT,
                updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            );
            CREATE TABLE IF NOT EXISTS snippets (
                name TEXT PRIMARY KEY,
                body TEXT NOT NULL,
                updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            );
            CREATE TABLE IF NOT EXISTS incident_bundles (
                id INTEGER PRIMARY KEY,
                timestamp TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                host_tag TEXT,
                symptom TEXT NOT NULL,
                observed TEXT,
                checks_run TEXT,
                diagnosis TEXT,
                resolution TEXT,
                status TEXT NOT NULL DEFAULT 'open'
            );
            CREATE TABLE IF NOT EXISTS feedback (
                bundle_id INTEGER,
                rating TEXT NOT NULL,
                comment TEXT,
                timestamp TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            );",
        )?;
        Ok(Self { connection })
    }

    pub fn open_default() -> Result<Self> {
        let path = default_database_path()
            .context("local application data directory is unavailable")?;
        Self::open(path)
    }

    pub fn record(
        &self,
        error_signature: &str,
        host_tag: Option<&str>,
        resolution: &str,
        reply_template: Option<&str>,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT INTO incidents
             (error_signature, host_tag, resolution, reply_template)
             VALUES (?1, ?2, ?3, ?4)",
            params![error_signature, host_tag, resolution, reply_template],
        )?;
        Ok(())
    }

    pub fn search(&self, error_signature: &str, host_tag: Option<&str>, limit: usize) -> Result<Vec<IncidentMatch>> {
        let mut statement = self.connection.prepare(
            "SELECT error_signature, host_tag, resolution, reply_template, updated_at
             FROM incidents
             ORDER BY
                CASE WHEN (?1 IS NOT NULL AND host_tag = ?1) THEN 0 ELSE 1 END,
                updated_at DESC
             LIMIT 200",
        )?;
        let rows = statement.query_map(params![host_tag], |row| {
            Ok(IncidentMatch {
                error_signature: row.get(0)?,
                host_tag: row.get(1)?,
                resolution: row.get(2)?,
                reply_template: row.get(3)?,
                updated_at: row.get(4)?,
            })
        })?;
        let mut matches = Vec::new();
        for row in rows {
            let incident = row?;
            if host_tag.is_some() && incident.host_tag.as_deref() == host_tag {
                matches.push(incident);
                continue;
            }
            if token_overlap(error_signature, &incident.error_signature) >= 0.5 {
                matches.push(incident);
            }
        }
        matches.truncate(limit);
        Ok(matches)
    }

    pub fn set_host_profile(&self, host_tag: &str, os_family: &str, firewall: &str, escalation: &str, patterns: &str) -> Result<()> {
        self.connection.execute(
            "INSERT INTO host_profiles(host_tag, os_family, firewall_stack, escalation_rules, window_patterns)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(host_tag) DO UPDATE SET os_family=?2, firewall_stack=?3,
             escalation_rules=?4, window_patterns=?5, updated_at=CURRENT_TIMESTAMP",
            params![host_tag, os_family, firewall, escalation, patterns],
        )?;
        Ok(())
    }

    pub fn set_snippet(&self, name: &str, body: &str) -> Result<()> {
        self.connection.execute(
            "INSERT INTO snippets(name, body) VALUES (?1, ?2)
             ON CONFLICT(name) DO UPDATE SET body=?2, updated_at=CURRENT_TIMESTAMP",
            params![name, body],
        )?;
        Ok(())
    }

    pub fn save_bundle(&self, host_tag: Option<&str>, symptom: &str, observed: &str, checks: &str, diagnosis: &str, resolution: Option<&str>) -> Result<i64> {
        self.connection.execute(
            "INSERT INTO incident_bundles(host_tag, symptom, observed, checks_run, diagnosis, resolution)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![host_tag, symptom, observed, checks, diagnosis, resolution],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn feedback(&self, bundle_id: i64, rating: &str, comment: &str) -> Result<()> {
        self.connection.execute(
            "INSERT INTO feedback(bundle_id, rating, comment) VALUES (?1, ?2, ?3)",
            params![bundle_id, rating, comment],
        )?;
        Ok(())
    }

    pub fn shift_digest(&self) -> Result<String> {
        let mut statement = self.connection.prepare(
            "SELECT timestamp, host_tag, symptom, observed, checks_run, diagnosis, resolution, status
             FROM incident_bundles ORDER BY timestamp DESC LIMIT 100",
        )?;
        let mut rows = statement.query([])?;
        let mut digest = String::from("# SentinelPal Shift Digest\n\n");
        while let Some(row) = rows.next()? {
            digest.push_str(&format!(
                "## {} | {}\n- Symptom: {}\n- Observed: {}\n- Checks run: {}\n- Diagnosis: {}\n- Resolution: {}\n- Status: {}\n\n",
                row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?.unwrap_or_else(|| "unassigned".into()),
                row.get::<_, String>(2)?, row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                row.get::<_, Option<String>>(4)?.unwrap_or_default(), row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                row.get::<_, Option<String>>(6)?.unwrap_or_default(), row.get::<_, String>(7)?,
            ));
        }
        Ok(digest)
    }
}

fn token_overlap(left: &str, right: &str) -> f32 {
    let left: std::collections::HashSet<String> = left
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|token| token.len() >= 3)
        .map(|token| token.to_ascii_lowercase())
        .collect();
    let right: std::collections::HashSet<String> = right
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|token| token.len() >= 3)
        .map(|token| token.to_ascii_lowercase())
        .collect();
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let intersection = left.intersection(&right).count() as f32;
    intersection / left.union(&right).count().max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_and_finds_incident() {
        let directory = std::env::temp_dir().join(format!("sentinel-memory-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let memory = IncidentMemory::open(directory.join("history.db")).unwrap();
        memory
            .record("421 timeout exim", Some("prod-mail"), "retry queue and check DNS", None)
            .unwrap();
        let matches = memory.search("exim 421 timeout", None, 5).unwrap();
        assert_eq!(matches.len(), 1);
        let _ = std::fs::remove_dir_all(directory);
    }
}
