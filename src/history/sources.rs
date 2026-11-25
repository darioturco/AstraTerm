use super::{Agent, Conversation, Snapshot, add_model, clean, valid_id};
use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

const MAX_SESSIONS: usize = 1000;
const WINDOW: u64 = 256 * 1024;

#[derive(Clone)]
pub struct Roots {
    pub codex: PathBuf,
    pub claude: PathBuf,
    pub opencode: PathBuf,
}
impl Roots {
    pub fn discover() -> Self {
        let home = directories::BaseDirs::new()
            .map(|d| d.home_dir().to_owned())
            .unwrap_or_default();
        Self {
            codex: std::env::var_os("CODEX_HOME")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".codex")),
            claude: std::env::var_os("CLAUDE_CONFIG_DIR")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".claude")),
            opencode: std::env::var_os("XDG_DATA_HOME")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".local/share"))
                .join("opencode"),
        }
    }
}
#[derive(PartialEq, Eq)]
struct Fingerprint {
    size: u64,
    modified: Option<SystemTime>,
}
#[derive(Default)]
pub(super) struct Loader {
    files: HashMap<PathBuf, (Fingerprint, Option<Conversation>)>,
    last_good: HashMap<Agent, Vec<Conversation>>,
    issues: Vec<String>,
}
impl Loader {
    pub fn load(&mut self, roots: &Roots) -> Snapshot {
        self.issues.clear();
        let mut snapshot = Snapshot::default();
        for (agent, result) in [
            (Agent::Codex, self.codex(&roots.codex)),
            (Agent::OpenCode, self.opencode(&roots.opencode)),
            (Agent::Claude, self.claude(&roots.claude)),
        ] {
            match result {
                Ok(rows) => {
                    self.last_good.insert(agent, rows.clone());
                    snapshot.conversations.extend(rows);
                }
                Err(error) => {
                    let cached = self.last_good.get(&agent);
                    snapshot.warnings.push(format!(
                        "{}: {error:#}{}",
                        agent.label(),
                        if cached.is_some() {
                            " (mostrando ultima lectura valida)"
                        } else {
                            ""
                        }
                    ));
                    if let Some(rows) = cached {
                        snapshot.conversations.extend(rows.iter().cloned());
                    }
                }
            }
        }
        snapshot.warnings.append(&mut self.issues);
        snapshot.conversations.sort_by(|a, b| {
            b.updated_ms
                .cmp(&a.updated_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        let mut seen = HashSet::new();
        snapshot
            .conversations
            .retain(|c| seen.insert((c.agent, c.id.clone())));
        snapshot
    }
    fn codex(&mut self, root: &Path) -> Result<Vec<Conversation>> {
        let mut dbs = entries(root)?
            .into_iter()
            .filter_map(|path| {
                let name = path.file_name()?.to_str()?;
                let version = name
                    .strip_prefix("state_")?
                    .strip_suffix(".sqlite")?
                    .parse::<u32>()
                    .ok()?;
                Some((version, path))
            })
            .collect::<Vec<_>>();
        dbs.sort_by_key(|(version, _)| std::cmp::Reverse(*version));
        if let Some((_, path)) = dbs.first() {
            let db = read_db(path)?;
            let columns = columns(&db, "threads")?;
            let model = if columns.contains("model") {
                "model"
            } else {
                "NULL"
            };
            let name = if columns.contains("name") {
                "COALESCE(NULLIF(name,''),title)"
            } else {
                "title"
            };
            let updated = if columns.contains("updated_at_ms") {
                "COALESCE(updated_at_ms,updated_at*1000)"
            } else {
                "updated_at*1000"
            };
            let archived = if columns.contains("archived") {
                "archived"
            } else {
                "0"
            };
            let filter = if columns.contains("source") {
                "WHERE source NOT LIKE '%subagent%'"
            } else {
                ""
            };
            let query = format!(
                "SELECT id,{name},cwd,{model},{updated},{archived},rollout_path FROM threads {filter} ORDER BY {updated} DESC LIMIT {MAX_SESSIONS}"
            );
            let mut statement = db
                .prepare(&query)
                .context("Unsupported Codex history schema")?;
            let rows = statement.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, bool>(5)?,
                    row.get::<_, String>(6)?,
                ))
            })?;
            let mut result = Vec::new();
            for row in rows {
                let (id, title, cwd, model, updated_ms, archived, rollout) = row?;
                if !valid_id(&id) {
                    continue;
                }
                let mut models = Vec::new();
                if let Some(model) = model {
                    add_model(&mut models, &model);
                }
                if models.is_empty()
                    && let Ok(Some(record)) = self.file(Path::new(&rollout), Agent::Codex)
                {
                    models = record.models;
                }
                result.push(Conversation {
                    agent: Agent::Codex,
                    id,
                    title: clean(&title, 180),
                    cwd: nonempty_path(&cwd),
                    models,
                    updated_ms,
                    archived,
                });
            }
            return Ok(result);
        }
        self.json_files(&root.join("sessions"), Agent::Codex, 5)
    }
    fn claude(&mut self, root: &Path) -> Result<Vec<Conversation>> {
        self.json_files(&root.join("projects"), Agent::Claude, 2)
    }
    fn json_files(&mut self, root: &Path, agent: Agent, depth: usize) -> Result<Vec<Conversation>> {
        let mut paths = Vec::new();
        walk(root, depth, &mut paths)?;
        paths.retain(|path| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| !s.starts_with("agent-"))
        });
        paths
            .sort_by_key(|path| std::cmp::Reverse(path.metadata().and_then(|m| m.modified()).ok()));
        paths.truncate(MAX_SESSIONS);
        let retained: HashSet<_> = paths.iter().cloned().collect();
        self.files
            .retain(|path, _| !path.starts_with(root) || retained.contains(path));
        let mut rows = Vec::new();
        let mut unreadable = 0;
        for path in paths {
            match self.file(&path, agent) {
                Ok(Some(row)) => rows.push(row),
                Ok(None) => {}
                Err(_) => {
                    unreadable += 1;
                    if let Some((_, Some(previous))) = self.files.get(&path) {
                        rows.push(previous.clone());
                    }
                }
            }
        }
        if rows.is_empty() && unreadable > 0 {
            anyhow::bail!("Could not read {unreadable} conversation files");
        }
        if unreadable > 0 {
            self.issues.push(format!("{}: {unreadable} archivos no se pudieron actualizar; se conservan los registros anteriores disponibles", agent.label()));
        }
        Ok(rows)
    }
    fn file(&mut self, path: &Path, agent: Agent) -> Result<Option<Conversation>> {
        let metadata = path.metadata()?;
        let fingerprint = Fingerprint {
            size: metadata.len(),
            modified: metadata.modified().ok(),
        };
        if let Some((previous, row)) = self.files.get(path)
            && previous == &fingerprint
        {
            return Ok(row.clone());
        }
        let row = parse_file(path, agent, &metadata)?;
        // A file being rewritten may temporarily contain no complete messages.
        // Do not replace a valid cache entry with that intermediate state.
        if row.is_none() && self.files.get(path).is_some_and(|(_, row)| row.is_some()) {
            anyhow::bail!("Conversation has no complete records yet");
        }
        self.files
            .insert(path.to_owned(), (fingerprint, row.clone()));
        Ok(row)
    }
    fn opencode(&mut self, root: &Path) -> Result<Vec<Conversation>> {
        let override_db = std::env::var_os("OPENCODE_DB")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let path = match override_db {
            Some(p) if p.is_absolute() => p,
            Some(p) => root.join(p),
            None => root.join("opencode.db"),
        };
        if !path.exists() {
            return self.opencode_legacy(root);
        }
        let db = read_db(&path)?;
        let fields = columns(&db, "session")?;
        let model = if fields.contains("model") {
            "model"
        } else {
            "NULL"
        };
        let archived = if fields.contains("time_archived") {
            "time_archived IS NOT NULL AND time_archived > 0"
        } else {
            "0"
        };
        let filter = if fields.contains("parent_id") {
            "WHERE parent_id IS NULL"
        } else {
            ""
        };
        let query = format!(
            "SELECT id,title,directory,time_updated,{archived},{model} FROM session {filter} ORDER BY time_updated DESC LIMIT {MAX_SESSIONS}"
        );
        let mut statement = db
            .prepare(&query)
            .context("Unsupported OpenCode history schema")?;
        let rows = statement.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, bool>(4)?,
                r.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut result = Vec::new();
        let mut messages=db.prepare("SELECT data FROM message WHERE session_id=?1 AND length(data)<262144 ORDER BY time_created DESC LIMIT 128").ok();
        for row in rows {
            let (id, title, cwd, updated_ms, archived, model) = row?;
            if !valid_id(&id) {
                continue;
            }
            let mut models = Vec::new();
            if let Some(model) = model {
                model_value(
                    &mut models,
                    &serde_json::from_str::<Value>(&model).unwrap_or(Value::String(model)),
                );
            }
            if let Some(statement) = &mut messages {
                let data = statement.query_map([&id], |r| r.get::<_, String>(0))?;
                let mut observed = Vec::new();
                for json in data.flatten() {
                    if let Ok(value) = serde_json::from_str::<Value>(&json)
                        && value["role"] == "assistant"
                    {
                        observed.push(value);
                    }
                }
                for value in observed.into_iter().rev() {
                    message_model(&mut models, &value);
                }
            }
            result.push(Conversation {
                agent: Agent::OpenCode,
                id,
                title: clean(&title, 180),
                cwd: nonempty_path(&cwd),
                models,
                updated_ms,
                archived,
            });
        }
        Ok(result)
    }
    fn opencode_legacy(&mut self, root: &Path) -> Result<Vec<Conversation>> {
        let mut paths = Vec::new();
        walk_json(&root.join("storage/session"), 3, &mut paths)?;
        paths.truncate(MAX_SESSIONS);
        let mut result = Vec::new();
        for path in paths {
            let Ok(bytes) = crate::config::read_limited(&path, 1024 * 1024) else {
                continue;
            };
            let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            let Some(id) = v["id"].as_str().filter(|s| valid_id(s)) else {
                continue;
            };
            if v["parentID"].is_string() {
                continue;
            }
            let mut models = Vec::new();
            model_value(&mut models, &v["model"]);
            let message_dir = root.join("storage/message").join(id);
            let mut messages = entries(&message_dir)?;
            messages.sort();
            for path in messages
                .into_iter()
                .rev()
                .take(128)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                if let Ok(bytes) = crate::config::read_limited(&path, 256 * 1024)
                    && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
                {
                    message_model(&mut models, &value);
                }
            }
            result.push(Conversation {
                agent: Agent::OpenCode,
                id: id.into(),
                title: clean(v["title"].as_str().unwrap_or("OpenCode conversation"), 180),
                cwd: v["directory"].as_str().and_then(nonempty_path),
                models,
                updated_ms: v["time"]["updated"].as_i64().unwrap_or(0),
                archived: v["time"]["archived"].is_number(),
            });
        }
        Ok(result)
    }
}

