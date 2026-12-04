use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git(directory: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(directory)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_same_xtask_reads_the_workspace_of_each_worktree() {
    let path = std::env::temp_dir().join(format!("arcforge-xtask-worktree-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let fixture = Fixture(path);
    let primary = fixture.0.join("primary");
    let linked = fixture.0.join("linked worktree");
    fs::create_dir_all(primary.join("release")).unwrap();
    fs::create_dir_all(primary.join("member/src")).unwrap();
    fs::write(
        primary.join("Cargo.toml"),
        "[workspace]\nmembers = [\"member\"]\nresolver = \"3\"\n",
    )
    .unwrap();
    fs::write(
        primary.join("member/Cargo.toml"),
        "[package]\nname = \"member\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(primary.join("member/src/lib.rs"), "").unwrap();
    let manifest = include_str!("../../release/targets.json");
    fs::write(primary.join("release/targets.json"), manifest).unwrap();
    git(&primary, &["init", "-q"]);
    git(&primary, &["add", "."]);
    git(
        &primary,
        &[
            "-c",
            "user.name=ArcForge test",
            "-c",
            "user.email=arcforge-test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=unused-hooks",
            "commit",
            "-qm",
            "Create workspace fixture",
        ],
    );
    git(
        &primary,
        &["worktree", "add", "--detach", "../linked worktree"],
    );

    for (checkout, runner) in [(&primary, "primary-runner"), (&linked, "linked-runner")] {
        let mut targets: Value = serde_json::from_str(manifest).unwrap();
        targets["targets"][0]["runner"] = Value::String(runner.into());
        fs::write(
            checkout.join("release/targets.json"),
            serde_json::to_vec(&targets).unwrap(),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(checkout.join("member"))
            .arg("ci-matrix")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let matrix: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(matrix["include"][0]["runner"], runner);
    }
}
