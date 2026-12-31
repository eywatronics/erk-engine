//! The demo host's resource provider (p1-contract §6).
//!
//! Erk reads no file; the host does, and decides what content may reach.
//! This one serves images and style sheets by relative URL from the opened
//! page's directory and nothing outside it: an absolute path, a `file:` or any other scheme, and
//! a `..` that climbs out of the directory are refused, so a page cannot
//! read `file:///etc/passwd`. `memory://` is the scheme for assets an
//! application embeds; the demo embeds none yet, so it finds nothing.
//! Fonts are the app's own, from the system's (p1-contract §6.2); they do
//! not come here.

use std::path::{Path, PathBuf};

use erk::{ResourceKind, ResourceRequest, Responder};

use crate::watch::Served;

pub(crate) struct Provider {
    /// The opened page's directory, resolved; `None` if it cannot be.
    root: Option<PathBuf>,
    /// Where each served URL and its file go, for `--watch`.
    served: Option<Served>,
}

impl Provider {
    pub(crate) fn for_page(page: &Path) -> Self {
        let directory = page.parent().unwrap_or(Path::new("."));
        let directory = if directory.as_os_str().is_empty() {
            Path::new(".")
        } else {
            directory
        };
        Self {
            root: directory.canonicalize().ok(),
            served: None,
        }
    }

    /// Note each URL served from a file, and the file, in `served`.
    pub(crate) fn recording(self, served: Served) -> Self {
        Self {
            served: Some(served),
            ..self
        }
    }

    /// Answer `request`: the file, or missing.
    pub(crate) fn answer(&self, request: &ResourceRequest, responder: Responder) {
        match self.find(request) {
            Some((mime, data)) => responder.respond(mime, data),
            None => responder.missing(),
        }
    }

    /// The MIME type and bytes the page's directory has for `request`.
    fn find(&self, request: &ResourceRequest) -> Option<(&'static str, Vec<u8>)> {
        if request.kind == ResourceKind::Font {
            return None;
        }
        let url = request.url.trim();
        if url.starts_with("memory://") {
            return None;
        }
        // A scheme (`file:`, `http:`) or a drive letter, and absolute paths.
        if url.contains(':') || url.starts_with(['/', '\\']) {
            return None;
        }
        let path = url.split(['?', '#']).next().unwrap_or(url);
        let root = self.root.as_ref()?;
        let resolved = root.join(path).canonicalize().ok()?;
        if !resolved.starts_with(root) || !resolved.is_file() {
            return None;
        }
        let data = std::fs::read(&resolved).ok()?;
        let mime = match resolved
            .extension()
            .and_then(|extension| extension.to_str())
        {
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("css") => "text/css",
            _ => "",
        };
        if let Some(served) = &self.served {
            served.borrow_mut().push((request.url.clone(), resolved));
        }
        Some((mime, data))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn request(url: &str) -> ResourceRequest {
        ResourceRequest {
            id: 7,
            url: url.to_owned(),
            kind: ResourceKind::Image,
        }
    }

    /// A test's own directory, removed when the test ends.
    struct Base(PathBuf);

    impl Drop for Base {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A page in a fresh directory with an image beside it and a secret one
    /// level up.
    ///
    /// The tests run in parallel threads of one process, so the directory
    /// is per call, not per process: a shared one had two tests writing the
    /// same files at once, and Windows refuses a write to a file another
    /// thread has open.
    fn site() -> (Base, Provider) {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        let call = CALLS.fetch_add(1, Ordering::Relaxed);
        let base = std::env::temp_dir().join(format!("erk-provider-{}-{call}", std::process::id()));
        let site = base.join("site");
        std::fs::create_dir_all(site.join("img")).unwrap();
        std::fs::write(site.join("img/logo.png"), b"\x89PNG\r\n\x1a\nrest").unwrap();
        std::fs::write(site.join("app.css"), b"p { color: red }").unwrap();
        std::fs::write(base.join("secret.png"), b"secret").unwrap();
        let page = site.join("page.html");
        std::fs::write(&page, "<p>x</p>").unwrap();
        let provider = Provider::for_page(&page);
        (Base(base), provider)
    }

    #[test]
    fn a_relative_url_is_served_from_the_page_directory() {
        let (_base, provider) = site();
        let (mime, data) = provider
            .find(&request("img/logo.png"))
            .expect("the image is served");
        assert_eq!(mime, "image/png");
        assert!(data.starts_with(b"\x89PNG"));
    }

    #[test]
    fn nothing_outside_the_page_directory_is_served() {
        let (base, provider) = site();
        let outside = base.0.join("secret.png");
        // Inside the directory, but absolute: content names resources by
        // relative URL, never by a path on this machine.
        let inside = base.0.join("site/img/logo.png");
        for url in [
            "../secret.png",
            "img/../../secret.png",
            "file:///etc/passwd",
            "/etc/passwd",
            "http://example.com/a.png",
            "memory://logo.png",
            &outside.display().to_string(),
            &inside.display().to_string(),
        ] {
            assert!(
                provider.find(&request(url)).is_none(),
                "{url} must not be served"
            );
        }
    }

    #[test]
    fn style_sheets_come_from_the_page_directory_too() {
        let (_base, provider) = site();
        let asked = ResourceRequest {
            kind: ResourceKind::Stylesheet,
            ..request("app.css")
        };
        let (mime, data) = provider.find(&asked).expect("the sheet is served");
        assert_eq!((mime, &data[..]), ("text/css", &b"p { color: red }"[..]));
    }

    #[test]
    fn fonts_do_not_come_from_the_page_directory() {
        let (_base, provider) = site();
        let asked = ResourceRequest {
            kind: ResourceKind::Font,
            ..request("img/logo.png")
        };
        assert!(provider.find(&asked).is_none());
    }

    #[test]
    fn a_recording_provider_notes_each_served_url_and_its_file() {
        let (base, provider) = site();
        let served = Served::default();
        let provider = provider.recording(served.clone());
        for url in [
            "img/logo.png",
            "img/../app.css",
            "missing.png",
            "../secret.png",
        ] {
            let _ = provider.find(&request(url));
        }
        let site = base.join("site").canonicalize().unwrap();
        assert_eq!(
            *served.borrow(),
            [
                ("img/logo.png".to_owned(), site.join("img").join("logo.png")),
                ("img/../app.css".to_owned(), site.join("app.css")),
            ]
        );
    }
}
