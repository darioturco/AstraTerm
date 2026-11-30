use crate::{
    config::{atomic_write, read_limited},
    model::TabSpec,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub version: u32,
    pub active: usize,
    pub tabs: Vec<TabSpec>,
    #[serde(default)]
    pub layout: Layout,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layout {
    pub history_open: bool,
    pub history_width: u16,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            history_open: false,
            history_width: 300,
        }
    }
}
impl Session {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1,
            "Unsupported session version {}",
            self.version
        );
        ensure!(self.tabs.len() <= 12, "Session exceeds 12 tabs");
        ensure!(
            (230..=550).contains(&self.layout.history_width),
            "Invalid history panel width"
        );
        ensure!(
            self.active < self.tabs.len() || self.tabs.is_empty() && self.active == 0,
            "Invalid active tab"
        );
        for tab in &self.tabs {
            ensure!(
                tab.title.chars().count() <= 120 && !tab.title.chars().any(char::is_control),
                "Invalid tab title"
            );
            ensure!(
                tab.command.len() <= 128
                    && tab
                        .command
                        .iter()
                        .all(|s| s.len() <= 8192 && !s.contains('\0')),
                "Invalid command arguments"
            );
            ensure!(!tab.cwd.as_os_str().is_empty(), "Empty working directory");
        }
        Ok(())
    }
}

pub struct Store {
    path: PathBuf,
    _lock: File,
    pub blocked: bool,
}
impl Store {
    pub fn acquire(profile: &Path) -> Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(profile)?;
        }
        #[cfg(not(unix))]
        fs::create_dir_all(profile)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(profile.join("session.lock"))?;
        lock.try_lock().context(
            "Otra ventana de AstraTerm usa este perfil; esta ventana no guardará la disposición",
        )?;
        Ok(Self {
            path: profile.join("session.toml"),
            _lock: lock,
            blocked: false,
        })
    }
    pub fn load(&mut self) -> Result<Option<Session>> {
        if !self.path.exists() {
            return Ok(None);
        }
        let result = (|| {
            let bytes = read_limited(&self.path, 1024 * 1024)?;
            let session: Session = toml::from_str(std::str::from_utf8(&bytes)?)?;
            session.validate()?;
            Ok(Some(session))
        })();
        if result.is_err() {
            self.blocked = true;
        }
        result
    }
    pub fn save(&self, session: &Session) -> Result<()> {
        ensure!(
            !self.blocked,
            "Unreadable saved session preserved; explicitly replace it to enable saving"
        );
        session.validate()?;
        atomic_write(&self.path, toml::to_string_pretty(session)?.as_bytes())
    }
    pub fn replace_unreadable(&mut self, session: &Session) -> Result<()> {
        session.validate()?;
        atomic_write(&self.path, toml::to_string_pretty(session)?.as_bytes())?;
        self.blocked = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Session {
        Session {
            version: 1,
            active: 0,
            layout: Layout::default(),
            tabs: vec![TabSpec::new(
                std::env::current_dir().unwrap(),
                vec!["does-not-exist".into(), "argument with spaces".into()],
            )],
        }
    }
    #[test]
    fn older_sessions_use_default_layout_and_new_layout_roundtrips() {
        let old: Session = toml::from_str("version = 1\nactive = 0\ntabs = []\n").unwrap();
        assert_eq!(old.layout, Layout::default());
        old.validate().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::acquire(dir.path()).unwrap();
        let mut session = sample();
        session.layout = Layout {
            history_open: false,
            history_width: 410,
        };
        store.save(&session).unwrap();
        assert_eq!(store.load().unwrap(), Some(session.clone()));
        session.layout.history_width = 0;
        assert!(store.save(&session).is_err());
    }

    #[test]
    fn session_roundtrips_without_spawning_and_locks_profile() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::acquire(dir.path()).unwrap();
        assert!(Store::acquire(dir.path()).is_err());
        store.save(&sample()).unwrap();
        assert_eq!(store.load().unwrap().unwrap(), sample());
        drop(store);
        assert!(Store::acquire(dir.path()).is_ok());
    }
    #[test]
    fn malformed_or_future_sessions_are_preserved_until_explicit_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::acquire(dir.path()).unwrap();
        fs::write(&store.path, "version = 999").unwrap();
        let original = fs::read(&store.path).unwrap();
        assert!(store.load().is_err());
        assert!(store.save(&sample()).is_err());
        assert_eq!(fs::read(&store.path).unwrap(), original);
        store.replace_unreadable(&sample()).unwrap();
        assert_eq!(store.load().unwrap(), Some(sample()));
    }
    #[test]
    fn credentials_are_omitted_from_persisted_commands() {
        let spec = TabSpec::new(
            std::env::current_dir().unwrap(),
            vec!["agent".into(), "--api-key=value".into()],
        );
        assert!(spec.for_session().command.is_empty());
        assert_eq!(spec.command.len(), 2);
    }
}
