//! The model: Kokoro 82M through ONNX Runtime, loaded at run time from the library that the hearing worker brings.
use std::path::Path;

use crate::speak::{Failed, Model};
use crate::style::{Style, DIM};

pub struct Kokoro {
    session: ort::session::Session,
    /// The model of the ONNX build names its first input `input_ids`; older exports call it `tokens`.
    tokens_input: &'static str,
}

impl Kokoro {
    /// `library` is `libonnxruntime.so`; `model` the `.onnx` file. A library that is missing, or older than API 18, is an error here
    /// (the ort crate would panic on it, so the file is looked at first).
    pub fn load(library: &Path, model: &Path) -> Result<Kokoro, Failed> {
        if !library.is_file() || !model.is_file() {
            return Err(Failed::Model);
        }
        let loaded = std::panic::catch_unwind(|| -> Result<ort::session::Session, Failed> {
            ort::init_from(library).map_err(|_| Failed::Model)?.commit();
            let mut builder = ort::session::Session::builder().map_err(|_| Failed::Model)?;
            builder = builder.with_intra_threads(2).map_err(|_| Failed::Model)?;
            builder.commit_from_file(model).map_err(|_| Failed::Model)
        });
        let session = loaded.map_err(|_| Failed::Model)??;
        let tokens_input = if session.inputs().iter().any(|i| i.name() == "input_ids") { "input_ids" } else { "tokens" };
        Ok(Kokoro { session, tokens_input })
    }
}

impl Model for Kokoro {
    fn run(&mut self, ids: &[i64], style: &[f32; DIM]) -> Result<Vec<f32>, Failed> {
        let tensor = |e: ort::Error| {
            let _ = e;
            Failed::Model
        };
        let tokens = ort::value::Tensor::from_array(([1usize, ids.len()], ids.to_vec())).map_err(tensor)?;
        let style = ort::value::Tensor::from_array(([1usize, DIM], style.to_vec())).map_err(tensor)?;
        let speed = ort::value::Tensor::from_array(([1usize], vec![1.0f32])).map_err(tensor)?;
        let outputs = self
            .session
            .run(vec![(self.tokens_input.to_string(), ort::session::SessionInputValue::from(tokens)), ("style".to_string(), style.into()), ("speed".to_string(), speed.into())])
            .map_err(tensor)?;
        let (_, samples) = outputs[0].try_extract_tensor::<f32>().map_err(tensor)?;
        Ok(samples.to_vec())
    }
}

/// The voice file: only `af_heart` (choosing among voices is not in this step).
pub fn load_style(path: &Path) -> Result<Style, Failed> {
    let bytes = std::fs::read(path).map_err(|_| Failed::Model)?;
    Style::parse(&bytes).map_err(|_| Failed::Model)
}
