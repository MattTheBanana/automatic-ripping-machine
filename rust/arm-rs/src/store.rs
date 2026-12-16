use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use serde::Serialize;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{FromRow, SqlitePool};

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct JobSummary {
    pub id: i64,
    pub device: String,
    pub disc_type: String,
    pub status: String,
    pub output_dir: String,
    pub created_at: String,
    pub finished_at: Option<String>,
    pub error: Option<String>,
}

impl Store {
    pub async fn connect(database_path: impl AsRef<Path>) -> Result<Self> {
        let database_path = database_path.as_ref();
        if let Some(parent) = database_path.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .with_context(|| format!("creating database directory {}", parent.display()))?;
            }
        }

        let options = SqliteConnectOptions::new()
            .filename(database_path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(Duration::from_secs(30));

        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await
            .with_context(|| format!("opening Rust ARM database {}", database_path.display()))?;

        // Rust's initial data is isolated in arm_rs_* tables. It does not change,
        // migrate or claim ownership of the legacy SQLAlchemy tables.
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS arm_rs_jobs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                device TEXT NOT NULL,
                disc_type TEXT NOT NULL,
                status TEXT NOT NULL,
                output_dir TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                finished_at TEXT,
                error TEXT
            )
            "#,
        )
        .execute(&pool)
        .await?;

        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS arm_rs_job_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                job_id INTEGER NOT NULL,
                created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                event TEXT NOT NULL,
                detail TEXT,
                FOREIGN KEY(job_id) REFERENCES arm_rs_jobs(id)
            )
            "#,
        )
        .execute(&pool)
        .await?;

        Ok(Self { pool })
    }

    pub async fn create_job(&self, device: &str, disc_type: &str) -> Result<i64> {
        let result = sqlx::query(
            "INSERT INTO arm_rs_jobs (device, disc_type, status) VALUES (?, ?, 'queued')",
        )
        .bind(device)
        .bind(disc_type)
        .execute(&self.pool)
        .await?;
        Ok(result.last_insert_rowid())
    }

    pub async fn set_output_dir(&self, job_id: i64, output_dir: &str) -> Result<()> {
        sqlx::query("UPDATE arm_rs_jobs SET output_dir = ? WHERE id = ?")
            .bind(output_dir)
            .bind(job_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn update_status(
        &self,
        job_id: i64,
        status: &str,
        error: Option<&str>,
    ) -> Result<()> {
        sqlx::query(
            r#"
            UPDATE arm_rs_jobs
            SET status = ?,
                error = ?,
                finished_at = CASE
                    WHEN ? IN ('raw_ripped', 'failed', 'cancelled')
                    THEN CURRENT_TIMESTAMP
                    ELSE finished_at
                END
            WHERE id = ?
            "#,
        )
        .bind(status)
        .bind(error)
        .bind(status)
        .bind(job_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn add_event(&self, job_id: i64, event: &str, detail: Option<&str>) -> Result<()> {
        sqlx::query("INSERT INTO arm_rs_job_events (job_id, event, detail) VALUES (?, ?, ?)")
            .bind(job_id)
            .bind(event)
            .bind(detail)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn list_jobs(&self, limit: i64) -> Result<Vec<JobSummary>> {
        sqlx::query_as::<_, JobSummary>(
            r#"
            SELECT id, device, disc_type, status, output_dir, created_at, finished_at, error
            FROM arm_rs_jobs
            ORDER BY id DESC
            LIMIT ?
            "#,
        )
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await
        .context("querying Rust ARM jobs")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn creates_an_isolated_rust_job_record() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let db_path = temp.path().join("arm.db");
        let store = Store::connect(&db_path).await.expect("database");
        let job_id = store.create_job("/dev/sr0", "dvd").await.expect("job");
        store
            .update_status(job_id, "raw_ripped", None)
            .await
            .expect("status");
        let jobs = store.list_jobs(10).await.expect("jobs");
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].status, "raw_ripped");
    }
}
