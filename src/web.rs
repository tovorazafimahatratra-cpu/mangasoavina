//! Outils communs aux pages : contexte des gabarits, rendu, lecture des formulaires.

use askama::Template;
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Response};
use chrono::NaiveDate;
use uuid::Uuid;

use crate::auth::Utilisateur;
use crate::erreur::{AppError, Resultat};
use crate::i18n::{Langue, Tr};

/// Contexte commun à toutes les pages (langue, utilisateur, menu).
#[derive(Debug, Clone)]
pub struct Ctx {
    pub tr: Tr,
    pub utilisateur: Option<Utilisateur>,
    pub menu: &'static str,
}

impl Ctx {
    pub fn anonyme(langue: Langue) -> Ctx {
        Ctx {
            tr: Tr::new(langue),
            utilisateur: None,
            menu: "",
        }
    }

    pub fn new(u: &Utilisateur, menu: &'static str) -> Ctx {
        Ctx {
            tr: u.tr(),
            utilisateur: Some(u.clone()),
            menu,
        }
    }

    pub fn est_admin(&self) -> bool {
        self.utilisateur.as_ref().is_some_and(|u| u.est_admin())
    }

    pub fn peut_ecrire_recensement(&self) -> bool {
        self.utilisateur
            .as_ref()
            .is_some_and(|u| u.peut_ecrire_recensement())
    }

    pub fn peut_ecrire_sacrements(&self) -> bool {
        self.utilisateur
            .as_ref()
            .is_some_and(|u| u.peut_ecrire_sacrements())
    }

    pub fn peut_verifier_famille(&self) -> bool {
        self.utilisateur
            .as_ref()
            .is_some_and(|u| u.peut_verifier_famille())
    }
    pub fn peut_voir_statistiques(&self) -> bool {
        self.utilisateur
            .as_ref()
            .is_some_and(|u| u.peut_voir_statistiques())
    }

    pub fn peut_voir_carte_famille(&self) -> bool {
        self.utilisateur
            .as_ref()
            .is_some_and(|u| u.peut_voir_carte_famille())
    }

    pub fn peut_gerer_doublons_famille(&self) -> bool {
        self.utilisateur
            .as_ref()
            .is_some_and(|u| u.peut_gerer_doublons_famille())
    }

    /// Ajout de sacrements : registre (prêtre, secrétariat) ou déclaration (recensement).
    pub fn peut_ajouter_sacrements(&self) -> bool {
        self.peut_ecrire_sacrements() || self.peut_ecrire_recensement()
    }
}

pub fn html<T: Template>(page: T) -> Resultat<Response> {
    Ok(Html(page.render()?).into_response())
}

pub fn est_htmx(entetes: &HeaderMap) -> bool {
    entetes.contains_key("HX-Request") && !entetes.contains_key("HX-Boosted")
}

/// Texte saisi : espaces retirés, vide = absent.
pub fn texte(v: &str) -> Option<String> {
    let v = v.trim();
    (!v.is_empty()).then(|| v.to_owned())
}

/// Date d'un champ `<input type="date">` (AAAA-MM-JJ) ; vide = absente.
pub fn date(v: &str) -> Result<Option<NaiveDate>, chrono::ParseError> {
    let v = v.trim();
    if v.is_empty() {
        return Ok(None);
    }
    NaiveDate::parse_from_str(v, "%Y-%m-%d").map(Some)
}

pub fn uuid(v: &str) -> Resultat<Uuid> {
    Uuid::parse_str(v.trim()).map_err(|_| AppError::Invalide("identifiant".into()))
}

pub fn uuid_opt(v: &str) -> Resultat<Option<Uuid>> {
    if v.trim().is_empty() {
        Ok(None)
    } else {
        uuid(v).map(Some)
    }
}

/// Valeur d'une date pour un champ `<input type="date">`.
pub fn valeur_date(d: &Option<NaiveDate>) -> String {
    d.map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

pub fn aujourd_hui() -> NaiveDate {
    chrono::Utc::now().date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lecture_champs() {
        assert_eq!(texte("  a "), Some("a".into()));
        assert_eq!(texte("   "), None);
        assert_eq!(date(""), Ok(None));
        assert_eq!(date("2020-02-29"), Ok(NaiveDate::from_ymd_opt(2020, 2, 29)));
        assert!(date("29/02/2020").is_err());
    }
}
