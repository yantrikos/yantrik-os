//! `yantrik-gesture`: serve | replay <stream.jsonl> | gen-streams <dir> | bench ...

use std::io::BufReader;
use std::os::fd::FromRawFd;
use std::path::PathBuf;
use std::sync::Arc;
use yantrik_gesture::service::{LandmarkSource, OpenError, Service, Sink, Why};
use yantrik_gesture::{socket, stream, synth, Classifier, Config};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("gen-streams") => gen_streams(args.get(1).map(String::as_str)),
        Some("replay") => replay(args.get(1).map(String::as_str)),
        Some("serve") => serve(&args[1..]),
        #[cfg(feature = "models")]
        Some("bench") => bench::run(&args[1..]),
        _ => Err("usage: yantrik-gesture serve [--stream FILE] [--control-fd N] | replay FILE | gen-streams DIR | bench [--image F] [--size WxH] [--threads N]".into()),
    };
    if let Err(e) = r {
        eprintln!("yantrik-gesture: {e}");
        std::process::exit(2);
    }
}

fn gen_streams(dir: Option<&str>) -> Result<(), String> {
    let dir = PathBuf::from(dir.ok_or("gen-streams DIR")?);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (name, steps, want) in synth::recorded_set() {
        let f =
            std::fs::File::create(dir.join(format!("{name}.jsonl"))).map_err(|e| e.to_string())?;
        stream::write(std::io::BufWriter::new(f), &steps).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(format!("{name}.expect")), want.join("\n") + "\n")
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn replay(file: Option<&str>) -> Result<(), String> {
    let f = std::fs::File::open(file.ok_or("replay FILE")?).map_err(|e| e.to_string())?;
    let steps = stream::read(BufReader::new(f))?;
    let mut c = Classifier::new(Config::default());
    for s in &steps {
        for g in c.update(s.t, &s.to_hands()?) {
            print!("{}", g.wire());
        }
    }
    Ok(())
}

/// `serve [--stream FILE] [--control-fd N]`
///
/// Live capture is allowed only with `--control-fd N`: an fd the shell inherited to this process
/// (one end of a socket pair it made), which no other process can reach. Without it the service
/// takes only `--stream` (a recording, no camera) and a bound socket, which any process of the
/// same user could connect to first.
fn serve(args: &[String]) -> Result<(), String> {
    let arg = |name: &str| args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone());
    let stream_file = arg("--stream").map(PathBuf::from);
    let hub = match arg("--control-fd") {
        Some(n) => {
            let fd: i32 = n.parse().map_err(|_| "--control-fd wants a number")?;
            // SAFETY: the shell passed this fd to us for this purpose and nothing else here owns it.
            let s = unsafe { std::os::unix::net::UnixStream::from_raw_fd(fd) };
            Arc::new(socket::Hub::from_control(s))
        }
        None if stream_file.is_some() => Arc::new(socket::Hub::bind(&socket::default_path()?)?),
        None => {
            return Err(
                "no --control-fd: live capture only starts for the shell that launched this \
                 service, over the channel it inherited (use --stream FILE for a recording)"
                    .into(),
            )
        }
    };
    let sink: Arc<dyn Sink> = hub.clone();
    let open: yantrik_gesture::service::Opener = Box::new(
        move |cancel| -> Result<Box<dyn LandmarkSource>, OpenError> {
            if let Some(f) = &stream_file {
                let file = std::fs::File::open(f)
                    .map_err(|e| OpenError::new(Why::Device, format!("{}: {e}", f.display())))?;
                let steps = stream::read(BufReader::new(file))
                    .map_err(|e| OpenError::new(Why::Device, e))?;
                return Ok(Box::new(stream::Replay::new(steps)));
            }
            live(cancel)
        },
    );
    let mut svc = Service::new(open, sink, Config::default());
    svc.serve(&hub);
    Ok(())
}

/// Models first, then the camera: a model that will not load never lights the camera, and the
/// light (the `open` status) follows the device, which is opened last and closed first.
#[cfg(all(feature = "camera", feature = "models"))]
fn live(cancel: &std::sync::atomic::AtomicBool) -> Result<Box<dyn LandmarkSource>, OpenError> {
    use std::sync::atomic::Ordering;
    let stopped = || OpenError::new(Why::Cancelled, "gesture mode went off while starting");
    let dev = std::env::var("YANTRIK_GESTURE_DEVICE").unwrap_or_else(|_| "/dev/video0".into());
    let (w, h) = (320, 240);
    let tracker = yantrik_gesture::engine::Tracker::load(&yantrik_gesture::engine::model_dir(), 1)
        .map_err(|e| OpenError::new(Why::Model, e))?;
    if cancel.load(Ordering::SeqCst) {
        return Err(stopped());
    }
    let cam = yantrik_gesture::capture::Camera::open(&dev, w, h)
        .map_err(|e| OpenError::new(Why::Device, e))?;
    Ok(Box::new(yantrik_gesture::engine::Live::new(cam, tracker)))
}

#[cfg(not(all(feature = "camera", feature = "models")))]
fn live(_: &std::sync::atomic::AtomicBool) -> Result<Box<dyn LandmarkSource>, OpenError> {
    Err(OpenError::new(
        Why::Device,
        "this build has no camera or models (features `camera` and `models`); use --stream",
    ))
}

#[cfg(feature = "models")]
mod bench {
    pub fn run(args: &[String]) -> Result<(), String> {
        yantrik_gesture::engine::bench::run(args)
    }
}
