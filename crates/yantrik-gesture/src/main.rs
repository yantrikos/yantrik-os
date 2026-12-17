//! `yantrik-gesture`: serve | replay <stream.jsonl> | gen-streams <dir> | bench ...

use std::io::BufReader;
use std::path::PathBuf;
use std::sync::Arc;
use yantrik_gesture::service::{LandmarkSource, Service, Sink};
use yantrik_gesture::{socket, stream, synth, Classifier, Config};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("gen-streams") => gen_streams(args.get(1).map(String::as_str)),
        Some("replay") => replay(args.get(1).map(String::as_str)),
        Some("serve") => serve(&args[1..]),
        #[cfg(feature = "models")]
        Some("bench") => bench::run(&args[1..]),
        _ => Err("usage: yantrik-gesture serve [--stream FILE] | replay FILE | gen-streams DIR | bench [--image F] [--size WxH] [--threads N]".into()),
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

struct Opener;

fn serve(args: &[String]) -> Result<(), String> {
    let path = socket::default_path()?;
    let hub = Arc::new(socket::Hub::bind(&path)?);
    let sink: Arc<dyn Sink> = hub.clone();
    let stream_file = args
        .windows(2)
        .find(|w| w[0] == "--stream")
        .map(|w| PathBuf::from(&w[1]));
    let open: yantrik_gesture::service::Opener =
        Box::new(move || -> Result<Box<dyn LandmarkSource>, String> {
            if let Some(f) = &stream_file {
                let file = std::fs::File::open(f).map_err(|e| format!("{}: {e}", f.display()))?;
                return Ok(Box::new(stream::Replay::new(stream::read(
                    BufReader::new(file),
                )?)));
            }
            live()
        });
    let _ = Opener;
    let mut svc = Service::new(open, sink, Config::default());
    svc.serve(&hub)
}

#[cfg(all(feature = "camera", feature = "models"))]
fn live() -> Result<Box<dyn LandmarkSource>, String> {
    let dev = std::env::var("YANTRIK_GESTURE_DEVICE").unwrap_or_else(|_| "/dev/video0".into());
    let (w, h) = (320, 240);
    let cam = yantrik_gesture::capture::Camera::open(&dev, w, h)?;
    let tracker = yantrik_gesture::engine::Tracker::load(&yantrik_gesture::engine::model_dir(), 1)?;
    Ok(Box::new(yantrik_gesture::engine::Live::new(cam, tracker)))
}

#[cfg(not(all(feature = "camera", feature = "models")))]
fn live() -> Result<Box<dyn LandmarkSource>, String> {
    Err("this build has no camera or models (features `camera` and `models`); use --stream".into())
}

#[cfg(feature = "models")]
mod bench {
    pub fn run(args: &[String]) -> Result<(), String> {
        yantrik_gesture::engine::bench::run(args)
    }
}
