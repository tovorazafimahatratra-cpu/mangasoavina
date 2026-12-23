//! Authentification : mots de passe Argon2id, sessions en base, cookie
//! HttpOnly + SameSite=Strict, verrouillage après échecs, contrôle d'origine
//! des requêtes d'écriture (protection CSRF).

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use askama::Template;
use axum::Form;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::AppState;
use crate::erreur::{AppError, Resultat};
use crate::i18n::{Langue, Tr};
use crate::modele::RoleUtilisateur;
use crate::web::{Ctx, html};

pub const COOKIE_SESSION: &str = "msid";
pub const COOKIE_LANGUE: &str = "langue";
pub const LONGUEUR_MIN_MOT_DE_PASSE: usize = 12;
const ECHECS_AVANT_VERROU: i32 = 5;
const VERROU_MINUTES: i32 = 15;

// ------------------------------------------------------------ Mots de passe

pub fn hacher_mot_de_passe(mot_de_passe: &str) -> anyhow::Result<String> {
    Argon2::default()
        .hash_password(mot_de_passe.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("hachage impossible : {e}"))
}

pub fn verifier_mot_de_passe(mot_de_passe: &str, hash: &str) -> bool {
    Argon2::default()
        .verify_password(mot_de_passe.as_bytes(), hash)
        .is_ok()
}

/// Hachage valide d'un mot de passe aléatoire, utilisé pour que la réponse
/// prenne le même temps quand l'identifiant n'existe pas.
static HASH_FACTICE: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| hacher_mot_de_passe("mot-de-passe-factice-0000").unwrap());

// ------------------------------------------------------------------ Cookies

pub fn lire_cookie<'a>(entetes: &'a HeaderMap, nom: &str) -> Option<&'a str> {
    entetes
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|paire| paire.trim().split_once('='))
        .find(|(n, _)| *n == nom)
        .map(|(_, v)| v)
}

fn cookie(nom: &str, valeur: &str, secure: bool, max_age: Option<i64>) -> HeaderValue {
    let mut c = format!("{nom}={valeur}; Path=/; HttpOnly; SameSite=Strict");
    if secure {
        c.push_str("; Secure");
    }
    if let Some(s) = max_age {
        c.push_str(&format!("; Max-Age={s}"));
    }
    HeaderValue::from_str(&c).expect("cookie ASCII")
}

fn hacher_jeton(jeton: &str) -> String {
    hex::encode(Sha256::digest(jeton.as_bytes()))
}

fn nouveau_jeton() -> anyhow::Result<String> {
    let mut octets = [0u8; 32];
    getrandom::fill(&mut octets).map_err(|e| anyhow::anyhow!("aléa indisponible : {e}"))?;
    Ok(hex::encode(octets))
}

// -------------------------------------------------- Utilisateur connecté

/// Utilisateur authentifié. L'extraire dans un gestionnaire rend la page
/// accessible aux seuls utilisateurs connectés.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Utilisateur {
    pub id: Uuid,
    pub identifiant: String,
    pub nom_complet: String,
    pub role: RoleUtilisateur,
    pub quartier_id: Option<Uuid>,
    pub apv_id: Option<Uuid>,
    pub langue: String,
}

impl Utilisateur {
    pub fn tr(&self) -> Tr {
        Tr::new(Langue::depuis_code(&self.langue).unwrap_or_default())
    }

    pub fn est_admin(&self) -> bool {
        self.role == RoleUtilisateur::Admin
    }

    /// Création et modification des familles et personnes (recensement).
    pub fn peut_ecrire_recensement(&self) -> bool {
        matches!(
            self.role,
            RoleUtilisateur::Admin
                | RoleUtilisateur::Secretariat
                | RoleUtilisateur::RespQuartier
                | RoleUtilisateur::RespApv
        )
    }

    /// Marquer une famille « vérifiée » : le responsable d'APV fait la saisie,
    /// mais la vérification revient à un autre profil.
    pub fn peut_verifier_famille(&self) -> bool {
        self.peut_ecrire_recensement() && self.role != RoleUtilisateur::RespApv
    }

