//! Everything that can happen to Resident, as data.

use yantrik_resident_wire::reader::Heard;

#[derive(Clone, Debug)]
pub enum Command {
    /// The shell said something (or the pipe closed).
    Heard(Heard),
    Key { name: String, shift: bool },
    /// What the person typed (a letter, a slash, or in the line anything that prints).
    Text(String),
    Wheel(f32),
    Press(f32, f32),
    Moved(f32, f32),
    Released(f32, f32),
    /// A row of the list was chosen.
    Choose(usize),
    /// The button: ask the shell to open the real thing.
    Open,
    /// The window's size in physical pixels.
    Size(usize, usize),
    /// A part of the window (the surface, or a row of the list) has, or has lost, the keyboard: none left means covered or
    /// on another workspace.
    Focus(bool),
    /// The framework's word that Private mode changed.
    Private(bool),
    /// A minute after the pipe closed: close.
    GiveUp,
    /// The picture's timer.
    Tick,
}
