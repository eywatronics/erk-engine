//! The raster (p1-contract §1.1): it paints prepared frames and nothing
//! else. It holds no document, only its font and image tables (tables.rs),
//! filled from the frames' table updates.
//!
//! It paints with vello_cpu into frames for the host, or with vello_hybrid
//! into the host's window (M2.5). Starting the GPU takes seconds on a cold
//! start, so a raster on a window paints on the CPU until the GPU is ready,
//! then paints its last frame again there. When the GPU path is lost it
//! goes back to the CPU, that frame too.
//!
//! [`RasterThread`] runs a raster on a thread of its own, as the embedding
//! layer does.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::list::Prepared;
#[cfg(feature = "gpu")]
use crate::messages::Raster;
use crate::messages::{Frame, Painted};
use crate::paint;
use crate::tables::Tables;

/// How often a raster whose GPU is starting looks whether it is ready.
pub(crate) const GPU_POLL: Duration = Duration::from_millis(50);

/// How a raster starts: on the CPU, or on the CPU until the GPU path it is
/// starting is ready.
pub(crate) enum Start {
    Cpu,
    #[cfg(feature = "gpu")]
    Gpu(Receiver<Result<crate::gpu::Gpu, String>>),
}

/// What draws the frames.
#[cfg(feature = "gpu")]
enum Painter {
    /// vello_cpu: frames with their pixels go to the host.
    Cpu,
    /// vello_hybrid: frames go to the window.
    Gpu(Box<crate::gpu::Gpu>),
}

pub(crate) struct Rasterizer {
    tables: Tables,
    #[cfg(feature = "gpu")]
    painter: Painter,
    #[cfg(feature = "gpu")]
    starting: Option<Receiver<Result<crate::gpu::Gpu, String>>>,
    /// The last frame painted, its table updates applied: painted again
    /// when the GPU path takes over.
    last: Option<Prepared>,
    /// The last frame painted on the CPU: its tiles and its pixels, which
    /// the next frame paints again only where it differs (M5.6).
    cpu_frame: Option<(crate::damage::Tiles, Vec<u8>)>,
    /// The glyph outlines and hinting instances the CPU frames painted,
    /// kept for the next (`paint::paint_with`); vello_cpu drops those
    /// unused for a while.
    glyphs: vello_cpu::Resources,
}

impl Rasterizer {
    pub(crate) fn new(start: Start) -> Self {
        Self {
            tables: Tables::default(),
            #[cfg(feature = "gpu")]
            painter: Painter::Cpu,
            #[cfg(feature = "gpu")]
            starting: match start {
                Start::Gpu(starting) => Some(starting),
                Start::Cpu => None,
            },
            #[cfg(not(feature = "gpu"))]
            last: {
                let Start::Cpu = start;
                None
            },
            #[cfg(feature = "gpu")]
            last: None,
            cpu_frame: None,
            glyphs: vello_cpu::Resources::new(),
        }
    }

    /// Start on `window`'s GPU, painting on the CPU until it is ready. Call
    /// it on the thread that runs the window's event loop: some platforms
    /// give a window's handle only there. Also returns what to tell the
    /// host at once: why it paints on the CPU, when the GPU path cannot
    /// start at all.
    #[cfg(feature = "gpu")]
    pub(crate) fn on_window(
        window: std::sync::Arc<dyn crate::gpu::Window>,
        backends: wgpu::Backends,
    ) -> (Self, Vec<Painted>) {
        // The surface is made here, on the window's thread. Finding an
        // adapter and making a device takes seconds on a cold start (2-3 s
        // measured with a desktop GPU): that runs on a thread of its own.
        let start = match crate::gpu::Gpu::surface(window, backends) {
            Ok(surface) => {
                let (done, starting) = channel();
                let started = std::thread::Builder::new()
                    .name("erk-gpu-start".to_owned())
                    .spawn(move || {
                        let _ = done.send(crate::gpu::Gpu::for_surface(surface));
                    });
                match started {
                    Ok(_) => Ok(Start::Gpu(starting)),
                    Err(error) => Err(format!("no thread to start the GPU path: {error}")),
                }
            }
            Err(reason) => Err(reason),
        };
        match start {
            Ok(start) => (Self::new(start), Vec::new()),
            Err(reason) => (
                Self::new(Start::Cpu),
                vec![Painted::Raster(Raster::Cpu { reason })],
            ),
        }
    }

