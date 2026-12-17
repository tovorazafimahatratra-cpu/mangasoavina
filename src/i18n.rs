//! Traductions français / malgache (format Fluent).
//!
//! Les fichiers `locales/<langue>/main.ftl` sont intégrés au binaire à la
//! compilation. Le test `cles_identiques` vérifie que les deux langues
//! définissent exactement les mêmes clés.

use std::sync::LazyLock;

use chrono::NaiveDate;
use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use serde::{Deserialize, Serialize};
use unic_langid::langid;

use crate::modele::{RoleFamille, RoleUtilisateur, Sexe, StatutPersonne};

pub const FTL_FR: &str = include_str!("../locales/fr/main.ftl");
pub const FTL_MG: &str = include_str!("../locales/mg/main.ftl");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Langue {
    #[default]
    Fr,
    Mg,
}

impl Langue {
    pub fn code(self) -> &'static str {
        match self {
            Langue::Fr => "fr",
            Langue::Mg => "mg",
        }
    }

    pub fn depuis_code(code: &str) -> Option<Langue> {
        match code.trim().to_ascii_lowercase().as_str() {
            "fr" => Some(Langue::Fr),
            "mg" => Some(Langue::Mg),
            _ => None,
        }
    }

    /// Choisit une langue à partir d'un en-tête Accept-Language.
    pub fn depuis_accept_language(entete: &str) -> Langue {
        for partie in entete.split(',') {
            let code = partie.split(';').next().unwrap_or("").trim();
            let principal = code.split('-').next().unwrap_or("");
            if let Some(l) = Langue::depuis_code(principal) {
                return l;
            }
        }
        Langue::Fr
    }
}

struct Catalogues {
    fr: FluentBundle<FluentResource>,
    mg: FluentBundle<FluentResource>,
}

fn charger(source: &str, langue: unic_langid::LanguageIdentifier) -> FluentBundle<FluentResource> {
    let ressource = FluentResource::try_new(source.to_owned())
        .unwrap_or_else(|(_, erreurs)| panic!("fichier Fluent invalide ({langue}) : {erreurs:?}"));
    let mut bundle = FluentBundle::new_concurrent(vec![langue]);
    bundle.set_use_isolating(false);
    bundle
        .add_resource(ressource)
        .expect("clés Fluent en double");
    bundle
}

static CATALOGUES: LazyLock<Catalogues> = LazyLock::new(|| Catalogues {
    fr: charger(FTL_FR, langid!("fr")),
    mg: charger(FTL_MG, langid!("mg")),
});

/// Valeur copiable passée par valeur ou par référence (les gabarits Askama
/// transmettent des références de profondeur variable).
pub trait Valeur<T: Copy> {
    fn valeur(&self) -> T;
}
impl<T: Copy> Valeur<T> for T {
    fn valeur(&self) -> T {
        *self
    }
}
impl<T: Copy> Valeur<T> for &T {
    fn valeur(&self) -> T {
        **self
    }
}
impl<T: Copy> Valeur<T> for &&T {
    fn valeur(&self) -> T {
        ***self
    }
}

/// Traducteur passé à tous les gabarits.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tr {
    pub langue: Langue,
}

impl Tr {
    pub fn new(langue: Langue) -> Self {
        Tr { langue }
    }

