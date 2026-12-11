//! Reads the latest session context token count from local Claude JSONL logs.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const TAIL_WINDOWS: [u64; 3] = [256 * 1024, 1024 * 1024, 4 * 1024 * 1024];
const SESSION_STALE_AFTER: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
struct CachedFile {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
}

#[derive(Debug, Default)]
pub struct SessionTokenTracker {
    cached: Option<CachedFile>,
    last_tokens: u64,
}

impl SessionTokenTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn poll(&mut self) -> u64 {
        match claude_projects_dir() {
            Some(dir) => self.poll_in(&dir),
            None => {
                self.cached = None;
                self.last_tokens = 0;
                0
            }
        }
    }

    pub fn poll_in(&mut self, projects_dir: &Path) -> u64 {
        self.poll_in_at(projects_dir, SystemTime::now())
    }

    fn poll_in_at(&mut self, projects_dir: &Path, now: SystemTime) -> u64 {
        let Some(candidate) = newest_session_file(projects_dir) else {
            self.cached = None;
            self.last_tokens = 0;
            return 0;
        };
        if is_stale(candidate.modified, now) {
            self.cached = None;
            self.last_tokens = 0;
            return 0;
        }
        if self.cached.as_ref() == Some(&candidate) {
            return self.last_tokens;
        }
        match read_last_context_tokens(&candidate.path) {
            Ok(tokens) => {
                self.cached = Some(candidate);
                self.last_tokens = tokens;
                tokens
            }
            Err(_) => self.last_tokens,
        }
    }
}

fn is_stale(modified: Option<SystemTime>, now: SystemTime) -> bool {
    let Some(modified) = modified else {
        return true;
    };
    match now.duration_since(modified) {
        Ok(age) => age > SESSION_STALE_AFTER,
        Err(_) => false,
    }
}

pub fn claude_projects_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir).join("projects"));
    }
    crate::known_folders::home_dir().map(|home| home.join(".claude").join("projects"))
}

fn newest_session_file(projects_dir: &Path) -> Option<CachedFile> {
    let projects = fs::read_dir(projects_dir).ok()?;
    let mut best: Option<CachedFile> = None;

    for project_entry in projects.flatten() {
        if !project_entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let Ok(entries) = fs::read_dir(project_entry.path()) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            let path = entry.path();
            if !is_session_jsonl(&path) {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let candidate = CachedFile {
                path,
                modified: metadata.modified().ok(),
                len: metadata.len(),
            };
            let is_newer = best.as_ref().is_none_or(|current| {
                let current_key = (current.modified.unwrap_or(UNIX_EPOCH), &current.path);
                let next_key = (candidate.modified.unwrap_or(UNIX_EPOCH), &candidate.path);
                next_key > current_key
            });
            if is_newer {
                best = Some(candidate);
            }
        }
    }

    best
}

fn is_session_jsonl(path: &Path) -> bool {
    let is_jsonl = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("jsonl"));
    let is_agent = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("agent-"));
    is_jsonl && !is_agent
}

fn read_last_context_tokens(path: &Path) -> std::io::Result<u64> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if len == 0 {
        return Ok(0);
    }

    for window in TAIL_WINDOWS {
        let start = len.saturating_sub(window);
        let capacity = (len - start) as usize;
        file.seek(SeekFrom::Start(start))?;
        let mut buf = Vec::with_capacity(capacity);
        file.read_to_end(&mut buf)?;
        let text = String::from_utf8_lossy(&buf);
        if let Some(total) = parse_last_usage_tokens(&text, start > 0) {
            return Ok(total);
        }
        if start == 0 {
            break;
        }
    }

    Ok(0)
}

