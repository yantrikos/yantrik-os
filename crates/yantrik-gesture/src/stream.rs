//! Recorded landmark streams: one JSON line per frame, `{"t":ms,"hands":[[[x,y,z] x21], ...]}`.
//! They are test input only; nothing writes them while the service runs.

use crate::types::Hand;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, Write};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Step {
    pub t: u64,
    pub hands: Vec<Vec<[f32; 3]>>,
}

impl Step {
    pub fn from_hands(t: u64, hands: &[Hand]) -> Step {
        Step {
            t,
            hands: hands.iter().map(|h| h.pts.to_vec()).collect(),
        }
    }
    pub fn to_hands(&self) -> Result<Vec<Hand>, String> {
        self.hands
            .iter()
            .map(|p| {
                let pts: [[f32; 3]; 21] = p
                    .as_slice()
                    .try_into()
                    .map_err(|_| format!("a hand has 21 landmarks, this one has {}", p.len()))?;
                Ok(Hand { pts, score: 1.0 })
            })
            .collect()
    }
}

pub fn write(mut out: impl Write, steps: &[Step]) -> std::io::Result<()> {
    for s in steps {
        writeln!(out, "{}", serde_json::to_string(s).expect("plain data"))?;
    }
    Ok(())
}

pub fn read(input: impl BufRead) -> Result<Vec<Step>, String> {
    let mut v = Vec::new();
    for (n, line) in input.lines().enumerate() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let s: Step = serde_json::from_str(&line).map_err(|e| format!("line {}: {e}", n + 1))?;
        v.push(s);
    }
    Ok(v)
}

/// Replays a recorded stream as a source of hands (no camera, no model).
pub struct Replay {
    steps: std::vec::IntoIter<Step>,
}

impl Replay {
    pub fn new(steps: Vec<Step>) -> Self {
        Replay {
            steps: steps.into_iter(),
        }
    }
}

impl crate::service::LandmarkSource for Replay {
    fn next(
        &mut self,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Option<(u64, Vec<Hand>)>, String> {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(None);
        }
        match self.steps.next() {
            None => Ok(None),
            Some(s) => Ok(Some((s.t, s.to_hands()?))),
        }
    }
}