    pub fn code(&self) -> &'static str {
        self.langue.code()
    }

    fn bundle(&self) -> &'static FluentBundle<FluentResource> {
        match self.langue {
            Langue::Fr => &CATALOGUES.fr,
            Langue::Mg => &CATALOGUES.mg,
        }
    }

    fn formater(&self, cle: &str, args: Option<&FluentArgs>) -> String {
        let bundle = self.bundle();
        let Some(message) = bundle.get_message(cle) else {
            tracing::warn!(cle, langue = self.code(), "clé de traduction manquante");
            return cle.to_owned();
        };
        let Some(motif) = message.value() else {
            return cle.to_owned();
        };
        let mut erreurs = vec![];
        let texte = bundle.format_pattern(motif, args, &mut erreurs);
        if !erreurs.is_empty() {
            tracing::warn!(cle, ?erreurs, "erreur de formatage Fluent");
        }
        texte.into_owned()
    }

    /// Texte simple.
    pub fn t(&self, cle: &str) -> String {
        self.formater(cle, None)
    }

    /// Texte avec un argument nommé.
    /// Texte avec un argument nommé ; un argument numérique permet les
    /// formes du pluriel (`{ $n -> [one] ... *[other] ... }`).
    pub fn t1(&self, cle: &str, nom: &str, valeur: impl std::fmt::Display) -> String {
        let texte = valeur.to_string();
        let mut args = FluentArgs::new();
        match texte.parse::<f64>() {
            Ok(n) => args.set(nom.to_owned(), FluentValue::from(n)),
            Err(_) => args.set(nom.to_owned(), FluentValue::from(texte)),
        }
        self.formater(cle, Some(&args))
    }

    /// Texte avec plusieurs arguments nommés, passés comme texte.
    pub fn tn(&self, cle: &str, valeurs: &[(&str, String)]) -> String {
        let mut args = FluentArgs::new();
        for (nom, v) in valeurs {
            args.set(nom.to_string(), FluentValue::from(v.clone()));
        }
        self.formater(cle, Some(&args))
    }

    /// Motif d'entrée dans la paroisse.
    pub fn entree(&self, motif: impl AsRef<str>) -> String {
        self.t(&format!("entree-{}", motif.as_ref()))
    }

    /// Énumération : « a, b et c ».
    pub fn liste(&self, elements: &[String]) -> String {
        match elements {
            [] => String::new(),
            [seul] => seul.clone(),
            [debut @ .., dernier] => {
                format!("{} {} {}", debut.join(", "), self.t("mot-et"), dernier)
            }
        }
    }

    pub fn date(&self, d: impl Valeur<Option<NaiveDate>>) -> String {
        match d.valeur() {
            Some(d) => d.format("%d/%m/%Y").to_string(),
            None => String::new(),
        }
    }

    pub fn sexe(&self, s: impl Valeur<Sexe>) -> String {
        let s = &s.valeur();
        self.t(match s {
            Sexe::M => "sexe-m",
            Sexe::F => "sexe-f",
        })
    }

    pub fn statut(&self, s: impl Valeur<StatutPersonne>) -> String {
        let s = &s.valeur();
        self.t(&format!("statut-{}", s.code()))
    }

    pub fn role_famille(&self, r: impl Valeur<RoleFamille>) -> String {
        let r = &r.valeur();
        self.t(&format!("role-famille-{}", r.code()))
    }

    pub fn role_utilisateur(&self, r: impl Valeur<RoleUtilisateur>) -> String {
        let r = &r.valeur();
        self.t(&format!("role-utilisateur-{}", r.code()))
    }

    /// Libellé d'un sacrement selon la langue (les libellés sont en base).
    pub fn libelle<'a>(&self, fr: &'a str, mg: &'a str) -> &'a str {
        match self.langue {
            Langue::Fr => fr,
            Langue::Mg => mg,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn cles(source: &str) -> BTreeSet<String> {
        source
            .lines()
            .filter(|l| !l.starts_with(' ') && !l.starts_with('#') && l.contains('='))
            .map(|l| l.split('=').next().unwrap().trim().to_owned())
            .collect()
    }

    #[test]
    fn cles_identiques() {
        let fr = cles(FTL_FR);
        let mg = cles(FTL_MG);
        let manquantes_mg: Vec<_> = fr.difference(&mg).collect();
        let manquantes_fr: Vec<_> = mg.difference(&fr).collect();
        assert!(
            manquantes_mg.is_empty(),
            "clés absentes du malgache : {manquantes_mg:?}"
        );
        assert!(
            manquantes_fr.is_empty(),
            "clés absentes du français : {manquantes_fr:?}"
        );
    }

    #[test]
    fn catalogues_valides_et_traduits() {
        let fr = Tr::new(Langue::Fr);
        let mg = Tr::new(Langue::Mg);
        assert_eq!(fr.t("nav-familles"), "Familles");
        assert_ne!(mg.t("nav-familles"), "nav-familles");
        assert_eq!(fr.t1("familles-compte", "n", 3), "3 familles");
    }

    #[test]
    fn enums_traduits() {
        for tr in [Tr::new(Langue::Fr), Tr::new(Langue::Mg)] {
            for r in RoleFamille::TOUS {
                assert!(!tr.role_famille(r).starts_with("role-"));
            }
            for r in RoleUtilisateur::TOUS {
                assert!(!tr.role_utilisateur(r).starts_with("role-"));
            }
            for s in StatutPersonne::TOUS {
                assert!(!tr.statut(s).starts_with("statut-"));
            }
        }
    }

    #[test]
    fn accept_language() {
        assert_eq!(Langue::depuis_accept_language("mg-MG,fr;q=0.8"), Langue::Mg);
        assert_eq!(Langue::depuis_accept_language("en-US,fr;q=0.5"), Langue::Fr);
        assert_eq!(Langue::depuis_accept_language(""), Langue::Fr);
    }
}
