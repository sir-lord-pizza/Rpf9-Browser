//! What one pane asks of the window around it.
pub use rpfgame::Target;
use rpfgame::{Item, Place};

/// Where to go in a file that opens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Line(usize),
    /// The place of an instruction in a script.
    Code(u32),
}

pub enum Ask {
    Go(Place),
    /// A file, folder or archive, with its whole path.
    Show(String, Item, Option<Spot>),
    /// The same, but in the folder that it is in.
    Browse(String, Item, Option<Spot>),
    Unselect,
    Extract(Target),
    SearchHere,
    Keys,
}
