//! Reads the files of the game. The website and the desktop app both use this.
#![allow(dead_code)]

mod animdict;
mod audiosettings;
pub mod awc;
pub mod bink;
pub mod bounds;
mod clip;
mod engine;
mod faceshape;
pub mod find;
mod framefilter;
mod freespace;
mod fxdb;
mod graph;
mod heightmap;
mod jointlimit;
mod matcher;
mod menu;
pub mod meta;
pub mod model;
mod motion;
mod movenet;
mod particles;
pub mod psin;
mod pso;
mod raytrace;
mod rbf;
mod rig;
pub mod secondary;
mod sound;
mod surfacemask;
mod tables;
pub mod texttable;
pub mod texture;
pub mod ttpf;
pub mod view;
mod xma;
mod ytd;
mod zasd;

pub use engine::{Engine, Found, Model, ModelTexture, Pixels, ReadExe, Row, SearchHit};
pub use rpfscript::{constants, script};
pub use vicerpf_core as vicerpf;
