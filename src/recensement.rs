//! Questionnaire guidé d'enregistrement d'une famille, étape par étape :
//! foyer, chef de famille, conjoint, enfants, autres personnes, vérification.
//!
//! Chaque personne est enregistrée dès que son étape est validée : une
//! coupure de réseau en cours de questionnaire ne fait perdre que l'étape
//! en cours, et l'on reprend où l'on s'était arrêté.

use askama::Template;
use axum::Form;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use uuid::Uuid;

use crate::AppState;
use crate::audit::tracer;
use crate::auth::Utilisateur;
use crate::doublons::{FamilleSemblable, NouvelleFamille, controler_creation};
use crate::erreur::{AppError, Resultat};
use crate::familles::{Membre, erreur_role_pris, membres_famille, role_disponible, roles_occupes};
use crate::modele::{ApvAvecQuartier, RoleFamille, Sexe};
use crate::perimetre::{apvs_visibles, verifier_apv, verifier_famille};
use crate::personnes::{
    Doublon, FormPersonne, SacrementCoche, chercher_doublons, inserer_personne, role_famille,
    sacrements_a_cocher, sacrements_coches, sacrements_pour, valider,
};
use crate::personnes::{SacrementDeclare, Saisie};
use crate::web::{Ctx, html, texte, uuid_opt};

/// Étapes affichées dans la barre de progression.
pub const ETAPES: &[&str] = &[
    "questionnaire-etape-foyer",
    "questionnaire-etape-chef",
    "questionnaire-etape-conjoint",
    "questionnaire-etape-enfants",
    "questionnaire-etape-autres",
    "questionnaire-etape-verification",
];

#[derive(Clone, Copy, PartialEq)]
pub enum Etape {
    Chef,
    Conjoint,
    Enfants,
    Autres,
}

impl Etape {
    fn numero(self) -> usize {
        match self {
            Etape::Chef => 1,
            Etape::Conjoint => 2,
            Etape::Enfants => 3,
            Etape::Autres => 4,
        }
    }
    fn chemin(self) -> &'static str {
        match self {
            Etape::Chef => "chef",
            Etape::Conjoint => "conjoint",
            Etape::Enfants => "enfants",
            Etape::Autres => "autres",
        }
    }
    /// Étape suivante (chemin relatif à `/recensement/{id}/`).
    fn suivante(self) -> &'static str {
        match self {
            Etape::Chef => "conjoint",
            Etape::Conjoint => "enfants",
            Etape::Enfants => "autres",
            Etape::Autres => "fin",
        }
    }
    fn question(self) -> &'static str {
        match self {
            Etape::Chef => "questionnaire-question-chef",
            Etape::Conjoint => "questionnaire-question-conjoint",
            Etape::Enfants => "questionnaire-question-enfant",
            Etape::Autres => "questionnaire-question-autre",
        }
    }
    /// Plusieurs personnes possibles à cette étape.
    fn repetable(self) -> bool {
        matches!(self, Etape::Enfants | Etape::Autres)
    }
}

// ------------------------------------------------------------ Étape 1 : foyer

#[derive(Deserialize, Default)]
pub struct Foyer {
    #[serde(default)]
    pub apv: String,
    #[serde(default)]
    pub repere_adresse: String,
    #[serde(default)]
    pub telephone: String,
}

#[derive(Template)]
#[template(path = "recensement/foyer.html")]
struct PageFoyer {
    ctx: Ctx,
    etapes: &'static [&'static str],
    courante: usize,
    foyer: Foyer,
    apvs: Vec<ApvAvecQuartier>,
}

pub async fn foyer(
    State(etat): State<AppState>,
    u: Utilisateur,
    Query(mut foyer): Query<Foyer>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    let apvs = apvs_visibles(&etat.pool, &u).await?;
    if foyer.apv.is_empty() && apvs.len() == 1 {
        foyer.apv = apvs[0].id.to_string();
    }
    html(PageFoyer {
        ctx: Ctx::new(&u, "familles"),
        etapes: ETAPES,
        courante: 0,
        foyer,
        apvs,
    })
}

