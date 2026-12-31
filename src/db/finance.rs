use crate::models::{BudgetRequest, CategoryRequest, TransaksiKeuanganRequest, TransferRequest};

pub enum Change {
    Category(CategoryRequest, bool),
    Transaction(TransaksiKeuanganRequest, bool),
    Transfer(TransferRequest),
    Budget(BudgetRequest, bool),
    ArchiveAccount(i64),
    ArchiveCategory(i64),
    /// Both sides when it belongs to a transfer.
    ArchiveTransaction(i64),
    ArchiveBudget(i64),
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
