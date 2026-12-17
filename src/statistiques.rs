//! Statistiques de la paroisse, sur le modèle du rapport annuel :
//! chrétiens et foyers par Faritra, comparaison sur trois ans, sacrements
//! reçus dans l'année et organisations chrétiennes.
//!
//! Les chiffres de l'année en cours sont calculés à partir du recensement.
//! Ceux des années passées viennent du bilan enregistré pour l'année (photo
//! de fin d'année ou chiffres recopiés des rapports papier) ; à défaut, les
//! sacrements sont recomptés d'après les dates du registre.

use std::collections::HashMap;

use askama::Template;
use axum::Form;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use chrono::{Datelike, NaiveDate};
use serde::Deserialize;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::AppState;
use crate::audit::tracer;
use crate::auth::Utilisateur;
use crate::erreur::{AppError, Resultat};
use crate::web::{Ctx, aujourd_hui, html};

/// Chrétiens catholiques et foyers (état actuel du recensement).
pub const POPULATION: &[&str] = &[
    "baptises",
    "non_baptises",
    "pratiquants",
    "non_pratiquants",
    "pratique_inconnue",
    "familles",
    "familles_mariees",
    "familles_seul",
    "familles_union_libre",
];

/// Sacrements reçus dans l'année.
pub const SACREMENTS: &[&str] = &[
    "bapteme_0_1",
    "bapteme_1_7",
    "bapteme_7_plus",
    "bapteme_age_inconnu",
    "katekomena",
    "premiere_confession",
    "premiere_communion",
    "confirmation",
    "mariage_catholiques",
    "mariage_mixte",
    "mariage_disparite",
];

/// Mouvements de l'année (entrées, sorties, foyers), d'après les dates.
pub const MOUVEMENTS: &[&str] = &[
    "entrees_naissance",
    "entrees_arrivee",
    "entrees_mariage",
    "sorties_deces",
    "sorties_depart",
    "nouveaux_foyers",
    "demenagements",
];

/// Lignes affichées seulement quand elles ne sont pas vides.
const FACULTATIFS: &[&str] = &["pratique_inconnue", "bapteme_age_inconnu"];

type Chiffres = HashMap<String, i64>;

fn lire(ligne: &sqlx::postgres::PgRow, codes: &[&str]) -> Resultat<Chiffres> {
    codes
        .iter()
        .map(|c| Ok((c.to_string(), ligne.try_get::<i64, _>(*c)?)))
        .collect()
}

/// Base d'un pourcentage : les chrétiens pour les personnes, les foyers pour les foyers.
fn base(code: &str, c: &dyn Fn(&str) -> Option<i64>) -> Option<i64> {
    if code.starts_with("familles") {
        c("familles")
    } else {
        Some(c("baptises")? + c("non_baptises")?)
    }
}

/// Pourcentage à la française : 92,44%.
pub fn pourcent(n: i64, total: i64) -> String {
    if total <= 0 {
        return "—".into();
    }
    format!("{:.2}%", n as f64 * 100.0 / total as f64).replace('.', ",")
}

/// Entrées moins sorties.
pub fn solde(x: &HashMap<String, Option<i64>>) -> i64 {
    let v = |k: &str| x.get(k).copied().flatten().unwrap_or(0);
    v("entrees_naissance") + v("entrees_arrivee") + v("entrees_mariage")
        - v("sorties_deces")
        - v("sorties_depart")
}

fn nombre(v: Option<i64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_else(|| "—".into())
}

// ------------------------------------------------------------- Calculs

