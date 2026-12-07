//! The panel's static files, embedded into the binary by `build.rs` from
//! `web/dist` (spec §8), and how a path maps to one of them.

use std::borrow::Cow;
use std::collections::BTreeMap;

mod generated {
    include!(concat!(env!("OUT_DIR"), "/assets.rs"));
}

/// One file of the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub content_type: &'static str,
    pub bytes: Cow<'static, [u8]>,
}

/// The panel's files by path (`index.html`, `assets/app.js`, …).
#[derive(Debug, Clone, Default)]
pub struct Assets {
    files: BTreeMap<String, Cow<'static, [u8]>>,
}

impl Assets {
    /// The files `build.rs` embedded; empty when `web/dist` was not built.
    pub fn embedded() -> Assets {
        Assets {
            files: generated::ASSETS
                .iter()
                .map(|(name, bytes)| (name.to_string(), Cow::Borrowed(*bytes)))
                .collect(),
        }
    }

    /// Files given directly, for tests.
    pub fn from_files(files: impl IntoIterator<Item = (String, Vec<u8>)>) -> Assets {
        Assets {
            files: files
                .into_iter()
                .map(|(name, bytes)| (name, Cow::Owned(bytes)))
                .collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The file for a decoded URL path, else `index.html` (the panel routes
    /// in the browser), else `None`.
    /// The path is only a key into the set, so `..` cannot reach a file
    /// outside it; an unknown key gets the index.
    pub fn lookup(&self, path: &str) -> Option<Asset> {
        let key = path.trim_start_matches('/');
        let key = if key.is_empty() { "index.html" } else { key };
        let (name, bytes) = self
            .files
            .get_key_value(key)
            .or_else(|| self.files.get_key_value("index.html"))?;
        Some(Asset {
            content_type: content_type(name),
            bytes: bytes.clone(),
        })
    }
}

/// The content type the daemon sends for a file name (v0.1's table).
pub fn content_type(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    match ext {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript",
        "css" => "text/css",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ui() -> Assets {
        Assets::from_files([
            (
                "index.html".to_string(),
                b"<!doctype html><title>demo-ui</title>".to_vec(),
            ),
            ("assets/app.js".to_string(), b"console.log(1)".to_vec()),
            ("assets/style.css".to_string(), b"body{}".to_vec()),
        ])
    }

    #[test]
    fn a_file_is_served_with_its_type() {
        let asset = ui().lookup("/assets/app.js").unwrap();
        assert_eq!(asset.content_type, "text/javascript");
        assert_eq!(&*asset.bytes, b"console.log(1)");
        assert_eq!(
            ui().lookup("/").unwrap().content_type,
            "text/html; charset=utf-8"
        );
    }

    #[test]
    fn an_unknown_path_falls_back_to_the_index() {
        let index = ui().lookup("/index.html").unwrap();
        assert_eq!(
            ui().lookup("/services/demo").unwrap(),
            index,
            "the panel routes in the browser"
        );
        for escape in [
            "/../secret.txt",
            "/../../etc/passwd",
            "/assets/../../x",
            "/a/./b",
        ] {
            assert_eq!(
                ui().lookup(escape).unwrap(),
                index,
                "{escape}: never outside the set"
            );
        }
    }

    #[test]
    fn without_an_index_nothing_is_served() {
        let bare = Assets::from_files([("assets/app.js".to_string(), b"x".to_vec())]);
        assert!(bare.lookup("/nope").is_none());
        assert!(Assets::default().lookup("/").is_none());
        assert!(Assets::default().is_empty());
    }

    #[test]
    fn content_types_of_the_panel_files() {
        for (name, ty) in [
            ("a.html", "text/html; charset=utf-8"),
            ("a.js", "text/javascript"),
            ("a.css", "text/css"),
            ("a.svg", "image/svg+xml"),
            ("a.png", "image/png"),
            ("a.json", "application/json"),
            ("a.webmanifest", "application/manifest+json"),
            ("a.woff2", "font/woff2"),
            ("a.bin", "application/octet-stream"),
        ] {
            assert_eq!(content_type(name), ty, "{name}");
        }
    }
}
