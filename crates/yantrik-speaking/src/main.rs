//! No arguments, no filenames from the pipe, no text on stderr, nothing said kept anywhere.
use std::io::{self};
use std::os::fd::AsFd;
use std::path::Path;
use std::process::ExitCode;

use yantrik_sealed_pipe::Error;
use yantrik_speaking::{engine, espeak::Espeak, server, speak, ADDRESS_SPACE};

fn main() -> ExitCode {
    if run().is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run() -> Result<(), Error> {
    for (resource, bytes) in [(libc::RLIMIT_CORE, 0), (libc::RLIMIT_AS, ADDRESS_SPACE)] {
        let lim = libc::rlimit { rlim_cur: bytes, rlim_max: bytes };
        // SAFETY: the limit lives through the call and applies only to this process.
        if unsafe { libc::setrlimit(resource, &lim) } != 0 {
            return Err(Error::Unavailable);
        }
    }
    let input = io::stdin().as_fd().try_clone_to_owned().map_err(|_| Error::Stopped)?;
    let output = io::stdout().as_fd().try_clone_to_owned().map_err(|_| Error::Stopped)?;
    let mut model = engine::Kokoro::load(Path::new("/hearing/libonnxruntime.so"), Path::new("/model/model_quantized.onnx")).map_err(|_| Error::Unavailable)?;
    let style = engine::load_style(Path::new("/model/voices/af_heart.bin")).map_err(|_| Error::Unavailable)?;
    server::serve(std::fs::File::from(input), std::fs::File::from(output), |text| speak::speak(text, &Espeak, &style, &mut model))
}
