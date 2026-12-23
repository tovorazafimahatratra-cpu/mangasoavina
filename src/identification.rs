//! Identification des familles par QR code : chaque famille a un numéro
//! (`APV 201-001` : numéro de l'APV et numéro d'ordre dans l'APV) et un QR code qui ouvre sa fiche une fois scanné.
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

/// Numéro d'une famille : numéro de l'APV et numéro d'ordre sur 3 chiffres
/// (`APV 201-001`). Absent tant que l'APV n'a pas de numéro.
pub fn code_famille(apv_numero: Option<i32>, numero: i32) -> Option<String> {
    apv_numero.map(|a| format!("APV {a}-{numero:03}"))
}

/// Numéro d'APV et numéro d'ordre lus dans un code (`201-001`, `APV 201-1`).
pub fn numero_du_code(code: &str) -> Option<(i32, i32)> {
    let code = code.trim();
    let code = match code.get(..3) {
        Some(p) if p.eq_ignore_ascii_case("apv") => code[3..].trim_start(),
        _ => code,
    };
    let (apv, numero) = code.split_once('-')?;
    let apv = apv.trim().parse::<i32>().ok().filter(|n| *n > 0)?;
    let numero = numero.trim().parse::<i32>().ok().filter(|n| *n > 0)?;
    Some((apv, numero))
}

/// « APV 201 · Masindahy Jozefa » ; le numéro n'est pas répété quand le nom
/// est déjà « APV 201 ».
pub fn libelle(prefixe: &str, numero: Option<i32>, nom: &str) -> String {
    match numero {
        Some(n) if nom.eq_ignore_ascii_case(&format!("{prefixe} {n}")) => nom.to_owned(),
        Some(n) => format!("{prefixe} {n} · {nom}"),
        None => nom.to_owned(),
    }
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

/// QR code d'une famille : lien court vers sa fiche (absent sans numéro d'APV).
pub fn qr_famille(
    etat: &AppState,
    entetes: &HeaderMap,
    famille: &Famille,
) -> Resultat<Option<String>> {
    // Lien sans espace : /f/201-001.
    famille
        .apv_numero
        .map(|a| {
            qr_svg(&format!(
                "{}/f/{a}-{:03}",
                adresse_site(etat, entetes),
                famille.numero
            ))
        })
        .transpose()
}

/// Lien scanné : ouvre la fiche de la famille.
pub async fn ouvrir(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(code): Path<String>,
) -> Resultat<Response> {
    let (apv, numero) = numero_du_code(&code).ok_or(AppError::Introuvable)?;
    // Un ancien rattachement compte aussi : la carte d'une famille qui a
    // changé d'APV mène toujours à sa fiche.
    let id: Uuid = sqlx::query_scalar(
        "SELECT fa.famille_id FROM famille_apv fa JOIN apv a ON a.id = fa.apv_id
          WHERE a.numero = $1 AND fa.numero = $2",
    )
    .bind(apv)
    .bind(numero)
    .fetch_optional(&etat.pool)
    .await?
    .ok_or(AppError::Introuvable)?;
    // Famille fusionnée dans une autre : la carte mène à la famille conservée.
    let id = crate::doublons::fusionnee_dans(&etat.pool, id)
        .await?
        .unwrap_or(id);
    verifier_famille(&etat.pool, &u, id).await?;
    Ok(Redirect::to(&format!("/familles/{id}")).into_response())
}

#[derive(Template)]
#[template(path = "familles/carte.html")]
struct PageCarte {
    ctx: Ctx,
    famille: Famille,
    qr: Option<String>,
}

/// Carte d'identification à imprimer (et à remettre à la famille).
pub async fn carte(
    State(etat): State<AppState>,
    u: Utilisateur,
    entetes: HeaderMap,
    Path(id): Path<Uuid>,
) -> Resultat<Response> {
    u.exiger(u.peut_voir_carte_famille())?;
    verifier_famille(&etat.pool, &u, id).await?;
    let famille = charger_famille(&etat, id).await?;
    let qr = qr_famille(&etat, &entetes, &famille)?;
    html(PageCarte {
        ctx: Ctx::new(&u, "familles"),
        famille,
        qr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_et_numero() {
        assert_eq!(code_famille(Some(201), 1).as_deref(), Some("APV 201-001"));
        assert_eq!(
            code_famille(Some(201), 1234).as_deref(),
            Some("APV 201-1234")
        );
        assert_eq!(code_famille(None, 1), None);
        assert_eq!(numero_du_code("201-001"), Some((201, 1)));
        assert_eq!(numero_du_code(" APV 201-12 "), Some((201, 12)));
        assert_eq!(numero_du_code("apv201-3"), Some((201, 3)));
        assert_eq!(numero_du_code("201"), None);
        assert_eq!(numero_du_code("Jean-Pierre"), None);
        assert_eq!(numero_du_code("201-0"), None);
    }

    #[test]
    fn libelles() {
        assert_eq!(
            libelle("APV", Some(201), "Masindahy Jozefa"),
            "APV 201 · Masindahy Jozefa"
        );
        assert_eq!(libelle("APV", Some(201), "APV 201"), "APV 201");
        assert_eq!(libelle("APV", None, "Masindahy Jozefa"), "Masindahy Jozefa");
    }

    #[test]
    fn qr_en_svg() {
        let svg = qr_svg("https://exemple.mg/f/MGS-00042").unwrap();
        assert!(svg.contains("<svg"));
        assert!(!svg.contains("<script"));
    }
}
