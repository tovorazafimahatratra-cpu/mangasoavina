//! Tests de bout en bout : requêtes HTTP sur l'application complète, contre
//! une base PostgreSQL de test créée par `sqlx::test` (DATABASE_URL requis).

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use mangasoavina::config::Config;
use mangasoavina::init::{ParamsInit, initialiser};
use mangasoavina::{AppState, app};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const HOTE: &str = "mangasoavina.test";
const MDP: &str = "mot de passe de test";

struct Territoire {
    apv1: Uuid,
    apv2: Uuid,
    quartier1: Uuid,
}

async fn preparer(pool: &PgPool) -> Territoire {
    initialiser(
        pool,
        &ParamsInit {
            eglise: "Paroisse test".into(),
            code: "TEST".into(),
            identifiant: "admin".into(),
            nom_complet: "Administrateur".into(),
            mot_de_passe: MDP.into(),
        },
    )
    .await
    .unwrap();
    let (q1, q2, a1, a2) = (
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
    );
    sqlx::query(
        "INSERT INTO quartier (id, eglise_id, nom) SELECT $1, id, 'Quartier 1' FROM eglise;
         ",
    )
    .bind(q1)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO quartier (id, eglise_id, nom) SELECT $1, id, 'Quartier 2' FROM eglise",
    )
    .bind(q2)
    .execute(pool)
    .await
    .unwrap();
    for (a, q, nom) in [(a1, q1, "APV Saint-Joseph"), (a2, q2, "APV Sainte-Marie")] {
        sqlx::query("INSERT INTO apv (id, quartier_id, nom) VALUES ($1, $2, $3)")
            .bind(a)
            .bind(q)
            .bind(nom)
            .execute(pool)
            .await
            .unwrap();
    }
    let hash = mangasoavina::auth::hacher_mot_de_passe(MDP).unwrap();
    sqlx::query(
        "INSERT INTO utilisateur (id, identifiant, nom_complet, mot_de_passe_hash, role, quartier_id, langue)
         VALUES ($1, 'resp1', 'Responsable Q1', $2, 'resp_quartier', $3, 'mg')",
    )
    .bind(Uuid::now_v7())
    .bind(hash)
    .bind(q1)
    .execute(pool)
    .await
    .unwrap();
    Territoire {
        apv1: a1,
        apv2: a2,
        quartier1: q1,
    }
}

struct Client {
    app: Router,
    cookie: Option<String>,
}

struct Rep {
    statut: StatusCode,
    location: Option<String>,
    corps: String,
}

impl Client {
    fn new(pool: &PgPool) -> Client {
        let etat = AppState {
            pool: pool.clone(),
            config: Arc::new(Config::test()),
        };
        Client {
            app: app(etat),
            cookie: None,
        }
    }

    async fn envoyer(&mut self, req: Request<Body>) -> Rep {
        let rep = self.app.clone().oneshot(req).await.unwrap();
        let statut = rep.status();
        let location = rep
            .headers()
            .get(header::LOCATION)
            .map(|v| v.to_str().unwrap().to_owned());
        for c in rep.headers().get_all(header::SET_COOKIE) {
            let c = c.to_str().unwrap();
            if let Some(v) = c.strip_prefix("msid=") {
                self.cookie = Some(format!("msid={}", v.split(';').next().unwrap()));
            }
        }
        let corps = String::from_utf8(rep.into_body().collect().await.unwrap().to_bytes().to_vec())
            .unwrap();
        Rep {
            statut,
            location,
            corps,
        }
    }

    async fn get(&mut self, chemin: &str) -> Rep {
        let mut req = Request::get(chemin).header(header::HOST, HOTE);
        if let Some(c) = &self.cookie {
            req = req.header(header::COOKIE, c);
        }
        self.envoyer(req.body(Body::empty()).unwrap()).await
    }

    async fn post(&mut self, chemin: &str, champs: &[(&str, &str)]) -> Rep {
        let corps = champs
            .iter()
            .map(|(k, v)| format!("{}={}", k, encoder(v)))
            .collect::<Vec<_>>()
            .join("&");
        let mut req = Request::post(chemin)
            .header(header::HOST, HOTE)
            .header(header::ORIGIN, format!("https://{HOTE}"))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        if let Some(c) = &self.cookie {
            req = req.header(header::COOKIE, c);
        }
        self.envoyer(req.body(Body::from(corps)).unwrap()).await
    }