    /// Saisie des sacrements reçus (registres sacramentels).
    pub fn peut_ecrire_sacrements(&self) -> bool {
        matches!(
            self.role,
            RoleUtilisateur::Admin | RoleUtilisateur::Pretre | RoleUtilisateur::Secretariat
        )
    }

    /// Statistiques de la paroisse : comptes à l'échelle de toute l'église.
    pub fn peut_voir_statistiques(&self) -> bool {
        self.quartier_id.is_none() && self.apv_id.is_none()
    }

    /// Bilan annuel (photo de l'année, chiffres des années passées, taux de participation).
    pub fn peut_saisir_bilan(&self) -> bool {
        matches!(
            self.role,
            RoleUtilisateur::Admin | RoleUtilisateur::Secretariat
        )
    }

    /// Doublons de familles : passer outre l'avertissement « famille
    /// semblable » et fusionner deux familles saisies deux fois.
    pub fn peut_gerer_doublons_famille(&self) -> bool {
        matches!(
            self.role,
            RoleUtilisateur::Admin | RoleUtilisateur::Secretariat
        )
    }

    /// Numéro, QR code et carte à imprimer de la famille : réservés à
    /// l'équipe de la paroisse, pas aux responsables de quartier ou d'APV.
    pub fn peut_voir_carte_famille(&self) -> bool {
        !matches!(
            self.role,
            RoleUtilisateur::RespQuartier | RoleUtilisateur::RespApv
        )
    }

    pub fn exiger(&self, autorise: bool) -> Resultat<()> {
        if autorise {
            Ok(())
        } else {
            Err(AppError::Interdit)
        }
    }
}

/// Rejet quand aucune session valide : redirection vers la connexion
/// (via `HX-Redirect` pour les requêtes htmx).
pub struct ConnexionRequise {
    htmx: bool,
}

impl IntoResponse for ConnexionRequise {
    fn into_response(self) -> Response {
        if self.htmx {
            (StatusCode::UNAUTHORIZED, [("HX-Redirect", "/connexion")]).into_response()
        } else {
            Redirect::to("/connexion").into_response()
        }
    }
}

impl FromRequestParts<AppState> for Utilisateur {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        etat: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if let Some(u) = parts.extensions.get::<Utilisateur>() {
            return Ok(u.clone());
        }
        let htmx = parts.headers.contains_key("HX-Request");
        let Some(jeton) = lire_cookie(&parts.headers, COOKIE_SESSION) else {
            return Err(ConnexionRequise { htmx }.into_response());
        };
        let utilisateur = sqlx::query_as::<_, Utilisateur>(
            "UPDATE session s SET derniere_activite = now()
             FROM utilisateur u
             WHERE s.jeton_hash = $1 AND u.id = s.utilisateur_id AND u.actif
               AND s.derniere_activite > now() - make_interval(mins => $2)
             RETURNING u.id, u.identifiant, u.nom_complet, u.role, u.quartier_id, u.apv_id, u.langue",
        )
        .bind(hacher_jeton(jeton))
        .bind(etat.config.inactivite_minutes as i32)
        .fetch_optional(&etat.pool)
        .await
        .map_err(|e| AppError::from(e).into_response())?;
        match utilisateur {
            Some(u) => {
                parts.extensions.insert(u.clone());
                Ok(u)
            }
            None => Err(ConnexionRequise { htmx }.into_response()),
        }
    }
}

/// Langue d'un visiteur non connecté : cookie, puis Accept-Language.
pub fn langue_visiteur(entetes: &HeaderMap) -> Langue {
    lire_cookie(entetes, COOKIE_LANGUE)
        .and_then(Langue::depuis_code)
        .or_else(|| {
            entetes
                .get(header::ACCEPT_LANGUAGE)
                .and_then(|v| v.to_str().ok())
                .map(Langue::depuis_accept_language)
        })
        .unwrap_or_default()
}

// ------------------------------------------------------- Protection CSRF

fn hote_de(url: &str) -> Option<&str> {
    let reste = url.split_once("://").map(|(_, r)| r)?;
    Some(reste.split('/').next().unwrap_or(reste))
}

