//! Organisations chrétiennes : référentiel (catégories et organisations,
//! géré par l'administrateur) et inscription des personnes. Une personne
//! peut être inscrite à plusieurs organisations.

use askama::Template;
use axum::Form;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect, Response};
use chrono::NaiveDate;
use serde::Deserialize;
use uuid::Uuid;

use crate::AppState;
use crate::audit::tracer;
use crate::auth::Utilisateur;
use crate::erreur::{AppError, Resultat};
use crate::perimetre::verifier_personne;
use crate::web::{Ctx, aujourd_hui, date, html, texte, uuid};

// ------------------------------------------------------------ Référentiel

#[derive(sqlx::FromRow)]
pub struct LigneOrganisation {
    pub id: Uuid,
    pub categorie_id: Uuid,
    pub nom: String,
    pub active: bool,
    pub membres: i64,
}

pub struct Categorie {
    pub id: Uuid,
    pub nom: String,
    pub organisations: Vec<LigneOrganisation>,
}

/// Catégories et leurs organisations, dans l'ordre d'affichage.
pub async fn referentiel(pool: &sqlx::PgPool) -> Resultat<Vec<Categorie>> {
    let categories = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id, nom FROM categorie_organisation ORDER BY ordre, nom",
    )
    .fetch_all(pool)
    .await?;
    let organisations = sqlx::query_as::<_, LigneOrganisation>(
        "SELECT o.id, o.categorie_id, o.nom, o.active,
                (SELECT count(*) FROM adhesion_organisation ad
                   JOIN personne p ON p.id = ad.personne_id AND p.statut = 'actif'
                  WHERE ad.organisation_id = o.id AND ad.fin IS NULL) AS membres
         FROM organisation o ORDER BY o.nom",
    )
    .fetch_all(pool)
    .await?;
    let mut blocs: Vec<Categorie> = categories
        .into_iter()
        .map(|(id, nom)| Categorie {
            id,
            nom,
            organisations: vec![],
        })
        .collect();
    for o in organisations {
        if let Some(c) = blocs.iter_mut().find(|c| c.id == o.categorie_id) {
            c.organisations.push(o);
        }
    }
    Ok(blocs)
}

#[derive(Template)]
#[template(path = "organisations.html")]
struct PageOrganisations {
    ctx: Ctx,
    categories: Vec<Categorie>,
}

pub async fn page(State(etat): State<AppState>, u: Utilisateur) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    html(PageOrganisations {
        ctx: Ctx::new(&u, "organisations"),
        categories: referentiel(&etat.pool).await?,
    })
}

#[derive(Deserialize)]
pub struct FormNom {
    nom: String,
}

#[derive(Deserialize)]
pub struct FormOrganisation {
    categorie_id: String,
    nom: String,
}

#[derive(Deserialize)]
pub struct FormActive {
    #[serde(default)]
    active: String,
}

/// Les noms sont saisis en majuscules, comme dans les listes de la paroisse.
fn nom_valide(nom: &str) -> Resultat<String> {
    texte(nom)
        .map(|n| n.to_uppercase())
        .ok_or_else(|| AppError::Invalide("nom vide".into()))
}

fn doublon(e: sqlx::Error) -> AppError {
    match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            AppError::Invalide("nom déjà utilisé".into())
        }
        sqlx::Error::Database(d) if d.is_foreign_key_violation() => AppError::Introuvable,
        _ => e.into(),
    }
}

