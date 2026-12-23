//! Doublons de familles : familles semblables signalées avant d'en créer
//! une nouvelle, page des doublons possibles et fusion de deux familles
//! saisies deux fois.
//!
//! Deux familles se ressemblent quand elles ont un nom proche dans le même
//! APV, le même numéro de téléphone (famille, chef ou conjoint), ou le même
//! chef / conjoint (même nom et même date de naissance, ou mêmes prénoms
//! sans date). Seuls l'administrateur et le secrétariat peuvent passer outre
//! l'avertissement et fusionner deux familles.

use std::collections::{HashMap, HashSet};

use askama::Template;
use axum::Form;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use chrono::NaiveDate;
use serde::Deserialize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::AppState;
use crate::audit::tracer;
use crate::auth::Utilisateur;
use crate::erreur::{AppError, Resultat};
use crate::familles::{
    Famille, Membre, charger_famille, erreur_role_pris, membres_famille, roles_libres,
    roles_occupes,
};
use crate::i18n::Tr;
use crate::modele::{RoleFamille, StatutPersonne};
use crate::personnes::role_famille;
use crate::web::{Ctx, html, uuid};

/// Ressemblance de deux noms (trigrammes, sans accents ni casse) à partir
/// de laquelle deux familles du même APV sont signalées.
const SEUIL_NOM: f32 = 0.5;
/// Même seuil pour le nom complet du chef ou du conjoint, plus strict.
const SEUIL_PERSONNE: f32 = 0.6;

// ------------------------------------------- Familles semblables (création)

/// Famille déjà enregistrée qui ressemble à celle qu'on s'apprête à créer.
#[derive(sqlx::FromRow)]
pub struct FamilleSemblable {
    pub id: Uuid,
    pub nom_usuel: String,
    pub apv_nom: String,
    pub apv_numero: Option<i32>,
    pub numero: i32,
    pub chef: Option<String>,
    pub membres: i64,
    pub meme_nom: bool,
    pub meme_telephone: bool,
    pub meme_personne: bool,
    /// Dans le périmètre de l'utilisateur : sa fiche peut être ouverte.
    pub visible: bool,
}

impl FamilleSemblable {
    pub fn code(&self) -> Option<String> {
        crate::identification::code_famille(self.apv_numero, self.numero)
    }

    /// Pourquoi la famille est signalée : « même nom dans l'APV, même téléphone ».
    pub fn raisons(&self, tr: &Tr) -> String {
        let mut r = vec![];
        if self.meme_personne {
            r.push(tr.t("doublon-raison-personne"));
        }
        if self.meme_telephone {
            r.push(tr.t("doublon-raison-telephone"));
        }
        if self.meme_nom {
            r.push(tr.t("doublon-raison-nom"));
        }
        r.join(", ")
    }
}

/// Famille en cours de création.
pub struct NouvelleFamille<'a> {
    pub apv: Uuid,
    pub nom_usuel: &'a str,
    /// Chef de famille : nom, prénoms, date de naissance.
    pub chef: Option<(&'a str, Option<&'a str>, Option<NaiveDate>)>,
    pub telephones: Vec<String>,
}

