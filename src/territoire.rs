//! Administration du territoire : église, quartiers et APV.

use askama::Template;
use axum::Form;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use uuid::Uuid;

use crate::AppState;
use crate::audit::tracer;
use crate::auth::Utilisateur;
use crate::erreur::{AppError, Resultat};
use crate::web::{Ctx, html, texte, uuid};

#[derive(sqlx::FromRow)]
pub struct LigneApv {
    pub id: Uuid,
    pub numero: Option<i32>,
    pub nom: String,
    pub quartier_id: Uuid,
    pub familles: i64,
}

pub struct BlocQuartier {
    pub id: Uuid,
    pub numero: Option<i32>,
    pub nom: String,
    pub apvs: Vec<LigneApv>,
}

#[derive(Template)]
#[template(path = "territoire.html")]
struct PageTerritoire {
    ctx: Ctx,
    eglise: String,
    quartiers: Vec<BlocQuartier>,
}

pub async fn page(State(etat): State<AppState>, u: Utilisateur) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    let eglise: String = sqlx::query_scalar("SELECT nom FROM eglise ORDER BY nom LIMIT 1")
        .fetch_optional(&etat.pool)
        .await?
        .unwrap_or_default();
    let quartiers = sqlx::query_as::<_, (Uuid, Option<i32>, String)>(
        "SELECT id, numero, nom FROM quartier ORDER BY numero NULLS LAST, nom",
    )
    .fetch_all(&etat.pool)
    .await?;
    let apvs = sqlx::query_as::<_, LigneApv>(
        "SELECT a.id, a.numero, a.nom, a.quartier_id,
                (SELECT count(*) FROM famille_apv fa WHERE fa.apv_id = a.id AND fa.fin IS NULL) AS familles
         FROM apv a ORDER BY a.numero NULLS LAST, a.nom",
    )
    .fetch_all(&etat.pool)
    .await?;
    let mut blocs: Vec<BlocQuartier> = quartiers
        .into_iter()
        .map(|(id, numero, nom)| BlocQuartier {
            id,
            numero,
            nom,
            apvs: vec![],
        })
        .collect();
    for a in apvs {
        if let Some(b) = blocs.iter_mut().find(|b| b.id == a.quartier_id) {
            b.apvs.push(a);
        }
    }
    html(PageTerritoire {
        ctx: Ctx::new(&u, "territoire"),
        eglise,
        quartiers: blocs,
    })
}

#[derive(Deserialize)]
pub struct FormNom {
    #[serde(default)]
    numero: String,
    #[serde(default)]
    nom: String,
}

#[derive(Deserialize)]
pub struct FormApv {
    quartier_id: String,
    #[serde(default)]
    numero: String,
    #[serde(default)]
    nom: String,
}

/// Numéro (facultatif, entier positif) et nom ; sans nom, le nom est
/// déduit du numéro : « Faritra 4 », « APV 401 ».
fn numero_et_nom(numero: &str, nom: &str, prefixe: &str) -> Resultat<(Option<i32>, String)> {
    let numero = match texte(numero) {
        None => None,
        Some(n) => Some(
            n.parse::<i32>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| AppError::Invalide("numéro".into()))?,
        ),
    };
    let nom = match (texte(nom), numero) {
        (Some(nom), _) => nom,
        (None, Some(n)) => format!("{prefixe} {n}"),
        (None, None) => return Err(AppError::Invalide("nom vide".into())),
    };
    Ok((numero, nom))
}

/// Violation d'unicité (nom déjà utilisé) : rendue comme une requête invalide.
fn doublon(e: sqlx::Error) -> AppError {
    match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            AppError::Invalide("nom déjà utilisé".into())
        }
        _ => e.into(),
    }
}

pub async fn creer_quartier(
    State(etat): State<AppState>,
    u: Utilisateur,
    Form(f): Form<FormNom>,
) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    let (numero, nom) = numero_et_nom(&f.numero, &f.nom, "Faritra")?;
    let id = Uuid::now_v7();
    let mut tx = etat.pool.begin().await?;
    sqlx::query("INSERT INTO quartier (id, eglise_id, numero, nom) SELECT $1, id, $3, $2 FROM eglise ORDER BY nom LIMIT 1")
        .bind(id)
        .bind(&nom)
        .bind(numero)
        .execute(&mut *tx)
        .await
        .map_err(doublon)?;
    tracer(
        &mut *tx,
        Some(u.id),
        "creation",
        "quartier",
        Some(id),
        Some(serde_json::json!({ "numero": numero, "nom": nom })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/territoire").into_response())
}

pub async fn renommer_quartier(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(f): Form<FormNom>,
) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    let (numero, nom) = numero_et_nom(&f.numero, &f.nom, "Faritra")?;
    let mut tx = etat.pool.begin().await?;
    let n = sqlx::query("UPDATE quartier SET nom = $2, numero = $3 WHERE id = $1")
        .bind(id)
        .bind(&nom)
        .bind(numero)
        .execute(&mut *tx)
        .await
        .map_err(doublon)?
        .rows_affected();
    if n == 0 {
        return Err(AppError::Introuvable);
    }
    tracer(
        &mut *tx,
        Some(u.id),
        "modification",
        "quartier",
        Some(id),
        Some(serde_json::json!({ "numero": numero, "nom": nom })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/territoire").into_response())
}

pub async fn creer_apv(
    State(etat): State<AppState>,
    u: Utilisateur,
    Form(f): Form<FormApv>,
) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    let (numero, nom) = numero_et_nom(&f.numero, &f.nom, "APV")?;
    let quartier_id = uuid(&f.quartier_id)?;
    let id = Uuid::now_v7();
    let mut tx = etat.pool.begin().await?;
    sqlx::query("INSERT INTO apv (id, quartier_id, nom, numero) VALUES ($1, $2, $3, $4)")
        .bind(id)
        .bind(quartier_id)
        .bind(&nom)
        .bind(numero)
        .execute(&mut *tx)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(d) if d.is_foreign_key_violation() => AppError::Introuvable,
            _ => doublon(e),
        })?;
    tracer(
        &mut *tx,
        Some(u.id),
        "creation",
        "apv",
        Some(id),
        Some(serde_json::json!({ "numero": numero, "nom": nom })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/territoire").into_response())
}

pub async fn renommer_apv(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(f): Form<FormNom>,
) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    let (numero, nom) = numero_et_nom(&f.numero, &f.nom, "APV")?;
    let mut tx = etat.pool.begin().await?;
    let n = sqlx::query("UPDATE apv SET nom = $2, numero = $3 WHERE id = $1")
        .bind(id)
        .bind(&nom)
        .bind(numero)
        .execute(&mut *tx)
        .await
        .map_err(doublon)?
        .rows_affected();
    if n == 0 {
        return Err(AppError::Introuvable);
    }
    tracer(
        &mut *tx,
        Some(u.id),
        "modification",
        "apv",
        Some(id),
        Some(serde_json::json!({ "numero": numero, "nom": nom })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/territoire").into_response())
}