/// Chrétiens catholiques (personnes actives d'une famille recensée) et foyers,
/// par Faritra. Un foyer est « vita mariazy » si le chef ou le conjoint a reçu
/// le mariage ; sinon « tokatrano imaso » s'il y a un conjoint, « tokantena » sinon.
pub async fn population_par_faritra(pool: &PgPool) -> Resultat<Vec<(String, Chiffres)>> {
    let lignes = sqlx::query(
        "WITH chretiens AS (
           SELECT a.quartier_id, p.pratiquant,
                  EXISTS (SELECT 1 FROM sacrement_recu s
                           WHERE s.personne_id = p.id AND s.sacrement_code = 'bapteme') AS baptise
           FROM personne p
           JOIN appartenance_famille af ON af.personne_id = p.id AND af.fin IS NULL
           JOIN famille_apv fa ON fa.famille_id = af.famille_id AND fa.fin IS NULL
           JOIN apv a ON a.id = fa.apv_id
           WHERE p.statut = 'actif' AND est_catholique(p.confession)
         ), foyers AS (
           SELECT a.quartier_id,
                  EXISTS (SELECT 1 FROM appartenance_famille m
                            JOIN sacrement_recu s ON s.personne_id = m.personne_id
                           WHERE m.famille_id = f.id AND m.fin IS NULL AND m.role IN ('chef', 'conjoint')
                             AND s.sacrement_code IN ('mariage', 'mariage_disparite')) AS marie,
                  EXISTS (SELECT 1 FROM appartenance_famille m JOIN personne c ON c.id = m.personne_id
                           WHERE m.famille_id = f.id AND m.fin IS NULL AND m.role = 'conjoint'
                             AND c.statut = 'actif') AS couple
           FROM famille f
           JOIN famille_apv fa ON fa.famille_id = f.id AND fa.fin IS NULL
           JOIN apv a ON a.id = fa.apv_id
           WHERE EXISTS (SELECT 1 FROM appartenance_famille m JOIN personne x ON x.id = m.personne_id
                          WHERE m.famille_id = f.id AND m.fin IS NULL AND x.statut = 'actif')
         )
         SELECT q.nom,
           (SELECT count(*) FROM chretiens c WHERE c.quartier_id = q.id AND c.baptise) AS baptises,
           (SELECT count(*) FROM chretiens c WHERE c.quartier_id = q.id AND NOT c.baptise) AS non_baptises,
           (SELECT count(*) FROM chretiens c WHERE c.quartier_id = q.id AND c.pratiquant) AS pratiquants,
           (SELECT count(*) FROM chretiens c WHERE c.quartier_id = q.id AND NOT c.pratiquant) AS non_pratiquants,
           (SELECT count(*) FROM chretiens c WHERE c.quartier_id = q.id AND c.pratiquant IS NULL) AS pratique_inconnue,
           (SELECT count(*) FROM foyers f WHERE f.quartier_id = q.id) AS familles,
           (SELECT count(*) FROM foyers f WHERE f.quartier_id = q.id AND f.marie) AS familles_mariees,
           (SELECT count(*) FROM foyers f WHERE f.quartier_id = q.id AND NOT f.marie AND NOT f.couple) AS familles_seul,
           (SELECT count(*) FROM foyers f WHERE f.quartier_id = q.id AND NOT f.marie AND f.couple) AS familles_union_libre
         FROM quartier q
         ORDER BY q.numero NULLS LAST, q.nom",
    )
    .fetch_all(pool)
    .await?;
    lignes
        .iter()
        .map(|l| Ok((l.try_get::<String, _>("nom")?, lire(l, POPULATION)?)))
        .collect()
}

fn total(faritra: &[(String, Chiffres)]) -> Chiffres {
    let mut t = Chiffres::new();
    for (_, c) in faritra {
        for (k, v) in c {
            *t.entry(k.clone()).or_default() += v;
        }
    }
    for code in POPULATION {
        t.entry(code.to_string()).or_default();
    }
    t
}

/// Sacrements reçus dans l'année, d'après la date de réception. L'âge au
/// baptême sépare les tout-petits (moins d'un an), les enfants (1 à 7 ans) et
/// ceux qui ont l'âge de raison (« vory saina », 7 ans et plus). Un mariage
/// compte une fois par couple ; il est « mixte » quand l'un des époux n'est
/// pas catholique.
pub async fn sacrements_annee(pool: &PgPool, annee: i32) -> Resultat<Chiffres> {
    let ligne = sqlx::query(
        "WITH s AS (
           SELECT s.sacrement_code AS code, s.date_reception AS d, p.date_naissance AS n,
                  p.id AS personne_id, p.confession,
                  CASE WHEN af.role IN ('chef', 'conjoint') THEN af.famille_id END AS foyer
           FROM sacrement_recu s JOIN personne p ON p.id = s.personne_id
           LEFT JOIN appartenance_famille af ON af.personne_id = p.id AND af.fin IS NULL
           WHERE s.date_reception >= make_date($1, 1, 1) AND s.date_reception < make_date($1 + 1, 1, 1)
         ), mariages AS (
           SELECT DISTINCT ON (m.code, coalesce(m.foyer, m.personne_id)) m.code,
                  (NOT est_catholique(m.confession) OR EXISTS (
                     SELECT 1 FROM appartenance_famille af2 JOIN personne p2 ON p2.id = af2.personne_id
                      WHERE af2.famille_id = m.foyer AND af2.fin IS NULL
                        AND af2.role IN ('chef', 'conjoint') AND NOT est_catholique(p2.confession))) AS mixte
           FROM s m WHERE m.code IN ('mariage', 'mariage_disparite')
         )
         SELECT
           count(*) FILTER (WHERE code = 'bapteme' AND n IS NOT NULL AND d < n + interval '1 year') AS bapteme_0_1,
           count(*) FILTER (WHERE code = 'bapteme' AND n IS NOT NULL AND d >= n + interval '1 year'
                                  AND d < n + interval '7 years') AS bapteme_1_7,
           count(*) FILTER (WHERE code = 'bapteme' AND n IS NOT NULL AND d >= n + interval '7 years') AS bapteme_7_plus,
           count(*) FILTER (WHERE code = 'bapteme' AND n IS NULL) AS bapteme_age_inconnu,
           count(*) FILTER (WHERE code = 'katekomena') AS katekomena,
           count(*) FILTER (WHERE code = 'premiere_confession') AS premiere_confession,
           count(*) FILTER (WHERE code = 'premiere_communion') AS premiere_communion,
           count(*) FILTER (WHERE code = 'confirmation') AS confirmation,
           (SELECT count(*) FROM mariages WHERE code = 'mariage' AND NOT mixte) AS mariage_catholiques,
           (SELECT count(*) FROM mariages WHERE code = 'mariage' AND mixte) AS mariage_mixte,
           (SELECT count(*) FROM mariages WHERE code = 'mariage_disparite') AS mariage_disparite
         FROM s",
    )
    .bind(annee)
    .fetch_one(pool)
    .await?;
    lire(&ligne, SACREMENTS)
}

