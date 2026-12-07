//! Rotation while a real child process writes its log through the handle it
//! inherited (spec §7.6). On Windows this proves the share flags let the
//! daemon copy and truncate a file the child holds open; on every OS it
//! proves append mode leaves no NUL hole. The child is this test binary
//! started again in the `helper` role.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use porter::daemon::logs::{open_for_child, rotate_with, KEEP};

const HELPER_ENV: &str = "PORTER_T10_HELPER";
/// How long the writer writes.
const WRITE_FOR: Duration = Duration::from_secs(3);

/// A temp folder with a space and Cyrillic in its name, removed on drop,
/// even when an assert fails.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        let dir =
            std::env::temp_dir().join(format!("porter logs live Анна-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn numbered(path: &Path, n: usize) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(format!(".{n}"));
    PathBuf::from(s)
}

/// The numbers of the `line <n>` records in `text`, in file order. The test
/// harness of the child writes a few lines of its own into the same file.
fn numbers(text: &str) -> Vec<u64> {
    text.lines()
        .filter_map(|l| {
            l.rsplit_once("line ")
                .and_then(|(_, n)| n.trim().parse().ok())
        })
        .collect()
}

#[test]
fn windows_truncate_while_child_writes() {
    let dir = TempDir::new();
    let log = dir.0.join("my project").join("web.log");
    let out = open_for_child(&log).unwrap();
    let err = out.try_clone().unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "helper",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(HELPER_ENV, "writer")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .spawn()
        .expect("start writer");

    // The clock starts once the child writes: a slow start on a busy CI
    // machine must not eat the window.
    let size = || std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
    let begun = Instant::now();
    while size() == 0 && begun.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(size() > 0, "the child never wrote");

    // Rotate three times while the child writes, at the current size so the
    // copy is a full copy.
    let mut rotations = 0;
    let start = Instant::now();
    while rotations < 3 && start.elapsed() < WRITE_FOR {
        std::thread::sleep(Duration::from_millis(400));
        let at = size().max(1);
        if rotate_with(&log, at, KEEP).expect("rotate while the child holds the file") {
            rotations += 1;
        }
    }
    let status = child.wait().unwrap();
    assert!(status.success(), "writer exited with {status}");
    assert_eq!(rotations, 3, "every rotation went through");

    let mut body = Vec::new();
    std::fs::File::open(&log)
        .unwrap()
        .read_to_end(&mut body)
        .unwrap();
    let copy = std::fs::read(numbered(&log, 1)).unwrap();

    assert!(
        !body.contains(&0),
        "no NUL hole in the log after truncation"
    );
    assert!(!copy.contains(&0), "no NUL in the copy");
    let after = numbers(&String::from_utf8_lossy(&body));
    let before = numbers(&String::from_utf8_lossy(&copy));
    assert!(
        !after.is_empty(),
        "the child kept writing after the last truncation"
    );
    assert!(after.windows(2).all(|w| w[0] < w[1]), "records in order");
    assert!(!before.is_empty(), "the copy holds records");
    assert!(
        before.last() < after.first(),
        "the log continues where the copy ends: {:?} then {:?}",
        before.last(),
        after.first()
    );
}

/// Not a test: the child process role, set by `PORTER_T10_HELPER`.
/// `writer` prints `line <n>` every 5 ms for [`WRITE_FOR`].
#[test]
#[ignore = "helper process for windows_truncate_while_child_writes, started by it"]
fn helper() {
    if std::env::var(HELPER_ENV).as_deref() != Ok("writer") {
        return;
    }
    let start = Instant::now();
    let mut n = 0u64;
    while start.elapsed() < WRITE_FOR {
        println!("line {n}");
        eprintln!("line {}", n + 1);
        n += 2;
        std::thread::sleep(Duration::from_millis(5));
    }
}
