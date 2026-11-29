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

/// Prefer the user's Git Bash startup files on Windows. Keep cmd separate:
/// npm's Windows shims still need it when Git Bash is unavailable.
pub fn default_shell_command() -> Vec<String> {
    #[cfg(windows)]
    for base in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(base) {
            for suffix in ["Git/bin/bash.exe", "Programs/Git/bin/bash.exe"] {
                let path = PathBuf::from(&base).join(suffix);
                if path.is_file() {
                    return vec![
                        path.to_string_lossy().into_owned(),
                        "--login".into(),
                        "-i".into(),
                    ];
                }
            }
        }
    }
    vec![default_shell()]
}

#[cfg(windows)]
fn is_git_bash(program: &str) -> bool {
    let path = std::path::Path::new(program);
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("bash.exe"))
        && path
            .ancestors()
            .skip(2)
            .take(2)
            .any(|root| root.join("cmd/git.exe").is_file())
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
    pub fn builder_with_shell(&self, shell: &[String]) -> anyhow::Result<CommandBuilder> {
        let builder = self.builder()?;
        #[cfg(windows)]
        if shell.first().is_some_and(|program| is_git_bash(program)) {
            let mut builder = if is_git_bash(&self.command[0]) {
                builder
            } else {
                // A fixed script and positional arguments preserve literal IDs,
                // spaces and metacharacters without interpolating shell code.
                let mut builder = CommandBuilder::new(&shell[0]);
                let cmd = std::path::Path::new(&self.command[0])
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("cmd.exe"));
                let npm_shim = self.command.len() >= 4
                    && self.command[1].eq_ignore_ascii_case("/D")
                    && self.command[2].eq_ignore_ascii_case("/C")
                    && matches!(self.command[3].as_str(), "codex" | "opencode")
                    && cmd;
                // Explicit CMD commands must retain /C and /D as Windows flags.
                let script = if cmd && !npm_shim {
                    "MSYS2_ARG_CONV_EXCL='*' exec \"$@\""
                } else {
                    "exec \"$@\""
                };
                builder.args(["--login", "-c", script, "astraterm"]);
                builder.args(if npm_shim {
                    &self.command[3..]
                } else {
                    &self.command
                });
                builder.cwd(&self.cwd);
                builder
            };
            builder.env("CHERE_INVOKING", "1");
            if builder.get_env("MSYSTEM").is_none() {
                builder.env("MSYSTEM", "MINGW64");
            }
            return Ok(builder);
        }
        #[cfg(not(windows))]
        let _ = shell;
        Ok(builder)
    }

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
            "La carpeta no existe: {}",
            self.cwd.display()
        );
        let program = self
            .command
            .first()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Comando vacío"))?;
        let path = std::path::Path::new(program);
        anyhow::ensure!(
            !path.is_absolute() || path.is_file(),
            "El programa no existe: {program}"
        );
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
    #[cfg(windows)]
    fn git_bash_login_preserves_cwd_literal_arguments_and_profile_environment() {
        let shell = default_shell_command();
        if !is_git_bash(&shell[0]) {
            return;
        }
        let dir = tempfile::Builder::new()
            .prefix("astraterm login space ")
            .tempdir()
            .unwrap();
        std::fs::write(
            dir.path().join(".bash_profile"),
            "export ASTRATERM_LOGIN_PROBE=ready\n",
        )
        .unwrap();
        let literal = "a b; $(echo INJECTED) & %PATH%";
        let script = "import os,sys; from pathlib import Path; print('LOGIN:'+os.environ.get('ASTRATERM_LOGIN_PROBE','missing')); print('ARG:'+str(sys.argv[1]=='a b; $(echo INJECTED) & %PATH%')); print('CWD:'+str(Path.cwd()==Path(sys.argv[2])))";
        let spec = TabSpec::new(
            dir.path().into(),
            vec![
                "python".into(),
                "-c".into(),
                script.into(),
                literal.into(),
                dir.path().display().to_string(),
            ],
        );
        let mut command = spec.builder_with_shell(&shell).unwrap();
        command.env("HOME", dir.path());
        command.env_remove("ASTRATERM_LOGIN_PROBE");
        let mut terminal =
            crate::terminal::Terminal::spawn_sized(command, 100, 24, 180, || {}).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            terminal.poll();
            let output = terminal.parser.screen().contents();
            if ["LOGIN:ready", "ARG:True", "CWD:True"]
                .iter()
                .all(|probe| output.contains(probe))
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Login environment/arguments failed: {output}"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let npm = TabSpec::new(
            dir.path().into(),
            agent_command("codex", vec!["resume".into(), "session-id".into()]),
        );
        let command = npm.builder_with_shell(&shell).unwrap();
        assert_eq!(command.get_argv()[5..], ["codex", "resume", "session-id"]);
        let cmd = TabSpec::new(
            dir.path().into(),
            vec![
                default_shell(),
                "/D".into(),
                "/C".into(),
                "if \"%ASTRATERM_LOGIN_PROBE%\"==\"ready\" echo CMD_LOGIN_OK".into(),
            ],
        );
        let mut command = cmd.builder_with_shell(&shell).unwrap();
        command.env("HOME", dir.path());
        let mut terminal =
            crate::terminal::Terminal::spawn_sized(command, 100, 24, 180, || {}).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            terminal.poll();
            let output = terminal.parser.screen().contents();
            if output.contains("CMD_LOGIN_OK") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Explicit CMD flags/environment failed: {output}"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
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
