use super::*;
use crate::db::finance::{Change, Rejected};
use crate::models::TransferRequest;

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

pub(super) async fn lock_child(conn: &mut PgConnection, table: &str, id: i64, account: i64) -> Result<()> {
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

/// The other side of a transfer: its ID and account.
async fn counterpart(conn: &mut PgConnection, id: i64) -> Result<Option<(i64, i64)>> {
    Ok(sqlx::query_as(
        "SELECT o.id,o.id_akuntransaksi FROM transaksikeuangan t JOIN transaksikeuangan o
        ON o.transfer_id=t.transfer_id AND o.id<>t.id WHERE t.id=$1 AND o.archived_at IS NULL",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?)
}

/// Two linked transactions, plus an ordinary expense for the fee. The caller holds
/// the locks on both accounts.
async fn transfer(conn: &mut PgConnection, req: TransferRequest, from: i64, to: i64) -> Result<Value> {
    let id = match &req.request_id {
        Some(id) => uuid::Uuid::parse_str(id).map_err(|_| Rejected::Invalid)?,
        None => uuid::Uuid::new_v4(),
    }
    .to_string();
    let text = |value: &Option<crate::util::jackson_serde::ExactDecimal>| value.as_ref().map(|v| v.to_string());
    let (amount, fee) = (text(&req.nominal), text(&req.fee));
    let free = fee.as_ref().is_none_or(|v| v.parse() == Ok(0.0));
    ensure!(
        from != to
            && req.transaction_date.is_some()
            && amount.is_some_and(|v| budget::positive(&v))
            && (free || fee.is_some_and(|v| budget::positive(&v))),
        Rejected::Invalid
    );
    let mut names = HashMap::new();
    for row in sqlx::query("SELECT id,COALESCE(name,'') FROM akunkeuangan WHERE id=ANY($1)").bind([from, to]).fetch_all(&mut *conn).await? {
        names.insert(row.try_get::<i64, _>(0)?, row.try_get::<String, _>(1)?);
    }
    let mut saved = json!({"id": id, "fee": null});
    let entries = [
        ("from", from, 2, &req.nominal, format!("Transfer ke {}", names[&to])),
        ("to", to, 1, &req.nominal, format!("Transfer dari {}", names[&from])),
        ("fee", from, 2, &req.fee, format!("Biaya transfer ke {}", names[&to])),
    ];
    for (side, account, direction, amount, name) in entries.into_iter().take(if free { 2 } else { 3 }) {
        let entry = TransaksiKeuanganRequest {
            nominal: amount.clone(),
            transaction_date: req.transaction_date,
            ..serde_json::from_value(json!({"name": name, "description": req.description,
                "idAkunKeuangan": account, "jenis": direction}))?
        };
        let value = save_transaksi(conn, entry, true).await?;
        if side != "fee" {
            sqlx::query("UPDATE transaksikeuangan SET transfer_id=$2::text::uuid WHERE id=$1")
                .bind(value["id"].as_i64()).bind(&id).execute(&mut *conn).await?;
        }
        saved[side] = value;
    }
    Ok(saved)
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
        Transfer(req) => req.from_account.ok_or(Rejected::Invalid)?,
        Budget(req, _) => req.id_akun.ok_or(Rejected::Invalid)?,
        ArchiveBudget(id) => parent(conn, "budget", *id).await?,
    };
    // Set when a transaction is created, and never changed.
    let paired = match &change {
        ArchiveTransaction(id) | Transaction(TransaksiKeuanganRequest { id, .. }, false) => counterpart(conn, *id).await?,
        _ => None,
    };
    // A transfer must validate both accounts and any related category.
    // Lock accounts in a stable order, then recheck each relation under lock.
    let previous = match &change {
        Category(req, false) => parent(conn, "category", req.id).await?,
        Transaction(req, false) => parent(conn, "transaksikeuangan", req.id).await?,
        Transfer(req) => req.to_account.ok_or(Rejected::Invalid)?,
        _ => account,
    };
    let mut accounts = vec![account, previous];
    accounts.extend(paired.map(|(_, other)| other));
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
                // Changing one side would leave the two accounts with different amounts.
                if paired.is_some() {
                    return Err(Rejected::Conflict.into());
                }
            } else if req.id > 0 {
                return Err(Rejected::Invalid.into());
            }
            return save_transaksi(conn, req, create).await;
        }
        Transfer(req) => return transfer(conn, req, account, previous).await,
        Budget(req, create) => return budget::save(conn, account, req, create).await,
        ArchiveBudget(id) => {
            lock_child(conn, "budget", id, account).await?;
            budget::archive(conn, vec![id]).await?;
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
            let budgets = sqlx::query_scalar("SELECT id FROM budget WHERE category_id=$1 AND archived_at IS NULL ORDER BY id FOR UPDATE")
                .bind(id).fetch_all(&mut *conn).await?;
            budget::archive(conn, budgets).await?;
        }
        ArchiveTransaction(id) => {
            lock_child(conn, "transaksikeuangan", id, account).await?;
            let mut ids = vec![id];
            if let Some((other, account)) = paired {
                lock_child(conn, "transaksikeuangan", other, account).await?;
                ids.push(other);
            }
            sqlx::query("UPDATE transaksikeuangan SET archived_at=now() WHERE id=ANY($1)")
                .bind(&ids)
                .execute(&mut *conn)
                .await?;
            let deleted: Vec<_> = ids.into_iter().map(|id| (audit::DELETED, id)).collect();
            audit::record(conn, audit::Kind::Transaction, &deleted).await?;
        }
    }
    Ok(json!(true))
}