    /// Whether the GPU path is still starting: the caller should call
    /// [`Rasterizer::poll`] now and then.
    pub(crate) fn starting(&self) -> bool {
        #[cfg(feature = "gpu")]
        return self.starting.is_some();
        #[cfg(not(feature = "gpu"))]
        false
    }

    /// See whether the GPU path has started: if it has, say so and paint
    /// the last frame again there; if it failed, say why.
    pub(crate) fn poll(&mut self) -> Vec<Painted> {
        #[cfg(feature = "gpu")]
        if let Some(done) = &self.starting {
            let result = match done.try_recv() {
                Ok(result) => result,
                Err(std::sync::mpsc::TryRecvError::Empty) => return Vec::new(),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Err("the GPU start stopped".to_owned())
                }
            };
            self.starting = None;
            return match result {
                Ok(gpu) => {
                    let adapter = gpu.adapter.clone();
                    self.painter = Painter::Gpu(Box::new(gpu));
                    let mut out = vec![Painted::Raster(Raster::Gpu { adapter })];
                    if let Some(last) = self.last.take() {
                        out.extend(self.paint(last));
                    }
                    out
                }
                Err(reason) => vec![Painted::Raster(Raster::Cpu { reason })],
            };
        }
        Vec::new()
    }

    /// Bring the tables up to date for `prepared` and paint it: a frame
    /// with its pixels on the CPU, a presented one on the GPU.
    pub(crate) fn paint(&mut self, mut prepared: Prepared) -> Vec<Painted> {
        self.tables.apply(std::mem::take(&mut prepared.updates));
        let mut out = Vec::new();
        #[cfg(feature = "gpu")]
        if let Painter::Gpu(gpu) = &mut self.painter {
            let drawn = gpu.render(
                &prepared.list,
                &self.tables,
                prepared.width,
                prepared.height,
                prepared.scale,
            );
            match drawn {
                Ok(()) => {
                    self.cpu_frame = None;
                    out.push(Painted::Presented {
                        width: prepared.width,
                        height: prepared.height,
                    });
                    self.last = Some(prepared);
                    return out;
                }
                // The GPU path is lost: on with vello_cpu, this frame too.
                Err(reason) => {
                    self.painter = Painter::Cpu;
                    out.push(Painted::Raster(Raster::Cpu { reason }));
                }
            }
        }
        let (width, height, scale) = (prepared.width, prepared.height, prepared.scale);
        let tiles = crate::damage::Tiles::of(&prepared.list, width, height, scale);
        // The last frame painted again where it differs, or a whole frame.
        let pixels = match self.cpu_frame.take().and_then(|(before, pixels)| {
            tiles.damage_to_paint(&before).map(|areas| (areas, pixels))
        }) {
            Some((areas, mut pixels)) => {
                paint::paint_damage(
                    &prepared.list,
                    &self.tables,
                    (width, height, scale),
                    &areas,
                    &mut pixels,
                    &mut self.glyphs,
                );
                pixels
            }
            None => paint::paint_with(
                &prepared.list,
                &self.tables,
                width,
                height,
                scale,
                &mut self.glyphs,
            )
            .data_as_u8_slice()
            .to_vec(),
        };
        self.cpu_frame = Some((tiles, pixels.clone()));
        let frame = Frame::new(width, height, pixels, prepared.list.dump())
            .painted_with_resources_pending(prepared.pending);
        out.push(Painted::Frame(frame));
        self.last = Some(prepared);
        out
    }

    /// The last frame painted on the CPU once more, as it was painted: for
    /// a host that let its copy go. Nothing before the first CPU frame, or
    /// once the GPU draws.
    fn again(&self) -> Option<Painted> {
        let ((_, pixels), last) = (self.cpu_frame.as_ref()?, self.last.as_ref()?);
        let frame = Frame::new(last.width, last.height, pixels.clone(), last.list.dump())
            .painted_with_resources_pending(last.pending);
        Some(Painted::Frame(frame))
    }

    /// Skip `prepared` for a newer frame: its table updates still apply.
    fn skip(&mut self, prepared: Prepared) {
        self.tables.apply(prepared.updates);
    }
}

