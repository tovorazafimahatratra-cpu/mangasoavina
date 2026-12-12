//! Journal d'audit : qui a fait quoi, quand, sur quelle fiche.

use sqlx::PgExecutor;
use uuid::Uuid;

pub async fn tracer<'e>(
    exec: impl PgExecutor<'e>,
    utilisateur_id: Option<Uuid>,
    action: &str,
    entite: &str,
    entite_id: Option<Uuid>,
    details: Option<serde_json::Value>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO journal_audit (utilisateur_id, action, entite, entite_id, details)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(utilisateur_id)
    .bind(action)
    .bind(entite)
    .bind(entite_id)
    .bind(details)
    .execute(exec)
    .await?;
    Ok(())
}