/// Familles qui ressemblent à une famille sur le point d'être créée.
/// La recherche couvre toute la paroisse (un foyer saisi dans le mauvais
/// APV est aussi un doublon) ; le nom proche ne compte que dans le même APV.
pub async fn familles_semblables(
    pool: &PgPool,
    u: &Utilisateur,
    f: &NouvelleFamille<'_>,
) -> Resultat<Vec<FamilleSemblable>> {
    let (chef_nom, chef_prenoms, chef_naissance) = match f.chef {
        Some((n, p, d)) => (Some(n), p, d),
        None => (None, None, None),
    };
    Ok(sqlx::query_as::<_, FamilleSemblable>(
        "WITH tel AS (
           SELECT DISTINCT telephone_cle(t) AS k FROM unnest($8::text[]) t
            WHERE telephone_cle(t) IS NOT NULL),
         resp AS (
           SELECT af.famille_id, p.nom, p.prenoms, p.date_naissance, p.telephone
             FROM appartenance_famille af JOIN personne p ON p.id = af.personne_id
            WHERE af.fin IS NULL AND af.role IN ('chef', 'conjoint')),
         c AS (
           SELECT f.id, f.nom_usuel, a.nom AS apv_nom, a.numero AS apv_numero, fa.numero,
                  (SELECT p.nom || coalesce(' ' || p.prenoms, '')
                     FROM appartenance_famille af JOIN personne p ON p.id = af.personne_id
                    WHERE af.famille_id = f.id AND af.fin IS NULL AND af.role = 'chef'
                    ORDER BY p.statut IN ('decede', 'parti'), af.debut LIMIT 1) AS chef,
                  (SELECT count(*)
                     FROM appartenance_famille af JOIN personne p ON p.id = af.personne_id
                    WHERE af.famille_id = f.id AND af.fin IS NULL AND p.statut = 'actif') AS membres,
                  (fa.apv_id = $3 AND (
                     similarity(f_unaccent(lower(f.nom_usuel)), f_unaccent(lower($4))) >= $9
                     OR ($5::text IS NOT NULL AND EXISTS (
                       SELECT 1 FROM resp r WHERE r.famille_id = f.id
                          AND similarity(f_unaccent(lower(r.nom || ' ' || coalesce(r.prenoms, ''))),
                                         f_unaccent(lower($5 || ' ' || coalesce($6, '')))) >= $10)))) AS meme_nom,
                  (EXISTS (SELECT 1 FROM tel WHERE tel.k = telephone_cle(f.telephone))
                   OR EXISTS (SELECT 1 FROM resp r JOIN tel ON tel.k = telephone_cle(r.telephone)
                               WHERE r.famille_id = f.id)) AS meme_telephone,
                  ($5::text IS NOT NULL AND EXISTS (
                     SELECT 1 FROM resp r WHERE r.famille_id = f.id
                        AND f_unaccent(lower(r.nom)) = f_unaccent(lower($5))
                        AND (($7::date IS NOT NULL AND r.date_naissance = $7)
                             OR ($7::date IS NULL
                                 AND f_unaccent(lower(coalesce(r.prenoms, ''))) = f_unaccent(lower(coalesce($6, ''))))))) AS meme_personne,
                  (($1::uuid IS NULL OR a.quartier_id = $1) AND ($2::uuid IS NULL OR a.id = $2)) AS visible
             FROM famille f
             JOIN famille_apv fa ON fa.famille_id = f.id AND fa.fin IS NULL
             JOIN apv a ON a.id = fa.apv_id
            WHERE f.fusionnee_dans IS NULL)
         SELECT * FROM c
          WHERE meme_nom OR meme_telephone OR meme_personne
          ORDER BY meme_personne DESC, meme_telephone DESC, nom_usuel
          LIMIT 5",
    )
    .bind(u.quartier_id)
    .bind(u.apv_id)
    .bind(f.apv)
    .bind(f.nom_usuel)
    .bind(chef_nom)
    .bind(chef_prenoms)
    .bind(chef_naissance)
    .bind(&f.telephones)
    .bind(SEUIL_NOM)
    .bind(SEUIL_PERSONNE)
    .fetch_all(pool)
    .await?)
}

/// Contrôle avant la création d'une famille : renvoie les familles
/// semblables à afficher, ou rien si la création peut se faire (aucune
/// famille semblable, ou avertissement confirmé par un compte autorisé).
pub async fn controler_creation(
    pool: &PgPool,
    u: &Utilisateur,
    f: &NouvelleFamille<'_>,
    confirme: bool,
) -> Resultat<Vec<FamilleSemblable>> {
    if confirme && u.peut_gerer_doublons_famille() {
        return Ok(vec![]);
    }
    familles_semblables(pool, u, f).await
}

