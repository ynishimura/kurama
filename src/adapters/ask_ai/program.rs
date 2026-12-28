//! An AI that is a program: it reads the prompt on stdin and prints the answer. It runs in an empty directory with few variables, in a process group that ends with it, and neither its output nor its time is without a limit.

use std::path::Path;
use std::process::Stdio;

use rustix::process::{Pid, Signal, kill_process_group};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::domain::types::limits::ASK;

/// What the program gets of the environment: enough to find itself, its sign-in
/// and a proxy, whose URL can have a password. No other one is a credential.
const ENVIRONMENT: [&str; 16] = [
    "PATH",
    "HOME",
    "USER",
    "LANG",
    "TERM",
    "TMPDIR",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
];

/// What `program` prints for `prompt`, or the last line of what it failed with.
pub async fn ask(program: &Path, arguments: &[&str], prompt: &str) -> Result<String, String> {
    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    let variables = ENVIRONMENT.iter();
    let variables = variables.filter_map(|name| Some((name, std::env::var_os(name)?)));
    let mut child = Command::new(program)
        .args(arguments)
        .env_clear()
        .envs(variables)
        .current_dir(directory.path())
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let mut group = Group(child.id().and_then(|id| Pid::from_raw(id as i32)));
    let mut stdin = child.stdin.take().expect("piped");
    let stdout = child.stdout.take().expect("piped");
    let stderr = child.stderr.take().expect("piped");
    let (_, status, said, complained) = tokio::join!(
        // Beside the others: one that answers early does not read all of it.
        async move {
            let _ = stdin.write_all(prompt.as_bytes()).await;
        },
        async {
            let status = child.wait().await;
            // What it started and left behind has the pipes open.
            group.end();
            status
        },
        read_end(stdout),
        read_end(stderr),
    );
    let (said, is_cut) = said;
    let status = status.map_err(|error| error.to_string())?;
    if !status.success() {
        let last = |text: &str| {
            let line = text.lines().rfind(|line| !line.trim().is_empty());
            line.map(|line| line.trim().to_owned())
        };
        return Err(last(&complained.0)
            .or_else(|| last(&said))
            .unwrap_or_else(|| status.to_string()));
    }
    match is_cut {
        true => Err(format!(
            "the answer has more than {} bytes",
            ASK.answer_bytes
        )),
        false => Ok(said),
    }
}

/// The program and what it started. They end with it, or once nobody waits.
struct Group(Option<Pid>);

