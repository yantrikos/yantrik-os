//! Install the provider store as the target user. Keep the key off argv and
//! do not open an existing (possibly public) file for writing.
use std::io::Write;
use std::process::{Command, Stdio};

// Work in the destination directory so the rename is atomic. Check the byte
// count before publishing: EOF alone cannot tell a broken writer from success.
const SAVE: &str = r#"
set -eu
umask 077
cd "$1"
tmp=$(mktemp .providers.XXXXXXXX)
trap 'rm -f -- "$tmp"' EXIT
cat > "$tmp"
test "$(wc -c < "$tmp")" -eq "$2"
mv -fT -- "$tmp" providers.yaml
"#;

pub(super) fn save(mount_dir: &str, username: &str, yaml: &str) -> Result<(), String> {
    let mut command = Command::new("sudo");
    command.args([
        "chroot",
        &format!("--userspec={username}:{username}"),
        mount_dir,
    ]);
    let directory = format!("/home/{username}/.config/yantrik");
    write_store(&mut command, &directory, yaml)
        .map_err(|e| format!("Could not save the private provider settings (providers.yaml): {e}"))
}

fn write_store(command: &mut Command, directory: &str, yaml: &str) -> std::io::Result<()> {
    let mut child = command
        .args(["/bin/sh", "-c", SAVE, "save-provider", directory, &yaml.len().to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let written = child.stdin.take().expect("piped stdin").write_all(yaml.as_bytes());
    let status = child.wait()?;
    written?;
    if !status.success() {
        return Err(std::io::Error::other(format!("private write failed ({status})")));
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn provider_install_uses_a_new_private_file_and_leaves_the_old_inode_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("providers.yaml");
        let old = dir.path().join("previous");
        fs::write(&old, "previous").unwrap();
        symlink(&old, &path).unwrap();
        let yaml = "name: Café\napi_key: sample-only\n";
        let mut cmd = Command::new("env");
        write_store(&mut cmd, dir.path().to_str().unwrap(), yaml).unwrap();
        assert_eq!(fs::read_to_string(&old).unwrap(), "previous");
        assert_eq!(fs::read_to_string(&path).unwrap(), yaml);
        assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!format!("{cmd:?}").contains("sample-only"));
    }

    #[test]
    fn a_short_write_preserves_the_previous_store_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("providers.yaml");
        fs::write(&path, "previous").unwrap();
        let status = Command::new("/bin/sh")
            .args(["-c", SAVE, "save-provider", dir.path().to_str().unwrap(), "1"])
            .stdin(Stdio::null())
            .status()
            .unwrap();
        assert!(!status.success());
        assert_eq!(fs::read_to_string(path).unwrap(), "previous");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_rename_is_an_install_error_without_the_key() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("providers.yaml")).unwrap();
        let error = write_store(&mut Command::new("env"), dir.path().to_str().unwrap(), "sample-only").unwrap_err();
        assert!(!error.to_string().contains("sample-only"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