/// Mouvements des chrétiens catholiques dans l'année : entrées (naissance,
/// arrivée, mariage, d'après le motif et la date d'entrée), sorties (décès,
/// départ ; sans date, l'année de la saisie), nouveaux foyers (foyer rattaché
/// dans l'année dont le chef vient d'une autre famille de la paroisse ou est
/// entré après le recensement) et déménagements d'un APV à un autre.
pub async fn mouvements_annee(pool: &PgPool, annee: i32) -> Resultat<Chiffres> {
    let ligne = sqlx::query(
        "WITH bornes AS (SELECT make_date($1, 1, 1) AS d0, make_date($1 + 1, 1, 1) AS d1)
         SELECT
           (SELECT count(*) FROM personne p, bornes b WHERE est_catholique(p.confession)
              AND p.motif_entree = 'naissance' AND p.date_entree >= b.d0 AND p.date_entree < b.d1) AS entrees_naissance,
           (SELECT count(*) FROM personne p, bornes b WHERE est_catholique(p.confession)
              AND p.motif_entree = 'arrivee' AND p.date_entree >= b.d0 AND p.date_entree < b.d1) AS entrees_arrivee,
           (SELECT count(*) FROM personne p, bornes b WHERE est_catholique(p.confession)
              AND p.motif_entree = 'mariage' AND p.date_entree >= b.d0 AND p.date_entree < b.d1) AS entrees_mariage,
           (SELECT count(*) FROM personne p, bornes b WHERE est_catholique(p.confession) AND p.statut = 'decede'
              AND coalesce(p.date_deces, p.modifie_le::date) >= b.d0
              AND coalesce(p.date_deces, p.modifie_le::date) < b.d1) AS sorties_deces,
           (SELECT count(*) FROM personne p, bornes b WHERE est_catholique(p.confession) AND p.statut = 'parti'
              AND coalesce(p.date_depart, p.modifie_le::date) >= b.d0
              AND coalesce(p.date_depart, p.modifie_le::date) < b.d1) AS sorties_depart,
           (SELECT count(*) FROM famille f, bornes b
             WHERE f.fusionnee_dans IS NULL
               AND (SELECT min(debut) FROM famille_apv WHERE famille_id = f.id) >= b.d0
               AND (SELECT min(debut) FROM famille_apv WHERE famille_id = f.id) < b.d1
               AND EXISTS (
                 SELECT 1 FROM appartenance_famille c JOIN personne p ON p.id = c.personne_id
                  WHERE c.famille_id = f.id AND c.role = 'chef'
                    AND (p.motif_entree <> 'recensement'
                         OR EXISTS (SELECT 1 FROM appartenance_famille avant
                                     WHERE avant.personne_id = p.id AND avant.famille_id <> f.id)))) AS nouveaux_foyers,
           (SELECT count(*) FROM famille_apv fa, bornes b
             WHERE fa.debut >= b.d0 AND fa.debut < b.d1
               AND EXISTS (SELECT 1 FROM famille_apv x
                            WHERE x.famille_id = fa.famille_id AND x.debut < fa.debut)) AS demenagements",
    )
    .bind(annee)
    .fetch_one(pool)
    .await?;
    lire(&ligne, MOUVEMENTS)
}