// ------------------------------------------------- Étapes des personnes

#[derive(Template)]
#[template(path = "recensement/personne.html")]
struct PagePersonne {
    ctx: Ctx,
    etapes: &'static [&'static str],
    courante: usize,
    /// `None` à l'étape du chef : la famille n'existe pas encore.
    famille_id: Option<Uuid>,
    famille_nom: String,
    /// Données du foyer reportées à l'étape du chef.
    foyer: Foyer,
    etape: &'static str,
    question: &'static str,
    /// Libellé du lien « passer cette étape ».
    etape_passer: &'static str,
    repetable: bool,
    suivante: &'static str,
    roles: Vec<RoleFamille>,
    deja: Vec<Membre>,
    form: FormPersonne,
    sacrements: Vec<SacrementCoche>,
    organisations: crate::organisations::OrganisationsCochees,
    erreurs: Vec<String>,
    doublons: Vec<Doublon>,
    /// Familles déjà enregistrées qui ressemblent à celle du chef saisi.
    semblables: Vec<FamilleSemblable>,
}

fn roles_de(etape: Etape) -> Vec<RoleFamille> {
    match etape {
        Etape::Chef => vec![RoleFamille::Chef],
        Etape::Conjoint => vec![RoleFamille::Conjoint],
        Etape::Enfants => vec![RoleFamille::Enfant],
        Etape::Autres => vec![RoleFamille::AutreParent, RoleFamille::ACharge],
    }
}

/// Codes des sacrements proposés à une étape (les plus larges si plusieurs rôles).
fn codes_de(etape: Etape) -> &'static [&'static str] {
    match etape {
        Etape::Enfants => sacrements_pour(RoleFamille::Enfant),
        _ => sacrements_pour(RoleFamille::Chef),
    }
}

struct Contexte<'a> {
    etat: &'a AppState,
    u: &'a Utilisateur,
    etape: Etape,
    famille_id: Option<Uuid>,
    foyer: Foyer,
}

impl Contexte<'_> {
    async fn rendre(
        self,
        form: FormPersonne,
        erreurs: Vec<String>,
        doublons: Vec<Doublon>,
        semblables: Vec<FamilleSemblable>,
    ) -> Resultat<Response> {
        let (famille_nom, deja) = match self.famille_id {
            Some(id) => {
                let nom: String = sqlx::query_scalar("SELECT nom_usuel FROM famille WHERE id = $1")
                    .bind(id)
                    .fetch_one(&self.etat.pool)
                    .await?;
                let roles = roles_de(self.etape);
                let deja = membres_famille(&self.etat.pool, id)
                    .await?
                    .into_iter()
                    .filter(|m| m.fin.is_none() && roles.contains(&m.role))
                    .collect();
                (nom, deja)
            }
            None => (String::new(), vec![]),
        };
        let sacrements = sacrements_a_cocher(&self.etat.pool, codes_de(self.etape), &form).await?;
        let organisations = crate::organisations::a_cocher(&self.etat.pool, &form.autres).await?;
        html(PagePersonne {
            ctx: Ctx::new(self.u, "familles"),
            etapes: ETAPES,
            courante: self.etape.numero(),
            famille_id: self.famille_id,
            famille_nom,
            foyer: self.foyer,
            etape: self.etape.chemin(),
            question: self.etape.question(),
            etape_passer: match self.etape {
                Etape::Conjoint => "questionnaire-passer-conjoint",
                Etape::Enfants => "questionnaire-passer-enfants",
                _ => "questionnaire-passer-autres",
            },
            repetable: self.etape.repetable(),
            suivante: self.etape.suivante(),
            roles: roles_de(self.etape),
            deja,
            form,
            sacrements,
            organisations,
            erreurs,
            doublons,
            semblables,
        })
    }
}

