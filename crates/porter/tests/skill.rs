//! The agent skill `skills/porter/SKILL.md` (plan T16, spec §9) against the
//! real binary. The commands come from the skill itself, read at run time,
//! so the skill and this test cannot drift apart:
//!
//! - every `porter …` command the skill shows — in a ```sh block or in an
//!   inline code span — must parse with the real argument parser, after its
//!   `<placeholders>` are filled from [`PLACEHOLDERS`];
//! - the ```sh walk blocks, in document order, are run one line at a time
//!   against `porter daemon run` on port 7725 in a temp `PORTER_HOME`: the
//!   `book → add → start → stop → release → history` cycle the skill
//!   teaches. Each one must exit 0.
//!
//! Two changes the test makes to the skill's own lines, and only these:
//! `<port>` becomes the port `book` printed, and the command after `--` of
//! `porter add` becomes this test binary in its helper role (a process that
//! listens on the port), because `npm run dev` does not exist here.
//!
//! Ports 7722–7725, one test at a time; run under the machine-wide port lock.
//! Its own runner (`harness = false`), as `tests/live.rs`: the helper role
//! must not print the standard harness's lines into its service log.

use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use porter::net::is_listening;

const HELPER_ARG: &str = "--porter-skill-helper";
const TEST_PORTS: [u16; 4] = [7722, 7723, 7724, 7725];
const DAEMON_PORT: u16 = 7725;

/// What each placeholder of the skill stands for when a command is parsed.
/// A placeholder missing here fails the test, and so does one the skill
/// does not use: add it, with a value that parses the way an agent's real
/// value would, or remove it.
const PLACEHOLDERS: &[(&str, &str)] = &[
    ("<project>", "shop"),
    ("<activity>", "fix-login"),
    ("<new-activity>", "fix-login-again"),
    ("<service>", "web"),
    ("<port>", "7722"),
    ("<n>", "2"),
    ("<path>", "."),
    ("<date>", "2026-11-01"),
    ("<title>", "a title"),
    ("<file>", "compose.yaml"),
    ("<container>", "shop-db"),
    ("<compose-service>", "db"),
    ("<new-id>", "app"),
    ("<cwd>", "./web"),
];

fn skill_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/porter/SKILL.md")
}

fn skill_text() -> String {
    let path = skill_path();
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("the skill is at {}: {e}", path.display()))
}

/// A fenced block: its info string and its lines.
struct Block {
    info: String,
    lines: Vec<String>,
}

fn blocks(text: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut current: Option<Block> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(info) = trimmed.strip_prefix("```") {
            match current.take() {
                Some(block) => out.push(block),
                None => {
                    current = Some(Block {
                        info: info.trim().to_string(),
                        lines: Vec::new(),
                    })
                }
            }
        } else if let Some(block) = current.as_mut() {
            block.lines.push(trimmed.to_string());
        }
    }
    assert!(current.is_none(), "an unclosed code block in the skill");
    out
}

fn is_sh(block: &Block) -> bool {
    block.info.split_whitespace().next() == Some("sh")
}

fn is_walk(block: &Block) -> bool {
    is_sh(block) && block.info.split_whitespace().any(|w| w == "walk")
}

/// `porter …` lines of the ```sh blocks, with a trailing `# comment` cut.
fn block_commands(block: &Block) -> Vec<String> {
    block
        .lines
        .iter()
        .map(|l| match l.find(" #") {
            Some(i) => l[..i].trim_end().to_string(),
            None => l.trim_end().to_string(),
        })
        .filter(|l| l.starts_with("porter "))
        .collect()
}

/// `porter …` inline code spans outside the code blocks.
fn inline_commands(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_block = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_block = !in_block;
            continue;
        }
        if in_block {
            continue;
        }
        let mut parts = line.split('`');
        parts.next();
        while let Some(span) = parts.next() {
            if span.starts_with("porter ") {
                out.push(span.to_string());
            }
            parts.next();
        }
    }
    out
}

/// Shell words: blanks split, '…' and "…" quote.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.push(c),
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None => {
                word.push(c);
                started = true;
            }
        }
    }
    assert!(quote.is_none(), "an unclosed quote in {line:?}");
    if started {
        out.push(word);
    }
    out
}