/// Chiffres enregistrés pour une année.
async fn bilan(pool: &PgPool, annee: i32) -> Resultat<Chiffres> {
    let lignes = sqlx::query_as::<_, (String, i32)>(
        "SELECT indicateur, valeur FROM bilan_annuel WHERE annee = $1",
    )
    .bind(annee)
    .fetch_all(pool)
    .await?;
    Ok(lignes.into_iter().map(|(k, v)| (k, v as i64)).collect())
}

/// Chiffres d'une année pour la comparaison : calculés pour l'année en
/// cours ; enregistrés pour une année passée (sacrements recomptés à défaut).
async fn chiffres_annee(
    pool: &PgPool,
    annee: i32,
    courante: i32,
    population: &Chiffres,
) -> Resultat<HashMap<String, Option<i64>>> {
    let calcules = sacrements_annee(pool, annee).await?;
    let mut c: HashMap<String, Option<i64>> = mouvements_annee(pool, annee)
        .await?
        .into_iter()
        .map(|(k, v)| (k, Some(v)))
        .collect();
    if annee == courante {
        for code in POPULATION {
            c.insert(code.to_string(), population.get(*code).copied());
        }
        for code in SACREMENTS {
            c.insert(code.to_string(), calcules.get(*code).copied());
        }
    } else {
        let enregistres = bilan(pool, annee).await?;
        for code in POPULATION {
            c.insert(code.to_string(), enregistres.get(*code).copied());
        }
        for code in SACREMENTS {
            c.insert(
                code.to_string(),
                enregistres.get(*code).or(calcules.get(*code)).copied(),
            );
        }
    }
    Ok(c)
}

// ------------------------------------------------------ Organisations

#[derive(sqlx::FromRow)]
struct OrgBrute {
    id: Uuid,
    categorie: String,
    nom: String,
    active: bool,
    membres: i64,
}

async fn organisations(pool: &PgPool) -> Resultat<Vec<OrgBrute>> {
    Ok(sqlx::query_as::<_, OrgBrute>(
        "SELECT o.id, c.nom AS categorie, o.nom, o.active,
                (SELECT count(*) FROM adhesion_organisation ad
                   JOIN personne p ON p.id = ad.personne_id AND p.statut = 'actif'
                  WHERE ad.organisation_id = o.id AND ad.fin IS NULL) AS membres
         FROM organisation o JOIN categorie_organisation c ON c.id = o.categorie_id
         ORDER BY c.ordre, c.nom, o.nom",
    )
    .fetch_all(pool)
    .await?)
}

/// Membres et taux de participation enregistrés, par (organisation, année).
async fn organisations_annees(
    pool: &PgPool,
    annees: &[i32],
) -> Resultat<HashMap<(Uuid, i32), (Option<i32>, Option<i16>)>> {
    let lignes = sqlx::query_as::<_, (Uuid, i32, Option<i32>, Option<i16>)>(
        "SELECT organisation_id, annee, membres, fahavitrihana FROM organisation_annee
         WHERE annee = ANY($1)",
    )
    .bind(annees)
    .fetch_all(pool)
    .await?;
    Ok(lignes
        .into_iter()
        .map(|(o, a, m, f)| ((o, a), (m, f)))
        .collect())
}

/// Membres de chaque organisation au 31 décembre d'une année passée,
/// d'après l'historique des inscriptions ; rien pour une année antérieure à
/// la première inscription saisie dans l'application.
async fn membres_fin_annee(pool: &PgPool, annee: i32) -> Resultat<Option<HashMap<Uuid, i64>>> {
    let suivi: bool = sqlx::query_scalar(
        "SELECT coalesce(min(cree_le)::date <= make_date($1, 12, 31), false) FROM adhesion_organisation",
    )
    .bind(annee)
    .fetch_one(pool)
    .await?;
    if !suivi {
        return Ok(None);
    }
    let lignes = sqlx::query_as::<_, (Uuid, i64)>(
        "SELECT o.id, count(ad.id) FILTER (
                  WHERE coalesce(ad.depuis, ad.cree_le::date) <= make_date($1, 12, 31)
                    AND (ad.fin IS NULL OR ad.fin > make_date($1, 12, 31)))
         FROM organisation o LEFT JOIN adhesion_organisation ad ON ad.organisation_id = o.id
         GROUP BY o.id",
    )
    .bind(annee)
    .fetch_all(pool)
    .await?;
    Ok(Some(lignes.into_iter().collect()))
}

pub struct LigneOrg {
    pub numero: String,
    pub nom: String,
    pub valeurs: Vec<String>,
    pub fahavitrihana: String,
}

pub struct BlocOrg {
    pub categorie: String,
    pub lignes: Vec<LigneOrg>,
}

// --------------------------------------------------------------- Page