/// Chef de famille actuel : nom, sexe et sacrement du mariage, pour
/// préremplir les étapes suivantes.
async fn chef(
    etat: &AppState,
    famille_id: Uuid,
) -> Resultat<Option<(String, Sexe, Option<String>)>> {
    Ok(sqlx::query_as::<_, (String, Sexe, Option<String>)>(
        "SELECT p.nom, p.sexe,
                (SELECT s.sacrement_code FROM sacrement_recu s WHERE s.personne_id = p.id
                   AND s.sacrement_code IN ('mariage', 'mariage_disparite') ORDER BY s.cree_le LIMIT 1)
         FROM appartenance_famille af JOIN personne p ON p.id = af.personne_id
         WHERE af.famille_id = $1 AND af.fin IS NULL AND af.role = 'chef'
         ORDER BY p.statut IN ('decede', 'parti'), af.debut LIMIT 1",
    )
    .bind(famille_id)
    .fetch_optional(&etat.pool)
    .await?)
}

/// Formulaire vide préparé pour une étape.
async fn form_initial(etat: &AppState, famille_id: Uuid, etape: Etape) -> Resultat<FormPersonne> {
    let mut form = FormPersonne {
        role: roles_de(etape)[0].code().into(),
        ..Default::default()
    };
    if let Some((nom, sexe, marie)) = chef(etat, famille_id).await? {
        match etape {
            Etape::Conjoint => {
                form.sexe = if sexe == Sexe::M { "F" } else { "M" }.into();
                if let Some(code) = marie {
                    form.autres.insert(format!("sac_{code}"), "1".into());
                }
            }
            Etape::Enfants => form.nom = nom,
            _ => {}
        }
    }
    Ok(form)
}

pub async fn page_chef(
    State(etat): State<AppState>,
    u: Utilisateur,
    Query(foyer): Query<Foyer>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    let apv = uuid_opt(&foyer.apv)?.ok_or_else(|| AppError::Invalide("APV".into()))?;
    verifier_apv(&etat.pool, &u, apv).await?;
    let form = FormPersonne {
        role: "chef".into(),
        ..Default::default()
    };
    Contexte {
        etat: &etat,
        u: &u,
        etape: Etape::Chef,
        famille_id: None,
        foyer,
    }
    .rendre(form, vec![], vec![], vec![])
    .await
}

pub async fn page_etape(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path((id, etape)): Path<(Uuid, String)>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_famille(&etat.pool, &u, id).await?;
    let etape = etape_de(&etape)?;
    if etape == Etape::Conjoint
        && roles_occupes(&etat.pool, id, None)
            .await?
            .contains(&RoleFamille::Conjoint)
    {
        return Ok(Redirect::to(&format!("/recensement/{id}/enfants")).into_response());
    }
    let form = form_initial(&etat, id, etape).await?;
    Contexte {
        etat: &etat,
        u: &u,
        etape,
        famille_id: Some(id),
        foyer: Foyer::default(),
    }
    .rendre(form, vec![], vec![], vec![])
    .await
}

fn etape_de(chemin: &str) -> Resultat<Etape> {
    match chemin {
        "conjoint" => Ok(Etape::Conjoint),
        "enfants" => Ok(Etape::Enfants),
        "autres" => Ok(Etape::Autres),
        _ => Err(AppError::Introuvable),
    }
}

/// Personne validée, prête à être enregistrée.
type Valide = (Saisie, RoleFamille, Vec<SacrementDeclare>);