/// Famille dans laquelle une famille a été fusionnée (en suivant les
/// fusions successives), pour que ses anciens liens et sa carte QR mènent
/// à la famille conservée.
pub async fn fusionnee_dans(pool: &PgPool, id: Uuid) -> Resultat<Option<Uuid>> {
    let mut courante = id;
    let mut cible = None;
    for _ in 0..10 {
        let suivante: Option<Option<Uuid>> =
            sqlx::query_scalar("SELECT fusionnee_dans FROM famille WHERE id = $1")
                .bind(courante)
                .fetch_optional(pool)
                .await?;
        match suivante.flatten() {
            Some(s) => {
                cible = Some(s);
                courante = s;
            }
            None => break,
        }
    }
    Ok(cible)
}

// ------------------------------------------------ Page des doublons possibles

#[derive(sqlx::FromRow)]
pub struct Paire {
    pub a_id: Uuid,
    pub a_nom: String,
    pub a_apv: String,
    pub a_apv_numero: Option<i32>,
    pub a_numero: i32,
    pub a_chef: Option<String>,
    pub a_membres: i64,
    pub b_id: Uuid,
    pub b_nom: String,
    pub b_apv: String,
    pub b_apv_numero: Option<i32>,
    pub b_numero: i32,
    pub b_chef: Option<String>,
    pub b_membres: i64,
    pub raisons: Vec<String>,
}

