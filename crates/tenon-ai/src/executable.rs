use std::{
    env,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use crate::process::ManagedProcess;

const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_PROBE_OUTPUT: u64 = 64 * 1024;

/// 在 PATH 与 npm 全局目录中查找；`configured` 是用户手动指定的路径，优先使用。
pub fn find(name: &str, configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = configured {
        return path.is_file().then(|| path.to_owned());
    }
    let mut directories: Vec<PathBuf> = env::var_os("PATH")
        .map(|path| env::split_paths(&path).collect())
        .unwrap_or_default();
    if let Some(data) = env::var_os("APPDATA") {
        directories.push(PathBuf::from(data).join("npm"));
    }
    find_in(name, &directories)
}

fn find_in(name: &str, directories: &[PathBuf]) -> Option<PathBuf> {
    // npm 同时安装无扩展名的 shell 脚本，Windows 无法直接运行它。
    let extensions: &[&str] = if cfg!(windows) {
        &["exe", "cmd"]
    } else {
        &[""]
    };
    directories
        .iter()
        // 相对的 PATH 条目会让当前目录中的同名文件被执行。
        .filter(|directory| directory.is_absolute())
        .flat_map(|directory| {
            extensions
                .iter()
                .map(move |extension| directory.join(name).with_extension(extension))
        })
        .find(|path| path.is_file())
}

pub(crate) struct Probe {
    pub succeeded: bool,
    pub output: String,
}

/// 运行只输出少量信息后退出的命令；超时返回 `None`。
pub(crate) fn probe(
    executable: &Path,
    arguments: impl IntoIterator<Item = &'static str>,
    environment: impl IntoIterator<Item = (String, String)>,
) -> Option<Probe> {
    let mut process = ManagedProcess::spawn(
        Command::new(executable)
            .args(arguments)
            .envs(environment)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null()),
    )
    .ok()?;
    if !process.wait(PROBE_TIMEOUT) {
        return None;
    }
    let child = process.child_mut();
    let succeeded = child.wait().ok()?.success();
    let mut output = Vec::new();
    child
        .stdout
        .take()?
        .take(MAX_PROBE_OUTPUT)
        .read_to_end(&mut output)
        .ok()?;
    Some(Probe {
        succeeded,
        output: String::from_utf8_lossy(&output).trim().to_owned(),
    })
}

/// 从 `codex-cli 0.180.0` 之类的输出中取出版本号。
pub(crate) fn parse_version(output: &str) -> Option<(u32, u32, u32)> {
    output.split_whitespace().find_map(|word| {
        let word = word.trim_start_matches('v');
        let core = word.split(['-', '+']).next()?;
        let mut parts = core.split('.').map(|part| part.parse().ok());
        let version = (parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn parses_versions() {
        assert_eq!(parse_version("codex-cli 0.180.0"), Some((0, 180, 0)));
        assert_eq!(parse_version("v1.2.3-beta.1 (x)"), Some((1, 2, 3)));
        assert_eq!(parse_version("unknown 1.2"), None);
    }

    #[test]
    fn finds_only_runnable_files_in_absolute_directories() {
        let directory = tempfile::tempdir().unwrap();
        let directories = [PathBuf::from("."), directory.path().to_owned()];
        fs::write(directory.path().join("agent.txt"), "").unwrap();
        assert_eq!(find_in("agent", &directories), None);
        let name = if cfg!(windows) { "agent.cmd" } else { "agent" };
        fs::write(directory.path().join(name), "").unwrap();
        assert_eq!(
            find_in("agent", &directories),
            Some(directory.path().join(name))
        );
    }

    #[cfg(windows)]
    #[test]
    fn probes_report_exit_status_and_output() {
        let result = probe(Path::new("cmd.exe"), ["/d", "/c", "echo 1.2.3& exit 3"], []).unwrap();
        assert!(!result.succeeded);
        assert_eq!(result.output, "1.2.3");
    }
}
