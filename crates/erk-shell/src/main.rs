//! Erk Engine shell: opens a local HTML file in a window, or paints it to a
//! PNG without one.
//!
//! ```text
//! erk [--cpu | --gl] [--watch] <file.html>
//! erk --screenshot <out.png> <file.html>
//! ```
//!
//! The shell is the first host of the `erk` crate: it reads the file and
//! serves the page's resources, and runs the counter demo's logic. The
//! engine does no I/O of its own; resources, time and configuration come
//! from the host.

mod counter;
mod resources;
mod watch;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use erk::{App, Config, LogLevel};

use crate::resources::Provider;
use crate::watch::{Reload, Served};

const USAGE: &str = "\
usage: erk [--cpu | --gl] [--watch] <file.html>
       erk --screenshot <out.png> <file.html>
       erk --help

Opens <file.html> in a window; images and style sheets come from its
directory. F12 opens DevTools.

  --cpu         draw with the CPU instead of the GPU
  --gl          draw on the GPU through OpenGL
  --watch       show changes to the page's files as they are saved: a style
                sheet or an image keeps the page's state (typed text, focus,
                selection), the HTML file loads the page again
  --screenshot  paint the page without a window, as the window would, to a
                PNG of 800x600
  --help        print this
";

/// Screenshot size, the same as the golden images.
const SCREENSHOT_WIDTH: u32 = 800;
const SCREENSHOT_HEIGHT: u32 = 600;

/// How many turns a screenshot waits for resources that arrive later.
const SCREENSHOT_TURNS: u64 = 8;

enum Command {
    /// `gpu`: draw on the GPU when the machine can (`--cpu` turns it
    /// off); `gl`: through OpenGL (`--gl`); `watch`: show the page's files
    /// as they change (`--watch`).
    Window {
        page: PathBuf,
        gpu: bool,
        gl: bool,
        watch: bool,
    },
    Screenshot {
        out: PathBuf,
        page: PathBuf,
    },
    Help,
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let args: Vec<String> = args.collect();
    let usage = || USAGE.to_owned();
    match &args[..] {
        [help] if help == "--help" => return Ok(Command::Help),
        [flag, out, page] if flag == "--screenshot" => {
            return Ok(Command::Screenshot {
                out: out.into(),
                page: page.into(),
            });
        }
        _ => {}
    }
    let (mut renderer, mut watch, mut page) = (None, false, None);
    for arg in args {
        match arg.as_str() {
            "--cpu" | "--gl" if renderer.is_none() => renderer = Some(arg),
            "--watch" if !watch => watch = true,
            _ if !arg.starts_with("--") && page.is_none() => page = Some(arg),
            _ => return Err(usage()),
        }
    }
    let gl = renderer.as_deref() == Some("--gl");
    Ok(Command::Window {
        page: page.ok_or_else(usage)?.into(),
        gpu: renderer.as_deref() != Some("--cpu"),
        gl,
        watch,
    })
}

fn main() -> ExitCode {
    let command = match parse_args(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(usage) => {
            eprintln!("{usage}");
            return ExitCode::from(2);
        }
    };
    let result = match command {
        Command::Window {
            page,
            gpu,
            gl,
            watch,
        } => read_page(&page).and_then(|html| window(&page, &html, gpu, gl, watch)),
        Command::Screenshot { out, page } => {
            read_page(&page).and_then(|html| screenshot(&page, &html, &out))
        }
        Command::Help => {
            print!("{USAGE}");
            Ok(())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("erk: {message}");
            ExitCode::FAILURE
        }
    }
}

fn read_page(page: &Path) -> Result<String, String> {
    std::fs::read_to_string(page).map_err(|e| format!("cannot read {}: {e}", page.display()))
}

/// The app's messages, on standard error: how the window draws, refused
/// resources.
fn log(_: LogLevel, message: &str) {
    eprintln!("erk: {message}");
}

/// Open `page` (already read as `html`) in a window and run until it
/// closes; with `watch`, showing its files as they change.
fn window(page: &Path, html: &str, gpu: bool, gl: bool, watch: bool) -> Result<(), String> {
    let title = format!(
        "Erk — {}",
        page.file_name().map_or_else(
            || page.display().to_string(),
            |name| name.to_string_lossy().into_owned()
        )
    );
    let mut app = App::new(Config {
        title: title.clone(),
        gpu,
        gl,
        log_level: LogLevel::Info,
        ..Config::default()
    })
    .map_err(|status| format!("cannot make the app: {status:?}"))?;
    let served = watch.then(Served::default);
    open(&mut app, page, html, served.clone());
    // F12 opens DevTools in a second window (M7 plan, decision 7).
    erk_devtools::enable(&mut app, devtools_options(&title, gpu, gl));
    let Some(served) = served else {
        return app.run().map_err(|error| error.to_string());
    };
    // The window's loop is the host's here, to read the files between its
    // turns (M7.5): `run` would keep it until the window closes.
    let mut reload = Reload::new(page, served);
    let clock = Instant::now();
    let now = || u64::try_from(clock.elapsed().as_nanos()).unwrap_or(u64::MAX);
    watch::drive(&mut app, &mut reload, now, |app, wait| app.pump(Some(wait)))
        .map_err(|error| error.to_string())
}