impl Paire {
    pub fn a_code(&self) -> Option<String> {
        crate::identification::code_famille(self.a_apv_numero, self.a_numero)
    }
    pub fn b_code(&self) -> Option<String> {
        crate::identification::code_famille(self.b_apv_numero, self.b_numero)
    }
    pub fn libelle_raisons(&self, tr: &Tr) -> String {
        ["personne", "telephone", "nom"]
            .iter()
            .filter(|r| self.raisons.iter().any(|x| x == *r))
            .map(|r| tr.t(&format!("doublon-raison-{r}")))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

const LIMITE_PAIRES: i64 = 200;

/// Paires de familles actives qui se ressemblent, hors paires déjà
/// déclarées distinctes.
pub async fn paires(pool: &PgPool) -> Resultat<Vec<Paire>> {
    Ok(sqlx::query_as::<_, Paire>(
        "WITH f AS (
           SELECT f.id, f.nom_usuel, f_unaccent(lower(f.nom_usuel)) AS n, fa.apv_id,
                  a.nom AS apv_nom, a.numero AS apv_numero, fa.numero
             FROM famille f
             JOIN famille_apv fa ON fa.famille_id = f.id AND fa.fin IS NULL
             JOIN apv a ON a.id = fa.apv_id
            WHERE f.fusionnee_dans IS NULL),
         resp AS (
           SELECT af.famille_id, f_unaccent(lower(p.nom)) AS nom,
                  f_unaccent(lower(coalesce(p.prenoms, ''))) AS prenoms, p.date_naissance AS dn,
                  telephone_cle(p.telephone) AS tel
             FROM appartenance_famille af JOIN personne p ON p.id = af.personne_id
            WHERE af.fin IS NULL AND af.role IN ('chef', 'conjoint')),
         tel AS (
           SELECT f.id, telephone_cle(f.telephone) AS k FROM famille f WHERE telephone_cle(f.telephone) IS NOT NULL
           UNION SELECT famille_id, tel FROM resp WHERE tel IS NOT NULL),
         candidates AS (
           SELECT x.id AS a, y.id AS b, 'nom' AS raison
             FROM f x JOIN f y ON y.apv_id = x.apv_id AND x.id < y.id
            WHERE similarity(x.n, y.n) >= $1
           UNION
           SELECT least(t1.id, t2.id), greatest(t1.id, t2.id), 'telephone'
             FROM tel t1 JOIN tel t2 ON t2.k = t1.k AND t1.id < t2.id
           UNION
           SELECT least(r1.famille_id, r2.famille_id), greatest(r1.famille_id, r2.famille_id), 'personne'
             FROM resp r1 JOIN resp r2 ON r2.nom = r1.nom AND r1.famille_id < r2.famille_id
            WHERE (r1.dn IS NOT NULL AND r1.dn = r2.dn)
               OR ((r1.dn IS NULL OR r2.dn IS NULL) AND r1.prenoms <> '' AND r1.prenoms = r2.prenoms)),
         p AS (
           SELECT c.a, c.b, array_agg(DISTINCT c.raison) AS raisons
             FROM candidates c
            WHERE NOT EXISTS (SELECT 1 FROM famille_pas_doublon d WHERE d.famille_a = c.a AND d.famille_b = c.b)
            GROUP BY c.a, c.b)
         SELECT p.raisons,
                fa.id AS a_id, fa.nom_usuel AS a_nom, fa.apv_nom AS a_apv, fa.apv_numero AS a_apv_numero, fa.numero AS a_numero,
                fb.id AS b_id, fb.nom_usuel AS b_nom, fb.apv_nom AS b_apv, fb.apv_numero AS b_apv_numero, fb.numero AS b_numero,
                (SELECT pe.nom || coalesce(' ' || pe.prenoms, '') FROM appartenance_famille af JOIN personne pe ON pe.id = af.personne_id
                  WHERE af.famille_id = fa.id AND af.fin IS NULL AND af.role = 'chef' ORDER BY pe.statut IN ('decede', 'parti'), af.debut LIMIT 1) AS a_chef,
                (SELECT pe.nom || coalesce(' ' || pe.prenoms, '') FROM appartenance_famille af JOIN personne pe ON pe.id = af.personne_id
                  WHERE af.famille_id = fb.id AND af.fin IS NULL AND af.role = 'chef' ORDER BY pe.statut IN ('decede', 'parti'), af.debut LIMIT 1) AS b_chef,
                (SELECT count(*) FROM appartenance_famille af JOIN personne pe ON pe.id = af.personne_id
                  WHERE af.famille_id = fa.id AND af.fin IS NULL AND pe.statut = 'actif') AS a_membres,
                (SELECT count(*) FROM appartenance_famille af JOIN personne pe ON pe.id = af.personne_id
                  WHERE af.famille_id = fb.id AND af.fin IS NULL AND pe.statut = 'actif') AS b_membres
           FROM p JOIN f fa ON fa.id = p.a JOIN f fb ON fb.id = p.b
          ORDER BY cardinality(p.raisons) DESC, fa.nom_usuel, fb.nom_usuel
          LIMIT $2",
    )
    .bind(SEUIL_NOM)
    .bind(LIMITE_PAIRES + 1)
    .fetch_all(pool)
    .await?)
}

#[derive(Template)]
#[template(path = "familles/doublons.html")]
struct PageDoublons {
    ctx: Ctx,
    paires: Vec<Paire>,
    limite_atteinte: bool,
}

pub async fn page(State(etat): State<AppState>, u: Utilisateur) -> Resultat<Response> {
    u.exiger(u.peut_gerer_doublons_famille())?;
    let mut paires = paires(&etat.pool).await?;
    let limite_atteinte = paires.len() as i64 > LIMITE_PAIRES;
    paires.truncate(LIMITE_PAIRES as usize);
    html(PageDoublons {
        ctx: Ctx::new(&u, "familles"),
        paires,
        limite_atteinte,
    })
}

#[derive(Deserialize)]
pub struct FormPaire {
    a: String,
    b: String,
}

/// « Ce ne sont pas des doublons » : la paire n'est plus proposée.
pub async fn ignorer(
    State(etat): State<AppState>,
    u: Utilisateur,
    Form(f): Form<FormPaire>,
) -> Resultat<Response> {
    u.exiger(u.peut_gerer_doublons_famille())?;
    let (a, b) = (uuid(&f.a)?, uuid(&f.b)?);
    if a == b {
        return Err(AppError::Invalide("familles identiques".into()));
    }
    let (a, b) = if a < b { (a, b) } else { (b, a) };
    let mut tx = etat.pool.begin().await?;
    sqlx::query(
        "INSERT INTO famille_pas_doublon (famille_a, famille_b, par)
         SELECT $1, $2, $3 WHERE $1::uuid < $2::uuid ON CONFLICT DO NOTHING",
    )
    .bind(a)
    .bind(b)
    .bind(u.id)
    .execute(&mut *tx)
    .await?;
    tracer(
        &mut *tx,
        Some(u.id),
        "pas_doublon",
        "famille",
        Some(a),
        Some(serde_json::json!({ "autre_famille": b })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/familles/doublons").into_response())
}

// ------------------------------------------------------------------- Fusion

#[derive(Deserialize)]
pub struct ParamsFusion {
    garder: String,
    retirer: String,
}

/// Membre de la famille retirée et ce qu'il devient.
pub struct LigneFusion {
    pub membre: Membre,
    /// Membre de la famille conservée qui est la même personne.
    pub meme_personne: Option<Uuid>,
    /// Rôle proposé s'il est ajouté à la famille conservée.
    pub role: RoleFamille,
}

impl LigneFusion {
    pub fn est_meme(&self, id: impl std::borrow::Borrow<Uuid>) -> bool {
        self.meme_personne == Some(*id.borrow())
    }
    pub fn a_role(&self, code: &str) -> bool {
        self.role.code() == code
    }
}

#[derive(Template)]
#[template(path = "familles/fusion.html")]
struct PageFusion {
    ctx: Ctx,
    garder: Famille,
    retirer: Famille,
    membres_garder: Vec<Membre>,
    lignes: Vec<LigneFusion>,
    roles: Vec<RoleFamille>,
    erreurs: Vec<String>,
}

/// Famille encore active (non fusionnée, avec un APV courant).
async fn famille_active(etat: &AppState, id: Uuid) -> Resultat<Famille> {
    if fusionnee_dans(&etat.pool, id).await?.is_some() {
        return Err(AppError::Invalide("famille déjà fusionnée".into()));
    }
    charger_famille(etat, id).await
}

async fn membres_courants(pool: &PgPool, id: Uuid) -> Resultat<Vec<Membre>> {
    Ok(membres_famille(pool, id)
        .await?
        .into_iter()
        .filter(|m| m.fin.is_none())
        .collect())
}

/// Pour chaque membre de la famille retirée, le membre de la famille
/// conservée qui semble être la même personne (même nom et même date de
/// naissance, ou mêmes prénoms sans date).
async fn correspondances(
    pool: &PgPool,
    retirer: Uuid,
    garder: Uuid,
) -> Resultat<HashMap<Uuid, Uuid>> {
    let lignes: Vec<(Uuid, Option<Uuid>)> = sqlx::query_as(
        "SELECT s.personne_id,
                (SELECT t.personne_id FROM appartenance_famille t JOIN personne pt ON pt.id = t.personne_id
                  WHERE t.famille_id = $2 AND t.fin IS NULL
                    AND f_unaccent(lower(pt.nom)) = f_unaccent(lower(ps.nom))
                    AND ((ps.date_naissance IS NOT NULL AND pt.date_naissance = ps.date_naissance)
                         OR ((ps.date_naissance IS NULL OR pt.date_naissance IS NULL)
                             AND f_unaccent(lower(coalesce(pt.prenoms, ''))) = f_unaccent(lower(coalesce(ps.prenoms, '')))))
                  ORDER BY t.debut LIMIT 1)
           FROM appartenance_famille s JOIN personne ps ON ps.id = s.personne_id
          WHERE s.famille_id = $1 AND s.fin IS NULL",
    )
    .bind(retirer)
    .bind(garder)
    .fetch_all(pool)
    .await?;
    Ok(lignes
        .into_iter()
        .filter_map(|(s, t)| t.map(|t| (s, t)))
        .collect())
}

/// Rôle proposé à un membre ajouté : le sien, sauf si la famille conservée
/// a déjà un chef (ou un conjoint) ; il devient alors « autre parent ».
fn role_propose(role: RoleFamille, membres_garder: &[Membre]) -> RoleFamille {
    let occupe = membres_garder
        .iter()
        .any(|m| m.role == role && m.statut.occupe_son_role());
    if role.unique() && occupe {
        RoleFamille::AutreParent
    } else {
        role
    }
}

async fn rendre_fusion(
    etat: &AppState,
    u: &Utilisateur,
    garder: Uuid,
    retirer: Uuid,
    choix: Option<&HashMap<String, String>>,
    erreurs: Vec<String>,
) -> Resultat<Response> {
    let f_garder = famille_active(etat, garder).await?;
    let f_retirer = famille_active(etat, retirer).await?;
    let membres_garder = membres_courants(&etat.pool, garder).await?;
    let auto = correspondances(&etat.pool, retirer, garder).await?;
    let lignes = membres_courants(&etat.pool, retirer)
        .await?
        .into_iter()
        .map(|m| {
            let id = m.personne_id;
            let (meme_personne, role) = match choix {
                // Réaffichage après une erreur : les choix saisis.
                Some(c) => (
                    c.get(&format!("m_{id}"))
                        .and_then(|v| Uuid::parse_str(v).ok()),
                    role_propose(
                        c.get(&format!("r_{id}"))
                            .and_then(|r| role_famille(r))
                            .unwrap_or(m.role),
                        &membres_garder,
                    ),
                ),
                None => (
                    auto.get(&id).copied(),
                    role_propose(m.role, &membres_garder),
                ),
            };
            LigneFusion {
                membre: m,
                meme_personne,
                role,
            }
        })
        .collect();
    html(PageFusion {
        ctx: Ctx::new(u, "familles"),
        garder: f_garder,
        retirer: f_retirer,
        membres_garder,
        lignes,
        roles: roles_libres(&roles_occupes(&etat.pool, garder, None).await?),
        erreurs,
    })
}

pub async fn page_fusion(
    State(etat): State<AppState>,
    u: Utilisateur,
    Query(p): Query<ParamsFusion>,
) -> Resultat<Response> {
    u.exiger(u.peut_gerer_doublons_famille())?;
    let (garder, retirer) = (uuid(&p.garder)?, uuid(&p.retirer)?);
    if garder == retirer {
        return Err(AppError::Invalide("familles identiques".into()));
    }
    rendre_fusion(&etat, &u, garder, retirer, None, vec![]).await
}

/// Fusionne la famille `retirer` dans la famille `garder`. Chaque membre de
/// la famille retirée est soit ajouté à la famille conservée (avec le rôle
/// choisi), soit reconnu comme la même personne qu'un de ses membres : ses
/// sacrements, inscriptions et son historique passent alors sur cette
/// fiche, et sa fiche en double est supprimée.
pub async fn fusionner(
    State(etat): State<AppState>,
    u: Utilisateur,
    Form(champs): Form<HashMap<String, String>>,
) -> Resultat<Response> {
    u.exiger(u.peut_gerer_doublons_famille())?;
    let tr = u.tr();
    let champ = |k: &str| champs.get(k).map(String::as_str).unwrap_or("");
    let (garder, retirer) = (uuid(champ("garder"))?, uuid(champ("retirer"))?);
    if garder == retirer {
        return Err(AppError::Invalide("familles identiques".into()));
    }
    let version = |k: &str| champ(k).trim().parse::<i32>().unwrap_or(0);

    let mut tx = etat.pool.begin().await?;
    // Verrou sur les deux familles, dans un ordre fixe.
    let verrous: Vec<(Uuid, i32, Option<Uuid>)> = sqlx::query_as(
        "SELECT id, version, fusionnee_dans FROM famille WHERE id = ANY($1) ORDER BY id FOR UPDATE",
    )
    .bind(vec![garder, retirer])
    .fetch_all(&mut *tx)
    .await?;
    if verrous.len() != 2 {
        return Err(AppError::Introuvable);
    }
    for (id, v, fusion) in &verrous {
        if fusion.is_some() {
            return Err(AppError::Invalide("famille déjà fusionnée".into()));
        }
        let attendue = if *id == garder {
            version("version_garder")
        } else {
            version("version_retirer")
        };
        if *v != attendue {
            return Err(AppError::Conflit);
        }
    }

    let membres_garder: HashSet<Uuid> = sqlx::query_scalar(
        "SELECT personne_id FROM appartenance_famille WHERE famille_id = $1 AND fin IS NULL",
    )
    .bind(garder)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .collect();
    let membres_retirer: Vec<(Uuid, StatutPersonne)> = sqlx::query_as(
        "SELECT af.personne_id, p.statut
           FROM appartenance_famille af JOIN personne p ON p.id = af.personne_id
          WHERE af.famille_id = $1 AND af.fin IS NULL ORDER BY af.debut, af.personne_id",
    )
    .bind(retirer)
    .fetch_all(&mut *tx)
    .await?;

    // Lecture et contrôle des choix.
    let mut erreurs = vec![];
    let mut fusions: Vec<(Uuid, Uuid)> = vec![];
    let mut ajouts: Vec<(Uuid, RoleFamille)> = vec![];
    let mut deja_choisies = HashSet::new();
    // Un seul chef et un seul conjoint dans la famille réunie.
    let mut occupes = roles_occupes(&mut *tx, garder, None).await?;
    for (p, statut) in &membres_retirer {
        match champ(&format!("m_{p}")) {
            "" | "nouveau" => match role_famille(champ(&format!("r_{p}"))) {
                Some(r) => {
                    if occupes.contains(&r) {
                        erreurs.push(erreur_role_pris(&tr, r));
                    } else if r.unique() && statut.occupe_son_role() {
                        occupes.push(r);
                    }
                    ajouts.push((*p, r));
                }
                None => erreurs.push(tr.t("erreur-role-requis")),
            },
            v => {
                let cible = uuid(v)?;
                if !membres_garder.contains(&cible) {
                    return Err(AppError::Invalide("personne hors de la famille".into()));
                }
                if !deja_choisies.insert(cible) {
                    erreurs.push(tr.t("fusion-erreur-meme-personne"));
                }
                fusions.push((*p, cible));
            }
        }
    }
    if !erreurs.is_empty() {
        drop(tx);
        erreurs.dedup();
        return rendre_fusion(&etat, &u, garder, retirer, Some(&champs), erreurs).await;
    }

    for (s, t) in &fusions {
        fusionner_personne(&mut tx, *s, *t, retirer).await?;
        tracer(
            &mut *tx,
            Some(u.id),
            "fusion",
            "personne",
            Some(*t),
            Some(serde_json::json!({ "personne_supprimee": s, "famille_retiree": retirer })),
        )
        .await?;
    }
    for (p, role) in &ajouts {
        sqlx::query(
            "UPDATE appartenance_famille SET famille_id = $2, role = $3
              WHERE personne_id = $1 AND famille_id = $4 AND fin IS NULL",
        )
        .bind(p)
        .bind(garder)
        .bind(role)
        .bind(retirer)
        .execute(&mut *tx)
        .await?;
    }
    // La famille conservée complète ses coordonnées manquantes.
    sqlx::query(
        "UPDATE famille g SET telephone = coalesce(g.telephone, r.telephone),
                repere_adresse = coalesce(g.repere_adresse, r.repere_adresse),
                verifiee_le = greatest(g.verifiee_le, r.verifiee_le),
                modifie_le = now(), version = g.version + 1
           FROM famille r WHERE g.id = $1 AND r.id = $2",
    )
    .bind(garder)
    .bind(retirer)
    .execute(&mut *tx)
    .await?;
    // La famille retirée garde son numéro (sa carte QR mène à la famille
    // conservée) mais n'a plus d'APV courant : elle sort des listes et des
    // statistiques.
    sqlx::query(
        "UPDATE famille SET fusionnee_dans = $2, fusionnee_le = now(), modifie_le = now(), version = version + 1
          WHERE id = $1",
    )
    .bind(retirer)
    .bind(garder)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE famille SET fusionnee_dans = $2 WHERE fusionnee_dans = $1")
        .bind(retirer)
        .bind(garder)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE famille_apv SET fin = greatest(current_date, debut) WHERE famille_id = $1 AND fin IS NULL",
    )
    .bind(retirer)
    .execute(&mut *tx)
    .await?;
    tracer(
        &mut *tx,
        Some(u.id),
        "fusion",
        "famille",
        Some(garder),
        Some(serde_json::json!({
            "famille_retiree": retirer,
            "memes_personnes": fusions.iter().map(|(s, t)| serde_json::json!({ "supprimee": s, "conservee": t })).collect::<Vec<_>>(),
            "ajoutes": ajouts.iter().map(|(p, r)| serde_json::json!({ "personne": p, "role": r.code() })).collect::<Vec<_>>(),
        })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/familles/{garder}")).into_response())
}

/// Réunit la fiche `s` (en double, membre de la famille retirée) dans la
/// fiche `t`, puis supprime `s`.
async fn fusionner_personne(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    s: Uuid,
    t: Uuid,
    famille_retiree: Uuid,
) -> Resultat<()> {
    // Renseignements manquants sur la fiche conservée.
    sqlx::query(
        "UPDATE personne t SET prenoms = coalesce(t.prenoms, s.prenoms),
                date_naissance = coalesce(t.date_naissance, s.date_naissance),
                telephone = coalesce(t.telephone, s.telephone),
                profession = coalesce(t.profession, s.profession),
                pratiquant = coalesce(t.pratiquant, s.pratiquant),
                modifie_le = now(), version = t.version + 1
           FROM personne s WHERE t.id = $1 AND s.id = $2",
    )
    .bind(t)
    .bind(s)
    .execute(&mut **tx)
    .await?;
    // Sacrements que la fiche conservée n'a pas encore.
    sqlx::query(
        "UPDATE sacrement_recu SET personne_id = $1
          WHERE personne_id = $2
            AND sacrement_code NOT IN (SELECT sacrement_code FROM sacrement_recu WHERE personne_id = $1)",
    )
    .bind(t)
    .bind(s)
    .execute(&mut **tx)
    .await?;
    // Inscriptions aux organisations (une seule inscription en cours par organisation).
    sqlx::query(
        "UPDATE adhesion_organisation SET personne_id = $1
          WHERE personne_id = $2
            AND NOT (fin IS NULL AND organisation_id IN (
                  SELECT organisation_id FROM adhesion_organisation WHERE personne_id = $1 AND fin IS NULL))",
    )
    .bind(t)
    .bind(s)
    .execute(&mut **tx)
    .await?;
    // Appartenance en double à la famille retirée, puis anciennes familles.
    sqlx::query(
        "DELETE FROM appartenance_famille WHERE personne_id = $1 AND famille_id = $2 AND fin IS NULL",
    )
    .bind(s)
    .bind(famille_retiree)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "UPDATE appartenance_famille a SET personne_id = $1
          WHERE a.personne_id = $2 AND a.fin IS NOT NULL
            AND NOT EXISTS (SELECT 1 FROM appartenance_famille x
                             WHERE x.personne_id = $1 AND x.famille_id = a.famille_id AND x.debut = a.debut)",
    )
    .bind(t)
    .bind(s)
    .execute(&mut **tx)
    .await?;
    sqlx::query("DELETE FROM personne WHERE id = $1")
        .bind(s)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn membre(role: RoleFamille) -> Membre {
        Membre {
            personne_id: Uuid::nil(),
            nom: "RAKOTO".into(),
            prenoms: None,
            sexe: crate::modele::Sexe::M,
            date_naissance: None,
            statut: crate::modele::StatutPersonne::Actif,
            role,
            debut: chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            fin: None,
            sacrements_fr: vec![],
            sacrements_mg: vec![],
            organisations: vec![],
        }
    }

    #[test]
    fn role_propose_sans_second_chef() {
        let garder = vec![membre(RoleFamille::Chef)];
        assert!(role_propose(RoleFamille::Chef, &garder) == RoleFamille::AutreParent);
        assert!(role_propose(RoleFamille::Conjoint, &garder) == RoleFamille::Conjoint);
        assert!(role_propose(RoleFamille::Enfant, &garder) == RoleFamille::Enfant);
        assert!(role_propose(RoleFamille::Chef, &[]) == RoleFamille::Chef);
        // Un chef décédé ne tient plus le rôle.
        let mut decede = membre(RoleFamille::Chef);
        decede.statut = StatutPersonne::Decede;
        assert!(role_propose(RoleFamille::Chef, &[decede]) == RoleFamille::Chef);
    }
}
