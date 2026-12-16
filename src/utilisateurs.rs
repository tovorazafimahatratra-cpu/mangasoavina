//! Comptes utilisateurs : administration (création, rôle, périmètre,
//! désactivation, réinitialisation) et changement de son propre mot de passe.

use askama::Template;
use axum::Form;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::AppState;
use crate::audit::tracer;
use crate::auth::{
    LONGUEUR_MIN_MOT_DE_PASSE, Utilisateur, hacher_mot_de_passe, verifier_mot_de_passe,
};
use crate::erreur::{AppError, Resultat};
use crate::modele::{ApvAvecQuartier, Quartier, RoleUtilisateur};
use crate::web::{Ctx, html, texte, uuid_opt};

#[derive(sqlx::FromRow)]
pub struct LigneUtilisateur {
    pub id: Uuid,
    pub identifiant: String,
    pub nom_complet: String,
    pub role: RoleUtilisateur,
    pub perimetre: Option<String>,
    pub actif: bool,
}

#[derive(Template)]
#[template(path = "utilisateurs/liste.html")]
struct PageListe {
    ctx: Ctx,
    utilisateurs: Vec<LigneUtilisateur>,
}

pub async fn liste(State(etat): State<AppState>, u: Utilisateur) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    let utilisateurs = sqlx::query_as::<_, LigneUtilisateur>(
        "SELECT u.id, u.identifiant, u.nom_complet, u.role, u.actif,
                coalesce(q.nom, qa.nom || ' / ' || a.nom) AS perimetre
         FROM utilisateur u
         LEFT JOIN quartier q ON q.id = u.quartier_id
         LEFT JOIN apv a ON a.id = u.apv_id
         LEFT JOIN quartier qa ON qa.id = a.quartier_id
         ORDER BY u.actif DESC, u.nom_complet",
    )
    .fetch_all(&etat.pool)
    .await?;
    html(PageListe {
        ctx: Ctx::new(&u, "utilisateurs"),
        utilisateurs,
    })
}

#[derive(Deserialize, Default)]
pub struct FormUtilisateur {
    #[serde(default)]
    pub identifiant: String,
    #[serde(default)]
    pub nom_complet: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub quartier_id: String,
    #[serde(default)]
    pub apv_id: String,
    #[serde(default)]
    pub langue: String,
    #[serde(default)]
    pub mot_de_passe: String,
}

#[derive(Template)]
#[template(path = "utilisateurs/nouveau.html")]
struct PageNouveau {
    ctx: Ctx,
    form: FormUtilisateur,
    roles: &'static [RoleUtilisateur],
    quartiers: Vec<Quartier>,
    apvs: Vec<ApvAvecQuartier>,
    erreurs: Vec<String>,
}

async fn territoire(pool: &PgPool) -> Resultat<(Vec<Quartier>, Vec<ApvAvecQuartier>)> {
    let quartiers = sqlx::query_as::<_, Quartier>(
        "SELECT id, nom FROM quartier ORDER BY numero NULLS LAST, nom",
    )
    .fetch_all(pool)
    .await?;
    let apvs = sqlx::query_as::<_, ApvAvecQuartier>(
        "SELECT a.id, a.nom, a.quartier_id, q.nom AS quartier_nom
         FROM apv a JOIN quartier q ON q.id = a.quartier_id ORDER BY q.numero NULLS LAST, q.nom, a.numero NULLS LAST, a.nom",
    )
    .fetch_all(pool)
    .await?;
    Ok((quartiers, apvs))
}

pub async fn nouveau(State(etat): State<AppState>, u: Utilisateur) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    let (quartiers, apvs) = territoire(&etat.pool).await?;
    let form = FormUtilisateur {
        role: "resp_quartier".into(),
        langue: "mg".into(),
        ..Default::default()
    };
    html(PageNouveau {
        ctx: Ctx::new(&u, "utilisateurs"),
        form,
        roles: RoleUtilisateur::TOUS,
        quartiers,
        apvs,
        erreurs: vec![],
    })
}

pub async fn creer(
    State(etat): State<AppState>,
    u: Utilisateur,
    Form(form): Form<FormUtilisateur>,
) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    let tr = u.tr();
    let mut erreurs = vec![];
    let identifiant = texte(&form.identifiant);
    let nom_complet = texte(&form.nom_complet);
    if identifiant.is_none() || nom_complet.is_none() {
        erreurs.push(tr.t("erreur-champs-requis"));
    }
    let role = RoleUtilisateur::TOUS
        .iter()
        .copied()
        .find(|r| r.code() == form.role);
    let (mut quartier_id, mut apv_id) = (uuid_opt(&form.quartier_id)?, uuid_opt(&form.apv_id)?);
    match role {
        Some(RoleUtilisateur::RespQuartier) => {
            apv_id = None;
            if quartier_id.is_none() {
                erreurs.push(tr.t("erreur-quartier-requis"));
            }
        }
        Some(RoleUtilisateur::RespApv) => {
            quartier_id = None;
            if apv_id.is_none() {
                erreurs.push(tr.t("erreur-apv-requis"));
            }
        }
        Some(_) => {
            quartier_id = None;
            apv_id = None;
        }
        None => erreurs.push(tr.t("erreur-role-requis")),
    }
    if form.mot_de_passe.chars().count() < LONGUEUR_MIN_MOT_DE_PASSE {
        erreurs.push(tr.t1("erreur-mot-de-passe-court", "n", LONGUEUR_MIN_MOT_DE_PASSE));
    }
    let langue = if form.langue == "fr" { "fr" } else { "mg" };
    if erreurs.is_empty() {
        let hash = hacher_mot_de_passe(&form.mot_de_passe)?;
        let id = Uuid::now_v7();
        let mut tx = etat.pool.begin().await?;
        let r = sqlx::query(
            "INSERT INTO utilisateur (id, identifiant, nom_complet, mot_de_passe_hash, role, quartier_id, apv_id, langue)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(id)
        .bind(&identifiant)
        .bind(&nom_complet)
        .bind(&hash)
        .bind(role)
        .bind(quartier_id)
        .bind(apv_id)
        .bind(langue)
        .execute(&mut *tx)
        .await;
        match r {
            Ok(_) => {
                tracer(
                    &mut *tx,
                    Some(u.id),
                    "creation",
                    "utilisateur",
                    Some(id),
                    Some(serde_json::json!({ "identifiant": identifiant, "role": form.role })),
                )
                .await?;
                tx.commit().await?;
                return Ok(Redirect::to("/utilisateurs").into_response());
            }
            Err(sqlx::Error::Database(d)) if d.is_unique_violation() => {
                erreurs.push(tr.t("erreur-identifiant-pris"))
            }
            Err(e) => return Err(e.into()),
        }
    }
    let (quartiers, apvs) = territoire(&etat.pool).await?;
    let form = FormUtilisateur {
        mot_de_passe: String::new(),
        ..form
    };
    html(PageNouveau {
        ctx: Ctx::new(&u, "utilisateurs"),
        form,
        roles: RoleUtilisateur::TOUS,
        quartiers,
        apvs,
        erreurs,
    })
}