enum ToRaster {
    Paint(Prepared),
    Skip(Prepared),
    Again,
    Shutdown,
}

/// A raster on a thread of its own: frames go in with
/// [`RasterThread::paint`], and what was painted goes to the sink it was
/// started with, on the raster's thread: a channel's sender, or a window
/// event loop's proxy.
pub struct RasterThread {
    to: Sender<ToRaster>,
    handle: Option<JoinHandle<()>>,
}

impl RasterThread {
    /// A raster that paints on the CPU, into frames for the host.
    pub fn cpu(sink: impl FnMut(Painted) + Send + 'static) -> Self {
        Self::start(|| (Rasterizer::new(Start::Cpu), Vec::new()), sink)
    }

    /// A raster that paints into `window` on the GPU (p1-contract §7: the
    /// host's window), on the CPU while the GPU starts or when it cannot.
    /// Call it on the thread that runs the window's event loop: some
    /// platforms give a window's handle only there.
    #[cfg(feature = "gpu")]
    pub fn on_window(
        window: impl crate::gpu::Window,
        sink: impl FnMut(Painted) + Send + 'static,
    ) -> Self {
        Self::on_window_with(
            std::sync::Arc::new(window),
            crate::gpu::WINDOW_BACKENDS,
            sink,
        )
    }

    /// [`RasterThread::on_window`] through OpenGL rather than the
    /// platform's own graphics API (on Windows DX12): less memory, slower
    /// painting ([`crate::gpu::GL_BACKENDS`]). Without GL it paints on the
    /// CPU.
    #[cfg(feature = "gpu")]
    pub fn on_window_gl(
        window: impl crate::gpu::Window,
        sink: impl FnMut(Painted) + Send + 'static,
    ) -> Self {
        Self::on_window_with(std::sync::Arc::new(window), crate::gpu::GL_BACKENDS, sink)
    }

    #[cfg(feature = "gpu")]
    pub(crate) fn on_window_with(
        window: std::sync::Arc<dyn crate::gpu::Window>,
        backends: wgpu::Backends,
        sink: impl FnMut(Painted) + Send + 'static,
    ) -> Self {
        let (rasterizer, told) = Rasterizer::on_window(window, backends);
        Self::start(move || (rasterizer, told), sink)
    }

    fn start(
        make: impl FnOnce() -> (Rasterizer, Vec<Painted>) + Send + 'static,
        mut sink: impl FnMut(Painted) + Send + 'static,
    ) -> Self {
        let (to, inbox) = channel();
        let handle = std::thread::Builder::new()
            .name("erk-raster".to_owned())
            .spawn(move || {
                let (rasterizer, told) = make();
                told.into_iter().for_each(&mut sink);
                run(rasterizer, &inbox, &mut sink);
            })
            .expect("the raster thread starts");
        Self {
            to,
            handle: Some(handle),
        }
    }

    /// Paint `prepared`. A frame still queued when a newer one arrives is
    /// skipped.
    pub fn paint(&self, prepared: Prepared) {
        // A raster that has stopped paints nothing.
        let _ = self.to.send(ToRaster::Paint(prepared));
    }

    /// Do not paint `prepared`, a newer frame will be; its table updates
    /// still reach the raster, which the next frames rely on.
    pub fn skip(&self, prepared: Prepared) {
        let _ = self.to.send(ToRaster::Skip(prepared));
    }

    /// Send the last CPU frame again, its pixels as the raster keeps them
    /// for painting the next one: a window that shows a frame need not
    /// keep a copy of its own (M5.13), and asks for it when the screen
    /// lost it. Nothing comes before the first CPU frame or on the GPU,
    /// and a frame being painted comes in its place.
    pub fn again(&self) {
        let _ = self.to.send(ToRaster::Again);
    }
}