    async fn connexion(&mut self, identifiant: &str) {
        let r = self
            .post(
                "/connexion",
                &[("identifiant", identifiant), ("mot_de_passe", MDP)],
            )
            .await;
        assert_eq!(
            r.statut,
            StatusCode::SEE_OTHER,
            "connexion de {identifiant} : {}",
            r.corps
        );
    }

    /// Crée une famille et renvoie son identifiant.
    async fn creer_famille(&mut self, nom: &str, apv: Uuid) -> Uuid {
        let r = self
            .post(
                "/familles",
                &[("nom_usuel", nom), ("apv_id", &apv.to_string())],
            )
            .await;
        assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
        r.location
            .unwrap()
            .trim_start_matches("/familles/")
            .parse()
            .unwrap()
    }
}

fn encoder(v: &str) -> String {
    v.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn connexion_obligatoire_puis_acces(pool: PgPool) {
    preparer(&pool).await;
    let mut c = Client::new(&pool);
    let r = c.get("/").await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    assert_eq!(r.location.as_deref(), Some("/connexion"));

    let r = c
        .post(
            "/connexion",
            &[
                ("identifiant", "admin"),
                ("mot_de_passe", "faux mot de passe"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains("Identifiant ou mot de passe incorrect"));
    assert!(c.cookie.is_none());

    c.connexion("ADMIN").await;
    let r = c.get("/").await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains("APV Saint-Joseph"));

    c.post("/deconnexion", &[]).await;
    assert_eq!(c.get("/").await.statut, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn verrouillage_apres_cinq_echecs(pool: PgPool) {
    preparer(&pool).await;
    let mut c = Client::new(&pool);
    for _ in 0..5 {
        c.post(
            "/connexion",
            &[("identifiant", "admin"), ("mot_de_passe", "mauvais")],
        )
        .await;
    }
    let r = c
        .post(
            "/connexion",
            &[("identifiant", "admin"), ("mot_de_passe", MDP)],
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains("Compte bloqué 15 minutes"));
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn ecriture_sans_origine_refusee(pool: PgPool) {
    preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("admin").await;
    let req = Request::post("/territoire/quartiers")
        .header(header::HOST, HOTE)
        .header(header::COOKIE, c.cookie.clone().unwrap())
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("nom=Pirate"))
        .unwrap();
    assert_eq!(c.envoyer(req).await.statut, StatusCode::FORBIDDEN);
    let req = Request::post("/territoire/quartiers")
        .header(header::HOST, HOTE)
        .header(header::ORIGIN, "https://ailleurs.example")
        .header(header::COOKIE, c.cookie.clone().unwrap())
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("nom=Pirate"))
        .unwrap();
    assert_eq!(c.envoyer(req).await.statut, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn saisie_d_une_famille(pool: PgPool) {
    let t = preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("admin").await;
    let f = c.creer_famille("RAKOTO Jean", t.apv1).await;

    // Nouveau membre : rôle chef proposé pour une famille vide.
    let r = c.get(&format!("/familles/{f}/membres/nouveau")).await;
    assert!(r.corps.contains(r#"value="chef" selected"#));

    let membres = format!("/familles/{f}/membres");
    let r = c
        .post(
            &membres,
            &[
                ("role", "chef"),
                ("nom", "Rakoto"),
                ("prenoms", "Jean"),
                ("sexe", "M"),
                ("date_naissance", "1980-05-12"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    let r = c
        .post(
            &membres,
            &[
                ("role", "enfant"),
                ("nom", "RAKOTO"),
                ("prenoms", "Hery"),
                ("sexe", "M"),
                ("date_naissance", "2010-01-03"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);

    // Validation : sexe manquant.
    let r = c
        .post(&membres, &[("role", "enfant"), ("nom", "RAKOTO")])
        .await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains("Indiquez le sexe"));

    // Doublon : même nom et même date de naissance, accents et casse ignorés.
    let r = c
        .post(
            &membres,
            &[
                ("role", "enfant"),
                ("nom", "rakotó"),
                ("sexe", "M"),
                ("date_naissance", "2010-01-03"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains("Une personne semblable existe"));
    let r = c
        .post(
            &membres,
            &[
                ("role", "enfant"),
                ("nom", "rakotó"),
                ("sexe", "M"),
                ("date_naissance", "2010-01-03"),
                ("confirmer_doublon", "1"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);

    let r = c.get(&format!("/familles/{f}")).await;
    assert!(r.corps.contains("Chef de famille"));
    assert!(r.corps.contains("Hery"));

    // Recherche par nom d'un membre, sans accents.
    let r = c.get("/familles?q=hery").await;
    assert!(r.corps.contains("RAKOTO Jean"));
    let r = c.get("/familles?q=inexistant").await;
    assert!(r.corps.contains("Aucune famille"));

    // Sacrement, puis refus d'un second baptême.
    let p: Uuid = sqlx::query_scalar("SELECT id FROM personne WHERE prenoms = 'Hery'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let r = c
        .post(
            &format!("/personnes/{p}/sacrements"),
            &[
                ("sacrement_code", "bapteme"),
                ("date_reception", "2010-04-04"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    let r = c
        .post(
            &format!("/personnes/{p}/sacrements"),
            &[("sacrement_code", "bapteme")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::BAD_REQUEST);
    let r = c.get(&format!("/personnes/{p}")).await;
    assert!(r.corps.contains("Baptême"));
    assert!(r.corps.contains("04/04/2010"));

    // Vérification de la famille.
    c.post(&format!("/familles/{f}/verifier"), &[]).await;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM famille WHERE verifiee_le IS NOT NULL")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1);

    // Journal d'audit alimenté.
    let n: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM journal_audit WHERE entite = 'personne' AND action = 'creation'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(n, 3);
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn enfant_qui_fonde_son_foyer(pool: PgPool) {
    let t = preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("admin").await;
    let parents = c.creer_famille("RABE", t.apv1).await;
    c.post(
        &format!("/familles/{parents}/membres"),
        &[
            ("role", "enfant"),
            ("nom", "RABE"),
            ("prenoms", "Fara"),
            ("sexe", "F"),
        ],
    )
    .await;
    let p: Uuid = sqlx::query_scalar("SELECT id FROM personne")
        .fetch_one(&pool)
        .await
        .unwrap();
    c.post(
        &format!("/personnes/{p}/sacrements"),
        &[("sacrement_code", "bapteme")],
    )
    .await;

    let foyer = c.creer_famille("RAKOTO Fara", t.apv2).await;
    let r = c
        .get(&format!("/familles/{foyer}/membres/existant?q=fara"))
        .await;
    assert!(r.corps.contains(&p.to_string()));
    let r = c
        .post(
            &format!("/familles/{foyer}/membres/existant"),
            &[("personne_id", &p.to_string()), ("role", "conjoint")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);

    // Une seule appartenance ouverte, l'ancienne est conservée, le sacrement suit la personne.
    let (ouvertes, total): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE fin IS NULL), count(*) FROM appartenance_famille WHERE personne_id = $1",
    )
    .bind(p)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((ouvertes, total), (1, 2));
    let r = c.get(&format!("/familles/{foyer}")).await;
    assert!(r.corps.contains("Conjoint"));
    assert!(r.corps.contains("Baptême"));
    let r = c.get(&format!("/familles/{parents}")).await;
    assert!(r.corps.contains("Anciens membres"));
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn perimetre_du_responsable_de_quartier(pool: PgPool) {
    let t = preparer(&pool).await;
    let mut admin = Client::new(&pool);
    admin.connexion("admin").await;
    let ailleurs = admin.creer_famille("FAMILLE Q2", t.apv2).await;

    let mut resp = Client::new(&pool);
    resp.connexion("resp1").await;
    // Interface en malgache (langue du compte).
    let r = resp.get("/").await;
    assert!(r.corps.contains("Fandrosoan&#39;ny fanisana"));
    assert!(r.corps.contains("APV Saint-Joseph"));
    assert!(!r.corps.contains("APV Sainte-Marie"));

    // Famille d'un autre quartier : invisible et non modifiable.
    assert_eq!(
        resp.get(&format!("/familles/{ailleurs}")).await.statut,
        StatusCode::NOT_FOUND
    );
    assert!(!resp.get("/familles").await.corps.contains("FAMILLE Q2"));
    let r = resp
        .post(
            &format!("/familles/{ailleurs}/membres"),
            &[("role", "chef"), ("nom", "X"), ("sexe", "M")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::NOT_FOUND);
    let r = resp
        .post(
            "/familles",
            &[("nom_usuel", "INTRUS"), ("apv_id", &t.apv2.to_string())],
        )
        .await;
    assert_eq!(r.statut, StatusCode::FORBIDDEN);

    // Saisie dans son quartier : autorisée.
    let f = resp.creer_famille("RASOA", t.apv1).await;
    let r = resp
        .post(
            &format!("/familles/{f}/membres"),
            &[("role", "chef"), ("nom", "Rasoa"), ("sexe", "F")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);

    // Pas de registres sacramentels ni d'administration.
    let p: Uuid = sqlx::query_scalar("SELECT id FROM personne WHERE nom = 'RASOA'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let r = resp
        .post(
            &format!("/personnes/{p}/sacrements"),
            &[("sacrement_code", "bapteme")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::FORBIDDEN);
    assert_eq!(resp.get("/territoire").await.statut, StatusCode::FORBIDDEN);
    assert_eq!(
        resp.get("/utilisateurs").await.statut,
        StatusCode::FORBIDDEN
    );
    let _ = t.quartier1;
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn demenagement_historise_et_conflit_de_version(pool: PgPool) {
    let t = preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("admin").await;
    let f = c.creer_famille("RANDRIA", t.apv1).await;
    // Rattachement antidaté pour simuler une famille enregistrée depuis longtemps.
    sqlx::query("UPDATE famille_apv SET debut = '2020-01-01' WHERE famille_id = $1")
        .bind(f)
        .execute(&pool)
        .await
        .unwrap();
    let r = c
        .post(
            &format!("/familles/{f}/demenager"),
            &[("apv_id", &t.apv2.to_string()), ("date", "2025-06-01")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    let lignes: Vec<(Uuid, Option<chrono::NaiveDate>)> =
        sqlx::query_as("SELECT apv_id, fin FROM famille_apv WHERE famille_id = $1 ORDER BY debut")
            .bind(f)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(lignes.len(), 2);
    assert_eq!(lignes[0].0, t.apv1);
    assert!(lignes[0].1.is_some());
    assert_eq!(lignes[1], (t.apv2, None));

    // Deux modifications à partir de la même version : la seconde est refusée.
    let version: i32 = sqlx::query_scalar("SELECT version FROM famille WHERE id = $1")
        .bind(f)
        .fetch_one(&pool)
        .await
        .unwrap();
    let v = version.to_string();
    let r = c
        .post(
            &format!("/familles/{f}"),
            &[("nom_usuel", "RANDRIA A"), ("version", &v)],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    let r = c
        .post(
            &format!("/familles/{f}"),
            &[("nom_usuel", "RANDRIA B"), ("version", &v)],
        )
        .await;
    assert_eq!(r.statut, StatusCode::CONFLICT);
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn administration_des_comptes_et_du_territoire(pool: PgPool) {
    let t = preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("admin").await;

    let r = c
        .post(
            "/territoire/apv",
            &[
                ("quartier_id", &t.quartier1.to_string()),
                ("nom", "APV Saint-Paul"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    assert!(c.get("/territoire").await.corps.contains("APV Saint-Paul"));
    let r = c
        .post(
            "/territoire/apv",
            &[
                ("quartier_id", &t.quartier1.to_string()),
                ("nom", "APV Saint-Paul"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::BAD_REQUEST);

    // Mot de passe trop court refusé, puis création d'un responsable d'APV.
    let r = c
        .post(
            "/utilisateurs",
            &[
                ("identifiant", "apv1"),
                ("nom_complet", "Resp APV"),
                ("role", "resp_apv"),
                ("apv_id", &t.apv1.to_string()),
                ("mot_de_passe", "court"),
            ],
        )
        .await;
    assert!(r.corps.contains("au moins 12"));
    let r = c
        .post(
            "/utilisateurs",
            &[
                ("identifiant", "apv1"),
                ("nom_complet", "Resp APV"),
                ("role", "resp_apv"),
                ("apv_id", &t.apv1.to_string()),
                ("langue", "fr"),
                ("mot_de_passe", MDP),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);

    let mut apv = Client::new(&pool);
    apv.connexion("apv1").await;
    assert_eq!(apv.get("/").await.statut, StatusCode::OK);

    // Désactivation : la session ouverte est fermée.
    let id: Uuid = sqlx::query_scalar("SELECT id FROM utilisateur WHERE identifiant = 'apv1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    c.post(&format!("/utilisateurs/{id}/actif"), &[("actif", "false")])
        .await;
    assert_eq!(apv.get("/").await.statut, StatusCode::SEE_OTHER);
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn changement_de_langue(pool: PgPool) {
    preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("admin").await;
    assert!(c.get("/").await.corps.contains("Avancement du recensement"));
    let r = c
        .post("/langue", &[("langue", "mg"), ("retour", "/familles")])
        .await;
    assert_eq!(r.location.as_deref(), Some("/familles"));
    let r = c.get("/").await;
    assert!(r.corps.contains("Fandrosoan&#39;ny fanisana"));
    assert!(r.corps.contains(r#"lang="mg""#));
}
