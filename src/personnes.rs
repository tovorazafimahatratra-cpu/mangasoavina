//! Personnes : ajout à une famille (nouvelle ou existante), fiche,
//! modification, statut (décès, départ), sortie de famille et sacrements.

use askama::Template;
use axum::Form;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use chrono::NaiveDate;
use std::collections::HashMap;

use serde::Deserialize;
use uuid::Uuid;

use crate::AppState;
use crate::audit::tracer;
use crate::auth::Utilisateur;
use crate::erreur::{AppError, Resultat};
use crate::familles::{erreur_role_pris, role_disponible, roles_libres, roles_occupes};
use crate::modele::{Personne, RoleFamille, Sexe, StatutPersonne};
use crate::perimetre::{verifier_famille, verifier_personne};
use crate::web::{Ctx, aujourd_hui, date, html, texte, uuid, valeur_date};

// ------------------------------------------------------------ Formulaire

#[derive(Deserialize, Default, Clone)]
pub struct FormPersonne {
    #[serde(default)]
    pub nom: String,
    #[serde(default)]
    pub prenoms: String,
    #[serde(default)]
    pub sexe: String,
    #[serde(default)]
    pub date_naissance: String,
    #[serde(default)]
    pub confession: String,
    #[serde(default)]
    pub telephone: String,
    #[serde(default)]
    pub profession: String,
    /// « Tonga mivavaka » : `oui`, `non` ou vide (non renseigné).
    #[serde(default)]
    pub pratiquant: String,
    /// Entrée dans la paroisse : `recensement`, `naissance`, `arrivee`, `mariage`.
    #[serde(default)]
    pub motif_entree: String,
    #[serde(default)]
    pub date_entree: String,
    #[serde(default)]
    pub role: String,
    /// Coché quand l'utilisateur confirme qu'il ne s'agit pas d'un doublon.
    #[serde(default)]
    pub confirmer_doublon: String,
    #[serde(default)]
    pub version: String,
    /// Autres champs : sacrements cochés (`sac_<code>`, `sacdate_<code>`,
    /// `sacpar_<code>`) et suite du questionnaire.
    #[serde(flatten)]
    pub autres: HashMap<String, String>,
}

impl FormPersonne {
    /// Motif d'entrée sélectionné (recensement par défaut).
    pub fn motif_choisi(&self, m: impl AsRef<str>) -> bool {
        let choisi = match self.motif_entree.trim() {
            "" => "recensement",
            v => v,
        };
        choisi == m.as_ref()
    }

    pub fn version(&self) -> i32 {
        self.version.trim().parse().unwrap_or(0)
    }
}

// ---------------------------------------------- Sacrements à cocher

/// Sacrements proposés à un adulte, dans l'ordre du référentiel.
const SACREMENTS_ADULTE: &[&str] = &[
    "bapteme",
    "katekomena",
    "premiere_confession",
    "premiere_communion",
    "confirmation",
    "mariage",
    "mariage_disparite",
];

/// Sacrements proposés à la saisie d'une personne selon son rôle.
pub fn sacrements_pour(role: RoleFamille) -> &'static [&'static str] {
    match role {
        RoleFamille::Chef | RoleFamille::Conjoint | RoleFamille::AutreParent => SACREMENTS_ADULTE,
        RoleFamille::Enfant | RoleFamille::ACharge => &[
            "bapteme",
            "premiere_confession",
            "premiere_communion",
            "confirmation",
        ],
    }
}

/// Ligne de la liste « sacrements reçus » d'un formulaire.
#[derive(Clone)]
pub struct SacrementCoche {
    pub code: String,
    pub libelle_fr: String,
    pub libelle_mg: String,
    pub coche: bool,
    pub date: String,
    pub paroisse: String,
}

/// Construit la liste à cocher à partir du référentiel et des valeurs saisies.
pub async fn sacrements_a_cocher(
    pool: &sqlx::PgPool,
    codes: &[&str],
    form: &FormPersonne,
) -> Resultat<Vec<SacrementCoche>> {
    let referentiel = sqlx::query_as::<_, SacrementRef>(
        "SELECT code, libelle_fr, libelle_mg FROM sacrement WHERE code = ANY($1) ORDER BY ordre",
    )
    .bind(codes.iter().map(|c| c.to_string()).collect::<Vec<_>>())
    .fetch_all(pool)
    .await?;
    let champ = |prefixe: &str, code: &str| {
        form.autres
            .get(&format!("{prefixe}_{code}"))
            .cloned()
            .unwrap_or_default()
    };
    Ok(referentiel
        .into_iter()
        .map(|r| SacrementCoche {
            coche: !champ("sac", &r.code).is_empty(),
            date: champ("sacdate", &r.code),
            paroisse: champ("sacpar", &r.code),
            code: r.code,
            libelle_fr: r.libelle_fr,
            libelle_mg: r.libelle_mg,
        })
        .collect())
}

