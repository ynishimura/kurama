//! `tests/db/bastion-up.sh` run with a stand-in for `aws` whose
//! `send-command` runs the remote script here, and with stand-ins for what that
//! script asks on the instance.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

mod support;
use support::executable;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `aws`: a stack that is there, an agent that is online, and one command, in
/// progress and without output until the script it carries has ended.
const AWS: &str = r#"#!/bin/bash
case "$*" in
  "ec2 describe-images"*) echo ami-1 ;;
  "cloudformation deploy"*) ;;
  "cloudformation describe-stacks"*) echo i-1 ;;
  "ssm describe-instance-information"*) echo Online ;;
  "ssm send-command"*)
    arguments=$*
    parameters=${arguments##*file://}
    parameters=${parameters%% *}
    python3 -c 'import json, sys; print("\n".join(json.load(open(sys.argv[1]))["commands"]))' \
      "$parameters" > "$SCRATCH/remote.sh"
    (bash "$SCRATCH/remote.sh" > "$SCRATCH/output"; echo $? > "$SCRATCH/ended") > /dev/null 2>&1 < /dev/null &
    echo c-1
    ;;
  "ssm get-command-invocation"*"--query Status "*)
    case "$(cat "$SCRATCH/ended" 2>/dev/null)" in
      "") echo InProgress ;;
      0) echo Success ;;
      *) echo Failed ;;
    esac
    ;;
  "ssm get-command-invocation"*"--query StandardOutputContent "*)
    [ ! -s "$SCRATCH/ended" ] || cat "$SCRATCH/output"
    ;;
  *) echo "unexpected: aws $*" >&2; exit 2 ;;
esac
"#;

/// The database is active from the `asks`th time it is asked for, and answers
/// once before the seed has written its rows.
fn bastion_up(engine: &str, asks: u32, database_seconds: u32) -> Output {
    let dir = std::env::temp_dir().join(format!(
        "xtask-bastion-up-{engine}-{asks}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let scratch = Scratch(dir);
    let bin = scratch.0.join("bin");
    executable(&bin.join("aws"), AWS);
    executable(&bin.join("sleep"), "#!/bin/sh\nexec /bin/sleep 0.1\n");
    executable(
        &bin.join("systemctl"),
        "#!/bin/sh\necho asked >> \"$SCRATCH/asked\"\n[ \"$(wc -l < \"$SCRATCH/asked\")\" -ge \"$ASKS\" ]\n",
    );
    for client in ["psql", "mysql"] {
        executable(
            &bin.join(client),
            "#!/bin/sh\n[ -e \"$SCRATCH/seeded\" ] && echo 4 && exit\n: > \"$SCRATCH/seeded\"\necho 0\n",
        );
    }
    executable(
        &bin.join("tail"),
        "#!/bin/sh\necho 'Cloud-init v. 22.2.2 finished at 04:14:09 +0000'\n",
    );
    Command::new("bash")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/db/bastion-up.sh"))
        .env("HOME", &scratch.0)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("SCRATCH", &scratch.0)
        .env("ASKS", asks.to_string())
        .env("KURAMA_BASTION_ENGINE", engine)
        .env(
            "KURAMA_BASTION_DATABASE_SECONDS",
            database_seconds.to_string(),
        )
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn bastion_up_waits_for_a_database_that_is_still_being_installed() {
    for engine in ["postgresql", "mysql"] {
        let output = bastion_up(engine, 5, 60);

        assert!(output.status.success(), "{engine}: {output:?}");
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(
            said.contains("the database answers with the 4 rows of the seed"),
            "{engine}: {said}"
        );
    }
}

/// The log holds digits, which are no answer of the database.
#[test]
fn bastion_up_ends_with_the_log_of_a_database_that_never_starts() {
    let output = bastion_up("postgresql", u32::MAX, 1);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        said.contains("Cloud-init v. 22.2.2 finished at 04:14:09"),
        "{said}"
    );
    assert!(!said.contains("the database answers"), "{said}");
}
