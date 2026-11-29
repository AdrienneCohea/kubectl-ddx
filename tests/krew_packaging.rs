use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn sha256_file(path: &Path) -> String {
    let out = Command::new("sha256sum")
        .arg(path)
        .output()
        .expect("failed to run sha256sum");
    assert!(out.status.success(), "sha256sum failed");
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .unwrap()
        .to_string()
}

#[test]
fn license_and_krew_template_match_ecosystem_standards() {
    let root = repo_root();
    let license = fs::read_to_string(root.join("LICENSE")).expect("LICENSE must exist at repo root");
    assert!(license.contains("MIT License"));
    assert!(license.contains("Adrienne Cohea"));

    let template =
        fs::read_to_string(root.join(".krew.yaml")).expect(".krew.yaml must exist at repo root");
    assert!(template.contains("apiVersion: krew.googlecontainertools.github.com/v1alpha2"));
    assert!(template.contains("name: ddx"));
    assert!(template.contains("homepage: https://github.com/AdrienneCohea/kubectl-ddx"));
    for (os, arch, ext, bin) in [
        ("linux", "amd64", "tar.gz", "kubectl-ddx"),
        ("linux", "arm64", "tar.gz", "kubectl-ddx"),
        ("darwin", "amd64", "tar.gz", "kubectl-ddx"),
        ("darwin", "arm64", "tar.gz", "kubectl-ddx"),
        ("windows", "amd64", "zip", "kubectl-ddx.exe"),
    ] {
        assert!(
            template.contains(&format!("os: {os}")),
            "missing os: {os} in .krew.yaml"
        );
        assert!(
            template.contains(&format!("arch: {arch}")),
            "missing arch: {arch} in .krew.yaml"
        );
        assert!(
            template.contains(&format!(
                "kubectl-ddx-{{{{ .TagName }}}}-{os}-{arch}.{ext}"
            )),
            "missing archive URI for {os}/{arch} in .krew.yaml"
        );
        assert!(
            template.contains(&format!("bin: {bin}")),
            "missing bin: {bin} in .krew.yaml"
        );
    }
}

