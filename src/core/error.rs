use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CoreError {
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("platform error: {0}")]
    Platform(String),
    #[error("timeout: {0}")]
    Timeout(String),
    #[error("rollback failed: {0}")]
    Rollback(String),
}

impl CoreError {
    /// Stable exit codes used by the CLI.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Invalid(_) => 2,
            Self::Unsupported(_) => 3,
            Self::NotFound(_) => 4,
            Self::PermissionDenied(_) => 5,
            Self::Platform(_) | Self::Rollback(_) => 6,
            Self::Timeout(_) => 7,
        }
    }
}

pub type Result<T> = std::result::Result<T, CoreError>;
