pub mod hash;
pub mod error {
    #[derive(Debug, thiserror::Error)]
    pub enum Error {
        #[error("{what}: {why}")]
        Invalid { what: String, why: String },
        #[error("I/O error: {0}")]
        Io(#[from] std::io::Error),
        #[error("Failed to read file '{path}': {source}")]
        FileReadFailed { path: std::path::PathBuf, #[source] source: std::io::Error },
    }
    pub type Result<T> = std::result::Result<T, Error>;
}
pub mod gta6 {
    #[allow(dead_code)]
    pub mod hash;
}
pub mod gta5 { pub mod script {
    pub struct ScrProgram;
    impl ScrProgram { pub fn native_hashes(&self) -> Vec<u64> { Vec::new() } }
    pub mod natives;
} }
