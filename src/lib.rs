//! Mangasoavina : gestion des membres d'une paroisse catholique
//! (Église → Quartier → APV → Famille → Personnes).

pub mod accueil;
pub mod audit;
pub mod auth;
pub mod config;
pub mod doublons;
pub mod erreur;
pub mod familles;
pub mod i18n;
pub mod identification;
pub mod init;
pub mod modele;
pub mod organisations;
pub mod perimetre;
pub mod personnes;
pub mod recensement;
pub mod resume;
pub mod statistiques;
pub mod territoire;
pub mod utilisateurs;
pub mod web;

use std::sync::Arc;

use axum::Router;
use axum::http::{HeaderValue, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use sqlx::PgPool;
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

use crate::config::Config;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
}

async fn service_worker() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        include_str!("../static/sw.js"),
    )
}

async fn manifeste() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/manifest+json")],
        include_str!("../static/manifest.webmanifest"),
    )
}

/// Fichiers statiques intégrés au binaire (pas de dépendance au disque en production).
async fn statique(
    axum::extract::Path(fichier): axum::extract::Path<String>,
) -> axum::response::Response {
    let (type_mime, contenu): (&str, &'static [u8]) = match fichier.as_str() {
        "htmx-2.0.11.min.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../static/htmx-2.0.11.min.js"),
        ),
        "app.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../static/app.js"),
        ),
        "app.css" => (
            "text/css; charset=utf-8",
            include_bytes!("../static/app.css"),
        ),
        "icone.svg" => ("image/svg+xml", include_bytes!("../static/icone.svg")),
        "logo-192.png" => ("image/png", include_bytes!("../static/logo-192.png")),
        "logo-512.png" => ("image/png", include_bytes!("../static/logo-512.png")),
        _ => return axum::http::StatusCode::NOT_FOUND.into_response(),
    };
    (
        [
            (header::CONTENT_TYPE, type_mime),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        contenu,
    )
        .into_response()
}

async fn sante() -> &'static str {
    "ok"
}

pub fn app(etat: AppState) -> Router {
    let pages = Router::new()
        .route("/", get(accueil::page))
        .route(
            "/connexion",
            get(auth::page_connexion).post(auth::connexion),
        )
        .route("/deconnexion", post(auth::deconnexion))
        .route("/langue", post(auth::changer_langue))
        .route("/compte", get(utilisateurs::compte))
        .route(
            "/compte/mot-de-passe",
            post(utilisateurs::changer_mot_de_passe),
        )
        // Familles
        .route("/familles", get(familles::liste).post(familles::creer))
        .route("/familles/nouvelle", get(familles::nouvelle))
        .route("/familles/doublons", get(doublons::page))
        .route("/familles/doublons/ignorer", post(doublons::ignorer))
        .route(
            "/familles/fusion",
            get(doublons::page_fusion).post(doublons::fusionner),
        )
        .route(
            "/familles/{id}",
            get(familles::fiche).post(familles::enregistrer),
        )
        .route("/familles/{id}/modifier", get(familles::modifier))
        .route("/familles/{id}/carte", get(identification::carte))
        .route("/f/{code}", get(identification::ouvrir))
        .route("/familles/{id}/verifier", post(familles::verifier))
        .route("/familles/{id}/demenager", post(familles::demenager))
        .route("/familles/{id}/membres", post(personnes::ajouter_membre))
        .route(
            "/familles/{id}/membres/nouveau",
            get(personnes::nouveau_membre),
        )
        .route(
            "/familles/{id}/membres/existant",
            get(personnes::chercher_existant).post(personnes::rattacher_existant),
        )
        // Questionnaire de recensement
        .route("/recensement/nouveau", get(recensement::foyer))
        .route(
            "/recensement/nouveau/chef",
            get(recensement::page_chef).post(recensement::enregistrer_chef),
        )
        .route("/recensement/{id}/fin", get(recensement::page_fin))
        .route(
            "/recensement/{id}/{etape}",
            get(recensement::page_etape).post(recensement::enregistrer_etape),
        )
        // Personnes
        .route(
            "/personnes/{id}",
            get(personnes::fiche).post(personnes::enregistrer),
        )
        .route("/personnes/{id}/modifier", get(personnes::modifier))
        .route("/personnes/{id}/statut", post(personnes::changer_statut))
        .route(
            "/personnes/{id}/quitter-famille",
            post(personnes::quitter_famille),
        )
        .route(
            "/personnes/{id}/sacrements",
            post(personnes::ajouter_sacrement),
        )
        .route(
            "/personnes/{id}/sacrements/{sid}/supprimer",
            post(personnes::supprimer_sacrement),
        )
        .route(
            "/personnes/{id}/organisations",
            post(organisations::inscrire),
        )
        .route(
            "/personnes/{id}/organisations/{oid}/retirer",
            post(organisations::retirer),
        )
        // Statistiques
        .route("/statistiques", get(statistiques::page))
        .route(
            "/statistiques/bilan",
            get(statistiques::page_bilan).post(statistiques::enregistrer_bilan),
        )
        .route(
            "/statistiques/bilan-auto",
            post(statistiques::changer_bilan_auto),
        )
        // Administration
        .route(
            "/organisations",
            get(organisations::page).post(organisations::creer_organisation),
        )
        .route(
            "/organisations/categories",
            post(organisations::creer_categorie),
        )
        .route(
            "/organisations/categories/{id}",
            post(organisations::renommer_categorie),
        )
        .route(
            "/organisations/{id}",
            post(organisations::renommer_organisation),
        )
        .route(
            "/organisations/{id}/active",
            post(organisations::changer_active),
        )
        .route("/territoire", get(territoire::page))
        .route("/territoire/quartiers", post(territoire::creer_quartier))
        .route(
            "/territoire/quartiers/{id}",
            post(territoire::renommer_quartier),
        )
        .route("/territoire/apv", post(territoire::creer_apv))
        .route("/territoire/apv/{id}", post(territoire::renommer_apv))
        .route(
            "/utilisateurs",
            get(utilisateurs::liste).post(utilisateurs::creer),
        )
        .route("/utilisateurs/nouveau", get(utilisateurs::nouveau))
        .route(
            "/utilisateurs/{id}/actif",
            post(utilisateurs::changer_actif),
        )
        .route(
            "/utilisateurs/{id}/mot-de-passe",
            post(utilisateurs::reinitialiser),
        )
        .layer(axum::middleware::from_fn(auth::controle_origine))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ));

    Router::new()
        .merge(pages)
        .route("/sante", get(sante))
        .route("/sw.js", get(service_worker))
        .route("/manifest.webmanifest", get(manifeste))
        .route("/static/{fichier}", get(statique))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::REFERRER_POLICY,
            HeaderValue::from_static("same-origin"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(
                "default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; frame-ancestors 'none'; form-action 'self'",
            ),
        ))
        .layer(TraceLayer::new_for_http())
        .with_state(etat)
}
