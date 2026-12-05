//! Roblox client log parsing and tailing.
//!
//! Each `RobloxPlayerBeta.exe` writes its own file under
//! `%LOCALAPPDATA%\Roblox\logs`. The watchdog pairs a freshly spawned client
//! with the first unclaimed log file created after it started, then tails it.

use regex::Regex;
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogEvent {
    Joining { place_id: u64, job_id: String },
    Joined,
    Disconnected { code: Option<u32>, reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeAction {
    Rejoin,
    Stop,
    Flag,
}

pub fn describe_code(code: u32) -> &'static str {
    match code {
        264 => "Same account joined from another device",
        266 => "Connection timed out",
        267 => "Kicked by the experience",
        268 => "Unexpected client behaviour",
        272 => "Lost connection due to an error",
        273 => "Disconnected: account joined elsewhere",
        274 => "Server shut down",
        275 => "Server is shutting down for update",
        277 => "Lost connection to the game server",
        278 => "Disconnected for being idle 20 minutes",
        279 => "Failed to connect to the game",
        282 => "Disconnected from the game",
        292 => "Game is under heavy load",
        517 => "Server is unavailable",
        522 => "User you joined left",
        524 => "Not authorized to join this game",
        529 => "Roblox HTTP error",
        600 => "Banned from this experience",
        _ => "Disconnected",
    }
}

pub fn code_action(code: Option<u32>, stop_codes: &[u32], flag_codes: &[u32]) -> CodeAction {
    match code {
        Some(c) if flag_codes.contains(&c) => CodeAction::Flag,
        Some(c) if stop_codes.contains(&c) => CodeAction::Stop,
        _ => CodeAction::Rejoin,
    }
}

struct Patterns {
    joining: Regex,
    joined: Regex,
    disconnect_codes: Vec<Regex>,
    lost_connection: Regex,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| Patterns {
        joining: Regex::new(r"Joining game '([0-9a-fA-F-]{36})' place (\d+)").unwrap(),
        joined: Regex::new(r"(?i)game_join_loadtime|\[FLog::GameJoinLoadTime\]|Report game_join").unwrap(),
        disconnect_codes: vec![
            Regex::new(r"(?i)disconnection notification\.?\s*reason:\s*(\d+)").unwrap(),
            Regex::new(r"(?i)sending disconnect with reason:\s*(\d+)").unwrap(),
            Regex::new(r"(?i)\(error code:\s*(\d+)\)").unwrap(),
            Regex::new(r"(?i)\berror code\s*[:=]\s*(\d{3})\b").unwrap(),
        ],
        lost_connection: Regex::new(r"(?i)lost connection with reason\s*:\s*(.+)$").unwrap(),
    })
}

/// Parse one log line. Disconnect reasons below 200 are normal leaves and
/// teleport hand-offs, not errors, so they're ignored.
pub fn parse_line(line: &str) -> Option<LogEvent> {
    let p = patterns();
    if let Some(c) = p.joining.captures(line) {
        return Some(LogEvent::Joining { job_id: c[1].to_ascii_lowercase(), place_id: c[2].parse().ok()? });
    }
    for re in &p.disconnect_codes {
        if let Some(c) = re.captures(line) {
            let code: u32 = c[1].parse().ok()?;
            if code < 200 {
                return None;
            }
            return Some(LogEvent::Disconnected { code: Some(code), reason: describe_code(code).to_string() });
        }
    }
    if let Some(c) = p.lost_connection.captures(line) {
        return Some(LogEvent::Disconnected { code: None, reason: c[1].trim().chars().take(160).collect() });
    }
    if p.joined.is_match(line) {
        return Some(LogEvent::Joined);
    }
    None
}

pub fn roblox_logs_dir() -> Option<PathBuf> {
    crate::paths::local_app_data().map(|d| d.join("Roblox").join("logs"))
}

fn created_or_modified(meta: &std::fs::Metadata) -> Option<SystemTime> {
    meta.created().or_else(|_| meta.modified()).ok()
}

/// Player log files created at or after `since`, oldest first, excluding ones
/// already paired with a session.
pub fn find_new_player_logs(dir: &Path, since: SystemTime, claimed: &HashSet<PathBuf>) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<(SystemTime, PathBuf)> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_name()?.to_str()?.to_ascii_lowercase();
            if !name.ends_with(".log") || name.contains("studio") || !name.contains("player") {
                return None;
            }
            if claimed.contains(&path) {
                return None;
            }
            let t = created_or_modified(&e.metadata().ok()?)?;
            (t >= since).then_some((t, path))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, p)| p).collect()
}

/// Incremental reader that survives the file being rotated or truncated.
pub struct LogTail {
    pub path: PathBuf,
    offset: u64,
    partial: String,
    recent: std::collections::VecDeque<String>,
}

const RECENT_LINES: usize = 400;

impl LogTail {
    pub fn new(path: PathBuf) -> Self {
        Self { path, offset: 0, partial: String::new(), recent: Default::default() }
    }

