//! Erreurs applicatives et leur rendu HTTP.

use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("introuvable")]
    Introuvable,
    #[error("accès refusé")]
    Interdit,
    #[error("conflit de version")]
    Conflit,
    #[error("requête invalide : {0}")]
    Invalide(String),
    #[error(transparent)]
    Interne(#[from] anyhow::Error),
}

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> Self {
        AppError::Interne(e.into())
    }
}

impl From<askama::Error> for AppError {
    fn from(e: askama::Error) -> Self {
        AppError::Interne(e.into())
    }
}

pub type Resultat<T> = Result<T, AppError>;

#[derive(Template)]
#[template(path = "erreur.html")]
struct PageErreur {
    code: u16,
    message_fr: &'static str,
    message_mg: &'static str,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (statut, fr, mg) = match &self {
            AppError::Introuvable => (
                StatusCode::NOT_FOUND,
                "Page ou fiche introuvable.",
                "Tsy hita ilay pejy na taratasy.",
            ),
            AppError::Interdit => (
                StatusCode::FORBIDDEN,
                "Vous n'avez pas accès à cette page.",
                "Tsy afaka miditra amin'ity pejy ity ianao.",
            ),
            AppError::Conflit => (
                StatusCode::CONFLICT,
                "Cette fiche a été modifiée par quelqu'un d'autre entre-temps. Rechargez-la puis recommencez.",
                "Nisy olon-kafa nanova ity taratasy ity. Avereno sokafana ary avereno indray.",
            ),
            AppError::Invalide(_) => (
                StatusCode::BAD_REQUEST,
                "Requête invalide.",
                "Fangatahana tsy mety.",
            ),
            AppError::Interne(e) => {
                tracing::error!(erreur = ?e, "erreur interne");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Erreur interne. Réessayez plus tard.",
                    "Nisy olana teo amin'ny rafitra. Andramo indray afaka kelikely.",
                )
            }
        };
        if let AppError::Invalide(m) = &self {
            tracing::info!(message = %m, "requête invalide");
        }
        let page = PageErreur {
            code: statut.as_u16(),
            message_fr: fr,
            message_mg: mg,
        };
        match page.render() {
            Ok(html) => (statut, Html(html)).into_response(),
            Err(_) => (statut, fr).into_response(),
        }
    }
}
