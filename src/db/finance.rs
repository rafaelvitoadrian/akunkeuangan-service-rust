use crate::models::{CategoryRequest, TransaksiKeuanganRequest};

pub enum Change {
    Category(CategoryRequest, bool),
    Transaction(TransaksiKeuanganRequest, bool),
    ArchiveAccount(i64),
    ArchiveCategory(i64),
    ArchiveTransaction(i64),
}

#[derive(Debug, thiserror::Error)]
pub enum Rejected {
    #[error("invalid resource")]
    Invalid,
    #[error("resource not found")]
    Missing,
    #[error("resource still in use")]
    Conflict,
}
