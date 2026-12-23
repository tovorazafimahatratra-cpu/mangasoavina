//! Familles (foyers) : liste et recherche, fiche, création, modification,
//! déménagement historisé et vérification lors du recensement.

use askama::Template;
use axum::Form;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};
use chrono::NaiveDate;
use serde::Deserialize;
use uuid::Uuid;

use crate::AppState;
use crate::audit::tracer;
use crate::auth::Utilisateur;
use crate::erreur::{AppError, Resultat};
use crate::modele::{ApvAvecQuartier, RoleFamille, Sexe, StatutPersonne};
use crate::perimetre::{apvs_visibles, verifier_apv, verifier_famille};
use crate::web::{Ctx, aujourd_hui, date, est_htmx, html, texte, uuid, uuid_opt, valeur_date};

const LIMITE_LISTE: i64 = 200;

// --------------------------------------------------------------------- Liste

#[derive(Deserialize, Default)]
pub struct Filtre {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub apv: String,
    /// `1` : seulement les familles pas encore vérifiées cette année.
    #[serde(default)]
    pub a_verifier: String,
}

impl Filtre {
    pub fn a_verifier(&self) -> bool {
        !self.a_verifier.trim().is_empty()
    }
}

#[derive(sqlx::FromRow)]
pub struct LigneFamille {
    pub id: Uuid,
    pub nom_usuel: String,
    pub repere_adresse: Option<String>,
    pub verifiee_le: Option<NaiveDate>,
    pub apv_nom: String,
    pub quartier_nom: String,
    pub chef: Option<String>,
    pub membres: i64,
    pub apv_numero: Option<i32>,
    pub numero: i32,
}

impl LigneFamille {
    pub fn code(&self) -> Option<String> {
        crate::identification::code_famille(self.apv_numero, self.numero)
    }
}

#[derive(Template)]
#[template(path = "familles/liste.html")]
struct PageListe {
    ctx: Ctx,
    filtre: Filtre,
    apvs: Vec<ApvAvecQuartier>,
    familles: Vec<LigneFamille>,
    limite_atteinte: bool,
}

#[derive(Template)]
#[template(path = "familles/resultats.html")]
struct FragmentResultats {
    ctx: Ctx,
    familles: Vec<LigneFamille>,
    limite_atteinte: bool,
}

/// Échappe les jokers de LIKE dans une saisie de recherche.
fn motif_like(q: &str) -> String {
    let echappe = q
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{echappe}%")
}

