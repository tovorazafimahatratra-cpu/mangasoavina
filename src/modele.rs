//! Types du domaine partagés par les modules.

use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Deserialize)]
#[sqlx(type_name = "sexe")]
pub enum Sexe {
    M,
    F,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Deserialize)]
#[sqlx(type_name = "statut_personne", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum StatutPersonne {
    Actif,
    Decede,
    Parti,
    Inconnu,
}

impl StatutPersonne {
    pub const TOUS: &'static [StatutPersonne] = &[
        StatutPersonne::Actif,
        StatutPersonne::Decede,
        StatutPersonne::Parti,
        StatutPersonne::Inconnu,
    ];
    pub fn code(&self) -> &'static str {
        match self {
            StatutPersonne::Actif => "actif",
            StatutPersonne::Decede => "decede",
            StatutPersonne::Parti => "parti",
            StatutPersonne::Inconnu => "inconnu",
        }
    }
    /// Une personne décédée ou partie n'occupe plus son rôle dans la famille.
    pub fn occupe_son_role(self) -> bool {
        matches!(self, StatutPersonne::Actif | StatutPersonne::Inconnu)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Deserialize)]
#[sqlx(type_name = "role_famille", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum RoleFamille {
    Chef,
    Conjoint,
    Enfant,
    AutreParent,
    ACharge,
}

impl RoleFamille {
    pub const TOUS: &'static [RoleFamille] = &[
        RoleFamille::Chef,
        RoleFamille::Conjoint,
        RoleFamille::Enfant,
        RoleFamille::AutreParent,
        RoleFamille::ACharge,
    ];
    pub fn code(&self) -> &'static str {
        match self {
            RoleFamille::Chef => "chef",
            RoleFamille::Conjoint => "conjoint",
            RoleFamille::Enfant => "enfant",
            RoleFamille::AutreParent => "autre_parent",
            RoleFamille::ACharge => "a_charge",
        }
    }
    /// Rôle tenu par une seule personne à la fois dans une famille.
    pub fn unique(self) -> bool {
        matches!(self, RoleFamille::Chef | RoleFamille::Conjoint)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Deserialize)]
#[sqlx(type_name = "role_utilisateur", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum RoleUtilisateur {
    Admin,
    Pretre,
    Secretariat,
    RespQuartier,
    RespApv,
}

impl RoleUtilisateur {
    pub const TOUS: &'static [RoleUtilisateur] = &[
        RoleUtilisateur::Admin,
        RoleUtilisateur::Pretre,
        RoleUtilisateur::Secretariat,
        RoleUtilisateur::RespQuartier,
        RoleUtilisateur::RespApv,
    ];
    pub fn code(&self) -> &'static str {
        match self {
            RoleUtilisateur::Admin => "admin",
            RoleUtilisateur::Pretre => "pretre",
            RoleUtilisateur::Secretariat => "secretariat",
            RoleUtilisateur::RespQuartier => "resp_quartier",
            RoleUtilisateur::RespApv => "resp_apv",
        }
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Quartier {
    pub id: Uuid,
    pub nom: String,
}

/// APV avec le nom de son quartier, pour les listes déroulantes.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ApvAvecQuartier {
    pub id: Uuid,
    pub nom: String,
    pub quartier_id: Uuid,
    pub quartier_nom: String,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Personne {
    pub id: Uuid,
    pub nom: String,
    pub prenoms: Option<String>,
    pub sexe: Sexe,
    pub date_naissance: Option<NaiveDate>,
    pub confession: String,
    pub statut: StatutPersonne,
    pub date_deces: Option<NaiveDate>,
    pub date_depart: Option<NaiveDate>,
    pub telephone: Option<String>,
    pub profession: Option<String>,
    pub pratiquant: Option<bool>,
    pub motif_entree: String,
    pub date_entree: Option<NaiveDate>,
    pub modifie_le: DateTime<Utc>,
    pub version: i32,
}

impl Personne {
    pub fn nom_complet(&self) -> String {
        match &self.prenoms {
            Some(p) if !p.is_empty() => format!("{} {}", self.nom, p),
            _ => self.nom.clone(),
        }
    }

    /// Âge en années révolues à la date donnée.
    pub fn age_le(&self, jour: NaiveDate) -> Option<i32> {
        self.date_naissance
            .and_then(|n| jour.years_since(n).map(|a| a as i32))
    }

    pub fn age(&self) -> Option<i32> {
        self.age_le(Utc::now().date_naive())
    }
}