fn parse_last_usage_tokens(text: &str, skip_first_line: bool) -> Option<u64> {
    let slice = if skip_first_line {
        text.split_once('\n').map_or("", |(_, rest)| rest)
    } else {
        text
    };

    for line in slice.lines().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty() || !trimmed.contains("\"usage\"") {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        if value.get("isSidechain") == Some(&serde_json::Value::Bool(true)) {
            continue;
        }
        if value.get("type").and_then(serde_json::Value::as_str) == Some("progress") {
            continue;
        }
        let Some(usage) = value
            .get("message")
            .and_then(|message| message.get("usage"))
            .or_else(|| value.get("usage"))
            .and_then(serde_json::Value::as_object)
        else {
            continue;
        };
        let has_token_field = [
            "input_tokens",
            "cache_creation_input_tokens",
            "cache_read_input_tokens",
        ]
        .iter()
        .any(|key| usage.contains_key(*key));
        if !has_token_field {
            continue;
        }
        let token_count = |key: &str| {
            let val = usage.get(key);
            val.and_then(serde_json::Value::as_u64).unwrap_or(0)
        };
        let total = token_count("input_tokens")
            .saturating_add(token_count("cache_creation_input_tokens"))
            .saturating_add(token_count("cache_read_input_tokens"));
        if total > 0 {
            return Some(total);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_usage_line_and_skips_ignored_entries() {
        let log = concat!(
            "{\"type\":\"assistant\",\"message\":{\"usage\":{\"input_tokens\":10,",
            "\"cache_creation_input_tokens\":20,\"cache_read_input_tokens\":30}}}\n",
            "{\"type\":\"assistant\",\"isSidechain\":true,",
            "\"message\":{\"usage\":{\"input_tokens\":999}}}\n",
            "{\"type\":\"progress\",\"message\":{\"usage\":{\"input_tokens\":888}}}\n",
            "{\"type\":\"assistant\",\"message\":{\"usage\":{\"input_tokens\":0,",
            "\"cache_creation_input_tokens\":0,\"cache_read_input_tokens\":0}}}\n",
            "{\"type\":\"assistant\",\"message\":{\"usage\":{\"input_tokens\":4,",
            "\"cache_creation_input_tokens\":987,\"cache_read_input_tokens\":114565,",
            "\"output_tokens\":725,\"output_tokens_details\":{\"thinking_tokens\":18}}}}\n",
            "{invalid json line\n",
            "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"hello\"}}\n"
        );
        assert_eq!(parse_last_usage_tokens(log, false), Some(115_556));
    }

    #[test]
    fn skips_truncated_first_line_when_reading_tail() {
        let log = concat!(
            "cated_prefix\",\"usage\":{\"input_tokens\":99999}}\n",
            "{\"usage\":{\"input_tokens\":1200,\"cache_read_input_tokens\":300}}\n"
        );
        assert_eq!(parse_last_usage_tokens(log, true), Some(1_500));

        let single_truncated = "truncated_without_newline\",\"usage\":{\"input_tokens\":99999}}";
        assert_eq!(parse_last_usage_tokens(single_truncated, true), None);
    }

    #[test]
    fn picks_newest_project_session_ignoring_subagents_and_caches_reads() {
        let root = tempfile::tempdir().unwrap();
        let proj_a = root.path().join("proj-a");
        let proj_b = root.path().join("proj-b");
        let subagents = proj_b.join("subagents");
        fs::create_dir_all(&proj_a).unwrap();
        fs::create_dir_all(&subagents).unwrap();

        let older = proj_a.join("1111.jsonl");
        let older_line = concat!(
            "{\"message\":{\"usage\":{\"input_tokens\":100,",
            "\"cache_read_input_tokens\":400}}}\n"
        );
        fs::write(&older, older_line).unwrap();
        let old_time = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        File::options()
            .write(true)
            .open(&older)
            .unwrap()
            .set_modified(old_time)
            .unwrap();

        let newer = proj_b.join("2222.jsonl");
        let newer_line = concat!(
            "{\"message\":{\"usage\":{\"input_tokens\":500,",
            "\"cache_creation_input_tokens\":1000,",
            "\"cache_read_input_tokens\":2500}}}\n"
        );
        fs::write(&newer, newer_line).unwrap();
        let newer_time = old_time + Duration::from_secs(60);
        File::options()
            .write(true)
            .open(&newer)
            .unwrap()
            .set_modified(newer_time)
            .unwrap();

        let agent_root = proj_b.join("agent-side.jsonl");
        let agent_line = "{\"message\":{\"usage\":{\"input_tokens\":99999}}}\n";
        fs::write(&agent_root, agent_line).unwrap();
        let agent_nested = subagents.join("session.jsonl");
        fs::write(
            &agent_nested,
            "{\"message\":{\"usage\":{\"input_tokens\":77777}}}\n",
        )
        .unwrap();

        let mut tracker = SessionTokenTracker::new();
        assert_eq!(tracker.poll_in_at(root.path(), newer_time), 4_000);
        assert_eq!(tracker.poll_in_at(root.path(), newer_time), 4_000);

        let updated_line = concat!(
            "{\"message\":{\"usage\":{\"input_tokens\":1000,",
            "\"cache_read_input_tokens\":30500}}}\n"
        );
        let updated_time = newer_time + Duration::from_secs(10);
        fs::write(&newer, updated_line).unwrap();
        File::options()
            .write(true)
            .open(&newer)
            .unwrap()
            .set_modified(updated_time)
            .unwrap();
        let at_limit = updated_time + SESSION_STALE_AFTER;
        assert_eq!(tracker.poll_in_at(root.path(), at_limit), 31_500);

        let expired = at_limit + Duration::from_secs(1);
        assert_eq!(tracker.poll_in_at(root.path(), expired), 0);

        File::options()
            .write(true)
            .open(&newer)
            .unwrap()
            .set_modified(expired)
            .unwrap();
        assert_eq!(tracker.poll_in_at(root.path(), expired), 31_500);

        assert!(is_stale(None, updated_time));
        assert!(!is_stale(Some(expired), updated_time));

        let empty = tempfile::tempdir().unwrap();
        let missing = root.path().join("missing");
        assert_eq!(tracker.poll_in_at(empty.path(), expired), 0);
        assert_eq!(tracker.poll_in_at(&missing, expired), 0);
    }
}
