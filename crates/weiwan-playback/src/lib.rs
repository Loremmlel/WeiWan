//! Local audio decoding and the Windows shared-mode output worker.
mod decode;
pub use decode::{AudioReader, Converter};

#[cfg(windows)]
mod endpoint;
#[cfg(windows)]
mod player;
#[cfg(windows)]
pub use player::{PlaybackErrorKind, PlaybackState, Player, Status};
