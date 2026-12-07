//! `porter history`: searches the archive and the notes of every project.
use super::model::{Activity, Note, Registry};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    /// Archived activities with a service on this port, and notes that name
    /// it (alone or inside a range such as `41007-41008`).
    Port(u16),
    /// Everything archived or noted in one project.
    Project(String),
    /// Released or noted on or after this date (`YYYY-MM-DD`).
    Since(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryEntry {
    Archived(Activity),
    Note(Note),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryHit {
    pub project: String,
    pub entry: HistoryEntry,
}

impl HistoryHit {
    /// The date the hit is sorted by: `released` of an archived activity,
    /// the date of a note.
    pub fn date(&self) -> &str {
        match &self.entry {
            HistoryEntry::Archived(a) => a.released.as_deref().unwrap_or(&a.opened),
            HistoryEntry::Note(n) => &n.date,
        }
    }
}

/// Every archived activity and note that matches, newest first.
pub fn search(reg: &Registry, query: &Query) -> Vec<HistoryHit> {
    let mut hits = Vec::new();
    for p in &reg.projects {
        for a in &p.archive {
            let hit = match query {
                Query::Port(port) => a.services.iter().any(|s| s.port == *port),
                Query::Project(id) => &p.id == id,
                Query::Since(date) => a.released.as_deref().unwrap_or(&a.opened) >= date.as_str(),
            };
            if hit {
                hits.push(HistoryHit {
                    project: p.id.clone(),
                    entry: HistoryEntry::Archived(a.clone()),
                });
            }
        }
        for n in &p.notes {
            let hit = match query {
                Query::Port(port) => note_mentions(&n.note, *port),
                Query::Project(id) => &p.id == id,
                Query::Since(date) => n.date.as_str() >= date.as_str(),
            };
            if hit {
                hits.push(HistoryHit {
                    project: p.id.clone(),
                    entry: HistoryEntry::Note(n.clone()),
                });
            }
        }
    }
    // Stable: equal dates keep registry order.
    hits.sort_by(|a, b| b.date().cmp(a.date()));
    hits
}

/// Whether prose names `port`, alone or inside a range (`41007-41009`,
/// with `-`, `–` or `—`), as v1 history notes are written. Digits that are
/// part of a date (`2025-03-04`) or touch a dot (`v2.3000`, `1.5`) are not
/// ports.
fn note_mentions(text: &str, port: u16) -> bool {
    let numbers = port_like_numbers(text);
    let port = u32::from(port);
    for (k, &(_, end, n)) in numbers.iter().enumerate() {
        if n == port {
            return true;
        }
        if let Some(&(next_start, _, m)) = numbers.get(k + 1) {
            let between = text[end..next_start].trim();
            if ["-", "–", "—"].contains(&between) && n <= port && port <= m {
                return true;
            }
        }
    }
    false
}

/// Digit runs as (start, end, value), without dates and dotted numbers.
fn port_like_numbers(text: &str) -> Vec<(usize, usize, u32)> {
    let bytes = text.as_bytes();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            runs.push((start, i));
        } else {
            i += 1;
        }
    }
    // YYYY-MM-DD: three runs of 4, 2 and 2 digits joined by single dashes.
    let mut in_date = vec![false; runs.len()];
    for k in 0..runs.len().saturating_sub(2) {
        let [(a0, a1), (b0, b1), (c0, c1)] = [runs[k], runs[k + 1], runs[k + 2]];
        if a1 - a0 == 4
            && b1 - b0 == 2
            && c1 - c0 == 2
            && &text[a1..b0] == "-"
            && &text[b1..c0] == "-"
        {
            in_date[k..k + 3].iter_mut().for_each(|d| *d = true);
        }
    }
    runs.iter()
        .zip(in_date)
        .filter(|(&(start, end), in_date)| {
            let dot_before = start > 0 && bytes[start - 1] == b'.';
            let dot_after = end < bytes.len() && bytes[end] == b'.';
            !in_date && !dot_before && !dot_after
        })
        .filter_map(|(&(start, end), _)| text[start..end].parse().ok().map(|n| (start, end, n)))
        .collect()
}
