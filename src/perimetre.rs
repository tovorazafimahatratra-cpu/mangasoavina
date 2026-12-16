//! Périmètre d'un utilisateur (église entière, quartier ou APV) : toute
//! lecture et écriture de familles et personnes est filtrée côté serveur.
//!
//! Dans les requêtes, l'APV courant de la famille a l'alias `a` et le filtre
//! s'écrit `($1::uuid IS NULL OR a.quartier_id = $1) AND ($2::uuid IS NULL OR a.id = $2)`.

use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::Utilisateur;
use crate::erreur::{AppError, Resultat};
use crate::modele::{ApvAvecQuartier, Quartier};

/// APV que l'utilisateur peut voir, triés par quartier puis nom.
pub async fn apvs_visibles(pool: &PgPool, u: &Utilisateur) -> Resultat<Vec<ApvAvecQuartier>> {
    Ok(sqlx::query_as::<_, ApvAvecQuartier>(
        "SELECT a.id, a.nom, a.quartier_id, q.nom AS quartier_nom
         FROM apv a JOIN quartier q ON q.id = a.quartier_id
         WHERE ($1::uuid IS NULL OR a.quartier_id = $1) AND ($2::uuid IS NULL OR a.id = $2)
         ORDER BY q.numero NULLS LAST, q.nom, a.numero NULLS LAST, a.nom",
    )
    .bind(u.quartier_id)
    .bind(u.apv_id)
    .fetch_all(pool)
    .await?)
}

pub async fn quartiers_visibles(pool: &PgPool, u: &Utilisateur) -> Resultat<Vec<Quartier>> {
    Ok(sqlx::query_as::<_, Quartier>(
        "SELECT q.id, q.nom FROM quartier q
         WHERE ($1::uuid IS NULL OR q.id = $1)
           AND ($2::uuid IS NULL OR q.id = (SELECT quartier_id FROM apv WHERE id = $2))
         ORDER BY q.numero NULLS LAST, q.nom",
    )
    .bind(u.quartier_id)
    .bind(u.apv_id)
    .fetch_all(pool)
    .await?)
}

/// Vérifie qu'un APV est dans le périmètre (avant d'y rattacher une famille).
pub async fn verifier_apv(pool: &PgPool, u: &Utilisateur, apv_id: Uuid) -> Resultat<()> {
    let ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM apv a WHERE a.id = $3
           AND ($1::uuid IS NULL OR a.quartier_id = $1) AND ($2::uuid IS NULL OR a.id = $2))",
    )
    .bind(u.quartier_id)
    .bind(u.apv_id)
    .bind(apv_id)
    .fetch_one(pool)
    .await?;
    if ok { Ok(()) } else { Err(AppError::Interdit) }
}

/// Vérifie qu'une famille existe et que son APV courant est dans le périmètre.
/// Une fiche hors périmètre est traitée comme introuvable.
pub async fn verifier_famille(pool: &PgPool, u: &Utilisateur, famille_id: Uuid) -> Resultat<()> {
    let ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (
           SELECT 1 FROM famille_apv fa JOIN apv a ON a.id = fa.apv_id
           WHERE fa.famille_id = $3 AND fa.fin IS NULL
             AND ($1::uuid IS NULL OR a.quartier_id = $1) AND ($2::uuid IS NULL OR a.id = $2))",
    )
    .bind(u.quartier_id)
    .bind(u.apv_id)
    .bind(famille_id)
    .fetch_one(pool)
    .await?;
    if ok {
        Ok(())
    } else {
        Err(AppError::Introuvable)
    }
}

/// Une personne est visible si sa famille courante l'est. Une personne sans
/// famille courante n'est visible que des comptes à l'échelle de l'église.
pub async fn verifier_personne(pool: &PgPool, u: &Utilisateur, personne_id: Uuid) -> Resultat<()> {
    let ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (
           SELECT 1 FROM personne p
           LEFT JOIN appartenance_famille af ON af.personne_id = p.id AND af.fin IS NULL
           LEFT JOIN famille_apv fa ON fa.famille_id = af.famille_id AND fa.fin IS NULL
           LEFT JOIN apv a ON a.id = fa.apv_id
           WHERE p.id = $3
             AND (($1::uuid IS NULL AND $2::uuid IS NULL)
                  OR (a.id IS NOT NULL
                      AND ($1::uuid IS NULL OR a.quartier_id = $1) AND ($2::uuid IS NULL OR a.id = $2))))",
    )
    .bind(u.quartier_id)
    .bind(u.apv_id)
    .bind(personne_id)
    .fetch_one(pool)
    .await?;
    if ok {
        Ok(())
    } else {
        Err(AppError::Introuvable)
    }
}