/// Sacrement déclaré : code, date et paroisse.
pub type SacrementDeclare = (String, Option<NaiveDate>, Option<String>);

/// Sacrements cochés, dates vérifiées.
pub fn sacrements_coches(
    liste: &[SacrementCoche],
    tr: &crate::i18n::Tr,
) -> Result<Vec<SacrementDeclare>, Vec<String>> {
    let mut erreurs = vec![];
    let mut coches = vec![];
    for s in liste.iter().filter(|s| s.coche) {
        match date(&s.date) {
            Ok(Some(d)) if d > aujourd_hui() => erreurs.push(tr.t("erreur-date-future")),
            Ok(d) => coches.push((s.code.clone(), d, texte(&s.paroisse))),
            Err(_) => erreurs.push(tr.t("erreur-date-invalide")),
        }
    }
    if erreurs.is_empty() {
        Ok(coches)
    } else {
        Err(erreurs)
    }
}

/// Crée une personne, son appartenance à la famille et ses sacrements
/// déclarés, dans la transaction donnée.
pub async fn inserer_personne(
    tx: &mut sqlx::PgConnection,
    u: &Utilisateur,
    saisie: &Saisie,
    famille_id: Uuid,
    role: RoleFamille,
    sacrements: &[SacrementDeclare],
    organisations: &[Uuid],
) -> Resultat<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO personne (id, nom, prenoms, sexe, date_naissance, confession, telephone, profession,
                               pratiquant, motif_entree, date_entree)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(id)
    .bind(&saisie.nom)
    .bind(&saisie.prenoms)
    .bind(saisie.sexe)
    .bind(saisie.date_naissance)
    .bind(&saisie.confession)
    .bind(&saisie.telephone)
    .bind(&saisie.profession)
    .bind(saisie.pratiquant)
    .bind(saisie.motif_entree)
    .bind(saisie.date_entree)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO appartenance_famille (personne_id, famille_id, role) VALUES ($1, $2, $3)",
    )
    .bind(id)
    .bind(famille_id)
    .bind(role)
    .execute(&mut *tx)
    .await?;
    for (code, jour, paroisse) in sacrements {
        sqlx::query(
            "INSERT INTO sacrement_recu (id, personne_id, sacrement_code, date_reception, paroisse_lieu, source)
             VALUES ($1, $2, $3, $4, $5, 'declaration')",
        )
        .bind(Uuid::now_v7())
        .bind(id)
        .bind(code)
        .bind(jour)
        .bind(paroisse)
        .execute(&mut *tx)
        .await?;
    }
    let organisations = crate::organisations::inscrire_cochees(&mut *tx, id, organisations).await?;
    let codes: Vec<&str> = sacrements.iter().map(|s| s.0.as_str()).collect();
    tracer(
        &mut *tx,
        Some(u.id),
        "creation",
        "personne",
        Some(id),
        Some(serde_json::json!({ "famille_id": famille_id, "role": role.code(), "sacrements": codes, "organisations": organisations })),
    )
    .await?;
    Ok(id)
}

/// Données validées d'une personne.
pub struct Saisie {
    pub nom: String,
    pub prenoms: Option<String>,
    pub sexe: Sexe,
    pub date_naissance: Option<NaiveDate>,
    pub confession: String,
    pub telephone: Option<String>,
    pub profession: Option<String>,
    pub pratiquant: Option<bool>,
    pub motif_entree: &'static str,
    pub date_entree: Option<NaiveDate>,
}

/// Motifs d'entrée dans la paroisse.
pub const MOTIFS_ENTREE: &[&str] = &["recensement", "naissance", "arrivee", "mariage"];

/// Valeur du champ « tonga mivavaka ».
pub fn lire_pratiquant(v: &str) -> Option<bool> {
    match v.trim() {
        "oui" => Some(true),
        "non" => Some(false),
        _ => None,
    }
}

pub fn valeur_pratiquant(v: Option<bool>) -> String {
    match v {
        Some(true) => "oui".into(),
        Some(false) => "non".into(),
        None => String::new(),
    }
}

