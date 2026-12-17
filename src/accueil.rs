//! Tableau de bord : avancement du recensement dans le périmètre de l'utilisateur.

use askama::Template;
use axum::extract::State;
use axum::response::Response;
use uuid::Uuid;

use crate::AppState;
use crate::auth::Utilisateur;
use crate::erreur::Resultat;
use crate::web::{Ctx, html};

#[derive(sqlx::FromRow)]
pub struct LigneApv {
    pub apv_id: Uuid,
    pub apv_nom: String,
    pub quartier_nom: String,
    pub familles: i64,
    pub familles_verifiees: i64,
    /// Familles vérifiées depuis le 1er janvier (vérification annuelle).
    pub verifiees_annee: i64,
    pub personnes: i64,
    pub hommes: i64,
    pub femmes: i64,
}

#[derive(Default)]
pub struct Totaux {
    pub familles: i64,
    pub familles_verifiees: i64,
    pub verifiees_annee: i64,
    pub personnes: i64,
    pub hommes: i64,
    pub femmes: i64,
}

#[derive(Template)]
#[template(path = "accueil.html")]
struct PageAccueil {
    ctx: Ctx,
    lignes: Vec<LigneApv>,
    totaux: Totaux,
}

pub async fn page(State(etat): State<AppState>, u: Utilisateur) -> Resultat<Response> {
    let lignes = sqlx::query_as::<_, LigneApv>(
        "WITH familles AS (
           SELECT fa.apv_id, f.id, f.verifiee_le
           FROM famille f JOIN famille_apv fa ON fa.famille_id = f.id AND fa.fin IS NULL
         ), membres AS (
           SELECT fa.apv_id, p.sexe
           FROM personne p
           JOIN appartenance_famille af ON af.personne_id = p.id AND af.fin IS NULL
           JOIN famille_apv fa ON fa.famille_id = af.famille_id AND fa.fin IS NULL
           WHERE p.statut = 'actif'
         )
         SELECT a.id AS apv_id, a.nom AS apv_nom, q.nom AS quartier_nom,
                (SELECT count(*) FROM familles x WHERE x.apv_id = a.id) AS familles,
                (SELECT count(*) FROM familles x WHERE x.apv_id = a.id AND x.verifiee_le IS NOT NULL) AS familles_verifiees,
                (SELECT count(*) FROM familles x WHERE x.apv_id = a.id
                   AND x.verifiee_le >= date_trunc('year', current_date)) AS verifiees_annee,
                (SELECT count(*) FROM membres m WHERE m.apv_id = a.id) AS personnes,
                (SELECT count(*) FROM membres m WHERE m.apv_id = a.id AND m.sexe = 'M') AS hommes,
                (SELECT count(*) FROM membres m WHERE m.apv_id = a.id AND m.sexe = 'F') AS femmes
         FROM apv a JOIN quartier q ON q.id = a.quartier_id
         WHERE ($1::uuid IS NULL OR a.quartier_id = $1) AND ($2::uuid IS NULL OR a.id = $2)
         ORDER BY q.numero NULLS LAST, q.nom, a.numero NULLS LAST, a.nom",
    )
    .bind(u.quartier_id)
    .bind(u.apv_id)
    .fetch_all(&etat.pool)
    .await?;
    let totaux = lignes.iter().fold(Totaux::default(), |mut t, l| {
        t.familles += l.familles;
        t.familles_verifiees += l.familles_verifiees;
        t.verifiees_annee += l.verifiees_annee;
        t.personnes += l.personnes;
        t.hommes += l.hommes;
        t.femmes += l.femmes;
        t
    });
    html(PageAccueil {
        ctx: Ctx::new(&u, "accueil"),
        lignes,
        totaux,
    })
}