/// Fills every `<placeholder>`; an unknown one is an error.
fn fill(command: &str, extra: &[(&str, &str)]) -> Result<String, String> {
    let mut s = command.to_string();
    for (name, value) in extra.iter().chain(PLACEHOLDERS) {
        s = s.replace(name, value);
    }
    match (s.find('<'), s.find('>')) {
        (Some(a), Some(b)) if a < b => Err(format!(
            "{command:?}: placeholder {} is not in PLACEHOLDERS",
            &s[a..=b]
        )),
        _ => Ok(s),
    }
}

// --- Tests that need no daemon ------------------------------------------------

/// Every command the skill shows parses with the real parser.
fn every_command_in_the_skill_parses() {
    let text = skill_text();
    let mut commands: Vec<String> = blocks(&text)
        .iter()
        .filter(|b| is_sh(b))
        .flat_map(block_commands)
        .collect();
    commands.extend(inline_commands(&text));
    assert!(
        commands.len() >= 15,
        "the skill shows its commands: found {}",
        commands.len()
    );
    let mut bad = Vec::new();
    for command in &commands {
        let filled = match fill(command, &[]) {
            Ok(f) => f,
            Err(e) => {
                bad.push(e);
                continue;
            }
        };
        let args = words(&filled);
        assert_eq!(args[0], "porter");
        match porter::cli::parse_args(args[1..].iter().map(Into::into)) {
            Ok(_) => {}
            // A command named in prose (`porter book`), without its
            // arguments: it must still be a command, not a typo.
            Err(e) if args.len() == 2 && !e.starts_with("unknown command") => {}
            Err(e) => bad.push(format!("{command:?}: {e}")),
        }
    }
    assert!(
        bad.is_empty(),
        "commands of the skill that do not parse:\n{}",
        bad.join("\n")
    );
    let unused: Vec<&str> = PLACEHOLDERS
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| !commands.iter().any(|c| c.contains(name)))
        .collect();
    assert!(
        unused.is_empty(),
        "PLACEHOLDERS the skill's commands do not use: {unused:?}"
    );
}

/// A command in a block that is not ```sh would be skipped by both tests
/// above without a word: every block that shows `porter` is ```sh.
fn every_block_with_porter_is_sh() {
    let text = skill_text();
    let other: Vec<String> = blocks(&text)
        .iter()
        .filter(|b| !is_sh(b) && b.lines.iter().any(|l| l.contains("porter ")))
        .map(|b| format!("```{} → {:?}", b.info, b.lines))
        .collect();
    assert!(
        other.is_empty(),
        "blocks with porter commands that are not ```sh:\n{}",
        other.join("\n")
    );
}

/// The skill names each §9 topic, and carries the frontmatter an agent's
/// skill loader reads.
fn skill_has_frontmatter_and_the_spec_topics() {
    let text = skill_text();
    let front = text
        .strip_prefix("---\n")
        .and_then(|t| t.split_once("\n---\n"))
        .map(|(f, _)| f)
        .expect("YAML frontmatter");
    assert!(front.lines().any(|l| l == "name: porter"), "{front}");
    assert!(
        front.lines().any(|l| l.starts_with("description: ")),
        "{front}"
    );
    for needle in [
        "porter book",
        "porter add",
        "porter start",
        "porter stop",
        "porter release",
        "porter history",
        "porter list",
        "settings.release",
        "end-of-task",
        "next-task",
        "manual",
        "secret",
        "Claude Code",
    ] {
        assert!(text.contains(needle), "the skill mentions {needle:?}");
    }
    let walk: Vec<String> = blocks(&text)
        .iter()
        .filter(|b| is_walk(b))
        .flat_map(block_commands)
        .collect();
    let order = ["book", "add", "start", "stop", "release", "history"];
    let mut at = 0;
    for line in &walk {
        if at < order.len() && line.split_whitespace().nth(1) == Some(order[at]) {
            at += 1;
        }
    }
    assert_eq!(at, order.len(), "the walk goes {order:?}: {walk:#?}");
}

// --- The walk ---------------------------------------------------------------------

fn until(mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    cond()
}