pub fn valider(form: &FormPersonne, tr: &crate::i18n::Tr) -> Result<Saisie, Vec<String>> {
    let mut erreurs = vec![];
    let nom = texte(&form.nom);
    if nom.is_none() {
        erreurs.push(tr.t("erreur-nom-requis"));
    }
    let sexe = match form.sexe.as_str() {
        "M" => Some(Sexe::M),
        "F" => Some(Sexe::F),
        _ => {
            erreurs.push(tr.t("erreur-sexe-requis"));
            None
        }
    };
    let date_naissance = match date(&form.date_naissance) {
        Ok(Some(d)) if d > aujourd_hui() => {
            erreurs.push(tr.t("erreur-date-future"));
            None
        }
        Ok(d) => d,
        Err(_) => {
            erreurs.push(tr.t("erreur-date-invalide"));
            None
        }
    };
    let motif_entree = MOTIFS_ENTREE
        .iter()
        .copied()
        .find(|m| *m == form.motif_entree.trim())
        .unwrap_or("recensement");
    let date_entree = match date(&form.date_entree) {
        Ok(Some(d)) if d > aujourd_hui() => {
            erreurs.push(tr.t("erreur-date-future"));
            None
        }
        Ok(d) => d,
        Err(_) => {
            erreurs.push(tr.t("erreur-date-invalide"));
            None
        }
    };
    // Sans date : la naissance pour un nouveau-né, le jour de la saisie sinon.
    let date_entree = match motif_entree {
        "recensement" => date_entree,
        "naissance" => date_entree.or(date_naissance).or(Some(aujourd_hui())),
        _ => date_entree.or(Some(aujourd_hui())),
    };
    if !erreurs.is_empty() {
        return Err(erreurs);
    }
    Ok(Saisie {
        nom: nom.unwrap().to_uppercase(),
        prenoms: texte(&form.prenoms),
        sexe: sexe.unwrap(),
        date_naissance,
        confession: texte(&form.confession).unwrap_or_else(|| "catholique".into()),
        telephone: texte(&form.telephone),
        profession: texte(&form.profession),
        pratiquant: lire_pratiquant(&form.pratiquant),
        motif_entree,
        date_entree,
    })
}

pub fn role_famille(code: &str) -> Option<RoleFamille> {
    RoleFamille::TOUS.iter().copied().find(|r| r.code() == code)
}

/// Personne déjà enregistrée qui ressemble à une saisie.
#[derive(sqlx::FromRow)]
pub struct Doublon {
    pub id: Uuid,
    pub nom: String,
    pub prenoms: Option<String>,
    pub date_naissance: Option<NaiveDate>,
    pub famille: Option<String>,
}

/// Même nom (sans accents ni casse) et même date de naissance ; sans date,
/// mêmes nom et prénoms.
pub async fn chercher_doublons(etat: &AppState, s: &Saisie) -> Resultat<Vec<Doublon>> {
    Ok(sqlx::query_as::<_, Doublon>(
        "SELECT p.id, p.nom, p.prenoms, p.date_naissance, f.nom_usuel AS famille
         FROM personne p
         LEFT JOIN appartenance_famille af ON af.personne_id = p.id AND af.fin IS NULL
         LEFT JOIN famille f ON f.id = af.famille_id
         WHERE f_unaccent(lower(p.nom)) = f_unaccent(lower($1))
           AND (($2::date IS NOT NULL AND p.date_naissance = $2)
                OR ($2::date IS NULL AND f_unaccent(lower(coalesce(p.prenoms, ''))) = f_unaccent(lower($3))))
         LIMIT 5",
    )
    .bind(&s.nom)
    .bind(s.date_naissance)
    .bind(s.prenoms.clone().unwrap_or_default())
    .fetch_all(&etat.pool)
    .await?)
}

// ------------------------------------------------ Ajout d'un membre

#[derive(Template)]
#[template(path = "personnes/nouveau_membre.html")]
struct PageNouveauMembre {
    ctx: Ctx,
    famille_id: Uuid,
    famille_nom: String,
    form: FormPersonne,
    erreurs: Vec<String>,
    doublons: Vec<Doublon>,
    roles: Vec<RoleFamille>,
    sacrements: Vec<SacrementCoche>,
    organisations: crate::organisations::OrganisationsCochees,
}

/// Tous les sacrements du questionnaire ; le gabarit masque ceux des
/// adultes (catéchuménat, mariage) pour les enfants.
const SACREMENTS_MEMBRE: &[&str] = SACREMENTS_ADULTE;

