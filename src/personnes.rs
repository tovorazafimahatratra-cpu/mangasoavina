//! Personnes : ajout à une famille (nouvelle ou existante), fiche,
//! modification, statut (décès, départ), sortie de famille et sacrements.

use askama::Template;
use axum::Form;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use chrono::NaiveDate;
use serde::Deserialize;
use uuid::Uuid;

use crate::AppState;
use crate::audit::tracer;
use crate::auth::Utilisateur;
use crate::erreur::{AppError, Resultat};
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
    #[serde(default)]
    pub role: String,
    /// Coché quand l'utilisateur confirme qu'il ne s'agit pas d'un doublon.
    #[serde(default)]
    pub confirmer_doublon: String,
    #[serde(default)]
    pub version: i32,
}

/// Données validées d'une personne.
struct Saisie {
    nom: String,
    prenoms: Option<String>,
    sexe: Sexe,
    date_naissance: Option<NaiveDate>,
    confession: String,
    telephone: Option<String>,
    profession: Option<String>,
}

fn valider(form: &FormPersonne, tr: &crate::i18n::Tr) -> Result<Saisie, Vec<String>> {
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
    })
}

fn role_famille(code: &str) -> Option<RoleFamille> {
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
async fn chercher_doublons(etat: &AppState, s: &Saisie) -> Resultat<Vec<Doublon>> {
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
    roles: &'static [RoleFamille],
}

async fn nom_famille(etat: &AppState, id: Uuid) -> Resultat<String> {
    sqlx::query_scalar("SELECT nom_usuel FROM famille WHERE id = $1")
        .bind(id)
        .fetch_optional(&etat.pool)
        .await?
        .ok_or(AppError::Introuvable)
}

/// Rôle proposé par défaut : chef pour une famille vide, enfant sinon.
async fn role_par_defaut(etat: &AppState, famille_id: Uuid) -> Resultat<&'static str> {
    let a_un_chef: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM appartenance_famille WHERE famille_id = $1 AND fin IS NULL AND role = 'chef')",
    )
    .bind(famille_id)
    .fetch_one(&etat.pool)
    .await?;
    Ok(if a_un_chef { "enfant" } else { "chef" })
}

pub async fn nouveau_membre(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(famille_id): Path<Uuid>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_famille(&etat.pool, &u, famille_id).await?;
    let famille_nom = nom_famille(&etat, famille_id).await?;
    let form = FormPersonne {
        nom: famille_nom.to_uppercase(),
        role: role_par_defaut(&etat, famille_id).await?.into(),
        ..Default::default()
    };
    html(PageNouveauMembre {
        ctx: Ctx::new(&u, "familles"),
        famille_id,
        famille_nom,
        form,
        erreurs: vec![],
        doublons: vec![],
        roles: RoleFamille::TOUS,
    })
}

async fn refaire_membre(
    etat: &AppState,
    u: &Utilisateur,
    famille_id: Uuid,
    form: FormPersonne,
    erreurs: Vec<String>,
    doublons: Vec<Doublon>,
) -> Resultat<Response> {
    html(PageNouveauMembre {
        ctx: Ctx::new(u, "familles"),
        famille_id,
        famille_nom: nom_famille(etat, famille_id).await?,
        form,
        erreurs,
        doublons,
        roles: RoleFamille::TOUS,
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
    let resultat = valider(&form, &tr);
    let saisie = match (resultat, role) {
        (Ok(s), Some(_)) => s,
        (Err(mut e), r) => {
            if r.is_none() {
                e.push(tr.t("erreur-role-requis"));
            }
            return refaire_membre(&etat, &u, famille_id, form, e, vec![]).await;
        }
        (Ok(_), None) => {
            return refaire_membre(
                &etat,
                &u,
                famille_id,
                form,
                vec![tr.t("erreur-role-requis")],
                vec![],
            )
            .await;
        }
    };
    let role = role.unwrap();

    if form.confirmer_doublon.is_empty() {
        let doublons = chercher_doublons(&etat, &saisie).await?;
        if !doublons.is_empty() {
            return refaire_membre(&etat, &u, famille_id, form, vec![], doublons).await;
        }
    }

    let id = Uuid::now_v7();
    let mut tx = etat.pool.begin().await?;
    sqlx::query(
        "INSERT INTO personne (id, nom, prenoms, sexe, date_naissance, confession, telephone, profession)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(&saisie.nom)
    .bind(&saisie.prenoms)
    .bind(saisie.sexe)
    .bind(saisie.date_naissance)
    .bind(&saisie.confession)
    .bind(&saisie.telephone)
    .bind(&saisie.profession)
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
    tracer(
        &mut *tx,
        Some(u.id),
        "creation",
        "personne",
        Some(id),
        Some(serde_json::json!({ "famille_id": famille_id, "role": role.code() })),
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
    roles: &'static [RoleFamille],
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
        roles: RoleFamille::TOUS,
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
    statuts: &'static [StatutPersonne],
    aujourd_hui: String,
}

async fn charger_personne(etat: &AppState, id: Uuid) -> Resultat<Personne> {
    sqlx::query_as::<_, Personne>(
        "SELECT id, nom, prenoms, sexe, date_naissance, confession, statut, date_deces,
                date_depart, telephone, profession, modifie_le, version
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
    let personne = charger_personne(&etat, id).await?;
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
                sr.officiant, sr.numero_registre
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
        ctx: Ctx::new(&u, "familles"),
        personne,
        appartenances,
        famille_courante,
        sacrements,
        referentiel,
        statuts: StatutPersonne::TOUS,
        aujourd_hui: valeur_date(&Some(aujourd_hui())),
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
        version: p.version,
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
                telephone = $7, profession = $8, modifie_le = now(), version = version + 1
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
const UNIQUES: &[&str] = &["bapteme", "premiere_communion", "confirmation"];

pub async fn ajouter_sacrement(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
    Form(f): Form<FormSacrement>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_sacrements())?;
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
        "INSERT INTO sacrement_recu (id, personne_id, sacrement_code, date_reception, paroisse_lieu, officiant, numero_registre)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(sid)
    .bind(id)
    .bind(&f.sacrement_code)
    .bind(jour)
    .bind(texte(&f.paroisse_lieu))
    .bind(texte(&f.officiant))
    .bind(texte(&f.numero_registre))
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
        Some(serde_json::json!({ "personne_id": id, "sacrement": f.sacrement_code })),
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
    u.exiger(u.peut_ecrire_sacrements())?;
    verifier_personne(&etat.pool, &u, id).await?;
    let mut tx = etat.pool.begin().await?;
    let code: Option<String> = sqlx::query_scalar(
        "DELETE FROM sacrement_recu WHERE id = $1 AND personne_id = $2 RETURNING sacrement_code",
    )
    .bind(sid)
    .bind(id)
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
