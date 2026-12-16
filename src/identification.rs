//! Identification des familles par QR code : chaque famille a un numéro
//! (`MGS-00042`) et un QR code qui ouvre sa fiche une fois scanné.
//! La fiche reste soumise à la connexion et au périmètre de l'utilisateur.

use askama::Template;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Redirect, Response};
use qrcode::QrCode;
use qrcode::render::svg;
use uuid::Uuid;

use crate::AppState;
use crate::auth::Utilisateur;
use crate::erreur::{AppError, Resultat};
use crate::familles::{Famille, charger_famille};
use crate::perimetre::verifier_famille;
use crate::web::{Ctx, html};

/// Code lisible d'une famille : code de l'église et numéro sur 5 chiffres.
pub fn code_famille(eglise_code: &str, numero: i64) -> String {
    format!("{eglise_code}-{numero:05}")
}

/// Numéro contenu dans un code (`MGS-00042` ou `42`).
pub fn numero_du_code(code: &str) -> Option<i64> {
    code.trim()
        .rsplit('-')
        .next()
        .and_then(|n| n.parse::<i64>().ok())
        .filter(|n| *n > 0)
}

/// Adresse du site telle que l'utilisateur l'a ouverte (même hôte que le
/// contrôle d'origine des formulaires).
fn adresse_site(etat: &AppState, entetes: &HeaderMap) -> String {
    let hote = entetes
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .filter(|h| {
            !h.is_empty()
                && h.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        })
        .unwrap_or("localhost");
    let schema = if etat.config.cookie_secure {
        "https"
    } else {
        "http"
    };
    format!("{schema}://{hote}")
}

/// Image SVG d'un QR code (niveau de correction M, marge réglementaire).
pub fn qr_svg(contenu: &str) -> Resultat<String> {
    let code = QrCode::with_error_correction_level(contenu.as_bytes(), qrcode::EcLevel::M)
        .map_err(|e| AppError::Interne(anyhow::anyhow!("QR code : {e}")))?;
    Ok(code
        .render::<svg::Color>()
        .min_dimensions(200, 200)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

/// QR code d'une famille : lien court vers sa fiche.
pub fn qr_famille(etat: &AppState, entetes: &HeaderMap, famille: &Famille) -> Resultat<String> {
    qr_svg(&format!(
        "{}/f/{}",
        adresse_site(etat, entetes),
        famille.code()
    ))
}

/// Lien scanné : ouvre la fiche de la famille.
pub async fn ouvrir(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(code): Path<String>,
) -> Resultat<Response> {
    let numero = numero_du_code(&code).ok_or(AppError::Introuvable)?;
    let id: Uuid = sqlx::query_scalar("SELECT id FROM famille WHERE numero = $1")
        .bind(numero)
        .fetch_optional(&etat.pool)
        .await?
        .ok_or(AppError::Introuvable)?;
    verifier_famille(&etat.pool, &u, id).await?;
    Ok(Redirect::to(&format!("/familles/{id}")).into_response())
}

#[derive(Template)]
#[template(path = "familles/carte.html")]
struct PageCarte {
    ctx: Ctx,
    famille: Famille,
    chef: Option<String>,
    qr: String,
}

/// Carte d'identification à imprimer (et à remettre à la famille).
pub async fn carte(
    State(etat): State<AppState>,
    u: Utilisateur,
    entetes: HeaderMap,
    Path(id): Path<Uuid>,
) -> Resultat<Response> {
    verifier_famille(&etat.pool, &u, id).await?;
    let famille = charger_famille(&etat, id).await?;
    let chef: Option<String> = sqlx::query_scalar(
        "SELECT p.nom || coalesce(' ' || p.prenoms, '')
           FROM appartenance_famille af JOIN personne p ON p.id = af.personne_id
          WHERE af.famille_id = $1 AND af.fin IS NULL AND af.role = 'chef'
          ORDER BY af.debut LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&etat.pool)
    .await?;
    let qr = qr_famille(&etat, &entetes, &famille)?;
    html(PageCarte {
        ctx: Ctx::new(&u, "familles"),
        famille,
        chef,
        qr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_et_numero() {
        assert_eq!(code_famille("MGS", 42), "MGS-00042");
        assert_eq!(numero_du_code("MGS-00042"), Some(42));
        assert_eq!(numero_du_code(" 42 "), Some(42));
        assert_eq!(numero_du_code("MGS-abc"), None);
        assert_eq!(numero_du_code("0"), None);
    }

    #[test]
    fn qr_en_svg() {
        let svg = qr_svg("https://exemple.mg/f/MGS-00042").unwrap();
        assert!(svg.contains("<svg"));
        assert!(!svg.contains("<script"));
    }
}