async fn nom_famille(etat: &AppState, id: Uuid) -> Resultat<String> {
    sqlx::query_scalar("SELECT nom_usuel FROM famille WHERE id = $1")
        .bind(id)
        .fetch_optional(&etat.pool)
        .await?
        .ok_or(AppError::Introuvable)
}

/// Rôle proposé par défaut : chef pour une famille vide, enfant sinon.
async fn role_par_defaut(etat: &AppState, famille_id: Uuid) -> Resultat<&'static str> {
    let occupes = roles_occupes(&etat.pool, famille_id, None).await?;
    Ok(if occupes.contains(&RoleFamille::Chef) {
        "enfant"
    } else {
        "chef"
    })
}

/// Formulaire vide d'un nouveau membre : nom de la famille et rôle proposé.
async fn form_nouveau_membre(etat: &AppState, famille_id: Uuid) -> Resultat<FormPersonne> {
    Ok(FormPersonne {
        nom: nom_famille(etat, famille_id)
            .await?
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_uppercase(),
        role: role_par_defaut(etat, famille_id).await?.into(),
        ..Default::default()
    })
}

pub async fn nouveau_membre(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(famille_id): Path<Uuid>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_famille(&etat.pool, &u, famille_id).await?;
    let form = form_nouveau_membre(&etat, famille_id).await?;
    refaire_membre(&etat, &u, famille_id, form, vec![], vec![]).await
}

async fn refaire_membre(
    etat: &AppState,
    u: &Utilisateur,
    famille_id: Uuid,
    mut form: FormPersonne,
    erreurs: Vec<String>,
    doublons: Vec<Doublon>,
) -> Resultat<Response> {
    let roles = roles_libres(&roles_occupes(&etat.pool, famille_id, None).await?);
    // Rôle saisi mais déjà tenu : il n'est plus dans la liste.
    if role_famille(&form.role).is_some_and(|r| !roles.contains(&r)) {
        form.role = role_par_defaut(etat, famille_id).await?.into();
    }
    let sacrements = sacrements_a_cocher(&etat.pool, SACREMENTS_MEMBRE, &form).await?;
    let organisations = crate::organisations::a_cocher(&etat.pool, &form.autres).await?;
    html(PageNouveauMembre {
        ctx: Ctx::new(u, "familles"),
        famille_id,
        famille_nom: nom_famille(etat, famille_id).await?,
        form,
        erreurs,
        doublons,
        roles,
        sacrements,
        organisations,
    })
}

