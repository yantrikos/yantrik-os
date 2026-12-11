//! The Photos library: the part of Photos that is not a window.
//!
//! - [`scan`]: which picture files the person has (`~/Pictures`, `~/Downloads`, Studio's folder);
//! - [`index`]: those files, remembered in SQLite, read again only when they changed;
//! - [`words`]: where a picture came from, in one plain line;
//! - [`thumbs`]: the pictures on the wall, made by the OS's one thumbnail maker;
//! - [`rows`]: the wall's rows, justified to its width, and the day on a day's first picture;
//! - [`river`]: one bar a month;
//! - [`texts`]: the words in pictures, read by a reader the caller gives, kept in the index;
//! - [`ask`]: what a typed question matches, and why.
//!
//! Nothing here draws, and nothing here changes or removes a picture: the library only reads the
//! person's files. The index is derived data and can always be rebuilt from them.

pub mod ask;
pub mod index;
pub mod private;
pub mod river;
pub mod rows;
pub mod scan;
pub mod texts;
pub mod thumbs;
pub mod words;

pub use index::{Index, Picture};
pub use scan::{Found, Roots, Scan};