impl Group {
    fn end(&mut self) {
        if let Some(leader) = self.0.take() {
            let _ = kill_process_group(leader, Signal::KILL);
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.end();
    }
}

/// The last `ASK.answer_bytes` that come out of the pipe, and whether there were
/// more. All of it is read, as the program waits for that.
async fn read_end(mut pipe: impl AsyncRead + Unpin) -> (String, bool) {
    let (mut kept, mut is_cut) = (Vec::new(), false);
    let mut piece = [0; 8192];
    while let Ok(length @ 1..) = pipe.read(&mut piece).await {
        kept.extend_from_slice(&piece[..length]);
        let more = kept.len().saturating_sub(ASK.answer_bytes);
        kept.drain(..more);
        is_cut |= more > 0;
    }
    (String::from_utf8_lossy(&kept).into_owned(), is_cut)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rustix::process::test_kill_process;

    use super::*;

    async fn sh(script: &str, prompt: &str) -> Result<String, String> {
        ask(Path::new("/bin/sh"), &["-c", script], prompt).await
    }

    /// The shell makes a file before it writes the line.
    async fn has_line(file: &Path) {
        while !std::fs::read_to_string(file).unwrap().ends_with('\n') {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Whether the process whose id is in `file` ends. A killed one is still
    /// there until its new parent has taken note.
    async fn ends(file: &Path) -> bool {
        let id = std::fs::read_to_string(file).unwrap();
        let id = Pid::from_raw(id.trim().parse().unwrap()).unwrap();
        for _ in 0..500 {
            if test_kill_process(id).is_err() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }

    #[tokio::test]
    async fn ask_ai_a_program_reads_the_prompt_in_an_empty_directory_that_goes() {
        let answer = sh("pwd; ls -A | wc -l; cat; echo no >&2", "SELECT\n1")
            .await
            .unwrap();
        let lines: Vec<_> = answer.lines().map(str::trim).collect();
        assert_eq!(lines[1..], ["0", "SELECT", "1"]);
        assert!(!Path::new(lines[0]).exists());
    }

    #[tokio::test]
    async fn ask_ai_a_program_gets_the_named_variables_alone() {
        let names = sh("env | cut -d= -f1", "").await.unwrap();
        // The shell sets these itself.
        let of_sh = ["PWD", "OLDPWD", "SHLVL", "_"];
        let mut others = names
            .lines()
            .filter(|name| !ENVIRONMENT.contains(name) && !of_sh.contains(name));
        assert_eq!(others.next(), None);
        assert!(names.lines().any(|name| name == "PATH"));
        // Cargo sets it for a test.
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    }

    /// Neither side waits for the other with a full pipe.
    #[tokio::test]
    async fn ask_ai_a_long_prompt_and_answer_pass_each_other() {
        let prompt = "x".repeat(300_000);
        assert_eq!(sh("cat", &prompt).await.unwrap(), prompt);
        assert_eq!(sh("echo done", &prompt).await.unwrap(), "done\n");
    }

    #[tokio::test]
    async fn ask_ai_an_answer_has_a_limit() {
        let printed = |bytes: usize| format!("head -c {bytes} /dev/zero | tr '\\0' x");
        let answer = sh(&printed(ASK.answer_bytes), "").await.unwrap();
        assert_eq!(answer.len(), ASK.answer_bytes);
        let refused = sh(&printed(ASK.answer_bytes + 1), "").await.unwrap_err();
        assert_eq!(refused, "the answer has more than 1048576 bytes");
    }

    /// Claude Code says on stdout that nobody is signed in.
    #[tokio::test]
    async fn ask_ai_a_program_fails_with_its_last_line() {
        for (script, why) in [
            ("echo a; echo b >&2; echo ' c ' >&2; echo >&2; exit 3", "c"),
            ("echo 'Not logged in'; exit 1", "Not logged in"),
            ("exit 3", "exit status: 3"),
        ] {
            assert_eq!(sh(script, "").await.unwrap_err(), why, "{script}");
        }
        let missing = ask(Path::new("/nowhere/claude"), &[], "").await;
        assert!(missing.unwrap_err().contains("No such file"));
    }

    /// It has the pipes open, so an answer would not end before it does.
    #[tokio::test]
    async fn ask_ai_a_program_leaves_no_child_behind() {
        let id = tempfile::NamedTempFile::new().unwrap();
        let path = id.path().display();
        let script = format!("sleep 60 & echo $! > {path}; echo done");
        let answer = tokio::time::timeout(Duration::from_secs(30), sh(&script, "")).await;
        assert_eq!(answer.expect("sleep is not waited for").unwrap(), "done\n");
        assert!(ends(id.path()).await);
    }

    #[tokio::test]
    async fn ask_ai_a_program_nobody_waits_for_ends_with_its_children() {
        let (own, child) = (
            tempfile::NamedTempFile::new().unwrap(),
            tempfile::NamedTempFile::new().unwrap(),
        );
        let script = format!(
            "trap '' TERM; echo $$ > {}; sleep 60 & echo $! > {}; wait",
            own.path().display(),
            child.path().display(),
        );
        tokio::select! {
            answer = sh(&script, "") => panic!("it answered: {answer:?}"),
            () = has_line(child.path()) => {}
        }
        assert!(ends(own.path()).await && ends(child.path()).await);
    }
}