    /// Read whatever was appended since the last call and return complete lines.
    pub fn poll(&mut self) -> std::io::Result<Vec<String>> {
        let mut f = std::fs::File::open(&self.path)?;
        let len = f.metadata()?.len();
        if len < self.offset {
            self.offset = 0;
            self.partial.clear();
        }
        if len == self.offset {
            return Ok(Vec::new());
        }
        // Cap a single read so a huge file can't stall the watchdog.
        let to_read = (len - self.offset).min(4 * 1024 * 1024);
        f.seek(SeekFrom::Start(self.offset))?;
        let mut buf = vec![0u8; to_read as usize];
        f.read_exact(&mut buf)?;
        self.offset += to_read;

        let text = String::from_utf8_lossy(&buf);
        let mut combined = std::mem::take(&mut self.partial);
        combined.push_str(&text);
        let mut lines: Vec<String> = combined.split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect();
        self.partial = lines.pop().unwrap_or_default();
        lines.retain(|l| !l.is_empty());
        for l in &lines {
            if self.recent.len() == RECENT_LINES {
                self.recent.pop_front();
            }
            self.recent.push_back(l.clone());
        }
        Ok(lines)
    }

    pub fn recent(&self, n: usize) -> Vec<String> {
        let skip = self.recent.len().saturating_sub(n);
        self.recent.iter().skip(skip).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parses_joining() {
        let line = "2026-12-04T10:00:00.000Z,1.0,1a2c,6 [FLog::Output] ! Joining game '1A2B3C4D-1111-2222-3333-444455556666' place 920587237 at 128.116.1.2";
        assert_eq!(
            parse_line(line),
            Some(LogEvent::Joining { place_id: 920587237, job_id: "1a2b3c4d-1111-2222-3333-444455556666".into() })
        );
    }

    #[test]
    fn parses_disconnect_codes() {
        for (line, code) in [
            ("[FLog::Network] Disconnection Notification. Reason: 277", 277),
            ("[FLog::Network] Sending disconnect with reason: 279", 279),
            ("Lost connection to the game server, please reconnect (Error Code: 278)", 278),
        ] {
            match parse_line(line) {
                Some(LogEvent::Disconnected { code: Some(c), .. }) => assert_eq!(c, code, "{line}"),
                other => panic!("{line} -> {other:?}"),
            }
        }
    }

    #[test]
    fn normal_leave_is_not_an_error() {
        assert_eq!(parse_line("[FLog::Network] Sending disconnect with reason: 1"), None);
    }

    #[test]
    fn lost_connection_without_code() {
        match parse_line("[FLog::Output] Lost connection with reason : Lost connection to the game server") {
            Some(LogEvent::Disconnected { code: None, reason }) => assert!(reason.contains("Lost connection")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn joined_marker() {
        assert_eq!(parse_line("[FLog::GameJoinLoadTime] Report game_join_loadtime: placeid:1"), Some(LogEvent::Joined));
        assert_eq!(parse_line("[FLog::Graphics] something unrelated"), None);
    }

    #[test]
    fn code_policy() {
        assert_eq!(code_action(Some(268), &[264], &[268]), CodeAction::Flag);
        assert_eq!(code_action(Some(264), &[264], &[268]), CodeAction::Stop);
        assert_eq!(code_action(Some(277), &[264], &[268]), CodeAction::Rejoin);
        assert_eq!(code_action(None, &[264], &[268]), CodeAction::Rejoin);
    }

    #[test]
    fn tail_handles_partial_lines_and_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("0.1_Player_ABC_last.log");
        let mut f = std::fs::File::create(&p).unwrap();
        write!(f, "line one\nline tw").unwrap();
        f.flush().unwrap();
        let mut t = LogTail::new(p.clone());
        assert_eq!(t.poll().unwrap(), vec!["line one"]);
        write!(f, "o\r\nline three\n").unwrap();
        f.flush().unwrap();
        assert_eq!(t.poll().unwrap(), vec!["line two", "line three"]);
        drop(f);
        std::fs::write(&p, "fresh\n").unwrap();
        assert_eq!(t.poll().unwrap(), vec!["fresh"]);
        assert_eq!(t.recent(2), vec!["line three", "fresh"]);
    }

    #[test]
    fn finds_new_player_logs_only() {
        let dir = tempfile::tempdir().unwrap();
        let since = SystemTime::now() - std::time::Duration::from_secs(5);
        std::fs::write(dir.path().join("0.1_20261204_Player_A_last.log"), "x").unwrap();
        std::fs::write(dir.path().join("0.1_20261204_Studio_A_last.log"), "x").unwrap();
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
        let mut claimed = HashSet::new();
        let found = find_new_player_logs(dir.path(), since, &claimed);
        assert_eq!(found.len(), 1);
        claimed.insert(found[0].clone());
        assert!(find_new_player_logs(dir.path(), since, &claimed).is_empty());
    }
}
