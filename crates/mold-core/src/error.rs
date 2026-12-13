use thiserror::Error;

#[derive(Debug, Error)]
pub enum MoldError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("mesh is empty")]
    EmptyMesh,

    #[error("invalid mesh: {0}")]
    InvalidMesh(String),

    #[error("geometry backend '{backend}' does not implement '{op}' yet")]
    NotImplemented { backend: &'static str, op: &'static str },

    #[error("geometry operation failed: {0}")]
    Geometry(String),
}

pub type Result<T> = std::result::Result<T, MoldError>;
