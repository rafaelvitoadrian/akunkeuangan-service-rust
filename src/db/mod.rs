//! Repository trait with memory, Oracle and PostgreSQL implementations.
//!
//! PENTING: Rust tidak punya driver Oracle pure-Rust. Implementasi Oracle memakai
//! crate `oracle` (ODPI-C) yang butuh Oracle Instant Client — diaktifkan lewat
//! feature "oracle" saat client tersedia. Default: PostgreSQL; memory is used
//! explicitly for golden contract tests. PostgreSQL uses the native
//! Rust SQLx driver and runs its own embedded migrations at startup.

pub mod audit_gson;
pub mod json_shape;
pub mod list_query;
pub mod memory;
pub mod finance;
#[cfg(feature = "postgres")]
pub mod postgres_impl;
#[cfg(feature = "postgres")]
mod password;
#[cfg(feature = "postgres")]
mod postgres_lifecycle;
#[cfg(feature = "postgres")]
mod postgres_security;
#[cfg(feature = "postgres")]
mod postgres_security_graph;
#[cfg(feature = "oracle")]
pub mod oracle_impl;
#[cfg(feature = "oracle")]
mod oracle_lifecycle;

use crate::models::*;
use serde_json::Value;

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ValidationError(pub String);

type RepoFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output=anyhow::Result<T>>+Send+'a>>;