pub async fn liste(
    State(etat): State<AppState>,
    u: Utilisateur,
    entetes: HeaderMap,
    Query(filtre): Query<Filtre>,
) -> Resultat<Response> {
    let recherche = texte(&filtre.q).map(|q| motif_like(&q));
    let code = crate::identification::numero_du_code(&filtre.q);
    let apv = uuid_opt(&filtre.apv)?;
    let familles = sqlx::query_as::<_, LigneFamille>(
        "SELECT f.id, f.nom_usuel, f.repere_adresse, f.verifiee_le,
                a.nom AS apv_nom, q.nom AS quartier_nom, a.numero AS apv_numero, fa.numero,
                (SELECT p.nom || coalesce(' ' || p.prenoms, '')
                   FROM appartenance_famille af JOIN personne p ON p.id = af.personne_id
                  WHERE af.famille_id = f.id AND af.fin IS NULL AND af.role = 'chef'
                  ORDER BY p.statut IN ('decede', 'parti'), af.debut LIMIT 1) AS chef,
                (SELECT count(*)
                   FROM appartenance_famille af JOIN personne p ON p.id = af.personne_id
                  WHERE af.famille_id = f.id AND af.fin IS NULL AND p.statut = 'actif') AS membres
         FROM famille f
         JOIN famille_apv fa ON fa.famille_id = f.id AND fa.fin IS NULL
         JOIN apv a ON a.id = fa.apv_id
         JOIN quartier q ON q.id = a.quartier_id
         WHERE ($1::uuid IS NULL OR a.quartier_id = $1) AND ($2::uuid IS NULL OR a.id = $2)
           AND ($3::uuid IS NULL OR a.id = $3)
           AND ($4::text IS NULL
                OR (a.numero = $6 AND fa.numero = $7)
                OR f_unaccent(lower(f.nom_usuel)) LIKE f_unaccent(lower($4))
                OR EXISTS (SELECT 1 FROM appartenance_famille af JOIN personne p ON p.id = af.personne_id
                            WHERE af.famille_id = f.id AND af.fin IS NULL
                              AND f_unaccent(lower(p.nom || ' ' || coalesce(p.prenoms, '')))
                                  LIKE f_unaccent(lower($4))))
           AND (NOT $8 OR f.verifiee_le IS NULL OR f.verifiee_le < date_trunc('year', current_date))
         ORDER BY f.nom_usuel, f.id
         LIMIT $5",
    )
    .bind(u.quartier_id)
    .bind(u.apv_id)
    .bind(apv)
    .bind(recherche)
    .bind(LIMITE_LISTE + 1)
    .bind(code.map(|c| c.0))
    .bind(code.map(|c| c.1))
    .bind(filtre.a_verifier())
    .fetch_all(&etat.pool)
    .await?;
    let mut familles = familles;
    let limite_atteinte = familles.len() as i64 > LIMITE_LISTE;
    familles.truncate(LIMITE_LISTE as usize);

    let ctx = Ctx::new(&u, "familles");
    if est_htmx(&entetes) {
        return html(FragmentResultats {
            ctx,
            familles,
            limite_atteinte,
        });
    }
    let apvs = apvs_visibles(&etat.pool, &u).await?;
    html(PageListe {
        ctx,
        filtre,
        apvs,
        familles,
        limite_atteinte,
    })
}

// --------------------------------------------------------------------- Fiche

#[derive(sqlx::FromRow)]
pub struct Famille {
    pub id: Uuid,
    pub nom_usuel: String,
    pub repere_adresse: Option<String>,
    pub telephone: Option<String>,
    pub verifiee_le: Option<NaiveDate>,
    pub version: i32,
    pub apv_id: Uuid,
    pub apv_nom: String,
    pub quartier_nom: String,
    pub quartier_numero: Option<i32>,
    pub apv_numero: Option<i32>,
    /// Numéro d'ordre de la famille dans son APV.
    pub numero: i32,
    pub eglise_nom: String,
}

impl Famille {
    /// Numéro d'identification imprimé avec le QR code, ex. `201-001`.
    /// Absent tant que l'APV n'a pas de numéro.
    pub fn code(&self) -> Option<String> {
        crate::identification::code_famille(self.apv_numero, self.numero)
    }

    /// « Faritra 2 · Ambohimanarina » (sans répéter le numéro déjà dans le nom).
    pub fn faritra(&self) -> String {
        crate::identification::libelle("Faritra", self.quartier_numero, &self.quartier_nom)
    }

    /// « APV 201 · Masindahy Jozefa ».
    pub fn apv(&self) -> String {
        crate::identification::libelle("APV", self.apv_numero, &self.apv_nom)
    }
}

pub async fn charger_famille(etat: &AppState, id: Uuid) -> Resultat<Famille> {
    sqlx::query_as::<_, Famille>(
        "SELECT f.id, f.nom_usuel, f.repere_adresse, f.telephone, f.verifiee_le, f.version,
                a.id AS apv_id, a.nom AS apv_nom, q.nom AS quartier_nom,
                q.numero AS quartier_numero, a.numero AS apv_numero, fa.numero, e.nom AS eglise_nom
         FROM famille f
         JOIN famille_apv fa ON fa.famille_id = f.id AND fa.fin IS NULL
         JOIN apv a ON a.id = fa.apv_id
         JOIN quartier q ON q.id = a.quartier_id
         JOIN eglise e ON e.id = q.eglise_id
         WHERE f.id = $1",
    )
    .bind(id)
    .fetch_optional(&etat.pool)
    .await?
    .ok_or(AppError::Introuvable)
}