/// A temp folder with a space and Cyrillic in its name, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "porter skill Анна-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("shop")).unwrap();
        Dir(porter::paths::canonical(&dir))
    }

    fn home(&self) -> PathBuf {
        self.0.join("porter home")
    }

    /// A made-up registry: project `shop` in block 7720, whose 7720 and
    /// 7721 are held by reserved services, so `book` lands on 7722–7724.
    fn write_registry(&self) {
        let project = self.0.join("shop").display().to_string();
        let text = format!(
            "version: 2\nsettings:\n  release: end-of-task\nallocation: {{ block_size: 10, first_block: 7720 }}\nprojects:\n  - id: shop\n    title: Shop\n    path: {project:?}\n    blocks: [7720]\n    services:\n      - {{ port: 7720, id: hold-a, kind: reserved }}\n      - {{ port: 7721, id: hold-b, kind: reserved }}\n"
        );
        std::fs::create_dir_all(self.home()).unwrap();
        std::fs::write(self.home().join("registry.yaml"), text).unwrap();
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn porter(dir: &Dir, args: &[String]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_porter"));
    c.args(args)
        .env("PORTER_HOME", dir.home())
        .env("PORTER_PORT", DAEMON_PORT.to_string())
        .env_remove("PORTER_REGISTRY")
        .env("DOCKER_HOST", "tcp://127.0.0.1:1")
        .stdin(Stdio::null());
    c
}

fn run(dir: &Dir, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    porter(dir, &args).output().unwrap()
}

/// A running `porter daemon run`; stops the walk's service and itself on
/// drop, also when an assertion fails.
struct Daemon<'a> {
    dir: &'a Dir,
    child: Child,
    key: Option<String>,
}