#[derive(Deserialize)]
pub struct FormActif {
    actif: String,
}

/// Active ou désactive un compte ; la désactivation ferme ses sessions.
pub async fn changer_actif(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(f): Form<FormActif>,
) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    if id == u.id {
        return Err(AppError::Invalide(
            "désactivation de son propre compte".into(),
        ));
    }
    let actif = f.actif == "true";
    let mut tx = etat.pool.begin().await?;
    sqlx::query("UPDATE utilisateur SET actif = $2 WHERE id = $1")
        .bind(id)
        .bind(actif)
        .execute(&mut *tx)
        .await?;
    if !actif {
        sqlx::query("DELETE FROM session WHERE utilisateur_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tracer(
        &mut *tx,
        Some(u.id),
        if actif { "activation" } else { "desactivation" },
        "utilisateur",
        Some(id),
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/utilisateurs").into_response())
}

#[derive(Deserialize)]
pub struct FormReinit {
    mot_de_passe: String,
}

pub async fn reinitialiser(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(f): Form<FormReinit>,
) -> Resultat<Response> {
    u.exiger(u.est_admin())?;
    if f.mot_de_passe.chars().count() < LONGUEUR_MIN_MOT_DE_PASSE {
        return Err(AppError::Invalide("mot de passe trop court".into()));
    }
    let hash = hacher_mot_de_passe(&f.mot_de_passe)?;
    let mut tx = etat.pool.begin().await?;
    sqlx::query("UPDATE utilisateur SET mot_de_passe_hash = $2, echecs_connexion = 0, verrouille_jusqua = NULL WHERE id = $1")
        .bind(id)
        .bind(hash)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM session WHERE utilisateur_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tracer(
        &mut *tx,
        Some(u.id),
        "reinitialisation_mot_de_passe",
        "utilisateur",
        Some(id),
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/utilisateurs").into_response())
}

// ---------------------------------------------------------- Mon compte

#[derive(Template)]
#[template(path = "compte.html")]
struct PageCompte {
    ctx: Ctx,
    message: Option<String>,
    erreur: Option<String>,
}

pub async fn compte(u: Utilisateur) -> Resultat<Response> {
    html(PageCompte {
        ctx: Ctx::new(&u, "compte"),
        message: None,
        erreur: None,
    })
}

#[derive(Deserialize)]
pub struct FormMotDePasse {
    actuel: String,
    nouveau: String,
    confirmation: String,
}

pub async fn changer_mot_de_passe(
    State(etat): State<AppState>,
    u: Utilisateur,
    Form(f): Form<FormMotDePasse>,
) -> Resultat<Response> {
    let tr = u.tr();
    let hash: String =
        sqlx::query_scalar("SELECT mot_de_passe_hash FROM utilisateur WHERE id = $1")
            .bind(u.id)
            .fetch_one(&etat.pool)
            .await?;
    let erreur = if !verifier_mot_de_passe(&f.actuel, &hash) {
        Some(tr.t("compte-erreur-actuel"))
    } else if f.nouveau.chars().count() < LONGUEUR_MIN_MOT_DE_PASSE {
        Some(tr.t1("erreur-mot-de-passe-court", "n", LONGUEUR_MIN_MOT_DE_PASSE))
    } else if f.nouveau != f.confirmation {
        Some(tr.t("compte-erreur-confirmation"))
    } else {
        None
    };
    if erreur.is_some() {
        return html(PageCompte {
            ctx: Ctx::new(&u, "compte"),
            message: None,
            erreur,
        });
    }
    let nouveau_hash = hacher_mot_de_passe(&f.nouveau)?;
    let mut tx = etat.pool.begin().await?;
    sqlx::query("UPDATE utilisateur SET mot_de_passe_hash = $2 WHERE id = $1")
        .bind(u.id)
        .bind(nouveau_hash)
        .execute(&mut *tx)
        .await?;
    tracer(
        &mut *tx,
        Some(u.id),
        "changement_mot_de_passe",
        "utilisateur",
        Some(u.id),
        None,
    )
    .await?;
    tx.commit().await?;
    html(PageCompte {
        ctx: Ctx::new(&u, "compte"),
        message: Some(tr.t("compte-mot-de-passe-change")),
        erreur: None,
    })
}