/// Refuse toute requête d'écriture dont l'origine n'est pas le site lui-même.
/// Complète le cookie SameSite=Strict.
pub async fn controle_origine(requete: Request, next: Next) -> Response {
    if matches!(
        *requete.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        return next.run(requete).await;
    }
    let entetes = requete.headers();
    let hote = entetes.get(header::HOST).and_then(|v| v.to_str().ok());
    let origine = entetes
        .get(header::ORIGIN)
        .or_else(|| entetes.get(header::REFERER))
        .and_then(|v| v.to_str().ok())
        .and_then(hote_de);
    match (hote, origine) {
        (Some(h), Some(o)) if h.eq_ignore_ascii_case(o) => next.run(requete).await,
        _ => {
            tracing::warn!(?hote, ?origine, "requête d'écriture d'origine refusée");
            AppError::Interdit.into_response()
        }
    }
}

// ------------------------------------------------------- Pages connexion

#[derive(Template)]
#[template(path = "connexion.html")]
struct PageConnexion {
    ctx: Ctx,
    identifiant: String,
    erreur: Option<String>,
}

pub async fn page_connexion(entetes: HeaderMap) -> Resultat<Response> {
    let ctx = Ctx::anonyme(langue_visiteur(&entetes));
    html(PageConnexion {
        ctx,
        identifiant: String::new(),
        erreur: None,
    })
}

#[derive(Deserialize)]
pub struct FormConnexion {
    identifiant: String,
    mot_de_passe: String,
}

#[derive(sqlx::FromRow)]
struct CompteConnexion {
    id: Uuid,
    mot_de_passe_hash: String,
    langue: String,
    actif: bool,
    verrouille: bool,
}

pub async fn connexion(
    State(etat): State<AppState>,
    entetes: HeaderMap,
    Form(f): Form<FormConnexion>,
) -> Resultat<Response> {
    let tr = Tr::new(langue_visiteur(&entetes));
    let identifiant = f.identifiant.trim().to_owned();
    let compte = sqlx::query_as::<_, CompteConnexion>(
        "SELECT id, mot_de_passe_hash, langue, actif,
                coalesce(verrouille_jusqua > now(), false) AS verrouille
         FROM utilisateur WHERE lower(identifiant) = lower($1)",
    )
    .bind(&identifiant)
    .fetch_optional(&etat.pool)
    .await?;

    let hash = compte
        .as_ref()
        .map(|c| c.mot_de_passe_hash.clone())
        .unwrap_or_else(|| HASH_FACTICE.clone());
    let mot_de_passe = f.mot_de_passe;
    let correct = tokio::task::spawn_blocking(move || verifier_mot_de_passe(&mot_de_passe, &hash))
        .await
        .map_err(anyhow::Error::from)?;

    let echec = |cle: &str| {
        html(PageConnexion {
            ctx: Ctx::anonyme(tr.langue),
            identifiant: identifiant.clone(),
            erreur: Some(tr.t(cle)),
        })
    };

    let Some(compte) = compte else {
        return echec("connexion-erreur");
    };
    if compte.verrouille {
        return echec("connexion-verrouille");
    }
    if !correct || !compte.actif {
        sqlx::query(
            "UPDATE utilisateur SET
               echecs_connexion = CASE WHEN echecs_connexion + 1 >= $2 THEN 0 ELSE echecs_connexion + 1 END,
               verrouille_jusqua = CASE WHEN echecs_connexion + 1 >= $2
                                        THEN now() + make_interval(mins => $3) ELSE verrouille_jusqua END
             WHERE id = $1",
        )
        .bind(compte.id)
        .bind(ECHECS_AVANT_VERROU)
        .bind(VERROU_MINUTES)
        .execute(&etat.pool)
        .await?;
        crate::audit::tracer(
            &etat.pool,
            Some(compte.id),
            "echec_connexion",
            "utilisateur",
            Some(compte.id),
            None,
        )
        .await?;
        return echec("connexion-erreur");
    }

    let jeton = nouveau_jeton()?;
    let mut tx = etat.pool.begin().await?;
    sqlx::query(
        "UPDATE utilisateur SET echecs_connexion = 0, verrouille_jusqua = NULL WHERE id = $1",
    )
    .bind(compte.id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM session WHERE derniere_activite < now() - interval '1 day'")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO session (jeton_hash, utilisateur_id) VALUES ($1, $2)")
        .bind(hacher_jeton(&jeton))
        .bind(compte.id)
        .execute(&mut *tx)
        .await?;
    crate::audit::tracer(
        &mut *tx,
        Some(compte.id),
        "connexion",
        "utilisateur",
        Some(compte.id),
        None,
    )
    .await?;
    tx.commit().await?;

    let secure = etat.config.cookie_secure;
    let mut reponse = Redirect::to("/").into_response();
    let h = reponse.headers_mut();
    h.append(
        header::SET_COOKIE,
        cookie(COOKIE_SESSION, &jeton, secure, None),
    );
    h.append(
        header::SET_COOKIE,
        cookie(COOKIE_LANGUE, &compte.langue, secure, Some(31_536_000)),
    );
    Ok(reponse)
}