impl Drop for RasterThread {
    fn drop(&mut self) {
        let _ = self.to.send(ToRaster::Shutdown);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn run(mut rasterizer: Rasterizer, inbox: &Receiver<ToRaster>, sink: &mut impl FnMut(Painted)) {
    loop {
        let first = if rasterizer.starting() {
            match inbox.recv_timeout(GPU_POLL) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match inbox.recv() {
                Ok(message) => Some(message),
                Err(_) => return,
            }
        };
        let mut out = rasterizer.poll();
        // Only the newest of the queued frames is painted.
        let mut newest = None;
        let mut again = false;
        let mut message = first;
        while let Some(current) = message {
            match current {
                ToRaster::Paint(prepared) => {
                    if let Some(older) = newest.replace(prepared) {
                        rasterizer.skip(older);
                    }
                }
                ToRaster::Skip(prepared) => {
                    // Its updates come before any newer frame's.
                    if let Some(older) = newest.take() {
                        rasterizer.skip(older);
                    }
                    rasterizer.skip(prepared);
                }
                ToRaster::Again => again = true,
                ToRaster::Shutdown => return,
            }
            message = inbox.try_recv().ok();
        }
        if let Some(prepared) = newest {
            out.extend(rasterizer.paint(prepared));
        } else if again {
            out.extend(rasterizer.again());
        }
        out.into_iter().for_each(&mut *sink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;

    fn frame(painted: Vec<Painted>) -> Frame {
        painted
            .into_iter()
            .find_map(|painted| match painted {
                Painted::Frame(frame) => Some(frame),
                _ => None,
            })
            .expect("a CPU raster paints frames")
    }

    #[test]
    fn a_skipped_frames_table_updates_still_apply() {
        // The first frame brings the face; the second, painted in its
        // place, names it without sending it again.
        let mut engine = Engine::new();
        engine.load_html(r#"<p style="font-size: 30px">Erk</p>"#);
        engine.resize(120, 80);
        let (first, _) = engine.prepare();
        engine.resize(121, 80);
        let (second, _) = engine.prepare();
        let (first, second) = (first.unwrap(), second.unwrap());
        assert!(!first.updates.is_empty() && second.updates.is_empty());
        let mut skipping = Rasterizer::new(Start::Cpu);
        skipping.skip(first);
        let painted = frame(skipping.paint(second));
        assert!(
            painted.rgba().chunks(4).any(|pixel| pixel[0] < 128),
            "the text is painted"
        );
    }

    fn prepared(html: &str, width: u16) -> Prepared {
        let mut engine = Engine::new();
        engine.load_html(html);
        engine.resize(width, 60);
        engine.prepare().0.expect("a frame")
    }

    #[test]
    fn the_last_cpu_frame_comes_again_as_it_was_painted() {
        let mut rasterizer = Rasterizer::new(Start::Cpu);
        assert!(rasterizer.again().is_none(), "nothing painted yet");
        let painted = frame(rasterizer.paint(prepared(
            r#"<p style="font-size: 30px; color: red">Erk</p>"#,
            90,
        )));
        let again = frame(rasterizer.again().into_iter().collect());
        assert_eq!(
            (again.width(), again.height(), again.rgba()),
            (painted.width(), painted.height(), painted.rgba())
        );
        assert_eq!(again.display_list(), painted.display_list());
        assert_eq!(again.resources_pending(), painted.resources_pending());
    }

    /// How many glyph outlines `glyphs` keeps for fonts without variations:
    /// vello_cpu (pinned) shows the count only in its debug form.
    fn outlines(glyphs: &vello_cpu::Resources) -> usize {
        let shown = format!("{glyphs:?}");
        let count = shown
            .split("static_map: ")
            .nth(1)
            .expect("vello_cpu shows its outline cache");
        count
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|digits| digits.parse().ok())
            .expect("a count")
    }

    #[test]
    fn the_raster_keeps_the_outlines_of_the_glyphs_it_painted() {
        // Hinting a glyph costs more than painting it: on B20 the outlines
        // were most of a frame painted again where a field changed. The
        // raster keeps them from one frame to the next, a whole frame's
        // and a frame's painted again where it changed.
        let mut engine = Engine::new();
        engine.load_html(r#"<p id=p style="font-size: 20px; margin: 0">aa</p>"#);
        engine.resize(400, 300);
        let mut rasterizer = Rasterizer::new(Start::Cpu);
        frame(rasterizer.paint(engine.prepare().0.expect("a frame")));
        let first = outlines(&rasterizer.glyphs);
        assert!(first > 0, "the first frame's outlines are kept");
        let p = engine.query(None, "#p").unwrap().unwrap();
        engine.set_text(p, "ab").unwrap();
        let prepared = engine.prepare().0.expect("a frame");
        let before = rasterizer
            .cpu_frame
            .as_ref()
            .map(|(tiles, _)| tiles.clone());
        let tiles = crate::damage::Tiles::of(&prepared.list, 400, 300, prepared.scale);
        assert!(
            before
                .and_then(|before| tiles.damage_to_paint(&before))
                .is_some(),
            "the second frame is painted again where it changed"
        );
        frame(rasterizer.paint(prepared));
        assert!(
            outlines(&rasterizer.glyphs) > first,
            "the new glyph's outline joins the kept ones"
        );
    }

    #[test]
    fn a_raster_asked_again_sends_its_frame_once() {
        let (sink, painted) = std::sync::mpsc::channel();
        let raster = RasterThread::cpu(move |done| {
            let _ = sink.send(done);
        });
        let wait = || {
            frame(vec![
                painted
                    .recv_timeout(std::time::Duration::from_secs(30))
                    .expect("a frame"),
            ])
        };
        raster.again();
        raster.paint(prepared("<p>Erk</p>", 80));
        let first = wait();
        raster.again();
        let again = wait();
        assert_eq!(again.rgba(), first.rgba());
        drop(raster);
        assert!(painted.try_recv().is_err(), "nothing more was sent");
    }
}

#[cfg(all(test, feature = "gpu"))]
mod gpu_tests {
    use std::sync::Arc;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use wgpu::rwh::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle};

    use super::*;
    use crate::engine::Engine;

    /// A window that gives no handle, as one on a machine where the GPU
    /// path cannot start.
    #[derive(Debug)]
    struct NoWindow;

    impl HasWindowHandle for NoWindow {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            Err(HandleError::Unavailable)
        }
    }

    impl HasDisplayHandle for NoWindow {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            Err(HandleError::Unavailable)
        }
    }

    #[test]
    fn without_the_gpu_path_the_raster_still_paints_frames() {
        for backends in [wgpu::Backends::all(), wgpu::Backends::empty()] {
            let (sink, painted) = channel();
            let raster = RasterThread::on_window_with(Arc::new(NoWindow), backends, move |p| {
                let _ = sink.send(p);
            });
            let patience = Duration::from_secs(60);
            match painted.recv_timeout(patience) {
                Ok(Painted::Raster(Raster::Cpu { reason })) => {
                    assert!(!reason.is_empty(), "{backends:?}");
                }
                Ok(_) => panic!("{backends:?}: the raster was not told first"),
                Err(error) => panic!("{backends:?}: {error:?}"),
            }
            let mut engine = Engine::new();
            engine.load_html(r#"<html style="background: #123456"></html>"#);
            engine.resize(8, 4);
            raster.paint(engine.prepare().0.expect("a frame"));
            let frame = loop {
                match painted.recv_timeout(patience) {
                    Ok(Painted::Frame(frame)) => break frame,
                    Ok(Painted::Presented { .. }) => panic!("presented without a GPU"),
                    Ok(_) => {}
                    Err(error) => panic!("{backends:?}: no frame: {error:?}"),
                }
            };
            assert_eq!(&frame.rgba()[..4], &[0x12, 0x34, 0x56, 255]);
        }
    }
}
