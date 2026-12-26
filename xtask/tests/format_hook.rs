//! The hook of `.claude/settings.json` that formats a Rust file an agent
//! edited, run as Claude Code runs it: a shell command with the call of the
//! tool as JSON on stdin. A mistake in its quoting was an error that nobody
//! read, since the edit itself had succeeded.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

#[test]
fn format_hook_formats_the_edited_file_and_no_other() {
    let settings = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.claude/settings.json");
    let settings = std::fs::read_to_string(settings).unwrap();
    let settings: serde_json::Value = serde_json::from_str(&settings).unwrap();
    let command = settings["hooks"]["PostToolUse"][0]["hooks"][0]["command"].as_str();
    let dir = std::env::temp_dir().join(format!("xtask-format-hook-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, expected) in [
        ("edited.rs", "async fn f() {}\n"),
        ("notes.md", "async  fn f( ){}"),
    ] {
        let file = dir.join(name);
        std::fs::write(&file, "async  fn f( ){}").unwrap();
        let mut hook = Command::new("sh")
            .args(["-c", command.unwrap()])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let call = serde_json::json!({"tool_input": {"file_path": file}});
        write!(hook.stdin.take().unwrap(), "{call}").unwrap();
        assert!(hook.wait().unwrap().success(), "{name}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), expected, "{name}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