#[test]
fn package_script_normalizes_version_bundles_license_and_renders_manifest() {
    let root = repo_root();
    let script = root.join("scripts").join("package-krew.sh");
    assert!(script.exists(), "scripts/package-krew.sh must exist");

    let tmp = std::env::temp_dir().join(format!("kubectl-ddx-pkg-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let dummy_bin = tmp.join("dummy-bin");
    fs::write(&dummy_bin, b"#!/bin/sh\necho ddx\n").unwrap();
    let dist = tmp.join("dist");

    // Pass unprefixed "0.1.0" to verify normalization to "v0.1.0"
    let status_linux = Command::new(&script)
        .args([
            "archive",
            "--version",
            "0.1.0",
            "--os",
            "linux",
            "--arch",
            "amd64",
            "--bin",
        ])
        .arg(&dummy_bin)
        .arg("--out-dir")
        .arg(&dist)
        .status()
        .expect("failed to execute package-krew.sh archive (linux)");
    assert!(status_linux.success());

    let status_win = Command::new(&script)
        .args([
            "archive",
            "--version",
            "0.1.0",
            "--os",
            "windows",
            "--arch",
            "amd64",
            "--bin",
        ])
        .arg(&dummy_bin)
        .arg("--out-dir")
        .arg(&dist)
        .status()
        .expect("failed to execute package-krew.sh archive (windows)");
    assert!(status_win.success());

    let linux_tar = dist.join("kubectl-ddx-v0.1.0-linux-amd64.tar.gz");
    let win_zip = dist.join("kubectl-ddx-v0.1.0-windows-amd64.zip");
    assert!(linux_tar.exists(), "expected {}", linux_tar.display());
    assert!(win_zip.exists(), "expected {}", win_zip.display());

    // Verify tar.gz root entries (no leading subdirectory, contains kubectl-ddx and LICENSE)
    let tar_list = Command::new("tar")
        .arg("-tzf")
        .arg(&linux_tar)
        .output()
        .expect("failed to run tar -tzf");
    assert!(tar_list.status.success());
    let tar_entries: Vec<String> = String::from_utf8_lossy(&tar_list.stdout)
        .lines()
        .map(|s| s.trim_start_matches("./").to_string())
        .filter(|s| !s.is_empty())
        .collect();
    assert!(
        tar_entries.contains(&"kubectl-ddx".to_string()),
        "tar entries: {tar_entries:?}"
    );
    assert!(
        tar_entries.contains(&"LICENSE".to_string()),
        "tar entries: {tar_entries:?}"
    );

    // Verify zip root entries (contains kubectl-ddx.exe and LICENSE)
    let zip_list = Command::new("python3")
        .args(["-c", "import sys, zipfile; print('\\n'.join(zipfile.ZipFile(sys.argv[1]).namelist()))"])
        .arg(&win_zip)
        .output()
        .expect("failed to inspect zip with python3");
    assert!(zip_list.status.success());
    let zip_entries: Vec<String> = String::from_utf8_lossy(&zip_list.stdout)
        .lines()
        .map(str::to_string)
        .collect();
    assert!(
        zip_entries.contains(&"kubectl-ddx.exe".to_string()),
        "zip entries: {zip_entries:?}"
    );
    assert!(
        zip_entries.contains(&"LICENSE".to_string()),
        "zip entries: {zip_entries:?}"
    );

    // Render manifest with unprefixed "0.1.0"
    let manifest_path = dist.join("ddx.yaml");
    let status_manifest = Command::new(&script)
        .args([
            "manifest",
            "--version",
            "0.1.0",
            "--repo",
            "AdrienneCohea/kubectl-ddx",
            "--dist-dir",
        ])
        .arg(&dist)
        .arg("--out")
        .arg(&manifest_path)
        .status()
        .expect("failed to execute package-krew.sh manifest");
    assert!(status_manifest.success());

    let manifest = fs::read_to_string(&manifest_path).unwrap();
    let expected_linux_sha = sha256_file(&linux_tar);
    let expected_win_sha = sha256_file(&win_zip);

    assert!(manifest.contains("name: ddx"));
    assert!(manifest.contains("version: \"v0.1.0\""));
    assert!(manifest.contains(&format!("sha256: \"{expected_linux_sha}\"")) || manifest.contains(&format!("sha256: {expected_linux_sha}")));
    assert!(manifest.contains(&format!("sha256: \"{expected_win_sha}\"")) || manifest.contains(&format!("sha256: {expected_win_sha}")));
    assert!(manifest.contains("bin: kubectl-ddx"));
    assert!(manifest.contains("bin: kubectl-ddx.exe"));
    assert!(manifest.contains("https://github.com/AdrienneCohea/kubectl-ddx/releases/download/v0.1.0/kubectl-ddx-v0.1.0-linux-amd64.tar.gz"));
    assert!(manifest.contains("https://github.com/AdrienneCohea/kubectl-ddx/releases/download/v0.1.0/kubectl-ddx-v0.1.0-windows-amd64.zip"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn windows_archive_skips_broken_python3_stub_and_uses_working_python() {
    use std::os::unix::fs::PermissionsExt;

    let root = repo_root();
    let script = root.join("scripts").join("package-krew.sh");

    let tmp = std::env::temp_dir().join(format!("kubectl-ddx-win-stub-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let fake_bin_dir = tmp.join("bin");
    let dist = tmp.join("dist");
    fs::create_dir_all(&fake_bin_dir).unwrap();

    // Simulate WindowsApps/python3.exe Store alias stub (exists on PATH, exits 9009 when invoked)
    let broken_py3 = fake_bin_dir.join("python3");
    fs::write(&broken_py3, b"#!/bin/sh\nexit 9009\n").unwrap();
    fs::set_permissions(&broken_py3, fs::Permissions::from_mode(0o755)).unwrap();

    // Provide working `python` pointing to real python3
    let real_py3_out = Command::new("which")
        .arg("python3")
        .output()
        .expect("which python3");
    let real_py3 = String::from_utf8_lossy(&real_py3_out.stdout)
        .trim()
        .to_string();
    std::os::unix::fs::symlink(&real_py3, fake_bin_dir.join("python")).unwrap();

    let dummy_bin = tmp.join("dummy-bin.exe");
    fs::write(&dummy_bin, b"MZ-dummy").unwrap();

    let orig_path = std::env::var("PATH").unwrap_or_default();
    let test_path = format!("{}:{orig_path}", fake_bin_dir.display());

    let status = Command::new(&script)
        .env("PATH", &test_path)
        .args([
            "archive",
            "--version",
            "v0.1.0",
            "--os",
            "windows",
            "--arch",
            "amd64",
            "--bin",
        ])
        .arg(&dummy_bin)
        .arg("--out-dir")
        .arg(&dist)
        .status()
        .expect("failed to execute package-krew.sh");

    assert!(
        status.success(),
        "expected package-krew.sh to skip broken python3 stub and succeed via python"
    );
    assert!(dist.join("kubectl-ddx-v0.1.0-windows-amd64.zip").exists());

    let _ = fs::remove_dir_all(&tmp);
}