pub async fn deconnexion(State(etat): State<AppState>, entetes: HeaderMap) -> Resultat<Response> {
    if let Some(jeton) = lire_cookie(&entetes, COOKIE_SESSION) {
        sqlx::query("DELETE FROM session WHERE jeton_hash = $1")
            .bind(hacher_jeton(jeton))
            .execute(&etat.pool)
            .await?;
    }
    let mut reponse = Redirect::to("/connexion").into_response();
    reponse.headers_mut().append(
        header::SET_COOKIE,
        cookie(COOKIE_SESSION, "", etat.config.cookie_secure, Some(0)),
    );
    Ok(reponse)
}

#[derive(Deserialize)]
pub struct FormLangue {
    langue: String,
    #[serde(default)]
    retour: String,
}

/// Change la langue de l'interface (cookie et, si connecté, préférence du compte).
pub async fn changer_langue(
    State(etat): State<AppState>,
    utilisateur: Option<Utilisateur>,
    entetes: HeaderMap,
    Form(f): Form<FormLangue>,
) -> Resultat<Response> {
    let langue =
        Langue::depuis_code(&f.langue).ok_or_else(|| AppError::Invalide("langue".into()))?;
    if let Some(u) = utilisateur {
        sqlx::query("UPDATE utilisateur SET langue = $1 WHERE id = $2")
            .bind(langue.code())
            .bind(u.id)
            .execute(&etat.pool)
            .await?;
    }
    // Retour à la page d'origine : champ `retour`, sinon chemin du Referer.
    let referer = entetes
        .get(header::REFERER)
        .and_then(|v| v.to_str().ok())
        .and_then(|r| r.split_once("://"))
        .and_then(|(_, reste)| reste.find('/').map(|i| reste[i..].to_owned()));
    let candidat = if f.retour.is_empty() {
        referer.unwrap_or_default()
    } else {
        f.retour
    };
    let retour = if candidat.starts_with('/') && !candidat.starts_with("//") {
        candidat
    } else {
        "/".into()
    };
    let mut reponse = Redirect::to(&retour).into_response();
    reponse.headers_mut().append(
        header::SET_COOKIE,
        cookie(
            COOKIE_LANGUE,
            langue.code(),
            etat.config.cookie_secure,
            Some(31_536_000),
        ),
    );
    Ok(reponse)
}

impl axum::extract::OptionalFromRequestParts<AppState> for Utilisateur {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        etat: &AppState,
    ) -> Result<Option<Self>, Self::Rejection> {
        Ok(
            <Utilisateur as FromRequestParts<AppState>>::from_request_parts(parts, etat)
                .await
                .ok(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hachage_et_verification() {
        let h = hacher_mot_de_passe("un mot de passe assez long").unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verifier_mot_de_passe("un mot de passe assez long", &h));
        assert!(!verifier_mot_de_passe("mauvais", &h));
    }

    #[test]
    fn lecture_cookie() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            HeaderValue::from_static("a=1; msid=abc; langue=mg"),
        );
        assert_eq!(lire_cookie(&h, "msid"), Some("abc"));
        assert_eq!(lire_cookie(&h, "langue"), Some("mg"));
        assert_eq!(lire_cookie(&h, "x"), None);
    }

    #[test]
    fn hote_origine() {
        assert_eq!(hote_de("https://exemple.mg/familles"), Some("exemple.mg"));
        assert_eq!(hote_de("http://localhost:8080"), Some("localhost:8080"));
        assert_eq!(hote_de("pas-une-url"), None);
    }
}
