use portable_pty::CommandBuilder;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TabSpec {
    pub title: String,
    #[serde(default)]
    pub custom_title: bool,
    pub cwd: PathBuf,
    pub command: Vec<String>,
}

pub fn default_shell() -> String {
    #[cfg(windows)]
    {
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into())
    }
    #[cfg(not(windows))]
    {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into())
    }
}

/// Resolve the Windows npm shims used by Codex/OpenCode consistently for
/// both fresh conversations and resume. Arguments are fixed CLI flags and IDs.
pub fn agent_command(program: &str, args: Vec<String>) -> Vec<String> {
    #[cfg(windows)]
    if matches!(program, "codex" | "opencode") {
        return [default_shell(), "/D".into(), "/C".into(), program.into()]
            .into_iter()
            .chain(args)
            .collect();
    }
    std::iter::once(program.to_owned()).chain(args).collect()
}

impl TabSpec {
    pub fn for_session(&self) -> Self {
        let mut saved = self.clone();
        // Credential flags must not write their values to the session file.
        if self.command.iter().any(|arg| {
            let flag = arg.split('=').next().unwrap_or("").to_ascii_lowercase();
            flag.starts_with('-')
                && [
                    "password",
                    "token",
                    "secret",
                    "api-key",
                    "api_key",
                    "authorization",
                ]
                .iter()
                .any(|name| flag.contains(name))
        }) {
            saved.command.clear();
        }
        saved
    }
    pub fn new(cwd: PathBuf, mut command: Vec<String>) -> Self {
        if command.is_empty() {
            command.push(default_shell());
        }
        let title = std::path::Path::new(&command[0])
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        Self {
            title,
            custom_title: false,
            cwd,
            command,
        }
    }

    pub fn builder(&self) -> anyhow::Result<CommandBuilder> {
        anyhow::ensure!(
            self.cwd.is_dir(),
            "Directory does not exist: {}",
            self.cwd.display()
        );
        let program = self
            .command
            .first()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Empty command"))?;
        let mut builder = CommandBuilder::new(program);
        builder.args(&self.command[1..]);
        builder.cwd(&self.cwd);
        Ok(builder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_arguments_are_not_interpreted_as_shell_code() {
        let spec = TabSpec::new(
            std::env::current_dir().unwrap(),
            vec!["shell".into(), "path with spaces; $(not-a-command)".into()],
        );
        let builder = spec.builder().unwrap();
        assert_eq!(builder.get_argv().len(), 2);
        assert_eq!(builder.get_argv()[1], "path with spaces; $(not-a-command)");
    }
}
