use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn non_test_code_lines(raw: &str) -> String {
    let head = raw.split("#[cfg(test)]").next().unwrap_or(raw);
    head.lines()
        .filter(|ln| !ln.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn rust_sources_contain_no_banned_ssot_hardcodes() {
    let root = repo_root();
    let crates_dirs = [
        root.join("crates/linuxbox-schema/src"),
        root.join("crates/linuxbox-cli/src"),
        root.join("crates/linuxbox-daemon/src"),
    ];

    let banned_rust_literals = [
        "btv-e9-xt-mx5",
        "btv-e9-nec",
        "default_value = \"fusion\"",
        "default_value = \".linuxbox/stage\"",
        "web_hub_port = 8080",
    ];

    for dir in crates_dirs {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            if path.file_name().and_then(|n| n.to_str()) == Some("defaults.rs") {
                continue;
            }
            let raw = fs::read_to_string(&path).unwrap();
            let scanned = non_test_code_lines(&raw);
            for pat in banned_rust_literals {
                assert!(
                    !scanned.contains(pat),
                    "Forbidden hardcoded pattern '{pat}' in {}",
                    path.display()
                );
            }
            assert!(
                !raw.contains("/tmp/linuxbox-kodi-action.json"),
                "Forbidden legacy root IPC file '/tmp/linuxbox-kodi-action.json' in {}",
                path.display()
            );
        }
    }
}

#[test]
fn remote_keymaps_never_emit_pointer_buttons() {
    let root = repo_root();
    for dir in [root.join("remotes"), root.join("assets/etc/rc_keymaps")] {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let raw = fs::read_to_string(&path).unwrap();
            for (idx, line) in raw.lines().enumerate() {
                let code = line.split('#').next().unwrap_or("").trim();
                assert!(
                    !code.contains("\"BTN_"),
                    "Pointer button mapped in {}:{} ({code}); use a neutral key such as KEY_F6",
                    path.display(),
                    idx + 1
                );
            }
        }
    }
}

#[test]
fn desktop_session_start_hides_raw_x_output_behind_splash() {
    let root = repo_root();
    let start = fs::read_to_string(root.join("assets/usr-local-bin/start-desktop")).unwrap();
    assert!(start.contains("linuxbox-daemon splash"), "start-desktop must show the loading splash");
    assert!(
        start.contains("-nolisten tcp >\"$STARTX_LOG\" 2>&1"),
        "startx output must go to a log, not the tty1 console"
    );
    assert!(root.join("assets/usr-local-bin/tty-splash").is_file());
}

#[test]
fn target_assets_contain_no_legacy_root_kodi_ipc_file() {
    let root = repo_root();
    let bin_dir = root.join("assets/usr-local-bin");
    for entry in fs::read_dir(&bin_dir).unwrap() {
        let path = entry.unwrap().path();
        if !path.is_file() {
            continue;
        }
        let raw = fs::read_to_string(&path).unwrap();
        assert!(
            !raw.contains("/tmp/linuxbox-kodi-action.json"),
            "Forbidden legacy IPC file '/tmp/linuxbox-kodi-action.json' in {}",
            path.display()
        );
    }
}