/// Valide la personne saisie ; renvoie la page à réafficher en cas
/// d'erreur ou de doublon possible.
async fn valider_etape(
    cx: &Contexte<'_>,
    form: &FormPersonne,
) -> Resultat<Result<Valide, (Vec<String>, Vec<Doublon>)>> {
    let tr = cx.u.tr();
    let liste = sacrements_a_cocher(&cx.etat.pool, codes_de(cx.etape), form).await?;
    let mut erreurs = vec![];
    let saisie = valider(form, &tr).map_err(|e| erreurs.extend(e)).ok();
    let sacrements = sacrements_coches(&liste, &tr)
        .map_err(|e| erreurs.extend(e))
        .ok();
    let role = role_famille(&form.role).filter(|r| roles_de(cx.etape).contains(r));
    if role.is_none() {
        erreurs.push(tr.t("erreur-role-requis"));
    }
    let (Some(saisie), Some(sacrements), Some(role), true) =
        (saisie, sacrements, role, erreurs.is_empty())
    else {
        return Ok(Err((erreurs, vec![])));
    };
    if form.confirmer_doublon.is_empty() {
        let doublons = chercher_doublons(cx.etat, &saisie).await?;
        if !doublons.is_empty() {
            return Ok(Err((vec![], doublons)));
        }
    }
    let sacrements = sacrements
        .into_iter()
        .filter(|s| sacrements_pour(role).contains(&s.0.as_str()))
        .collect();
    Ok(Ok((saisie, role, sacrements)))
}

/// Nom usuel du foyer : nom et premier prénom du chef, par exemple « RAKOTO Jean ».
fn nom_usuel_de(chef: &Saisie) -> String {
    match chef
        .prenoms
        .as_deref()
        .and_then(|p| p.split_whitespace().next())
    {
        Some(p) => format!("{} {}", chef.nom, p),
        None => chef.nom.clone(),
    }
}

/// Étape du chef : crée la famille et son chef dans la même transaction.
pub async fn enregistrer_chef(
    State(etat): State<AppState>,
    u: Utilisateur,
    Form(form): Form<FormPersonne>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    let get = |cle: &str| form.autres.get(cle).cloned().unwrap_or_default();
    let foyer = Foyer {
        apv: get("foyer_apv"),
        repere_adresse: get("foyer_repere_adresse"),
        telephone: get("foyer_telephone"),
    };
    let apv = uuid_opt(&foyer.apv)?.ok_or_else(|| AppError::Invalide("APV".into()))?;
    verifier_apv(&etat.pool, &u, apv).await?;
    let cx = Contexte {
        etat: &etat,
        u: &u,
        etape: Etape::Chef,
        famille_id: None,
        foyer,
    };
    // Famille déjà enregistrée ? Contrôlé en même temps que les doublons de
    // personnes, pour n'afficher qu'un seul avertissement.
    let confirmer_famille = form
        .autres
        .get("confirmer_famille")
        .is_some_and(|v| !v.is_empty());
    let semblables = match valider(&form, &u.tr()) {
        Ok(s) => {
            let nom_usuel = nom_usuel_de(&s);
            let telephones = [texte(&cx.foyer.telephone), s.telephone.clone()]
                .into_iter()
                .flatten()
                .collect();
            let nouvelle = NouvelleFamille {
                apv,
                nom_usuel: &nom_usuel,
                chef: Some((&s.nom, s.prenoms.as_deref(), s.date_naissance)),
                telephones,
            };
            controler_creation(&etat.pool, &u, &nouvelle, confirmer_famille).await?
        }
        Err(_) => vec![],
    };
    let (saisie, role, sacrements) = match valider_etape(&cx, &form).await? {
        Ok(v) => v,
        Err((erreurs, doublons)) => return cx.rendre(form, erreurs, doublons, semblables).await,
    };
    if !semblables.is_empty() {
        return cx.rendre(form, vec![], vec![], semblables).await;
    }
    let doublon_confirme = confirmer_famille && u.peut_gerer_doublons_famille();
    let nom_usuel = nom_usuel_de(&saisie);
    let famille_id = Uuid::now_v7();
    let mut tx = etat.pool.begin().await?;
    sqlx::query(
        "INSERT INTO famille (id, nom_usuel, repere_adresse, telephone) VALUES ($1, $2, $3, $4)",
    )
    .bind(famille_id)
    .bind(&nom_usuel)
    .bind(texte(&cx.foyer.repere_adresse))
    .bind(texte(&cx.foyer.telephone).or_else(|| saisie.telephone.clone()))
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO famille_apv (famille_id, apv_id, debut) VALUES ($1, $2, current_date)",
    )
    .bind(famille_id)
    .bind(apv)
    .execute(&mut *tx)
    .await?;
    tracer(
        &mut *tx,
        Some(u.id),
        "creation",
        "famille",
        Some(famille_id),
        Some(serde_json::json!({ "nom_usuel": nom_usuel, "apv_id": apv, "questionnaire": true, "doublon_confirme": doublon_confirme })),
    )
    .await?;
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
    Ok(Redirect::to(&format!("/recensement/{famille_id}/conjoint")).into_response())
}

