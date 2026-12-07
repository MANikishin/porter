//! Public identity of Porter: names that tie the binary to a published home.
//!
//! Decided 2026-12-07 (spec `docs/superpowers/specs/2026-11-26-porter-v2-design.md`,
//! §12a and its key decisions log): the project is published from
//! `github.com/MANikishin/porter`. The rest of the code reads these names
//! from this module only.

/// Reverse-DNS stem shared by the launchd label, the systemd unit and the
/// Windows scheduled task.
pub const SERVICE_LABEL_STEM: &str = "io.github.manikishin.porter";

/// Stems the daemon was installed under before: `porter daemon install` and
/// `uninstall` remove Porter's own service found under one of them, and
/// `porter status` says when one is left. `org.example.porter` was the
/// placeholder until the public identity was decided.
pub const LEGACY_SERVICE_LABEL_STEMS: &[&str] = &["org.example.porter"];

/// Where the v2 registry JSON schema is published (`$id`).
pub const SCHEMA_URL: &str =
    "https://raw.githubusercontent.com/MANikishin/porter/main/schema/porter-registry.v2.json";

/// Homebrew tap the formula is published from (the repository
/// `MANikishin/homebrew-porter`).
pub const HOMEBREW_TAP: &str = "MANikishin/porter";