fn read_db(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(std::time::Duration::from_millis(250))?;
    db.pragma_update(None, "query_only", true)?;
    Ok(db)
}
fn columns(db: &Connection, table: &str) -> Result<HashSet<String>> {
    Ok(db
        .prepare(&format!("PRAGMA table_info({table})"))?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<_>>()?)
}
fn entries(root: &Path) -> Result<Vec<PathBuf>> {
    match fs::read_dir(root) {
        Ok(entries) => Ok(entries.filter_map(|e| e.ok().map(|e| e.path())).collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}
fn walk(root: &Path, depth: usize, paths: &mut Vec<PathBuf>) -> Result<()> {
    walk_ext(root, depth, "jsonl", paths)
}
fn walk_json(root: &Path, depth: usize, paths: &mut Vec<PathBuf>) -> Result<()> {
    walk_ext(root, depth, "json", paths)
}
fn walk_ext(root: &Path, depth: usize, ext: &str, paths: &mut Vec<PathBuf>) -> Result<()> {
    if depth == 0 || paths.len() >= 10000 {
        return Ok(());
    }
    for path in entries(root)? {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_symlink() {
            continue;
        }
        if meta.is_dir() {
            walk_ext(&path, depth - 1, ext, paths)?;
        } else if path.extension().is_some_and(|e| e == ext) {
            paths.push(path);
        }
        if paths.len() >= 10000 {
            break;
        }
    }
    Ok(())
}
fn nonempty_path(text: &str) -> Option<PathBuf> {
    if text.is_empty() || text.contains('\0') {
        None
    } else {
        Some(text.into())
    }
}
fn timestamp(text: &str) -> Option<i64> {
    time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(|t| (t.unix_timestamp_nanos() / 1_000_000) as i64)
}
fn model_value(models: &mut Vec<String>, value: &Value) {
    if let Some(model) = value.as_str() {
        add_model(models, model);
        return;
    }
    let model = value["modelID"].as_str().or_else(|| value["id"].as_str());
    if let Some(model) = model {
        let provider = value["providerID"].as_str().unwrap_or("");
        add_model(
            models,
            &if provider.is_empty() {
                model.to_owned()
            } else {
                format!("{provider}/{model}")
            },
        );
    }
}
fn message_model(models: &mut Vec<String>, value: &Value) {
    if value["modelID"].is_string() {
        model_value(models, value);
    } else {
        model_value(models, &value["model"]);
    }
}
fn user_text(value: &Value) -> Option<String> {
    let content = &value["message"]["content"];
    let text = content
        .as_str()
        .or_else(|| content.as_array()?.iter().find(|p| p["type"] == "text")?["text"].as_str())?;
    let title = clean(text, 180);
    if title.is_empty() || title.starts_with('<') {
        None
    } else {
        Some(title)
    }
}
fn parse_file(path: &Path, agent: Agent, metadata: &fs::Metadata) -> Result<Option<Conversation>> {
    let fallback = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let mut row = Conversation {
        agent,
        id: if agent == Agent::Claude {
            fallback.into()
        } else {
            String::new()
        },
        title: String::new(),
        cwd: None,
        models: Vec::new(),
        updated_ms: metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|t| t.as_millis().min(i64::MAX as u128) as i64)
            .unwrap_or(0),
        archived: false,
    };
    let mut saw_message = false;
    let mut title_rank = 0;
    for offset in if metadata.len() > WINDOW {
        vec![0, metadata.len().saturating_sub(WINDOW).max(WINDOW)]
    } else {
        vec![0]
    } {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut reader = BufReader::new(file.take(WINDOW));
        let mut line = Vec::new();
        if offset > 0 {
            reader.read_until(b'\n', &mut line)?;
            line.clear();
        }
        while reader.read_until(b'\n', &mut line)? > 0 {
            if let Ok(value) = serde_json::from_slice::<Value>(&line) {
                let kind = value["type"].as_str().unwrap_or("");
                if agent == Agent::Claude {
                    if value["isSidechain"] == true {
                        line.clear();
                        continue;
                    }
                    if let Some(id) = value["sessionId"].as_str().filter(|s| valid_id(s)) {
                        row.id = id.into();
                    }
                    if let Some(cwd) = value["cwd"].as_str().and_then(nonempty_path) {
                        row.cwd = Some(cwd);
                    }
                    let named = match kind {
                        "custom-title" => Some((4, &value["customTitle"])),
                        "ai-title" => Some((3, &value["aiTitle"])),
                        "summary" => Some((2, &value["summary"])),
                        _ => None,
                    };
                    if let Some((rank, title)) = named
                        && rank >= title_rank
                        && let Some(title) = title.as_str()
                    {
                        row.title = clean(title, 180);
                        title_rank = rank;
                    }
                    if kind == "user" && value["isMeta"] != true {
                        saw_message = true;
                        if title_rank == 0
                            && let Some(title) = user_text(&value)
                        {
                            row.title = title;
                            title_rank = 1;
                        }
                    }
                    if kind == "assistant" {
                        saw_message = true;
                        model_value(&mut row.models, &value["message"]["model"]);
                    }
                } else {
                    let payload = &value["payload"];
                    match kind {
                        "session_meta" => {
                            if let Some(id) = payload["id"]
                                .as_str()
                                .or_else(|| payload["session_id"].as_str())
                            {
                                row.id = id.into();
                            }
                            row.cwd = payload["cwd"].as_str().and_then(nonempty_path);
                        }
                        "turn_context" => {
                            model_value(&mut row.models, &payload["model"]);
                            saw_message = true;
                        }
                        "event_msg" if payload["type"] == "user_message" => {
                            saw_message = true;
                            if row.title.is_empty() {
                                row.title = clean(payload["message"].as_str().unwrap_or(""), 180);
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(t) = value["timestamp"].as_str().and_then(timestamp) {
                    row.updated_ms = row.updated_ms.max(t);
                }
            }
            line.clear();
        }
    }
    if !valid_id(&row.id) || !saw_message {
        return Ok(None);
    }
    if row.title.is_empty() {
        row.title = format!(
            "{} {}",
            row.agent.label(),
            row.id.chars().take(12).collect::<String>()
        );
    }
    Ok(Some(row))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn claude_large_transcript_tracks_title_models_and_cache_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chat-123.jsonl");
        let mut file = File::create(&path).unwrap();
        writeln!(file, "{}", serde_json::json!({"type":"user","sessionId":"chat-123","cwd":dir.path(),"message":{"content":"First question"}})).unwrap();
        writeln!(
            file,
            "{}",
            serde_json::json!({"type":"assistant","message":{"model":"model-a"}})
        )
        .unwrap();
        // Oversized tool output between the bounded head/tail windows.
        writeln!(
            file,
            "{}",
            serde_json::json!({"type":"progress","data":"x".repeat(WINDOW as usize * 3)})
        )
        .unwrap();
        writeln!(
            file,
            "{}",
            serde_json::json!({"type":"custom-title","customTitle":"Named chat"})
        )
        .unwrap();
        writeln!(
            file,
            "{}",
            serde_json::json!({"type":"assistant","message":{"model":"model-b"}})
        )
        .unwrap();
        write!(file, "{{\"type\":").unwrap();
        drop(file);
        let mut loader = Loader::default();
        let row = loader.file(&path, Agent::Claude).unwrap().unwrap();
        assert_eq!(row.title, "Named chat");
        assert_eq!(row.models, ["model-a", "model-b"]);
        assert_eq!(row.cwd.as_deref(), Some(dir.path()));
        assert_eq!(loader.file(&path, Agent::Claude).unwrap(), Some(row));
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "null}}").unwrap();
        writeln!(
            file,
            "{}",
            serde_json::json!({"type":"assistant","message":{"model":"model-c"}})
        )
        .unwrap();
        drop(file);
        assert_eq!(
            loader
                .file(&path, Agent::Claude)
                .unwrap()
                .unwrap()
                .models
                .last()
                .unwrap(),
            "model-c"
        );
    }

    #[test]
    fn codex_older_schema_falls_back_to_rollout_model_and_excludes_subagents() {
        let dir = tempfile::tempdir().unwrap();
        let rollout = dir.path().join("rollout.jsonl");
        fs::write(&rollout, "{\"type\":\"session_meta\",\"payload\":{\"id\":\"chat-1\"}}\n{\"type\":\"turn_context\",\"payload\":{\"model\":\"recorded-model\"}}\n").unwrap();
        let path = dir.path().join("state_1.sqlite");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE threads(id TEXT,title TEXT,cwd TEXT,updated_at INTEGER,source TEXT,rollout_path TEXT);").unwrap();
        for (id, source) in [("chat-1", "cli"), ("child-1", "subagent")] {
            db.execute(
                "INSERT INTO threads VALUES(?1,'Chat',?2,123,?3,?4)",
                rusqlite::params![id, dir.path().to_str(), source, rollout.to_str()],
            )
            .unwrap();
        }
        drop(db);
        let rows = Loader::default().codex(dir.path()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].models, ["recorded-model"]);
        assert_eq!(rows[0].updated_ms, 123000);
        assert!(
            read_db(&path)
                .unwrap()
                .execute("DELETE FROM threads", [])
                .is_err()
        );
    }

    #[test]
    fn opencode_records_actual_assistant_models_and_excludes_child_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let db = Connection::open(dir.path().join("opencode.db")).unwrap();
        db.execute_batch("CREATE TABLE session(id TEXT,title TEXT,directory TEXT,time_updated INTEGER,time_archived INTEGER,parent_id TEXT,model TEXT);
            CREATE TABLE message(session_id TEXT,time_created INTEGER,data TEXT);
            INSERT INTO session VALUES('ses_1','Chat','/',123,0,NULL,NULL);
            INSERT INTO session VALUES('ses_child','Child','/',124,NULL,'ses_1',NULL);
            INSERT INTO message VALUES('ses_1',1,'{\"role\":\"assistant\",\"providerID\":\"provider\",\"modelID\":\"actual-model\"}');").unwrap();
        drop(db);
        let rows = Loader::default().opencode(dir.path()).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].archived);
        assert_eq!(rows[0].models, ["provider/actual-model"]);
    }

    #[test]
    fn transient_database_failure_preserves_history_then_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state_5.sqlite");
        let create = || {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE threads(id TEXT,title TEXT,cwd TEXT,updated_at INTEGER,rollout_path TEXT); INSERT INTO threads VALUES('chat-1','Chat','/',1,'missing');").unwrap();
        };
        create();
        let roots = Roots {
            codex: dir.path().into(),
            claude: dir.path().join("missing"),
            opencode: dir.path().join("missing"),
        };
        let mut loader = Loader::default();
        let original = loader.load(&roots).conversations;
        assert_eq!(original.len(), 1);
        fs::write(&path, b"broken sqlite").unwrap();
        let failed = loader.load(&roots);
        assert_eq!(failed.conversations, original);
        assert_eq!(failed.warnings.len(), 1);
        fs::remove_file(&path).unwrap();
        create();
        let db = Connection::open(&path).unwrap();
        db.execute("DELETE FROM threads", []).unwrap();
        drop(db);
        let recovered = loader.load(&roots);
        assert!(recovered.warnings.is_empty());
        assert!(recovered.conversations.is_empty());
    }

    #[test]
    fn temporarily_incomplete_jsonl_keeps_cached_entry_and_warns() {
        let dir = tempfile::tempdir().unwrap();
        let projects = dir.path().join("projects/demo");
        fs::create_dir_all(&projects).unwrap();
        let path = projects.join("chat-1.jsonl");
        fs::write(
            &path,
            "{\"type\":\"user\",\"sessionId\":\"chat-1\",\"message\":{\"content\":\"Hello\"}}\n",
        )
        .unwrap();
        let mut loader = Loader::default();
        let first = loader.claude(dir.path()).unwrap();
        assert_eq!(first.len(), 1);
        fs::write(&path, "{\"type\":").unwrap();
        assert_eq!(loader.claude(dir.path()).unwrap(), first);
        assert_eq!(loader.issues.len(), 1);
        fs::remove_file(&path).unwrap();
        assert!(loader.claude(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn broken_provider_does_not_hide_other_histories() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("state_5.sqlite"), b"invalid sqlite").unwrap();
        let roots = Roots {
            codex: dir.path().into(),
            claude: dir.path().join("missing"),
            opencode: dir.path().join("missing"),
        };
        let snapshot = Loader::default().load(&roots);
        assert_eq!(snapshot.warnings.len(), 1);
        assert!(snapshot.warnings[0].starts_with("Codex:"));
    }

    #[test]
    #[ignore = "Reads local history metadata; opt in explicitly"]
    fn local_history_metadata_smoke() {
        let mut loader = Loader::default();
        let roots = Roots::discover();
        for pass in 1..=2 {
            let start = std::time::Instant::now();
            let snapshot = loader.load(&roots);
            assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
            for agent in [Agent::Codex, Agent::Claude, Agent::OpenCode] {
                let rows: Vec<_> = snapshot
                    .conversations
                    .iter()
                    .filter(|c| c.agent == agent)
                    .collect();
                println!(
                    "{}: {} conversations, {} with recorded model",
                    agent.label(),
                    rows.len(),
                    rows.iter().filter(|c| !c.models.is_empty()).count()
                );
            }
            println!("Pass {pass}: {:?}", start.elapsed());
        }
    }
}
