//! Initialisation d'une installation : église et premier administrateur.

use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::{LONGUEUR_MIN_MOT_DE_PASSE, hacher_mot_de_passe};

pub struct ParamsInit {
    pub eglise: String,
    pub code: String,
    pub identifiant: String,
    pub nom_complet: String,
    pub mot_de_passe: String,
}

/// Crée l'église si aucune n'existe, puis le compte administrateur.
pub async fn initialiser(pool: &PgPool, p: &ParamsInit) -> anyhow::Result<()> {
    anyhow::ensure!(
        p.mot_de_passe.chars().count() >= LONGUEUR_MIN_MOT_DE_PASSE,
        "le mot de passe doit compter au moins {LONGUEUR_MIN_MOT_DE_PASSE} caractères"
    );
    let mut tx = pool.begin().await?;
    let existe: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM eglise)")
        .fetch_one(&mut *tx)
        .await?;
    if !existe {
        sqlx::query("INSERT INTO eglise (id, nom, code) VALUES ($1, $2, $3)")
            .bind(Uuid::now_v7())
            .bind(&p.eglise)
            .bind(&p.code)
            .execute(&mut *tx)
            .await?;
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO utilisateur (id, identifiant, nom_complet, mot_de_passe_hash, role, langue)
         VALUES ($1, $2, $3, $4, 'admin', 'fr')",
    )
    .bind(id)
    .bind(&p.identifiant)
    .bind(&p.nom_complet)
    .bind(hacher_mot_de_passe(&p.mot_de_passe)?)
    .execute(&mut *tx)
    .await?;
    crate::audit::tracer(
        &mut *tx,
        None,
        "creation",
        "utilisateur",
        Some(id),
        Some(serde_json::json!({ "init": true })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
