use super::*;
use crate::db::finance::{Change, Rejected};

// Lock parents before children. Ownership and relation checks must hold until commit.
pub(super) async fn lock_account(conn: &mut PgConnection, account: i64, owner: i64) -> Result<()> {
    sqlx::query(
        "SELECT id FROM akunkeuangan WHERE id=$1 AND id_user=$2
        AND ident_master IS NULL AND ident_revisionstate IS DISTINCT FROM 6 FOR UPDATE",
    )
    .bind(account)
    .bind(owner)
    .fetch_optional(conn)
    .await?
    .ok_or(Rejected::Missing)?;
    Ok(())
}

async fn lock_child(conn: &mut PgConnection, table: &str, id: i64, account: i64) -> Result<()> {
    sqlx::query(&format!(
        "SELECT id FROM {table} WHERE id=$1 AND id_akuntransaksi=$2
        AND archived_at IS NULL FOR UPDATE"
    ))
    .bind(id)
    .bind(account)
    .fetch_optional(conn)
    .await?
    .ok_or(Rejected::Missing)?;
    Ok(())
}

async fn parent(conn: &mut PgConnection, table: &str, id: i64) -> Result<i64> {
    Ok(sqlx::query_scalar::<_, Option<i64>>(&format!(
        "SELECT id_akuntransaksi FROM {table}
        WHERE id=$1 AND archived_at IS NULL"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await?
    .flatten()
    .ok_or(Rejected::Missing)?)
}

pub(super) async fn apply(conn: &mut PgConnection, email: &str, change: Change) -> Result<Value> {
    use Change::*;
    let owner: i64 = sqlx::query_scalar(
        "SELECT id FROM users WHERE email=$1 AND ident_master IS NULL
        AND ident_activationtype=1 AND ident_revisionstate=1 FOR SHARE",
    )
    .bind(email)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(Rejected::Missing)?;
    let account = match &change {
        Category(req, _) => relation_id(&req.akun_keuangan).ok_or(Rejected::Invalid)?,
        Transaction(req, _) => req.id_akun_keuangan.ok_or(Rejected::Invalid)?,
        ArchiveAccount(id) => *id,
        ArchiveCategory(id) => parent(conn, "category", *id).await?,
        ArchiveTransaction(id) => parent(conn, "transaksikeuangan", *id).await?,
    };
    // A transfer must validate both accounts and any related category.
    // Lock accounts in a stable order, then recheck each relation under lock.
    let previous = match &change {
        Category(req, false) => parent(conn, "category", req.id).await?,
        Transaction(req, false) => parent(conn, "transaksikeuangan", req.id).await?,
        _ => account,
    };
    let mut accounts = vec![account, previous];
    if let Transaction(req, _) = &change {
        if req.category.is_some() {
            let id = relation_id(&req.category).ok_or(Rejected::Invalid)?;
            accounts.push(parent(conn, "category", id).await?);
        }
    }
    accounts.sort_unstable();
    accounts.dedup();
    for id in &accounts {
        lock_account(conn, *id, owner).await?;
    }
    match change {
        Category(req, create) => {
            if !create {
                lock_child(conn, "category", req.id, previous).await?;
            } else if req.id > 0 {
                return Err(Rejected::Invalid.into());
            }
            return save_category(conn, req, create).await;
        }
        Transaction(req, create) => {
            if req.category.is_some() {
                let category = relation_id(&req.category).ok_or(Rejected::Invalid)?;
                let related = parent(conn, "category", category).await?;
                if !accounts.contains(&related) {
                    return Err(Rejected::Missing.into());
                }
                lock_child(conn, "category", category, related).await?;
            }
            if !create {
                lock_child(conn, "transaksikeuangan", req.id, previous).await?;
            } else if req.id > 0 {
                return Err(Rejected::Invalid.into());
            }
            return save_transaksi(conn, req, create).await;
        }
        ArchiveAccount(id) => {
            let used: bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM category WHERE id_akuntransaksi=$1 AND archived_at IS NULL)
                OR EXISTS(SELECT FROM transaksikeuangan WHERE id_akuntransaksi=$1 AND archived_at IS NULL)")
                .bind(id).fetch_one(&mut *conn).await?;
            if used {
                return Err(Rejected::Conflict.into());
            }
            sqlx::query(
                "UPDATE akunkeuangan SET ident_revisionstate=6, ident_activationtype=2,
                ident_lastupdateuser=$2,lastupdatetime=LOCALTIMESTAMP WHERE id=$1",
            )
            .bind(id)
            .bind(owner)
            .execute(&mut *conn)
            .await?;
            audit::record(conn, audit::Kind::Account, &[(audit::DELETED, id)]).await?;
        }
        ArchiveCategory(id) => {
            lock_child(conn, "category", id, account).await?;
            let used: bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM transaksikeuangan WHERE category_id=$1 AND archived_at IS NULL)")
                .bind(id).fetch_one(&mut *conn).await?;
            if used {
                return Err(Rejected::Conflict.into());
            }
            sqlx::query("UPDATE category SET archived_at=now() WHERE id=$1")
                .bind(id)
                .execute(&mut *conn)
                .await?;
            audit::record(conn, audit::Kind::Category, &[(audit::DELETED, id)]).await?;
        }
        ArchiveTransaction(id) => {
            lock_child(conn, "transaksikeuangan", id, account).await?;
            sqlx::query("UPDATE transaksikeuangan SET archived_at=now() WHERE id=$1")
                .bind(id)
                .execute(&mut *conn)
                .await?;
            audit::record(conn, audit::Kind::Transaction, &[(audit::DELETED, id)]).await?;
        }
    }
    Ok(json!(true))
}