pub struct LigneFaritra {
    pub cle: String,
    pub valeurs: Vec<i64>,
    pub total: i64,
}

pub struct LigneComparaison {
    pub cle: String,
    /// (nombre, pourcentage) par année.
    pub valeurs: Vec<(String, String)>,
}

pub struct LigneSacrement {
    pub cle: String,
    pub valeurs: Vec<String>,
}

#[derive(Template)]
#[template(path = "statistiques.html")]
struct PageStatistiques {
    ctx: Ctx,
    annee: i32,
    annees: Vec<i32>,
    choix_annees: Vec<i32>,
    faritra: Vec<String>,
    lignes_faritra: Vec<LigneFaritra>,
    comparaison: Vec<LigneComparaison>,
    sacrements: Vec<LigneSacrement>,
    mouvements: Vec<LigneSacrement>,
    organisations: Vec<BlocOrg>,
    peut_saisir: bool,
    resume: crate::resume::Resume,
    date_calcul: String,
    eglise: String,
}

#[derive(Deserialize)]
pub struct ParamAnnee {
    #[serde(default)]
    annee: String,
}

fn annee_choisie(p: &ParamAnnee, courante: i32) -> i32 {
    p.annee
        .trim()
        .parse()
        .ok()
        .filter(|a| (2000..=courante).contains(a))
        .unwrap_or(courante)
}

pub async fn page(
    State(etat): State<AppState>,
    u: Utilisateur,
    Query(p): Query<ParamAnnee>,
) -> Resultat<Response> {
    u.exiger(u.peut_voir_statistiques())?;
    let pool = &etat.pool;
    let courante = aujourd_hui().year();
    let annee = annee_choisie(&p, courante);
    let annees = vec![annee - 2, annee - 1, annee];

    let par_faritra = population_par_faritra(pool).await?;
    let totaux = total(&par_faritra);
    let visible = |code: &str, valeurs: Vec<Option<i64>>| {
        !FACULTATIFS.contains(&code) || valeurs.iter().any(|v| v.unwrap_or(0) > 0)
    };

    let lignes_faritra = POPULATION
        .iter()
        .filter(|c| visible(c, vec![totaux.get(**c).copied()]))
        .map(|c| LigneFaritra {
            cle: format!("stat-{c}"),
            valeurs: par_faritra.iter().map(|(_, v)| v[*c]).collect(),
            total: totaux[*c],
        })
        .collect();

    let mut par_annee = vec![];
    for a in &annees {
        par_annee.push(chiffres_annee(pool, *a, courante, &totaux).await?);
    }
    let comparaison = POPULATION
        .iter()
        .filter(|c| visible(c, par_annee.iter().map(|x| x[**c]).collect()))
        .map(|c| LigneComparaison {
            cle: format!("stat-{c}"),
            valeurs: par_annee
                .iter()
                .map(|x| {
                    let v = x[*c];
                    let pc = match (v, base(c, &|k| x[k])) {
                        (Some(v), Some(b)) => pourcent(v, b),
                        _ => "—".into(),
                    };
                    (nombre(v), pc)
                })
                .collect(),
        })
        .collect();
    let mut mouvements: Vec<LigneSacrement> = MOUVEMENTS
        .iter()
        .map(|c| LigneSacrement {
            cle: format!("stat-{c}"),
            valeurs: par_annee.iter().map(|x| nombre(x[*c])).collect(),
        })
        .collect();
    mouvements.insert(
        5,
        LigneSacrement {
            cle: "stat-solde".into(),
            valeurs: par_annee
                .iter()
                .map(|x| format!("{:+}", solde(x)))
                .collect(),
        },
    );
    let sacrements = SACREMENTS
        .iter()
        .filter(|c| visible(c, par_annee.iter().map(|x| x[**c]).collect()))
        .map(|c| LigneSacrement {
            cle: format!("stat-{c}"),
            valeurs: par_annee.iter().map(|x| nombre(x[*c])).collect(),
        })
        .collect();

    let orgs = organisations(pool).await?;
    let enregistres = organisations_annees(pool, &annees).await?;
    let mut historiques = HashMap::new();
    for a in &annees {
        if *a != courante {
            historiques.insert(*a, membres_fin_annee(pool, *a).await?);
        }
    }
    let mut blocs: Vec<BlocOrg> = vec![];
    let mut pour_resume = vec![];
    for o in orgs {
        let valeurs: Vec<Option<i64>> = annees
            .iter()
            .map(|a| {
                if *a == courante {
                    Some(o.membres)
                } else {
                    enregistres
                        .get(&(o.id, *a))
                        .and_then(|e| e.0)
                        .map(i64::from)
                        .or_else(|| historiques.get(a)?.as_ref()?.get(&o.id).copied())
                }
            })
            .collect();
        if !o.active && valeurs.iter().all(|v| v.unwrap_or(0) == 0) {
            continue;
        }
        let fahavitrihana = enregistres
            .get(&(o.id, annee))
            .and_then(|e| e.1)
            .map(|t| format!("{t}%"))
            .unwrap_or_else(|| "—".into());
        if blocs.last().is_none_or(|b| b.categorie != o.categorie) {
            blocs.push(BlocOrg {
                categorie: o.categorie.clone(),
                lignes: vec![],
            });
        }
        pour_resume.push(crate::resume::Organisation {
            nom: o.nom.clone(),
            membres: valeurs.clone(),
        });
        let bloc = blocs.last_mut().expect("bloc ajouté");
        bloc.lignes.push(LigneOrg {
            numero: format!("{:02}", bloc.lignes.len() + 1),
            nom: o.nom,
            valeurs: valeurs.into_iter().map(nombre).collect(),
            fahavitrihana,
        });
    }

    let date_calcul = aujourd_hui().format("%d/%m/%Y").to_string();
    let resume = crate::resume::resumer(
        &u.tr(),
        &annees,
        &par_annee,
        &pour_resume,
        (annee == courante).then_some(date_calcul.as_str()),
    );
    html(PageStatistiques {
        ctx: Ctx::new(&u, "statistiques"),
        resume,
        annee,
        annees,
        choix_annees: (2020..=courante).rev().collect(),
        faritra: par_faritra.into_iter().map(|(n, _)| n).collect(),
        lignes_faritra,
        comparaison,
        sacrements,
        mouvements,
        organisations: blocs,
        peut_saisir: u.peut_saisir_bilan(),
        date_calcul,
        eglise: sqlx::query_scalar("SELECT nom FROM eglise ORDER BY nom LIMIT 1")
            .fetch_optional(pool)
            .await?
            .unwrap_or_default(),
    })
}