/// Repository — kontrak akses data yang dipakai routes.
/// Implementasi harus mempertahankan perilaku persister Java.
///
/// Menggunakan Box<dyn Future> agar dyn-compatible (dipakai sebagai Arc<dyn Repository>).
pub trait Repository: Send + Sync {
    fn session_version<'a>(&'a self, _email: &'a str) -> RepoFuture<'a, Option<String>> {
        Box::pin(async { Ok(Some(String::new())) })
    }
    fn login_session<'a>(&'a self,email:&'a str,password:&'a str,v2:bool) -> RepoFuture<'a, Option<String>> {
        Box::pin(async move {
            let authenticated = if v2 { self.authenticate_user_v2(email,password).await? }
                else { self.authenticate_user_by_email(email,password).await? };
            if authenticated { self.session_version(email).await } else { Ok(None) }
        })
    }
    /// Invalidate every token of this user, on all devices.
    fn end_sessions<'a>(&'a self, _email: &'a str) -> RepoFuture<'a, ()> {
        Box::pin(async { anyhow::bail!("ending sessions requires PostgreSQL") })
    }
    fn finance_change<'a>(&'a self, _email: &'a str, change: finance::Change) -> RepoFuture<'a, Value> {
        use finance::Change::*;
        Box::pin(async move {
            match change {
                Category(req, true) => self.create_category(req).await,
                Category(req, false) => self.update_category(req).await,
                Transaction(req, true) => self.create_transaksi(req).await,
                Transaction(req, false) => self.update_transaksi(req).await,
                _ => anyhow::bail!("this change requires PostgreSQL"),
            }
        })
    }
    fn remove_user<'a>(&'a self, _email: &'a str, id: i64) -> RepoFuture<'a, bool> {
        self.delete_user(id)
    }
    fn fetch_all_user_models(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output=anyhow::Result<Vec<Value>>>+Send+'_>> {
        Box::pin(async move {
            let mut result = Vec::new();
            for raw in self.fetch_all_users().await? {
                result.push(self.user_model(raw).await?);
            }
            Ok(result)
        })
    }
    fn create_user_model<'a>(&'a self,req:UsersRequest)->std::pin::Pin<Box<dyn std::future::Future<Output=anyhow::Result<Value>>+Send+'a>> {
        Box::pin(async move { self.user_model(self.create_user(req).await?).await })
    }
    fn update_user_model<'a>(&'a self,req:UsersRequest)->std::pin::Pin<Box<dyn std::future::Future<Output=anyhow::Result<Value>>+Send+'a>> {
        Box::pin(async move { self.user_model(self.update_user(req).await?).await })
    }
    fn user_model<'a>(&'a self, raw: Value) -> std::pin::Pin<Box<dyn std::future::Future<Output=anyhow::Result<Value>>+Send+'a>> {
        Box::pin(async move { Ok(crate::security::user_model(&raw, serde_json::json!([]), None)) })
    }
    /// Legacy/memory repositories keep the recorded contract fixture behavior.
    /// PostgreSQL implements the current FunctionsAllowed service checks.
    /// WARNING: this default allows every caller, so Oracle and memory have no
    /// permission checks. Override it before exposing another backend.
    fn require_function<'a>(&'a self, _email: &'a str, _function: &'a str, _minimum: i64) -> std::pin::Pin<Box<dyn std::future::Future<Output=anyhow::Result<()>>+Send+'a>> {
        Box::pin(async { Ok(()) })
    }
    fn security_query<'a>(&'a self, _query: crate::security::SecurityQuery, _email: &'a str) -> std::pin::Pin<Box<dyn std::future::Future<Output=anyhow::Result<Value>>+Send+'a>> {
        Box::pin(async { anyhow::bail!("security management requires the PostgreSQL backend") })
    }
    fn security_write<'a>(&'a self, _write: crate::security::SecurityWrite, _email: &'a str) -> std::pin::Pin<Box<dyn std::future::Future<Output=anyhow::Result<Value>>+Send+'a>> {
        Box::pin(async { anyhow::bail!("security management requires the PostgreSQL backend") })
    }
    fn resolve_actor_ident<'a>(&'a self,email:&'a str) -> std::pin::Pin<Box<dyn std::future::Future<Output=anyhow::Result<Option<i64>>>+Send+'a>> {
        Box::pin(async move {
            Ok(self.fetch_all_users().await?.iter().find(|u|u["email"].as_str()==Some(email)).and_then(|u|u["id"].as_i64()))
        })
    }
    // System props
    fn get_system_prop_bool<'a>(
        &'a self,
        name: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<bool>> + Send + 'a>>;
    // Auth
    fn authenticate_user_by_email<'a>(
        &'a self,
        email: &'a str,
        password: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<bool>> + Send + 'a>>;
    fn authenticate_user_v2<'a>(
        &'a self,
        email: &'a str,
        password: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<bool>> + Send + 'a>>;
    // Users
    fn fetch_all_users(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Vec<Value>>> + Send + '_>>;
    fn fetch_user_by_id<'a>(
        &'a self,
        id: i64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Option<Value>>> + Send + 'a>>;
    fn create_user<'a>(
        &'a self,
        req: UsersRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Value>> + Send + 'a>>;
    fn update_user<'a>(
        &'a self,
        req: UsersRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Value>> + Send + 'a>>;
    fn change_password<'a>(
        &'a self,
        ident_user: i64,
        new_password: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Value>> + Send + 'a>>;
    /// Change a password and record who did it. Backends without this keep the old behavior.
    fn change_password_as<'a>(&'a self, ident_user: i64, new_password: &'a str, _actor: Option<i64>) -> RepoFuture<'a, Value> {
        self.change_password(ident_user, new_password)
    }
    fn delete_user<'a>(
        &'a self,
        id: i64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<bool>> + Send + 'a>>;
    // AkunKeuangan
    fn fetch_akun_keuangan_by_email<'a>(
        &'a self,
        email: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Vec<Value>>> + Send + 'a>>;
    fn fetch_akun_by_id<'a>(
        &'a self,
        id: i64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Option<Value>>> + Send + 'a>>;
    fn create_akun_keuangan<'a>(
        &'a self,
        req: AkunKeuanganRequest,
        email: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Value>> + Send + 'a>>;
    fn update_akun_keuangan<'a>(
        &'a self,
        req: AkunKeuanganRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Value>> + Send + 'a>>;
    // Category
    fn fetch_categories<'a>(
        &'a self,
        id_akun: i64,
        email: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Vec<Value>>> + Send + 'a>>;
    fn fetch_category_detail<'a>(
        &'a self,
        id_akun: i64,
        id_c: i64,
        email: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Option<Value>>> + Send + 'a>>;
    fn create_category<'a>(
        &'a self,
        cat: CategoryRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Value>> + Send + 'a>>;
    fn update_category<'a>(
        &'a self,
        cat: CategoryRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Value>> + Send + 'a>>;
    // TransaksiKeuangan
    fn fetch_transaksi_by_akun<'a>(
        &'a self,
        id_akun: i64,
        email: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Vec<Value>>> + Send + 'a>>;
    /// Complete legacy list envelope, encoded before sending HTTP headers so
    /// database/serialization failures still use the normal error response.
    /// PostgreSQL overrides this to avoid retaining a large nested JSON tree.
    fn fetch_transaksi_list_json<'a>(
        &'a self,
        id_akun: i64,
        email: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Vec<u8>>> + Send + 'a>> {
        Box::pin(async move {
            let list = self.fetch_transaksi_by_akun(id_akun, email).await?;
            Ok(serde_json::to_vec(&serde_json::json!({"data": list, "IdAkun": id_akun}))?)
        })
    }
    /// The same envelope for a filtered, sorted or paginated request.
    fn query_transaksi_list_json<'a>(
        &'a self,
        id_akun: i64,
        email: &'a str,
        query: &'a list_query::ListQuery,
    ) -> RepoFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let listing = query.apply(self.fetch_transaksi_by_akun(id_akun, email).await?)?;
            let mut body = serde_json::json!({"data": listing.rows, "IdAkun": id_akun});
            body.as_object_mut().expect("JSON object").extend(listing.extra);
            Ok(serde_json::to_vec(&body)?)
        })
    }
    /// Totals per category and period for the query's date, direction and category.
    fn transaction_report<'a>(
        &'a self,
        _id_akun: i64,
        _email: &'a str,
        _query: &'a list_query::ListQuery,
    ) -> RepoFuture<'a, Value> {
        Box::pin(async { anyhow::bail!("transaction reports require PostgreSQL") })
    }
    /// Daily totals of four months and the categories of the week and month up to `date_to`.
    fn transaction_overview<'a>(
        &'a self,
        _id_akun: i64,
        _email: &'a str,
        _query: &'a list_query::ListQuery,
    ) -> RepoFuture<'a, Value> {
        Box::pin(async { anyhow::bail!("transaction reports require PostgreSQL") })
    }
    /// Budgets of one account in the periods around `date_to`.
    fn budgets<'a>(
        &'a self,
        _id_akun: i64,
        _email: &'a str,
        _query: &'a list_query::ListQuery,
    ) -> RepoFuture<'a, Vec<Value>> {
        Box::pin(async { anyhow::bail!("budgets require PostgreSQL") })
    }
    fn fetch_transaksi_detail<'a>(
        &'a self,
        id_akun: i64,
        id_tk: i64,
        email: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Option<Value>>> + Send + 'a>>;
    fn create_transaksi<'a>(
        &'a self,
        tk: TransaksiKeuanganRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Value>> + Send + 'a>>;
    fn update_transaksi<'a>(
        &'a self,
        tk: TransaksiKeuanganRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Value>> + Send + 'a>>;
    fn fetch_transaksi_not_in_settlement_engine(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Vec<Value>>> + Send + '_>>;
    // Audit
    /// Record a login attempt that passed the rate limit. PostgreSQL only.
    fn record_login<'a>(&'a self, _email: &'a str, _success: bool) -> RepoFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn fetch_audit_events<'a>(&'a self, _query: &'a crate::audit::EventQuery) -> RepoFuture<'a, Vec<Value>> {
        Box::pin(async { anyhow::bail!("the audit trail requires PostgreSQL") })
    }
    fn fetch_event_entries<'a>(
        &'a self,
        event_id: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Vec<Value>>> + Send + 'a>>;
}
