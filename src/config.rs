use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const ANSI: [[u8; 3]; 16] = [
    [0, 0, 0],
    [205, 49, 49],
    [13, 188, 121],
    [229, 229, 16],
    [36, 114, 200],
    [188, 63, 188],
    [17, 168, 205],
    [229, 229, 229],
    [102, 102, 102],
    [241, 76, 76],
    [35, 209, 139],
    [245, 245, 67],
    [59, 142, 234],
    [214, 112, 214],
    [41, 184, 219],
    [255, 255, 255],
];

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub font_size: f32,
    pub notifications: bool,
    pub compact_claude: bool,
    pub scrollback: usize,
    pub max_tabs: usize,
    pub shell: Vec<String>,
    pub foreground: [u8; 3],
    pub background: [u8; 3],
    pub cursor: [u8; 3],
    pub selection: [u8; 3],
    pub palette: [[u8; 3]; 16],
    pub font_path: Option<PathBuf>,
    pub bold_font_path: Option<PathBuf>,
    pub italic_font_path: Option<PathBuf>,
    pub fallback_fonts: Vec<PathBuf>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            font_size: 16.0,
            notifications: true,
            compact_claude: true,
            scrollback: 2000,
            max_tabs: 12,
            shell: crate::model::default_shell_command(),
            foreground: [220, 223, 230],
            background: [18, 20, 26],
            cursor: [240, 240, 245],
            selection: [55, 77, 110],
            palette: ANSI,
            font_path: None,
            bold_font_path: None,
            italic_font_path: None,
            fallback_fonts: Vec::new(),
        }
    }
}
impl Settings {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.font_size.is_finite() && (8.0..=40.0).contains(&self.font_size),
            "El tamaño de letra debe estar entre 8 y 40"
        );
        ensure!(
            self.scrollback <= 5000,
            "El historial admite hasta 5000 líneas por pestaña"
        );
        ensure!(
            (1..=12).contains(&self.max_tabs),
            "El límite debe estar entre 1 y 12 pestañas"
        );
        ensure!(
            !self.shell.is_empty() && !self.shell[0].trim().is_empty(),
            "El comando de consola no puede estar vacío"
        );
        ensure!(
            self.shell.len() <= 128
                && self
                    .shell
                    .iter()
                    .all(|s| s.len() <= 8192 && !s.contains('\0')),
            "Argumentos de consola inválidos"
        );
        ensure!(
            self.fallback_fonts.len() <= 8,
            "Se admiten hasta 8 fuentes alternativas"
        );
        Ok(())
    }
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let bytes = read_limited(path, 64 * 1024)?;
        let settings: Self =
            toml::from_str(std::str::from_utf8(&bytes)?).context("Archivo config.toml inválido")?;
        settings.validate()?;
        Ok(settings)
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        atomic_write(path, toml::to_string_pretty(self)?.as_bytes())
    }
}

pub fn profile_dir(override_dir: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(path) = override_dir {
        return Ok(if path.is_absolute() {
            path
        } else {
            std::env::current_dir()?.join(path)
        });
    }
    directories::BaseDirs::new()
        .map(|dirs| {
            let profile = dirs.config_dir().join("AstraTerm");
            let legacy = dirs.config_dir().join("AgentTerm");
            if !profile.exists() && legacy.exists() {
                legacy
            } else {
                profile
            }
        })
        .context("Could not find user config directory; use --config-dir")
}

pub fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = fs::File::open(path).with_context(|| format!("Read {}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "File too large: {}",
        path.display()
    );
    Ok(bytes)
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("Missing parent directory")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    #[cfg(not(unix))]
    fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path)
        .with_context(|| format!("Save {}", path.display()))?;
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_roundtrip_replaces_atomically_and_rejects_invalid_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut settings = Settings::default();
        settings.save(&path).unwrap();
        settings.font_size = 20.0;
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
        let saved = fs::read(&path).unwrap();
        settings.font_size = f32::NAN;
        assert!(settings.save(&path).is_err());
        assert_eq!(saved, fs::read(&path).unwrap());
        fs::write(&path, "unknown = true").unwrap();
        assert!(Settings::load(&path).is_err());
    }
}