// ------------------------------------------------- Saisie du bilan

pub struct ChampBilan {
    pub code: String,
    pub cle: String,
    /// Valeur enregistrée (champ du formulaire).
    pub valeur: String,
    /// Valeur calculée par l'application (année en cours, ou sacrements).
    pub calcule: String,
}

pub struct ChampOrg {
    pub id: Uuid,
    pub categorie: String,
    pub nom: String,
    pub membres: String,
    pub calcule: String,
    pub fahavitrihana: String,
}

#[derive(Template)]
#[template(path = "statistiques_bilan.html")]
struct PageBilan {
    ctx: Ctx,
    annee: i32,
    courante: bool,
    auto: bool,
    population: Vec<ChampBilan>,
    sacrements: Vec<ChampBilan>,
    organisations: Vec<ChampOrg>,
}

pub async fn page_bilan(
    State(etat): State<AppState>,
    u: Utilisateur,
    Query(p): Query<ParamAnnee>,
) -> Resultat<Response> {
    u.exiger(u.peut_saisir_bilan())?;
    let pool = &etat.pool;
    let courante = aujourd_hui().year();
    let annee = annee_choisie(&p, courante);
    let enregistres = bilan(pool, annee).await?;
    let population = if annee == courante {
        total(&population_par_faritra(pool).await?)
    } else {
        Chiffres::new()
    };
    let sacrements = sacrements_annee(pool, annee).await?;
    let champ = |c: &&str, calcules: &Chiffres| ChampBilan {
        code: c.to_string(),
        cle: format!("stat-{c}"),
        valeur: enregistres
            .get(*c)
            .map(|v| v.to_string())
            .unwrap_or_default(),
        calcule: calcules.get(*c).map(|v| v.to_string()).unwrap_or_default(),
    };
    let org_enregistrees = organisations_annees(pool, &[annee]).await?;
    let organisations = organisations(pool)
        .await?
        .into_iter()
        .filter(|o| o.active || org_enregistrees.contains_key(&(o.id, annee)))
        .map(|o| {
            let e = org_enregistrees.get(&(o.id, annee));
            ChampOrg {
                id: o.id,
                categorie: o.categorie,
                nom: o.nom,
                membres: e
                    .and_then(|e| e.0)
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
                calcule: if annee == courante {
                    o.membres.to_string()
                } else {
                    String::new()
                },
                fahavitrihana: e
                    .and_then(|e| e.1)
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
            }
        })
        .collect();
    html(PageBilan {
        ctx: Ctx::new(&u, "statistiques"),
        annee,
        courante: annee == courante,
        auto: bilan_auto_actif(pool).await?,
        population: POPULATION.iter().map(|c| champ(c, &population)).collect(),
        sacrements: SACREMENTS.iter().map(|c| champ(c, &sacrements)).collect(),
        organisations,
    })
}