#[derive(sqlx::FromRow)]
pub struct Membre {
    pub personne_id: Uuid,
    pub nom: String,
    pub prenoms: Option<String>,
    pub sexe: Sexe,
    pub date_naissance: Option<NaiveDate>,
    pub statut: StatutPersonne,
    pub role: RoleFamille,
    pub debut: NaiveDate,
    pub fin: Option<NaiveDate>,
    /// Libellés des sacrements reçus, dans l'ordre liturgique.
    pub sacrements_fr: Vec<String>,
    pub sacrements_mg: Vec<String>,
    /// Organisations chrétiennes auxquelles la personne est inscrite.
    pub organisations: Vec<String>,
}

impl Membre {
    pub fn age(&self) -> Option<i32> {
        self.date_naissance
            .and_then(|n| aujourd_hui().years_since(n).map(|a| a as i32))
    }
    pub fn sacrements(&self, tr: &crate::i18n::Tr) -> String {
        match tr.langue {
            crate::i18n::Langue::Fr => self.sacrements_fr.join(", "),
            crate::i18n::Langue::Mg => self.sacrements_mg.join(", "),
        }
    }
}

/// Membres d'une famille (actuels puis anciens), avec leurs sacrements.
pub async fn membres_famille(pool: &sqlx::PgPool, id: Uuid) -> Resultat<Vec<Membre>> {
    Ok(sqlx::query_as::<_, Membre>(
        "SELECT p.id AS personne_id, p.nom, p.prenoms, p.sexe, p.date_naissance, p.statut,
                af.role, af.debut, af.fin,
                coalesce(array_agg(s.libelle_fr ORDER BY s.ordre) FILTER (WHERE s.code IS NOT NULL), '{}') AS sacrements_fr,
                coalesce(array_agg(s.libelle_mg ORDER BY s.ordre) FILTER (WHERE s.code IS NOT NULL), '{}') AS sacrements_mg,
                array(SELECT o.nom FROM adhesion_organisation ad JOIN organisation o ON o.id = ad.organisation_id
                      WHERE ad.personne_id = p.id AND ad.fin IS NULL ORDER BY o.nom) AS organisations
         FROM appartenance_famille af
         JOIN personne p ON p.id = af.personne_id
         LEFT JOIN sacrement_recu sr ON sr.personne_id = p.id
         LEFT JOIN sacrement s ON s.code = sr.sacrement_code
         WHERE af.famille_id = $1
         GROUP BY p.id, af.role, af.debut, af.fin
         ORDER BY af.fin NULLS FIRST,
                  array_position(ARRAY['chef','conjoint','enfant','autre_parent','a_charge']::role_famille[], af.role),
                  p.date_naissance NULLS LAST, p.nom",
    )
    .bind(id)
    .fetch_all(pool)
    .await?)
}

/// Rôles uniques (chef, conjoint) déjà tenus dans une famille par un membre
/// actuel, ni décédé ni parti. `sauf` : personne à ignorer.
pub async fn roles_occupes(
    ex: impl sqlx::PgExecutor<'_>,
    famille_id: Uuid,
    sauf: Option<Uuid>,
) -> Resultat<Vec<RoleFamille>> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT af.role
           FROM appartenance_famille af JOIN personne p ON p.id = af.personne_id
          WHERE af.famille_id = $1 AND af.fin IS NULL AND af.role IN ('chef', 'conjoint')
            AND p.statut NOT IN ('decede', 'parti')
            AND ($2::uuid IS NULL OR p.id <> $2)",
    )
    .bind(famille_id)
    .bind(sauf)
    .fetch_all(ex)
    .await?)
}

/// Rôles encore proposables dans une famille.
pub fn roles_libres(occupes: &[RoleFamille]) -> Vec<RoleFamille> {
    RoleFamille::TOUS
        .iter()
        .copied()
        .filter(|r| !occupes.contains(r))
        .collect()
}