pub async fn ajouter_membre(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(famille_id): Path<Uuid>,
    Form(form): Form<FormPersonne>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_famille(&etat.pool, &u, famille_id).await?;
    let tr = u.tr();
    let role = role_famille(&form.role);
    let liste = sacrements_a_cocher(&etat.pool, SACREMENTS_MEMBRE, &form).await?;
    let mut erreurs = vec![];
    let saisie = valider(&form, &tr).map_err(|e| erreurs.extend(e)).ok();
    let sacrements = sacrements_coches(&liste, &tr)
        .map_err(|e| erreurs.extend(e))
        .ok();
    match role {
        None => erreurs.push(tr.t("erreur-role-requis")),
        Some(r) => {
            if roles_occupes(&etat.pool, famille_id, None)
                .await?
                .contains(&r)
            {
                erreurs.push(erreur_role_pris(&tr, r));
            }
        }
    }
    let (Some(saisie), Some(sacrements), Some(role), true) =
        (saisie, sacrements, role, erreurs.is_empty())
    else {
        return refaire_membre(&etat, &u, famille_id, form, erreurs, vec![]).await;
    };
    // Le catéchuménat et le mariage ne sont pas proposés aux enfants.
    let sacrements: Vec<_> = sacrements
        .into_iter()
        .filter(|s| sacrements_pour(role).contains(&s.0.as_str()))
        .collect();

    if form.confirmer_doublon.is_empty() {
        let doublons = chercher_doublons(&etat, &saisie).await?;
        if !doublons.is_empty() {
            return refaire_membre(&etat, &u, famille_id, form, vec![], doublons).await;
        }
    }

    let mut tx = etat.pool.begin().await?;
    if !role_disponible(&mut tx, famille_id, role, None).await? {
        drop(tx);
        let erreurs = vec![erreur_role_pris(&tr, role)];
        return refaire_membre(&etat, &u, famille_id, form, erreurs, vec![]).await;
    }
    let organisations = crate::organisations::cochees(&form.autres);
    inserer_personne(
        &mut tx,
        &u,
        &saisie,
        famille_id,
        role,
        &sacrements,
        &organisations,
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/familles/{famille_id}")).into_response())
}

// -------------------------------------- Rattacher une personne existante

#[derive(Deserialize)]
pub struct RechercheExistant {
    #[serde(default)]
    q: String,
}

#[derive(sqlx::FromRow)]
pub struct Candidat {
    pub id: Uuid,
    pub nom: String,
    pub prenoms: Option<String>,
    pub date_naissance: Option<NaiveDate>,
    pub famille: Option<String>,
}

#[derive(Template)]
#[template(path = "personnes/candidats.html")]
struct FragmentCandidats {
    ctx: Ctx,
    famille_id: Uuid,
    candidats: Vec<Candidat>,
    roles: Vec<RoleFamille>,
}

/// Recherche (htmx) de personnes du périmètre à rattacher à cette famille,
/// par exemple un enfant qui fonde son propre foyer.
pub async fn chercher_existant(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(famille_id): Path<Uuid>,
    Query(r): Query<RechercheExistant>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_famille(&etat.pool, &u, famille_id).await?;
    let candidats = match texte(&r.q) {
        Some(q) if q.chars().count() >= 2 => sqlx::query_as::<_, Candidat>(
            "SELECT p.id, p.nom, p.prenoms, p.date_naissance, f.nom_usuel AS famille
             FROM personne p
             JOIN appartenance_famille af ON af.personne_id = p.id AND af.fin IS NULL
             JOIN famille f ON f.id = af.famille_id
             JOIN famille_apv fa ON fa.famille_id = f.id AND fa.fin IS NULL
             JOIN apv a ON a.id = fa.apv_id
             WHERE ($1::uuid IS NULL OR a.quartier_id = $1) AND ($2::uuid IS NULL OR a.id = $2)
               AND af.famille_id <> $3 AND p.statut = 'actif'
               AND f_unaccent(lower(p.nom || ' ' || coalesce(p.prenoms, ''))) LIKE '%' || f_unaccent(lower($4)) || '%'
             ORDER BY p.nom, p.prenoms LIMIT 10",
        )
        .bind(u.quartier_id)
        .bind(u.apv_id)
        .bind(famille_id)
        .bind(q.replace(['%', '_'], ""))
        .fetch_all(&etat.pool)
        .await?,
        _ => vec![],
    };
    html(FragmentCandidats {
        ctx: Ctx::new(&u, "familles"),
        famille_id,
        candidats,
        roles: roles_libres(&roles_occupes(&etat.pool, famille_id, None).await?),
    })
}

#[derive(Deserialize)]
pub struct FormRattacher {
    personne_id: String,
    role: String,
}

pub async fn rattacher_existant(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(famille_id): Path<Uuid>,
    Form(f): Form<FormRattacher>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_famille(&etat.pool, &u, famille_id).await?;
    let personne_id = uuid(&f.personne_id)?;
    verifier_personne(&etat.pool, &u, personne_id).await?;
    let role = role_famille(&f.role).ok_or_else(|| AppError::Invalide("rôle".into()))?;

    let mut tx = etat.pool.begin().await?;
    if !role_disponible(&mut tx, famille_id, role, Some(personne_id)).await? {
        drop(tx);
        let form = form_nouveau_membre(&etat, famille_id).await?;
        let erreurs = vec![erreur_role_pris(&u.tr(), role)];
        return refaire_membre(&etat, &u, famille_id, form, erreurs, vec![]).await;
    }
    let ancienne: Option<Uuid> = sqlx::query_scalar(
        "UPDATE appartenance_famille SET fin = current_date
         WHERE personne_id = $1 AND fin IS NULL RETURNING famille_id",
    )
    .bind(personne_id)
    .fetch_optional(&mut *tx)
    .await?;
    if ancienne == Some(famille_id) {
        return Err(AppError::Invalide("déjà membre".into()));
    }
    sqlx::query(
        "INSERT INTO appartenance_famille (personne_id, famille_id, role) VALUES ($1, $2, $3)
         ON CONFLICT (personne_id, famille_id, debut) DO UPDATE SET role = EXCLUDED.role, fin = NULL",
    )
    .bind(personne_id)
    .bind(famille_id)
    .bind(role)
    .execute(&mut *tx)
    .await?;
    tracer(
        &mut *tx,
        Some(u.id),
        "changement_famille",
        "personne",
        Some(personne_id),
        Some(serde_json::json!({ "de": ancienne, "vers": famille_id, "role": role.code() })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/familles/{famille_id}")).into_response())
}

// --------------------------------------------------------------- Fiche

#[derive(sqlx::FromRow)]
pub struct Appartenance {
    pub famille_id: Uuid,
    pub famille_nom: String,
    pub role: RoleFamille,
    pub debut: NaiveDate,
    pub fin: Option<NaiveDate>,
}

#[derive(sqlx::FromRow)]
pub struct SacrementRecu {
    pub id: Uuid,
    pub libelle_fr: String,
    pub libelle_mg: String,
    pub date_reception: Option<NaiveDate>,
    pub paroisse_lieu: Option<String>,
    pub officiant: Option<String>,
    pub numero_registre: Option<String>,
    pub source: String,
}

#[derive(sqlx::FromRow)]
pub struct SacrementRef {
    pub code: String,
    pub libelle_fr: String,
    pub libelle_mg: String,
}

#[derive(Template)]
#[template(path = "personnes/fiche.html")]
struct PageFiche {
    ctx: Ctx,
    personne: Personne,
    appartenances: Vec<Appartenance>,
    famille_courante: Option<Uuid>,
    sacrements: Vec<SacrementRecu>,
    referentiel: Vec<SacrementRef>,
    adhesions: Vec<crate::organisations::Adhesion>,
    organisations_proposees: Vec<crate::organisations::Categorie>,
    statuts: &'static [StatutPersonne],
    aujourd_hui: String,
    erreurs: Vec<String>,
}

async fn charger_personne(etat: &AppState, id: Uuid) -> Resultat<Personne> {
    sqlx::query_as::<_, Personne>(
        "SELECT id, nom, prenoms, sexe, date_naissance, confession, statut, date_deces,
                date_depart, telephone, profession, pratiquant, motif_entree, date_entree,
                modifie_le, version
         FROM personne WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&etat.pool)
    .await?
    .ok_or(AppError::Introuvable)
}

pub async fn fiche(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
) -> Resultat<Response> {
    verifier_personne(&etat.pool, &u, id).await?;
    rendre_fiche(&etat, &u, id, vec![]).await
}

async fn rendre_fiche(
    etat: &AppState,
    u: &Utilisateur,
    id: Uuid,
    erreurs: Vec<String>,
) -> Resultat<Response> {
    let personne = charger_personne(etat, id).await?;
    let appartenances = sqlx::query_as::<_, Appartenance>(
        "SELECT af.famille_id, f.nom_usuel AS famille_nom, af.role, af.debut, af.fin
         FROM appartenance_famille af JOIN famille f ON f.id = af.famille_id
         WHERE af.personne_id = $1 ORDER BY af.fin NULLS FIRST, af.debut DESC",
    )
    .bind(id)
    .fetch_all(&etat.pool)
    .await?;
    let famille_courante = appartenances
        .iter()
        .find(|a| a.fin.is_none())
        .map(|a| a.famille_id);
    let sacrements = sqlx::query_as::<_, SacrementRecu>(
        "SELECT sr.id, s.libelle_fr, s.libelle_mg, sr.date_reception, sr.paroisse_lieu,
                sr.officiant, sr.numero_registre, sr.source
         FROM sacrement_recu sr JOIN sacrement s ON s.code = sr.sacrement_code
         WHERE sr.personne_id = $1 ORDER BY s.ordre, sr.date_reception",
    )
    .bind(id)
    .fetch_all(&etat.pool)
    .await?;
    let referentiel = sqlx::query_as::<_, SacrementRef>(
        "SELECT code, libelle_fr, libelle_mg FROM sacrement ORDER BY ordre",
    )
    .fetch_all(&etat.pool)
    .await?;
    tracer(
        &etat.pool,
        Some(u.id),
        "consultation",
        "personne",
        Some(id),
        None,
    )
    .await?;
    html(PageFiche {
        ctx: Ctx::new(u, "familles"),
        personne,
        appartenances,
        famille_courante,
        sacrements,
        referentiel,
        adhesions: crate::organisations::adhesions(&etat.pool, id).await?,
        organisations_proposees: crate::organisations::proposees(&etat.pool, id).await?,
        statuts: StatutPersonne::TOUS,
        aujourd_hui: valeur_date(&Some(aujourd_hui())),
        erreurs,
    })
}

// --------------------------------------------------------- Modification

#[derive(Template)]
#[template(path = "personnes/formulaire.html")]
struct PageModifier {
    ctx: Ctx,
    personne_id: Uuid,
    form: FormPersonne,
    erreurs: Vec<String>,
}

pub async fn modifier(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_personne(&etat.pool, &u, id).await?;
    let p = charger_personne(&etat, id).await?;
    let form = FormPersonne {
        nom: p.nom,
        prenoms: p.prenoms.unwrap_or_default(),
        sexe: match p.sexe {
            Sexe::M => "M".into(),
            Sexe::F => "F".into(),
        },
        date_naissance: valeur_date(&p.date_naissance),
        confession: p.confession,
        telephone: p.telephone.unwrap_or_default(),
        profession: p.profession.unwrap_or_default(),
        pratiquant: valeur_pratiquant(p.pratiquant),
        motif_entree: p.motif_entree,
        date_entree: valeur_date(&p.date_entree),
        version: p.version.to_string(),
        ..Default::default()
    };
    html(PageModifier {
        ctx: Ctx::new(&u, "familles"),
        personne_id: id,
        form,
        erreurs: vec![],
    })
}

pub async fn enregistrer(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(form): Form<FormPersonne>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_personne(&etat.pool, &u, id).await?;
    let s = match valider(&form, &u.tr()) {
        Ok(s) => s,
        Err(erreurs) => {
            return html(PageModifier {
                ctx: Ctx::new(&u, "familles"),
                personne_id: id,
                form,
                erreurs,
            });
        }
    };
    let mut tx = etat.pool.begin().await?;
    let n = sqlx::query(
        "UPDATE personne SET nom = $2, prenoms = $3, sexe = $4, date_naissance = $5, confession = $6,
                telephone = $7, profession = $8, pratiquant = $10,
                motif_entree = $11, date_entree = $12, modifie_le = now(), version = version + 1
         WHERE id = $1 AND version = $9",
    )
    .bind(id)
    .bind(&s.nom)
    .bind(&s.prenoms)
    .bind(s.sexe)
    .bind(s.date_naissance)
    .bind(&s.confession)
    .bind(&s.telephone)
    .bind(&s.profession)
    .bind(form.version())
    .bind(s.pratiquant)
    .bind(s.motif_entree)
    .bind(s.date_entree)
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
        "personne",
        Some(id),
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/personnes/{id}")).into_response())
}

#[derive(Deserialize)]
pub struct FormStatut {
    statut: String,
    #[serde(default)]
    date: String,
}

/// Décès, départ de la paroisse, retour à « actif » ou « inconnu ».
pub async fn changer_statut(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(f): Form<FormStatut>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_personne(&etat.pool, &u, id).await?;
    let statut = StatutPersonne::TOUS
        .iter()
        .copied()
        .find(|s| s.code() == f.statut)
        .ok_or_else(|| AppError::Invalide("statut".into()))?;
    let jour = date(&f.date).map_err(|_| AppError::Invalide("date".into()))?;
    if jour.is_some_and(|j| j > aujourd_hui()) {
        return Err(AppError::Invalide("date future".into()));
    }
    let (deces, depart) = match statut {
        StatutPersonne::Decede => (jour, None),
        StatutPersonne::Parti => (None, jour),
        _ => (None, None),
    };
    let mut tx = etat.pool.begin().await?;
    // Retour d'une personne décédée ou partie : son rôle de chef ou de
    // conjoint a pu être repris entre-temps.
    let actuelle: Option<(StatutPersonne, Uuid, RoleFamille)> = sqlx::query_as(
        "SELECT p.statut, af.famille_id, af.role
           FROM personne p JOIN appartenance_famille af ON af.personne_id = p.id AND af.fin IS NULL
          WHERE p.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((avant, famille_id, role)) = actuelle
        && statut.occupe_son_role()
        && !avant.occupe_son_role()
        && !role_disponible(&mut tx, famille_id, role, Some(id)).await?
    {
        drop(tx);
        let erreurs = vec![erreur_role_pris(&u.tr(), role)];
        return rendre_fiche(&etat, &u, id, erreurs).await;
    }
    sqlx::query(
        "UPDATE personne SET statut = $2, date_deces = $3, date_depart = $4,
                modifie_le = now(), version = version + 1
         WHERE id = $1",
    )
    .bind(id)
    .bind(statut)
    .bind(deces)
    .bind(depart)
    .execute(&mut *tx)
    .await?;
    tracer(
        &mut *tx,
        Some(u.id),
        "changement_statut",
        "personne",
        Some(id),
        Some(serde_json::json!({ "statut": statut.code(), "date": jour })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/personnes/{id}")).into_response())
}

/// Ferme l'appartenance courante (la personne quitte le foyer). Réservé aux
/// comptes à l'échelle de l'église, car la personne sort alors du périmètre
/// des responsables de quartier.
pub async fn quitter_famille(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement() && u.quartier_id.is_none() && u.apv_id.is_none())?;
    verifier_personne(&etat.pool, &u, id).await?;
    let mut tx = etat.pool.begin().await?;
    let famille: Option<Uuid> = sqlx::query_scalar(
        "UPDATE appartenance_famille SET fin = current_date
         WHERE personne_id = $1 AND fin IS NULL RETURNING famille_id",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    tracer(
        &mut *tx,
        Some(u.id),
        "sortie_famille",
        "personne",
        Some(id),
        Some(serde_json::json!({ "famille_id": famille })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/personnes/{id}")).into_response())
}

// ----------------------------------------------------------- Sacrements

#[derive(Deserialize)]
pub struct FormSacrement {
    sacrement_code: String,
    #[serde(default)]
    date_reception: String,
    #[serde(default)]
    paroisse_lieu: String,
    #[serde(default)]
    officiant: String,
    #[serde(default)]
    numero_registre: String,
}

/// Sacrements qui ne se reçoivent qu'une fois.
const UNIQUES: &[&str] = &[
    "bapteme",
    "katekomena",
    "premiere_confession",
    "premiere_communion",
    "confirmation",
];

pub async fn ajouter_sacrement(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(f): Form<FormSacrement>,
) -> Resultat<Response> {
    // Les registres sont saisis par le prêtre et le secrétariat ; les
    // responsables du recensement enregistrent ce que la famille déclare.
    u.exiger(u.peut_ecrire_sacrements() || u.peut_ecrire_recensement())?;
    let source = if u.peut_ecrire_sacrements() {
        "registre"
    } else {
        "declaration"
    };
    verifier_personne(&etat.pool, &u, id).await?;
    let jour = date(&f.date_reception).map_err(|_| AppError::Invalide("date".into()))?;
    if jour.is_some_and(|j| j > aujourd_hui()) {
        return Err(AppError::Invalide("date future".into()));
    }
    let mut tx = etat.pool.begin().await?;
    if UNIQUES.contains(&f.sacrement_code.as_str()) {
        let deja: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM sacrement_recu WHERE personne_id = $1 AND sacrement_code = $2)",
        )
        .bind(id)
        .bind(&f.sacrement_code)
        .fetch_one(&mut *tx)
        .await?;
        if deja {
            return Err(AppError::Invalide("sacrement déjà enregistré".into()));
        }
    }
    let sid = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO sacrement_recu (id, personne_id, sacrement_code, date_reception, paroisse_lieu, officiant, numero_registre, source)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(sid)
    .bind(id)
    .bind(&f.sacrement_code)
    .bind(jour)
    .bind(texte(&f.paroisse_lieu))
    .bind(texte(&f.officiant))
    .bind(texte(&f.numero_registre))
    .bind(source)
    .execute(&mut *tx)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.is_foreign_key_violation() => AppError::Invalide("sacrement inconnu".into()),
        _ => e.into(),
    })?;
    tracer(
        &mut *tx,
        Some(u.id),
        "creation",
        "sacrement_recu",
        Some(sid),
        Some(serde_json::json!({ "personne_id": id, "sacrement": f.sacrement_code, "source": source })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/personnes/{id}")).into_response())
}

pub async fn supprimer_sacrement(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path((id, sid)): Path<(Uuid, Uuid)>,
) -> Resultat<Response> {
    // Hors prêtre et secrétariat, seuls les sacrements déclarés sont supprimables.
    u.exiger(u.peut_ecrire_sacrements() || u.peut_ecrire_recensement())?;
    let registre_autorise = u.peut_ecrire_sacrements();
    verifier_personne(&etat.pool, &u, id).await?;
    let mut tx = etat.pool.begin().await?;
    let code: Option<String> = sqlx::query_scalar(
        "DELETE FROM sacrement_recu WHERE id = $1 AND personne_id = $2 AND ($3 OR source = 'declaration')
         RETURNING sacrement_code",
    )
    .bind(sid)
    .bind(id)
    .bind(registre_autorise)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(code) = code else {
        return Err(AppError::Introuvable);
    };
    tracer(
        &mut *tx,
        Some(u.id),
        "suppression",
        "sacrement_recu",
        Some(sid),
        Some(serde_json::json!({ "personne_id": id, "sacrement": code })),
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/personnes/{id}")).into_response())
}