fn entier(v: Option<&String>, max: i64) -> Resultat<Option<i64>> {
    match v.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(s) => s
            .parse::<i64>()
            .ok()
            .filter(|n| (0..=max).contains(n))
            .map(Some)
            .ok_or_else(|| AppError::Invalide(format!("nombre invalide : {s}"))),
    }
}

/// Enregistre le bilan d'une année. Pour l'année en cours, les chiffres
/// calculés par l'application sont enregistrés (photo de l'année) avec les
/// taux de participation saisis ; pour une année passée, les chiffres saisis.
pub async fn enregistrer_bilan(
    State(etat): State<AppState>,
    u: Utilisateur,
    Form(form): Form<HashMap<String, String>>,
) -> Resultat<Response> {
    u.exiger(u.peut_saisir_bilan())?;
    let pool = &etat.pool;
    let courante = aujourd_hui().year();
    let annee: i32 = form
        .get("annee")
        .and_then(|a| a.trim().parse().ok())
        .filter(|a| (2000..=courante).contains(a))
        .ok_or_else(|| AppError::Invalide("année".into()))?;

    let mut valeurs: Vec<(String, Option<i64>)> = vec![];
    let mut orgs: Vec<(Uuid, Option<i64>, Option<i64>)> = vec![];
    let ids = sqlx::query_scalar::<_, Uuid>("SELECT id FROM organisation")
        .fetch_all(pool)
        .await?;
    if annee == courante {
        let (calcules, membres) = photo(pool, annee).await?;
        valeurs = calcules;
        for id in ids {
            let taux = entier(form.get(&format!("taux_{id}")), 100)?;
            orgs.push((id, membres.get(&id).copied(), taux));
        }
    } else {
        for c in POPULATION.iter().chain(SACREMENTS) {
            valeurs.push((
                c.to_string(),
                entier(form.get(&format!("ind_{c}")), 1_000_000)?,
            ));
        }
        for id in ids {
            let membres = entier(form.get(&format!("mbr_{id}")), 1_000_000)?;
            let taux = entier(form.get(&format!("taux_{id}")), 100)?;
            orgs.push((id, membres, taux));
        }
    }
    stocker(pool, Some(u.id), annee, &valeurs, &orgs).await?;
    Ok(Redirect::to(&format!("/statistiques?annee={annee}")).into_response())
}

/// Chiffres calculés à enregistrer pour une année : population et foyers
/// (état du jour), sacrements de l'année, membres actuels des organisations.
async fn photo(
    pool: &PgPool,
    annee: i32,
) -> Resultat<(Vec<(String, Option<i64>)>, HashMap<Uuid, i64>)> {
    let population = total(&population_par_faritra(pool).await?);
    let sacrements = sacrements_annee(pool, annee).await?;
    let mut valeurs = vec![];
    for c in POPULATION {
        valeurs.push((c.to_string(), population.get(*c).copied()));
    }
    for c in SACREMENTS {
        valeurs.push((c.to_string(), sacrements.get(*c).copied()));
    }
    let membres = organisations(pool)
        .await?
        .into_iter()
        .map(|o| (o.id, o.membres))
        .collect();
    Ok((valeurs, membres))
}