/// Vérifie, juste avant l'écriture, que la personne peut tenir ce rôle. La
/// famille reste verrouillée jusqu'à la fin de la transaction : deux
/// saisies simultanées ne peuvent pas créer deux chefs ou deux conjoints.
pub async fn role_disponible(
    tx: &mut sqlx::PgConnection,
    famille_id: Uuid,
    role: RoleFamille,
    sauf: Option<Uuid>,
) -> Resultat<bool> {
    if !role.unique() {
        return Ok(true);
    }
    sqlx::query("SELECT 1 FROM famille WHERE id = $1 FOR UPDATE")
        .bind(famille_id)
        .execute(&mut *tx)
        .await?;
    Ok(!roles_occupes(&mut *tx, famille_id, sauf)
        .await?
        .contains(&role))
}

/// Message affiché quand un rôle unique est déjà tenu.
pub fn erreur_role_pris(tr: &crate::i18n::Tr, role: RoleFamille) -> String {
    tr.t(match role {
        RoleFamille::Chef => "erreur-chef-existant",
        _ => "erreur-conjoint-existant",
    })
}

#[derive(sqlx::FromRow)]
pub struct HistoriqueApv {
    pub apv_nom: String,
    pub quartier_nom: String,
    pub debut: NaiveDate,
    pub fin: Option<NaiveDate>,
}

#[derive(Template)]
#[template(path = "familles/fiche.html")]
struct PageFiche {
    ctx: Ctx,
    famille: Famille,
    membres: Vec<Membre>,
    anciens: Vec<Membre>,
    historique: Vec<HistoriqueApv>,
    apvs: Vec<ApvAvecQuartier>,
    aujourd_hui: String,
    /// QR code d'identification de la famille (SVG).
    qr: Option<String>,
}

pub async fn fiche(
    State(etat): State<AppState>,
    u: Utilisateur,
    entetes: HeaderMap,
    Path(id): Path<Uuid>,
) -> Resultat<Response> {
    // Ancien lien d'une famille fusionnée dans une autre.
    if let Some(cible) = crate::doublons::fusionnee_dans(&etat.pool, id).await? {
        return Ok(Redirect::to(&format!("/familles/{cible}")).into_response());
    }
    verifier_famille(&etat.pool, &u, id).await?;
    let famille = charger_famille(&etat, id).await?;
    let qr = if u.peut_voir_carte_famille() {
        crate::identification::qr_famille(&etat, &entetes, &famille)?
    } else {
        None
    };
    let tous = membres_famille(&etat.pool, id).await?;
    let (membres, anciens): (Vec<_>, Vec<_>) = tous.into_iter().partition(|m| m.fin.is_none());
    let historique = sqlx::query_as::<_, HistoriqueApv>(
        "SELECT a.nom AS apv_nom, q.nom AS quartier_nom, fa.debut, fa.fin
         FROM famille_apv fa JOIN apv a ON a.id = fa.apv_id JOIN quartier q ON q.id = a.quartier_id
         WHERE fa.famille_id = $1 ORDER BY fa.debut DESC",
    )
    .bind(id)
    .fetch_all(&etat.pool)
    .await?;
    let apvs = apvs_visibles(&etat.pool, &u).await?;
    tracer(
        &etat.pool,
        Some(u.id),
        "consultation",
        "famille",
        Some(id),
        None,
    )
    .await?;
    html(PageFiche {
        ctx: Ctx::new(&u, "familles"),
        famille,
        membres,
        anciens,
        historique,
        apvs,
        aujourd_hui: valeur_date(&Some(aujourd_hui())),
        qr,
    })
}

// ---------------------------------------------------- Création, modification

#[derive(Deserialize, Default)]
pub struct FormFamille {
    #[serde(default)]
    pub nom_usuel: String,
    #[serde(default)]
    pub apv_id: String,
    #[serde(default)]
    pub repere_adresse: String,
    #[serde(default)]
    pub telephone: String,
    #[serde(default)]
    pub version: i32,
    /// Coché quand l'utilisateur confirme qu'il ne s'agit pas d'une famille
    /// déjà enregistrée (administrateur et secrétariat seulement).
    #[serde(default)]
    pub confirmer_famille: String,
}