impl<'a> Daemon<'a> {
    fn start(dir: &'a Dir) -> Daemon<'a> {
        let child = porter(dir, &["daemon".into(), "run".into()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Daemon {
            dir,
            child,
            key: None,
        };
        assert!(
            until(|| run(dir, &["status", "--json"]).status.code() == Some(0)),
            "the daemon answers"
        );
        daemon
    }
}

impl Drop for Daemon<'_> {
    fn drop(&mut self) {
        if let Some(key) = &self.key {
            let _ = run(self.dir, &["stop", key]);
        }
        #[cfg(unix)]
        // SAFETY: a signal to our own child.
        unsafe {
            libc::kill(self.child.id() as i32, libc::SIGTERM);
        }
        #[cfg(not(unix))]
        let _ = self.child.kill();
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One walk line as the arguments to run: placeholders filled, `porter`
/// dropped, and `porter add`'s command replaced by the helper.
fn walk_args(line: &str, port: Option<u16>) -> Vec<String> {
    let port = port.map(|p| p.to_string());
    let extra: Vec<(&str, &str)> = port.iter().map(|p| ("<port>", p.as_str())).collect();
    let filled = fill(line, &extra).unwrap();
    let mut args = words(&filled);
    args.remove(0);
    if args[0] == "add" {
        let dash = args
            .iter()
            .position(|a| a == "--")
            .expect("the walk's `porter add` runs a command after --");
        args.truncate(dash + 1);
        let exe = std::env::current_exe().unwrap().display().to_string();
        let port = port.as_deref().expect("add comes after book");
        args.extend([exe, HELPER_ARG.into(), port.into()]);
    }
    args
}

/// The skill's walk, line by line, against a real daemon.
fn the_skill_walk_books_adds_starts_and_releases() {
    assert!(
        until(|| TEST_PORTS.iter().all(|p| !is_listening(*p))),
        "the test ports are free before the test"
    );
    let dir = Dir::new();
    dir.write_registry();
    let mut daemon = Daemon::start(&dir);

    let text = skill_text();
    let walk: Vec<String> = blocks(&text)
        .iter()
        .filter(|b| is_walk(b))
        .flat_map(block_commands)
        .collect();
    assert!(!walk.is_empty(), "the skill has ```sh walk blocks");

    let mut port: Option<u16> = None;
    let mut started_key: Option<String> = None;
    let mut released = false;
    for line in &walk {
        let args = walk_args(line, port);
        if args[0] == "start" {
            // Before the command runs: whatever fails after it, the
            // daemon's Drop stops the service and frees the test port.
            started_key = Some(args[1].clone());
            daemon.key = started_key.clone();
        }
        // No retry: `start` right after `add` finds the service (POR-31).
        let out = porter(&dir, &args).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{line:?} → {args:?}: {out:?}");
        match args[0].as_str() {
            "book" => {
                assert!(args.iter().any(|a| a == "--json"), "{line}: book --json");
                let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
                let p = json["ports"][0].as_u64().expect("a booked port") as u16;
                assert!((7722..=7724).contains(&p), "booked {p}");
                port = Some(p);
            }
            "start" => {
                let p = port.expect("start comes after book");
                assert!(
                    until(|| is_listening(p)),
                    "{line}: the service listens on {p}"
                );
            }
            "stop" => {
                let p = port.expect("stop comes after book");
                assert!(!is_listening(p), "{line}: stop frees {p}");
            }
            "release" => {
                let listed = run(&dir, &["list", "shop", "--json"]);
                let json: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
                assert_eq!(
                    json["projects"][0]["activities"],
                    serde_json::json!([]),
                    "{line}: no open activity left"
                );
                released = true;
            }
            "history" => {
                let hits = run(&dir, &["history", &port.unwrap().to_string(), "--json"]);
                let json: serde_json::Value = serde_json::from_slice(&hits.stdout).unwrap();
                assert_eq!(json["hits"][0]["kind"], "archived", "{json}");
            }
            _ => {}
        }
    }
    assert!(
        started_key.is_some() && released,
        "the walk started and released"
    );
}

// --- Runner and helper ----------------------------------------------------------

/// The helper role: listens on the port, accepting and dropping every
/// connection, and prints a line every 100 ms. Ends by itself after 60 s.
fn helper(port: &str) {
    let port: u16 = port.parse().unwrap();
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
    std::thread::spawn(move || {
        for connection in server.incoming() {
            drop(connection);
        }
    });
    let mut out = std::io::stdout();
    for n in 0..600u64 {
        let _ = writeln!(out, "tick {n}");
        let _ = out.flush();
        std::thread::sleep(Duration::from_millis(100));
    }
}

type TestFn = fn();

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(HELPER_ARG) {
        helper(&args[1]);
        return;
    }
    let tests: Vec<(&str, TestFn)> = vec![
        (
            "every_command_in_the_skill_parses",
            every_command_in_the_skill_parses,
        ),
        (
            "every_block_with_porter_is_sh",
            every_block_with_porter_is_sh,
        ),
        (
            "skill_has_frontmatter_and_the_spec_topics",
            skill_has_frontmatter_and_the_spec_topics,
        ),
        (
            "the_skill_walk_books_adds_starts_and_releases",
            the_skill_walk_books_adds_starts_and_releases,
        ),
    ];
    let (mut filters, mut skips, mut list) = (Vec::new(), Vec::new(), false);
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        match arg.as_str() {
            "--list" => list = true,
            "--skip" => skips.extend(words.next().cloned()),
            flag if flag.starts_with('-') => {}
            word => filters.push(word.to_string()),
        }
    }
    let selected: Vec<_> = tests
        .into_iter()
        .filter(|(n, _)| filters.is_empty() || filters.iter().any(|f| n.contains(f.as_str())))
        .filter(|(n, _)| !skips.iter().any(|s| n.contains(s.as_str())))
        .collect();
    if list {
        for (name, _) in &selected {
            println!("{name}: test");
        }
        return;
    }
    println!("\nrunning {} tests", selected.len());
    let mut failed = Vec::new();
    for (name, test) in &selected {
        let started = Instant::now();
        let ok = std::panic::catch_unwind(test).is_ok();
        let took = started.elapsed().as_secs_f32();
        println!(
            "test {name} ... {} ({took:.1} s)",
            if ok { "ok" } else { "FAILED" }
        );
        if !ok {
            failed.push(*name);
        }
    }
    let result = if failed.is_empty() { "ok" } else { "FAILED" };
    println!(
        "\ntest result: {result}. {} passed; {} failed",
        selected.len() - failed.len(),
        failed.len()
    );
    if !failed.is_empty() {
        println!("failures:\n    {}", failed.join("\n    "));
        std::process::exit(101);
    }
}
