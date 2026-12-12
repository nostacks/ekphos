use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP_DIR: AtomicU64 = AtomicU64::new(0);

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let sequence = NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("ekphos-enc-cli-{label}-{}-{sequence}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_with_stdin(args: &[&str], stdin_data: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ekphos")).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.as_mut().unwrap().write_all(stdin_data.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn cli_encrypt_decrypt_stdout_and_in_place_roundtrip() {
    let dir = TestDir::new("roundtrip");
    let note = dir.path().join("secret.md");
    let original = "---\ntitle: Private\n---\n\n# Top Secret\nKeep safe.\n";
    fs::write(&note, original).unwrap();
    let note_arg = note.to_string_lossy().to_string();

    let enc = run_with_stdin(&["--encrypt", &note_arg], "my-pass\nmy-pass\n");
    assert!(enc.status.success(), "stderr: {}", String::from_utf8_lossy(&enc.stderr));
    let on_disk = fs::read_to_string(&note).unwrap();
    assert!(on_disk.starts_with("-----BEGIN EKPHOS ENCRYPTED NOTE-----"));
    assert!(!on_disk.contains("Top Secret"));

    // Wrong password fails cleanly without modifying the file.
    let wrong = run_with_stdin(&["--decrypt", "--stdout", &note_arg], "wrong-pass\n");
    assert!(!wrong.status.success());
    assert_eq!(fs::read_to_string(&note).unwrap(), on_disk);

    // Correct password with --stdout outputs plaintext without touching disk.
    let preview = run_with_stdin(&["--decrypt", "--stdout", &note_arg], "my-pass\n");
    assert!(preview.status.success(), "stderr: {}", String::from_utf8_lossy(&preview.stderr));
    assert_eq!(String::from_utf8_lossy(&preview.stdout), original);
    assert_eq!(fs::read_to_string(&note).unwrap(), on_disk);

    // Correct password in-place restores plaintext on disk.
    let dec = run_with_stdin(&["--decrypt", &note_arg], "my-pass\n");
    assert!(dec.status.success(), "stderr: {}", String::from_utf8_lossy(&dec.stderr));
    assert_eq!(fs::read_to_string(&note).unwrap(), original);
}