#[derive(Template)]
#[template(path = "familles/formulaire.html")]
struct PageFormulaire {
    ctx: Ctx,
    /// `None` pour une création.
    famille_id: Option<Uuid>,
    form: FormFamille,
    apvs: Vec<ApvAvecQuartier>,
    erreurs: Vec<String>,
    semblables: Vec<crate::doublons::FamilleSemblable>,
}

/// L'ancienne saisie libre renvoie vers le questionnaire guidé.
pub async fn nouvelle(u: Utilisateur, Query(filtre): Query<Filtre>) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    let cible = match uuid_opt(&filtre.apv)? {
        Some(apv) => format!("/recensement/nouveau?apv={apv}"),
        None => "/recensement/nouveau".into(),
    };
    Ok(Redirect::to(&cible).into_response())
}

pub async fn creer(
    State(etat): State<AppState>,
    u: Utilisateur,
    Form(form): Form<FormFamille>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    let tr = u.tr();
    let mut erreurs = vec![];
    let nom = texte(&form.nom_usuel);
    if nom.is_none() {
        erreurs.push(tr.t("erreur-nom-famille-requis"));
    }
    let apv_id = uuid_opt(&form.apv_id)?;
    if apv_id.is_none() {
        erreurs.push(tr.t("erreur-apv-requis"));
    }
    if !erreurs.is_empty() {
        let apvs = apvs_visibles(&etat.pool, &u).await?;
        return html(PageFormulaire {
            ctx: Ctx::new(&u, "familles"),
            famille_id: None,
            form,
            apvs,
            erreurs,
            semblables: vec![],
        });
    }
    let (nom, apv_id) = (nom.unwrap(), apv_id.unwrap());
    verifier_apv(&etat.pool, &u, apv_id).await?;
    let semblables = crate::doublons::controler_creation(
        &etat.pool,
        &u,
        &crate::doublons::NouvelleFamille {
            apv: apv_id,
            nom_usuel: &nom,
            chef: None,
            telephones: texte(&form.telephone).into_iter().collect(),
        },
        !form.confirmer_famille.is_empty(),
    )
    .await?;
    if !semblables.is_empty() {
        let apvs = apvs_visibles(&etat.pool, &u).await?;
        return html(PageFormulaire {
            ctx: Ctx::new(&u, "familles"),
            famille_id: None,
            form,
            apvs,
            erreurs: vec![],
            semblables,
        });
    }
    let doublon_confirme = !form.confirmer_famille.is_empty() && u.peut_gerer_doublons_famille();

    let id = Uuid::now_v7();
    let mut tx = etat.pool.begin().await?;
    sqlx::query(
        "INSERT INTO famille (id, nom_usuel, repere_adresse, telephone) VALUES ($1, $2, $3, $4)",
    )
    .bind(id)
    .bind(&nom)
    .bind(texte(&form.repere_adresse))
    .bind(texte(&form.telephone))
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO famille_apv (famille_id, apv_id, debut) VALUES ($1, $2, current_date)",
    )
    .bind(id)
    .bind(apv_id)
    .execute(&mut *tx)
    .await?;
    tracer(
        &mut *tx,
        Some(u.id),
        "creation",
        "famille",
        Some(id),
        Some(serde_json::json!({ "nom_usuel": nom, "apv_id": apv_id, "doublon_confirme": doublon_confirme })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/familles/{id}")).into_response())
}

pub async fn modifier(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_famille(&etat.pool, &u, id).await?;
    let f = charger_famille(&etat, id).await?;
    let form = FormFamille {
        nom_usuel: f.nom_usuel,
        apv_id: f.apv_id.to_string(),
        repere_adresse: f.repere_adresse.unwrap_or_default(),
        telephone: f.telephone.unwrap_or_default(),
        version: f.version,
        confirmer_famille: String::new(),
    };
    html(PageFormulaire {
        ctx: Ctx::new(&u, "familles"),
        famille_id: Some(id),
        form,
        apvs: vec![],
        erreurs: vec![],
        semblables: vec![],
    })
}

pub async fn enregistrer(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(form): Form<FormFamille>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_famille(&etat.pool, &u, id).await?;
    let Some(nom) = texte(&form.nom_usuel) else {
        let erreurs = vec![u.tr().t("erreur-nom-famille-requis")];
        return html(PageFormulaire {
            ctx: Ctx::new(&u, "familles"),
            famille_id: Some(id),
            form,
            apvs: vec![],
            erreurs,
            semblables: vec![],
        });
    };
    let mut tx = etat.pool.begin().await?;
    let n = sqlx::query(
        "UPDATE famille SET nom_usuel = $2, repere_adresse = $3, telephone = $4,
                modifie_le = now(), version = version + 1
         WHERE id = $1 AND version = $5",
    )
    .bind(id)
    .bind(&nom)
    .bind(texte(&form.repere_adresse))
    .bind(texte(&form.telephone))
    .bind(form.version)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(AppError::Conflit);
    }
    tracer(
        &mut *tx,
        Some(u.id),
        "modification",
        "famille",
        Some(id),
        Some(serde_json::json!({ "nom_usuel": nom })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/familles/{id}")).into_response())
}

/// Marque la famille comme vérifiée aujourd'hui (passage du recensement).
pub async fn verifier(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_famille(&etat.pool, &u, id).await?;
    let mut tx = etat.pool.begin().await?;
    sqlx::query("UPDATE famille SET verifiee_le = current_date, modifie_le = now(), version = version + 1 WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tracer(
        &mut *tx,
        Some(u.id),
        "verification",
        "famille",
        Some(id),
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/familles/{id}")).into_response())
}

#[derive(Deserialize)]
pub struct FormDemenagement {
    apv_id: String,
    date: String,
}

/// Change l'APV de la famille en fermant le rattachement courant : les
/// statistiques passées restent justes.
pub async fn demenager(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(f): Form<FormDemenagement>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_famille(&etat.pool, &u, id).await?;
    let apv_id = uuid(&f.apv_id)?;
    verifier_apv(&etat.pool, &u, apv_id).await?;
    let jour = date(&f.date)
        .map_err(|_| AppError::Invalide("date".into()))?
        .unwrap_or_else(aujourd_hui);

    let mut tx = etat.pool.begin().await?;
    let (apv_courant, debut): (Uuid, NaiveDate) = sqlx::query_as(
        "SELECT apv_id, debut FROM famille_apv WHERE famille_id = $1 AND fin IS NULL FOR UPDATE",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if apv_courant == apv_id {
        return Ok(Redirect::to(&format!("/familles/{id}")).into_response());
    }
    if jour < debut {
        return Err(AppError::Invalide(
            "date de déménagement antérieure au rattachement courant".into(),
        ));
    }
    if jour == debut {
        // Même jour : correction d'une erreur de saisie plutôt qu'un déménagement.
        sqlx::query("UPDATE famille_apv SET apv_id = $2 WHERE famille_id = $1 AND fin IS NULL")
            .bind(id)
            .bind(apv_id)
            .execute(&mut *tx)
            .await?;
    } else {
        sqlx::query("UPDATE famille_apv SET fin = $2 WHERE famille_id = $1 AND fin IS NULL")
            .bind(id)
            .bind(jour)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO famille_apv (famille_id, apv_id, debut) VALUES ($1, $2, $3)")
            .bind(id)
            .bind(apv_id)
            .bind(jour)
            .execute(&mut *tx)
            .await?;
    }
    tracer(
        &mut *tx,
        Some(u.id),
        "demenagement",
        "famille",
        Some(id),
        Some(serde_json::json!({ "de": apv_courant, "vers": apv_id, "date": jour })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/familles/{id}")).into_response())
}

#[cfg(test)]
mod tests {
    #[test]
    fn motif_like_echappe() {
        assert_eq!(super::motif_like("a%b_c"), "%a\\%b\\_c%");
    }
}
