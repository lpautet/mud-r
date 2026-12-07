//! Integration tests for the MUD-R project
//! These tests verify that different components work together correctly

use std::process::Command;

#[test]
fn test_help_output() {
    let output = Command::new("cargo")
        .args(["run", "--", "--help"])
        .output()
        .expect("Failed to execute command");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);

    // Verify help contains expected flags
    assert!(stdout.contains("--check"));
    assert!(stdout.contains("--dir"));
    assert!(stdout.contains("--mini"));
    assert!(stdout.contains("--quick"));
    assert!(stdout.contains("--restrict"));
    assert!(stdout.contains("--no-specials"));
}

#[test]
fn test_syntax_check_mode() {
    let output = Command::new("cargo")
        .args(["run", "--", "--check"])
        .output()
        .expect("Failed to execute command");

    // In check mode, the program should exit early
    // We expect it to either succeed or fail gracefully
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Should not crash with panic
    assert!(!stderr.contains("panic"));
    assert!(!stderr.contains("GURU MEDITATION"));
}

#[test]
fn truncated_world_records_stop_with_contextual_errors() {
    use std::fs;
    use std::process::Stdio;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    struct TempWorld(std::path::PathBuf);
    impl Drop for TempWorld {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let path = std::env::temp_dir().join(format!(
        "mud-r-truncated-world-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let temp = TempWorld(path);
    for subdir in ["world/zon", "world/wld"] {
        fs::create_dir_all(temp.0.join(subdir)).unwrap();
    }
    fs::write(temp.0.join("world/zon/index"), "0.zon\n$\n").unwrap();
    for (zone, index, record, expected, panics) in [
        (
            "#0\nTest zone~\n0 99 10 2\nS\n$\n",
            "0.wld\n$\n",
            "#0\nTest room~\nA description~\n",
            "Expecting roomflags/sector type of room #0 but file ended",
            false,
        ),
        (
            "#0\nTest zone~\n0 99 10 2\nS\n$\n",
            "0.wld\n$\n",
            "#0\nTest room~\nAn unterminated description",
            "fread_string: unexpected EOF at or near room #0",
            false,
        ),
        (
            "#0\nTest zone~\n0 99 10 2\nS\n$\n",
            "0.wld\n",
            "#0\nTest room~\nA description~\n0 0 1\nS\n$\n",
            "unexpected EOF in index file world/wld/index",
            false,
        ),
        (
            "#0\nTest zone~\n0 99 10 2\n\nS\n$\n",
            "0.wld\n$\n",
            "#0\nTest room~\nA description~\n",
            "Expecting roomflags/sector type of room #0 but file ended",
            false,
        ),
        (
            "#0\nTest zone~\n0 99 10 2\nM 0 1 1 1\n",
            "0.wld\n$\n",
            "#0\nTest room~\nA description~\n0 0 1\nS\n$\n",
            "Format error in world/zon/0.zon - premature end of file",
            false,
        ),
    ] {
        fs::write(temp.0.join("world/zon/0.zon"), zone).unwrap();
        fs::write(temp.0.join("world/wld/index"), index).unwrap();
        fs::write(temp.0.join("world/wld/0.wld"), record).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_mudr"))
            .args(["--check", "--dir"])
            .arg(&temp.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start world check");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if child.try_wait().expect("poll world check").is_some() {
                break;
            }
            if Instant::now() >= deadline {
                child.kill().expect("stop timed-out world check");
                child.wait().expect("reap world check");
                panic!("truncated world check exceeded 10 seconds");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().unwrap();
        let logs = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!output.status.success(), "{logs}");
        assert!(logs.contains(expected), "{logs}");
        assert_eq!(logs.contains("panicked"), panics, "{logs}");
    }
}

#[test]
fn malformed_shop_trade_lists_report_shop_and_file() {
    use std::fs;
    use std::process::Stdio;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    struct TempWorld(std::path::PathBuf);
    impl Drop for TempWorld {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let temp = TempWorld(std::env::temp_dir().join(format!(
            "mud-r-bad-shop-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
    for subdir in [
        "world/zon",
        "world/wld",
        "world/mob",
        "world/obj",
        "world/shp",
    ] {
        fs::create_dir_all(temp.0.join(subdir)).unwrap();
    }
    for (path, data) in [
        ("world/zon/index", "30.zon\n$\n"),
        ("world/zon/30.zon", "#30\nTest zone~\n3000 3099 10 2\nS\n$\n"),
        ("world/wld/index", "30.wld\n$\n"),
        ("world/wld/30.wld", "#3001\nTest room~\nA description~\n30 0 1\nS\n$\n"),
        ("world/mob/index", "0.mob\n$\n"),
        ("world/mob/0.mob", "#1\nguard~\na guard~\nA guard is here.~\nA guard.~\n0 0 0 S\n1 0 0 1d1+1 1d1+1\n0 0\n8 8 0\n$\n"),
        ("world/obj/index", "0.obj\n$\n"),
        ("world/obj/0.obj", "#1\nkey~\na key~\nA key is here.~\n~\n13 0 1\n0 0 0 0\n1 10 1\n$\n"),
        ("world/shp/index", "test.shp\n$\n"),
    ] {
        fs::write(temp.0.join(path), data).unwrap();
    }
    for (numbers, entry, expected) in [
        ("-1\n1.0\n0.5\n", "bogus\n", "invalid trade type"),
        (
            "-1\n1.0\n0.5\n",
            "weapon magic\n",
            "unexpected EOF in trade list",
        ),
        (
            "  -1  ; no products\n  1.0  ; purchase factor\n  0.5 ; sale factor\n",
            "bogus\n",
            "invalid trade type",
        ),
    ] {
        fs::write(
            temp.0.join("world/shp/test.shp"),
            format!("CircleMUD v3.0 Shop File~\n#42~\n{numbers}{entry}"),
        )
        .unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_mudr"))
            .args(["--check", "--dir"])
            .arg(&temp.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("malformed shop check exceeded 10 seconds");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().unwrap();
        let logs = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!output.status.success(), "{logs}");
        assert!(
            logs.contains("shop #42 in shop file world/shp/test.shp"),
            "{logs}"
        );
        assert!(logs.contains(expected), "{logs}");
        assert!(!logs.contains("panicked"), "{logs}");
    }
}

#[test]
fn test_invalid_port_handling() {
    let output = Command::new("cargo")
        .args(["run", "--", "100"]) // Port < 1024 should be rejected
        .output()
        .expect("Failed to execute command");

    let stderr = String::from_utf8_lossy(&output.stderr);

    // Should handle invalid port gracefully
    assert!(!stderr.contains("panic"));
}

#[test]
fn test_directory_flag() {
    let output = Command::new("cargo")
        .args(["run", "--", "--directory", "/tmp", "--check"])
        .output()
        .expect("Failed to execute command");

    let stderr = String::from_utf8_lossy(&output.stderr);

    // Should handle directory flag without crashing
    assert!(!stderr.contains("panic"));
}
