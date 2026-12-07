//! `check`: every rule over a parsed registry, split into errors and warnings.

use std::path::Path;

use super::model::Registry;
use super::rules::{self, Level};

/// One rule violation. `path` is a JSON pointer into the file
/// (`/projects/0/services/1/port`); `parse::LineIndex` turns it into a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub rule: &'static str,
    pub message: String,
    pub path: String,
}

/// Errors make a registry invalid (exit 1); warnings are printed and exit 0.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    pub errors: Vec<Finding>,
    pub warnings: Vec<Finding>,
}

/// The rules against the real disk and home folder.
pub fn check(reg: &Registry) -> Report {
    check_with(reg, &|p| p.exists(), std::env::home_dir().as_deref())
}

/// [`check`] with the disk injected, for tests.
pub fn check_with(
    reg: &Registry,
    path_exists: &dyn Fn(&Path) -> bool,
    home: Option<&Path>,
) -> Report {
    let mut report = Report::default();
    for (level, finding) in rules::apply(reg, path_exists, home) {
        match level {
            Level::Error => report.errors.push(finding),
            Level::Warning => report.warnings.push(finding),
        }
    }
    report
}