/// DevTools for the window titled `title`, drawn as the window is.
fn devtools_options(title: &str, gpu: bool, gl: bool) -> erk_devtools::Options {
    let defaults = erk_devtools::Options::default();
    erk_devtools::Options {
        config: Config {
            title: format!("DevTools — {title}"),
            gpu,
            gl,
            ..defaults.config
        },
        ..defaults
    }
}

/// Paint `html` without a window, as the window would, and write the frame
/// as a PNG once every resource request has been answered.
fn screenshot(page: &Path, html: &str, out: &Path) -> Result<(), String> {
    let mut app = App::headless(Config {
        width: SCREENSHOT_WIDTH,
        height: SCREENSHOT_HEIGHT,
        ..Config::default()
    })
    .map_err(|status| format!("cannot make the app: {status:?}"))?;
    open(&mut app, page, html, None);
    for turn in 0..SCREENSHOT_TURNS {
        app.tick(turn);
        if app.frame().is_some_and(|frame| !frame.resources_pending()) {
            break;
        }
    }
    let frame = app.frame().ok_or("nothing was painted")?;
    let png = frame.to_png().ok_or("the frame has no pixels")?;
    std::fs::write(out, png).map_err(|e| format!("cannot write {}: {e}", out.display()))
}

/// Load `html`, with the page's directory as its resources and the counter
/// demo's host on the pages that have one; the files served are noted in
/// `served`, for `--watch`.
fn open(app: &mut App, page: &Path, html: &str, served: Option<Served>) {
    app.set_log(log);
    let provider = Provider::for_page(page);
    let provider = match served {
        Some(served) => provider.recording(served),
        None => provider,
    };
    app.set_resource_provider(move |_, request, responder| provider.answer(request, responder));
    app.load_html(html);
    counter::install(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, String> {
        parse_args(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn a_single_path_opens_a_window() {
        assert!(matches!(
            parse(&["sayfa.html"]),
            Ok(Command::Window {
                gpu: true,
                gl: false,
                watch: false,
                ..
            })
        ));
        assert!(matches!(
            parse(&["--cpu", "sayfa.html"]),
            Ok(Command::Window {
                gpu: false,
                gl: false,
                ..
            })
        ));
        assert!(matches!(
            parse(&["--gl", "sayfa.html"]),
            Ok(Command::Window {
                gpu: true,
                gl: true,
                ..
            })
        ));
        assert!(parse(&["--cpu"]).is_err());
        assert!(parse(&["--gl"]).is_err());
        assert!(parse(&["--gpu", "sayfa.html"]).is_err());
    }

    #[test]
    fn watch_goes_with_the_window_and_its_renderer() {
        for args in [
            &["--watch", "sayfa.html"][..],
            &["sayfa.html", "--watch"],
            &["--cpu", "--watch", "sayfa.html"],
            &["--watch", "--gl", "sayfa.html"],
        ] {
            let Ok(Command::Window {
                page,
                gpu,
                gl,
                watch: true,
            }) = parse(args)
            else {
                panic!("{args:?} watches a window");
            };
            assert_eq!(page, PathBuf::from("sayfa.html"));
            assert_eq!(gpu, !args.contains(&"--cpu"), "{args:?}");
            assert_eq!(gl, args.contains(&"--gl"), "{args:?}");
        }
        for args in [
            &["--watch"][..],
            &["--watch", "--watch", "sayfa.html"],
            &["--cpu", "--gl", "sayfa.html"],
            &["--watch", "a.html", "b.html"],
            &["--watch", "--screenshot", "o.png", "p.html"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn help_is_asked_for_and_names_every_flag() {
        assert!(matches!(parse(&["--help"]), Ok(Command::Help)));
        assert!(parse(&["--help", "sayfa.html"]).is_err());
        for flag in ["--cpu", "--gl", "--watch", "--screenshot", "--help"] {
            assert!(USAGE.contains(&format!("  {flag} ")), "{flag}");
        }
    }

    #[test]
    fn screenshot_takes_an_output_and_a_page() {
        let Ok(Command::Screenshot { out, page }) = parse(&["--screenshot", "o.png", "p.html"])
        else {
            panic!("expected a screenshot command");
        };
        assert_eq!(
            (out, page),
            (PathBuf::from("o.png"), PathBuf::from("p.html"))
        );
    }

    #[test]
    fn anything_else_is_a_usage_error() {
        for args in [
            &[][..],
            &["--screenshot"],
            &["--screenshot", "o.png"],
            &["a", "b"],
            &["--screenshot", "o.png", "p.html", "q.html"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn devtools_opens_on_f12_drawn_as_the_window_is() {
        let options = devtools_options("Erk — sayfa.html", true, true);
        assert_eq!(options.key, Some(erk::Key::Function(12)));
        assert_eq!(options.config.title, "DevTools — Erk — sayfa.html");
        assert!(options.config.gpu && options.config.gl);
        let options = devtools_options("t", false, false);
        assert!(!options.config.gpu && !options.config.gl);
        // The rest is DevTools' own: its size, not the page's.
        let defaults = erk_devtools::Options::default();
        assert_eq!(
            (options.config.width, options.config.height),
            (defaults.config.width, defaults.config.height)
        );
    }
}