pub async fn creer_categorie(
    State(etat): State<AppState>,
    u: Utilisateur,
    Form(f): Form<FormNom>,
) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    let nom = nom_valide(&f.nom)?;
    let id = Uuid::now_v7();
    let mut tx = etat.pool.begin().await?;
    sqlx::query(
        "INSERT INTO categorie_organisation (id, nom, ordre)
         SELECT $1, $2, coalesce(max(ordre), 0) + 1 FROM categorie_organisation",
    )
    .bind(id)
    .bind(&nom)
    .execute(&mut *tx)
    .await
    .map_err(doublon)?;
    tracer(
        &mut *tx,
        Some(u.id),
        "creation",
        "categorie_organisation",
        Some(id),
        Some(serde_json::json!({ "nom": nom })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/organisations").into_response())
}

pub async fn renommer_categorie(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(f): Form<FormNom>,
) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    let nom = nom_valide(&f.nom)?;
    let mut tx = etat.pool.begin().await?;
    let n = sqlx::query("UPDATE categorie_organisation SET nom = $2 WHERE id = $1")
        .bind(id)
        .bind(&nom)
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
        "categorie_organisation",
        Some(id),
        Some(serde_json::json!({ "nom": nom })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/organisations").into_response())
}

pub async fn creer_organisation(
    State(etat): State<AppState>,
    u: Utilisateur,
    Form(f): Form<FormOrganisation>,
) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    let nom = nom_valide(&f.nom)?;
    let categorie_id = uuid(&f.categorie_id)?;
    let id = Uuid::now_v7();
    let mut tx = etat.pool.begin().await?;
    sqlx::query("INSERT INTO organisation (id, categorie_id, nom) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(categorie_id)
        .bind(&nom)
        .execute(&mut *tx)
        .await
        .map_err(doublon)?;
    tracer(
        &mut *tx,
        Some(u.id),
        "creation",
        "organisation",
        Some(id),
        Some(serde_json::json!({ "nom": nom, "categorie_id": categorie_id })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/organisations").into_response())
}

pub async fn renommer_organisation(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(f): Form<FormNom>,
) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    let nom = nom_valide(&f.nom)?;
    let mut tx = etat.pool.begin().await?;
    let n = sqlx::query("UPDATE organisation SET nom = $2 WHERE id = $1")
        .bind(id)
        .bind(&nom)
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
        "organisation",
        Some(id),
        Some(serde_json::json!({ "nom": nom })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/organisations").into_response())
}

/// Désactive (n'est plus proposée à l'inscription, les inscrits restent) ou réactive.
pub async fn changer_active(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(f): Form<FormActive>,
) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    let active = f.active == "1";
    let mut tx = etat.pool.begin().await?;
    let n = sqlx::query("UPDATE organisation SET active = $2 WHERE id = $1")
        .bind(id)
        .bind(active)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::Introuvable);
    }
    tracer(
        &mut *tx,
        Some(u.id),
        "modification",
        "organisation",
        Some(id),
        Some(serde_json::json!({ "active": active })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/organisations").into_response())
}

// ------------------------------------------------- Inscription des personnes

/// Organisation à laquelle une personne est inscrite.
#[derive(sqlx::FromRow)]
pub struct Adhesion {
    pub organisation_id: Uuid,
    pub categorie: String,
    pub organisation: String,
    pub depuis: Option<NaiveDate>,
    /// Date de sortie ; absente si la personne est toujours membre.
    pub fin: Option<NaiveDate>,
}

/// Inscriptions en cours puis anciennes inscriptions.
pub async fn adhesions(pool: &sqlx::PgPool, personne_id: Uuid) -> Resultat<Vec<Adhesion>> {
    Ok(sqlx::query_as::<_, Adhesion>(
        "SELECT o.id AS organisation_id, c.nom AS categorie, o.nom AS organisation, ad.depuis, ad.fin
         FROM adhesion_organisation ad
         JOIN organisation o ON o.id = ad.organisation_id
         JOIN categorie_organisation c ON c.id = o.categorie_id
         WHERE ad.personne_id = $1
         ORDER BY ad.fin IS NOT NULL, c.ordre, c.nom, o.nom, ad.fin DESC",
    )
    .bind(personne_id)
    .fetch_all(pool)
    .await?)
}

/// Organisations actives auxquelles la personne n'est pas encore inscrite,
/// par catégorie (les catégories vides sont retirées).
pub async fn proposees(pool: &sqlx::PgPool, personne_id: Uuid) -> Resultat<Vec<Categorie>> {
    let deja: Vec<Uuid> = sqlx::query_scalar(
        "SELECT organisation_id FROM adhesion_organisation WHERE personne_id = $1 AND fin IS NULL",
    )
    .bind(personne_id)
    .fetch_all(pool)
    .await?;
    let mut categories = referentiel(pool).await?;
    for c in &mut categories {
        c.organisations
            .retain(|o| o.active && !deja.contains(&o.id));
    }
    categories.retain(|c| !c.organisations.is_empty());
    Ok(categories)
}

#[derive(Deserialize)]
pub struct FormAdhesion {
    organisation_id: String,
    #[serde(default)]
    depuis: String,
}

pub async fn inscrire(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(f): Form<FormAdhesion>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_personne(&etat.pool, &u, id).await?;
    let organisation_id = uuid(&f.organisation_id)?;
    let depuis = date(&f.depuis).map_err(|_| AppError::Invalide("date".into()))?;
    if depuis.is_some_and(|j| j > aujourd_hui()) {
        return Err(AppError::Invalide("date future".into()));
    }
    let mut tx = etat.pool.begin().await?;
    let n = sqlx::query(
        "INSERT INTO adhesion_organisation (personne_id, organisation_id, depuis)
         SELECT $1, o.id, $3 FROM organisation o WHERE o.id = $2 AND o.active
         ON CONFLICT (personne_id, organisation_id) WHERE fin IS NULL DO NOTHING",
    )
    .bind(id)
    .bind(organisation_id)
    .bind(depuis)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(AppError::Invalide(
            "organisation inconnue ou déjà inscrite".into(),
        ));
    }
    tracer(
        &mut *tx,
        Some(u.id),
        "inscription_organisation",
        "personne",
        Some(id),
        Some(serde_json::json!({ "organisation_id": organisation_id, "depuis": depuis })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/personnes/{id}")).into_response())
}

#[derive(Deserialize)]
pub struct FormRetrait {
    #[serde(default)]
    fin: String,
}

/// Sortie d'une organisation : l'inscription est gardée avec sa date de fin
/// (aujourd'hui par défaut).
pub async fn retirer(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path((id, organisation_id)): Path<(Uuid, Uuid)>,
    Form(f): Form<FormRetrait>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_personne(&etat.pool, &u, id).await?;
    let fin = date(&f.fin)
        .map_err(|_| AppError::Invalide("date".into()))?
        .unwrap_or_else(aujourd_hui);
    if fin > aujourd_hui() {
        return Err(AppError::Invalide("date future".into()));
    }
    let mut tx = etat.pool.begin().await?;
    let n = sqlx::query(
        "UPDATE adhesion_organisation SET fin = greatest($3, depuis)
         WHERE personne_id = $1 AND organisation_id = $2 AND fin IS NULL",
    )
    .bind(id)
    .bind(organisation_id)
    .bind(fin)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(AppError::Introuvable);
    }
    tracer(
        &mut *tx,
        Some(u.id),
        "retrait_organisation",
        "personne",
        Some(id),
        Some(serde_json::json!({ "organisation_id": organisation_id, "fin": fin })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/personnes/{id}")).into_response())
}

// ------------------------------------- Cases à cocher des formulaires de saisie

pub struct OrganisationCochee {
    pub id: Uuid,
    pub nom: String,
    pub coche: bool,
}

pub struct CategorieCochee {
    pub nom: String,
    pub organisations: Vec<OrganisationCochee>,
}

/// Organisations actives à cocher dans le questionnaire (champs `org_<id>`).
pub struct OrganisationsCochees {
    pub categories: Vec<CategorieCochee>,
    /// Vrai si une case est déjà cochée : la liste est alors dépliée.
    pub ouvert: bool,
}

/// Identifiants des organisations cochées dans un formulaire.
pub fn cochees(champs: &std::collections::HashMap<String, String>) -> Vec<Uuid> {
    let mut ids: Vec<Uuid> = champs
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .filter_map(|(k, _)| k.strip_prefix("org_"))
        .filter_map(|id| id.parse().ok())
        .collect();
    ids.sort();
    ids
}

pub async fn a_cocher(
    pool: &sqlx::PgPool,
    champs: &std::collections::HashMap<String, String>,
) -> Resultat<OrganisationsCochees> {
    let choisies = cochees(champs);
    let categories: Vec<CategorieCochee> = referentiel(pool)
        .await?
        .into_iter()
        .map(|c| CategorieCochee {
            nom: c.nom,
            organisations: c
                .organisations
                .into_iter()
                .filter(|o| o.active)
                .map(|o| OrganisationCochee {
                    coche: choisies.contains(&o.id),
                    id: o.id,
                    nom: o.nom,
                })
                .collect(),
        })
        .filter(|c| !c.organisations.is_empty())
        .collect();
    Ok(OrganisationsCochees {
        ouvert: !choisies.is_empty(),
        categories,
    })
}

/// Inscrit une personne aux organisations actives données (les autres sont
/// ignorées) et renvoie celles retenues.
pub async fn inscrire_cochees(
    tx: &mut sqlx::PgConnection,
    personne_id: Uuid,
    ids: &[Uuid],
) -> Resultat<Vec<Uuid>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    Ok(sqlx::query_scalar(
        "INSERT INTO adhesion_organisation (personne_id, organisation_id)
         SELECT $1, o.id FROM organisation o WHERE o.id = ANY($2) AND o.active
         ON CONFLICT DO NOTHING
         RETURNING organisation_id",
    )
    .bind(personne_id)
    .bind(ids)
    .fetch_all(&mut *tx)
    .await?)
}
