//! Resources (M7.4): what Erk asked the host for (p1-contract §6), oldest
//! first: the URL as the content wrote it, its kind, whether the host
//! answered, with how many bytes, and how long the answer took. Every
//! kind shows the same way, whatever asked for it. Not a network panel:
//! Erk fetches nothing, the host answers. The roadmap's panel; Chrome has
//! none of this name.

use erk::{App, Context, Node, ResourceKind, ResourceStatus, Status};

use super::list::{Entry, List, ROW, element};
use super::monitors::millis;
use super::{Panel, Shared};

pub(crate) struct Resources {
    pub(crate) list: List,
    height: f32,
}

impl Resources {
    pub(crate) fn new(window: (u32, u32)) -> Self {
        Self {
            list: List::new(true),
            height: window.1 as f32,
        }
    }
}

/// A kind as the panel names it.
fn kind_name(kind: ResourceKind) -> &'static str {
    match kind {
        ResourceKind::Image => "image",
        ResourceKind::Stylesheet => "stylesheet",
        ResourceKind::Font => "font",
    }
}

/// A size in bytes, as Chrome's Network panel gives it.
pub(crate) fn size(bytes: usize) -> String {
    if bytes < 1000 {
        format!("{bytes} B")
    } else if bytes < 1_000_000 {
        format!("{:.1} kB", bytes as f64 / 1e3)
    } else {
        format!("{:.1} MB", bytes as f64 / 1e6)
    }
}

impl Panel for Resources {
    fn title(&self) -> &'static str {
        "Resources"
    }

    fn mount(&mut self, own: &mut Context, root: Node) -> Result<(), Status> {
        let table = element(own, root, "table")?;
        let head = element(own, table, "columns")?;
        for (class, text) in [
            ("url", "Name"),
            ("kind", "Type"),
            ("status", "Status"),
            ("size", "Size"),
            ("ms", "Time"),
        ] {
            let column = own.create_element("span")?;
            own.set_attr(column, "class", class)?;
            let label = own.create_text(text);
            own.append(column, label)?;
            own.append(head, column)?;
        }
        let body = element(own, table, "grow")?;
        self.list.mount(own, body, self.height - 2.0 * ROW)
    }

    fn follow(&mut self, page: &mut Context, _: &mut Shared, _: bool) {
        let Some(records) = page.records() else {
            self.list.read(0, |_| Entry::default());
            return;
        };
        // An answer changes a request in place: the lines on screen are
        // read again each turn, and a row is painted again only if its
        // line changed.
        let resources = &records.resources;
        self.list.read(resources.len(), |at| {
            let Some(request) = resources.iter().nth(at) else {
                return Entry::default();
            };
            let (class, status, bytes) = match request.status {
                ResourceStatus::Pending => ("pending", "pending", "—".to_owned()),
                ResourceStatus::Loaded { size: bytes } => ("", "loaded", size(bytes)),
                ResourceStatus::Missing => ("missing", "missing", "—".to_owned()),
            };
            let took = request.duration_ns.map_or_else(|| "—".to_owned(), millis);
            Entry::new(class)
                .span("url", request.url.clone())
                .span("kind", kind_name(request.kind))
                .span("status", status)
                .span("size", bytes)
                .span("ms", took)
        });
    }

    fn show(&mut self, own: &mut App) {
        self.list.show(own);
    }

    fn reset(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::size;

    #[test]
    fn sizes_read_as_chromes_network_panel_gives_them() {
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1000), "1.0 kB");
        assert_eq!(size(999_949), "999.9 kB");
        assert_eq!(size(2_500_000), "2.5 MB");
    }
}