/// Enregistre le bilan d'une année (une valeur absente efface la valeur enregistrée).
async fn stocker(
    pool: &PgPool,
    utilisateur: Option<Uuid>,
    annee: i32,
    valeurs: &[(String, Option<i64>)],
    orgs: &[(Uuid, Option<i64>, Option<i64>)],
) -> Resultat<()> {
    let mut tx = pool.begin().await?;
    for (code, v) in valeurs {
        match v {
            Some(v) => {
                sqlx::query(
                    "INSERT INTO bilan_annuel (annee, indicateur, valeur) VALUES ($1, $2, $3)
                     ON CONFLICT (annee, indicateur) DO UPDATE SET valeur = EXCLUDED.valeur",
                )
                .bind(annee)
                .bind(code)
                .bind(*v as i32)
                .execute(&mut *tx)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM bilan_annuel WHERE annee = $1 AND indicateur = $2")
                    .bind(annee)
                    .bind(code)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }
    for (id, membres, taux) in orgs {
        if membres.is_none() && taux.is_none() {
            sqlx::query("DELETE FROM organisation_annee WHERE organisation_id = $1 AND annee = $2")
                .bind(id)
                .bind(annee)
                .execute(&mut *tx)
                .await?;
        } else {
            sqlx::query(
                "INSERT INTO organisation_annee (organisation_id, annee, membres, fahavitrihana)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (organisation_id, annee)
                 DO UPDATE SET membres = EXCLUDED.membres, fahavitrihana = EXCLUDED.fahavitrihana",
            )
            .bind(id)
            .bind(annee)
            .bind(membres.map(|m| m as i32))
            .bind(taux.map(|t| t as i16))
            .execute(&mut *tx)
            .await?;
        }
    }
    tracer(
        &mut *tx,
        utilisateur,
        if utilisateur.is_some() {
            "modification"
        } else {
            "enregistrement_automatique"
        },
        "bilan_annuel",
        None,
        Some(serde_json::json!({ "annee": annee })),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

// ------------------------------------- Enregistrement automatique au 31 décembre

const PARAM_AUTO: &str = "bilan_auto";
const PARAM_AUTO_FAIT: &str = "bilan_auto_annee";

async fn parametre(pool: &PgPool, cle: &str) -> Resultat<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT valeur FROM parametre WHERE cle = $1")
            .bind(cle)
            .fetch_optional(pool)
            .await?,
    )
}

async fn fixer_parametre(pool: &PgPool, cle: &str, valeur: &str) -> Resultat<()> {
    sqlx::query(
        "INSERT INTO parametre (cle, valeur) VALUES ($1, $2)
         ON CONFLICT (cle) DO UPDATE SET valeur = EXCLUDED.valeur",
    )
    .bind(cle)
    .bind(valeur)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn bilan_auto_actif(pool: &PgPool) -> Resultat<bool> {
    Ok(parametre(pool, PARAM_AUTO).await?.as_deref() == Some("oui"))
}

/// Si l'option est active, enregistre les chiffres de l'année le 31 décembre
/// (ou en janvier pour l'année écoulée, si le serveur était arrêté ce jour-là),
/// une seule fois par année. Les taux de participation déjà saisis sont gardés.
/// Renvoie l'année enregistrée.
pub async fn bilan_auto_si_besoin(pool: &PgPool, jour: NaiveDate) -> Resultat<Option<i32>> {
    if !bilan_auto_actif(pool).await? {
        return Ok(None);
    }
    let annee = if jour.month() == 12 && jour.day() == 31 {
        jour.year()
    } else if jour.month() == 1 {
        jour.year() - 1
    } else {
        return Ok(None);
    };
    if parametre(pool, PARAM_AUTO_FAIT).await?.as_deref() == Some(annee.to_string().as_str()) {
        return Ok(None);
    }
    let (valeurs, membres) = photo(pool, annee).await?;
    let taux = organisations_annees(pool, &[annee]).await?;
    let orgs: Vec<(Uuid, Option<i64>, Option<i64>)> = membres
        .into_iter()
        .map(|(id, m)| {
            let t = taux.get(&(id, annee)).and_then(|e| e.1).map(i64::from);
            (id, Some(m), t)
        })
        .collect();
    stocker(pool, None, annee, &valeurs, &orgs).await?;
    fixer_parametre(pool, PARAM_AUTO_FAIT, &annee.to_string()).await?;
    tracing::info!(annee, "chiffres de l'année enregistrés automatiquement");
    Ok(Some(annee))
}

/// Tâche de fond du serveur : vérifie chaque heure s'il faut enregistrer.
pub async fn tache_bilan_auto(pool: PgPool) {
    let mut minuterie = tokio::time::interval(std::time::Duration::from_secs(3600));
    loop {
        minuterie.tick().await;
        if let Err(e) = bilan_auto_si_besoin(&pool, aujourd_hui()).await {
            tracing::error!(erreur = %e, "enregistrement automatique des chiffres de l'année");
        }
    }
}

#[derive(Deserialize)]
pub struct FormBilanAuto {
    #[serde(default)]
    actif: String,
}

pub async fn changer_bilan_auto(
    State(etat): State<AppState>,
    u: Utilisateur,
    Form(f): Form<FormBilanAuto>,
) -> Resultat<Response> {
    u.exiger(u.peut_saisir_bilan())?;
    let actif = !f.actif.is_empty();
    fixer_parametre(&etat.pool, PARAM_AUTO, if actif { "oui" } else { "non" }).await?;
    tracer(
        &etat.pool,
        Some(u.id),
        "modification",
        "parametre",
        None,
        Some(serde_json::json!({ PARAM_AUTO: actif })),
    )
    .await?;
    Ok(Redirect::to("/statistiques/bilan").into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pourcentages() {
        assert_eq!(pourcent(7155, 7740), "92,44%");
        assert_eq!(pourcent(1980, 1980), "100,00%");
        assert_eq!(pourcent(3, 0), "—");
    }
}
