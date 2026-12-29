//! Separate database role for the running service. Migrations keep using the owner.
use super::PostgresRepo;
use anyhow::{ensure, Result};

impl PostgresRepo {
    /// Create or update the role and give it access to the rows of the current
    /// schema only: no DDL, no migration history, and an append-only audit trail.
    pub async fn provision_runtime_role(&self, role: &str, password: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(724891345015::bigint)").execute(&mut *tx).await?;
        let (owner, schema): (String, String) = sqlx::query_as("SELECT current_user::text,current_schema()::text")
            .fetch_one(&mut *tx).await?;
        ensure!(role != owner, "POSTGRES_APP_USER must differ from the migration user");
        let existing: Option<bool> = sqlx::query_scalar(
            "SELECT rolsuper OR rolcreaterole OR rolcreatedb OR rolreplication OR rolbypassrls FROM pg_roles WHERE rolname=$1")
            .bind(role).fetch_optional(&mut *tx).await?;
        ensure!(existing != Some(true), "POSTGRES_APP_USER already exists with administrative attributes");
        // Role statements take no binds; PostgreSQL quotes the values itself.
        let verb = if existing.is_some() { "ALTER" } else { "CREATE" };
        let mut statements = vec![format!("SELECT format('{verb} ROLE %1$I LOGIN PASSWORD %3$L',$1,$2,$3)")];
        statements.extend([
            "REVOKE CREATE ON SCHEMA %2$I FROM PUBLIC",
            "REVOKE ALL ON SCHEMA %2$I FROM %1$I",
            "GRANT USAGE ON SCHEMA %2$I TO %1$I",
            "GRANT SELECT,INSERT,UPDATE,DELETE ON ALL TABLES IN SCHEMA %2$I TO %1$I",
            "GRANT USAGE,SELECT ON ALL SEQUENCES IN SCHEMA %2$I TO %1$I",
            "REVOKE ALL ON %2$I._sqlx_migrations FROM %1$I",
            "REVOKE UPDATE,DELETE ON %2$I.auditevent,%2$I.auditevententry FROM %1$I",
        ].map(|statement| format!("SELECT format('{statement}',$1,$2,$3)")));
        for statement in statements {
            let sql: String = sqlx::query_scalar(&statement).bind(role).bind(&schema).bind(password)
                .fetch_one(&mut *tx).await?;
            sqlx::query(&sql).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