pub async fn enregistrer_etape(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path((id, etape)): Path<(Uuid, String)>,
    Form(form): Form<FormPersonne>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_famille(&etat.pool, &u, id).await?;
    let etape = etape_de(&etape)?;
    let cx = Contexte {
        etat: &etat,
        u: &u,
        etape,
        famille_id: Some(id),
        foyer: Foyer::default(),
    };
    let (saisie, role, sacrements) = match valider_etape(&cx, &form).await? {
        Ok(v) => v,
        Err((erreurs, doublons)) => return cx.rendre(form, erreurs, doublons, vec![]).await,
    };
    let mut tx = etat.pool.begin().await?;
    if !role_disponible(&mut tx, id, role, None).await? {
        drop(tx);
        let erreurs = vec![erreur_role_pris(&u.tr(), role)];
        return cx.rendre(form, erreurs, vec![], vec![]).await;
    }
    let organisations = crate::organisations::cochees(&form.autres);
    inserer_personne(&mut tx, &u, &saisie, id, role, &sacrements, &organisations).await?;
    tx.commit().await?;
    // « Ajouter un autre » reste sur l'étape, sinon on passe à la suivante.
    let suite = if etape.repetable() && form.autres.get("suite").is_some_and(|s| s == "encore") {
        etape.chemin()
    } else {
        etape.suivante()
    };
    Ok(Redirect::to(&format!("/recensement/{id}/{suite}")).into_response())
}

// ------------------------------------------------- Étape finale : vérification

#[derive(Template)]
#[template(path = "recensement/fin.html")]
struct PageFin {
    ctx: Ctx,
    etapes: &'static [&'static str],
    courante: usize,
    famille_id: Uuid,
    famille_nom: String,
    lieu: String,
    verifiee: bool,
    membres: Vec<Membre>,
}

pub async fn page_fin(
    State(etat): State<AppState>,
    u: Utilisateur,
    Path(id): Path<Uuid>,
) -> Resultat<Response> {
    u.exiger(u.peut_ecrire_recensement())?;
    verifier_famille(&etat.pool, &u, id).await?;
    let (famille_nom, lieu, verifiee): (String, String, bool) = sqlx::query_as(
        "SELECT f.nom_usuel, q.nom || ' / ' || a.nom || coalesce(' · ' || f.repere_adresse, ''),
                f.verifiee_le IS NOT NULL
         FROM famille f
         JOIN famille_apv fa ON fa.famille_id = f.id AND fa.fin IS NULL
         JOIN apv a ON a.id = fa.apv_id JOIN quartier q ON q.id = a.quartier_id
         WHERE f.id = $1",
    )
    .bind(id)
    .fetch_one(&etat.pool)
    .await?;
    let membres = membres_famille(&etat.pool, id)
        .await?
        .into_iter()
        .filter(|m| m.fin.is_none())
        .collect();
    html(PageFin {
        ctx: Ctx::new(&u, "familles"),
        etapes: ETAPES,
        courante: 5,
        famille_id: id,
        famille_nom,
        lieu,
        verifiee,
        membres,
    })
}
