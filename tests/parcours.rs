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

    // Sacrement saisi par un responsable : enregistré comme déclaration.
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
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    let source: String =
        sqlx::query_scalar("SELECT source FROM sacrement_recu WHERE personne_id = $1")
            .bind(p)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(source, "declaration");

    // Pas d'administration.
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

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn questionnaire_guide(pool: PgPool) {
    let t = preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("resp1").await;
    let apv = t.apv1.to_string();

    // Étape 1 : foyer (aucune écriture), étape 2 : chef et ses sacrements.
    let r = c
        .get(&format!(
            "/recensement/nouveau/chef?apv={apv}&repere_adresse=Lot+II+M+45&telephone="
        ))
        .await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains("sac_mariage"));
    let r = c
        .post(
            "/recensement/nouveau/chef",
            &[
                ("foyer_apv", &apv),
                ("foyer_repere_adresse", "Lot II M 45"),
                ("foyer_telephone", "034 00 000 00"),
                ("telephone", "032 11 111 11"),
                ("role", "chef"),
                ("nom", "Rakoto"),
                ("prenoms", "Jean Marie"),
                ("sexe", "M"),
                ("date_naissance", "1975-03-02"),
                ("sac_bapteme", "1"),
                ("sacdate_bapteme", "1975-06-01"),
                ("sac_mariage", "1"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    let suite = r.location.unwrap();
    assert!(suite.ends_with("/conjoint"));
    let f: Uuid = suite.split('/').nth(2).unwrap().parse().unwrap();
    let (nom, repere): (String, Option<String>) =
        sqlx::query_as("SELECT nom_usuel, repere_adresse FROM famille WHERE id = $1")
            .bind(f)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        (nom.as_str(), repere.as_deref()),
        ("RAKOTO Jean", Some("Lot II M 45"))
    );

    // Conjoint : sexe opposé et mariage précochés.
    let r = c.get(&suite).await;
    assert!(r.corps.contains(r#"value="F" checked"#));
    assert!(r.corps.contains(r#"name="sac_mariage" value="1" checked"#));
    let r = c
        .post(
            &suite,
            &[
                ("role", "conjoint"),
                ("nom", "Rasoa"),
                ("sexe", "F"),
                ("sac_bapteme", "1"),
                ("sac_mariage", "1"),
            ],
        )
        .await;
    assert_eq!(
        r.location.as_deref(),
        Some(format!("/recensement/{f}/enfants").as_str())
    );
    // L'étape du conjoint, déjà faite, renvoie aux enfants.
    assert_eq!(c.get(&suite).await.statut, StatusCode::SEE_OTHER);

    // Enfants : nom du chef proposé, « ajouter un autre » reste sur l'étape,
    // le mariage n'est pas enregistré pour un enfant.
    let enfants = format!("/recensement/{f}/enfants");
    assert!(c.get(&enfants).await.corps.contains(r#"value="RAKOTO""#));
    assert!(!c.get(&enfants).await.corps.contains("sac_mariage"));
    let r = c
        .post(
            &enfants,
            &[
                ("role", "enfant"),
                ("nom", "RAKOTO"),
                ("prenoms", "Hery"),
                ("sexe", "M"),
                ("sac_bapteme", "1"),
                ("sac_mariage", "1"),
                ("suite", "encore"),
            ],
        )
        .await;
    assert_eq!(r.location.as_deref(), Some(enfants.as_str()));
    assert!(c.get(&enfants).await.corps.contains("Hery"));
    let r = c
        .post(
            &enfants,
            &[
                ("role", "enfant"),
                ("nom", "RAKOTO"),
                ("prenoms", "Soa"),
                ("sexe", "F"),
                ("suite", "suivant"),
            ],
        )
        .await;
    assert_eq!(
        r.location.as_deref(),
        Some(format!("/recensement/{f}/autres").as_str())
    );

    // Un rôle hors de l'étape est refusé.
    let r = c
        .post(
            &format!("/recensement/{f}/autres"),
            &[("role", "chef"), ("nom", "X"), ("sexe", "M")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK);

    // Vérification puis fin.
    let r = c.get(&format!("/recensement/{f}/fin")).await;
    assert!(r.corps.contains("Hery") && r.corps.contains("Soa") && r.corps.contains("RASOA"));
    c.post(&format!("/familles/{f}/verifier"), &[]).await;

    let (personnes, sacrements, mariages_enfants, declares): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM appartenance_famille WHERE famille_id = $1),
                (SELECT count(*) FROM sacrement_recu),
                (SELECT count(*) FROM sacrement_recu s JOIN appartenance_famille af ON af.personne_id = s.personne_id
                  WHERE af.role = 'enfant' AND s.sacrement_code = 'mariage'),
                (SELECT count(*) FROM sacrement_recu WHERE source = 'declaration')",
    )
    .bind(f)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (personnes, sacrements, mariages_enfants, declares),
        (4, 5, 0, 5)
    );
    let verifiee: bool =
        sqlx::query_scalar("SELECT verifiee_le IS NOT NULL FROM famille WHERE id = $1")
            .bind(f)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(verifiee);
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn questionnaire_respecte_le_perimetre(pool: PgPool) {
    let t = preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("resp1").await;
    let r = c
        .get(&format!("/recensement/nouveau/chef?apv={}", t.apv2))
        .await;
    assert_eq!(r.statut, StatusCode::FORBIDDEN);
    let r = c
        .post(
            "/recensement/nouveau/chef",
            &[
                ("foyer_apv", &t.apv2.to_string()),
                ("role", "chef"),
                ("nom", "X"),
                ("sexe", "M"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::FORBIDDEN);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM famille")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn inscription_aux_organisations(pool: PgPool) {
    let t = preparer(&pool).await;
    let org = |nom: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM organisation WHERE nom = $1")
                .bind(nom)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let (antily, chorale, afa) = (
        org("ANTILY").await,
        org("CHORALE UNISSON").await,
        org("AFA").await,
    );

    // Liste initiale chargée par la migration.
    let mut admin = Client::new(&pool);
    admin.connexion("admin").await;
    let r = admin.get("/organisations").await;
    assert_eq!(r.statut, StatusCode::OK);
    for nom in [
        "FIKAMBANANA MASINA",
        "VAOMIRAN",
        "VONDROM-BAVAKA",
        "ANKOHONANA",
        "KARISMATIKA",
    ] {
        assert!(r.corps.contains(nom), "{nom} absent");
    }
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM organisation")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 29);

    // Le responsable de quartier inscrit un chrétien à plusieurs organisations.
    let famille = admin.creer_famille("RABE", t.apv1).await;
    admin
        .post(
            &format!("/familles/{famille}/membres"),
            &[
                ("role", "chef"),
                ("nom", "RABE"),
                ("prenoms", "Jean"),
                ("sexe", "M"),
            ],
        )
        .await;
    let p: Uuid = sqlx::query_scalar("SELECT id FROM personne")
        .fetch_one(&pool)
        .await
        .unwrap();
    let mut resp = Client::new(&pool);
    resp.connexion("resp1").await;
    assert_eq!(
        resp.get("/organisations").await.statut,
        StatusCode::FORBIDDEN
    );
    for (o, depuis) in [(antily, "2015-03-01"), (chorale, "")] {
        let r = resp
            .post(
                &format!("/personnes/{p}/organisations"),
                &[("organisation_id", &o.to_string()), ("depuis", depuis)],
            )
            .await;
        assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    }
    let r = resp
        .post(
            &format!("/personnes/{p}/organisations"),
            &[("organisation_id", &antily.to_string())],
        )
        .await;
    assert_eq!(r.statut, StatusCode::BAD_REQUEST, "double inscription");
    let r = resp.get(&format!("/personnes/{p}")).await;
    assert!(r.corps.contains("ANTILY") && r.corps.contains("CHORALE UNISSON"));
    assert!(r.corps.contains("Fikambanana kristianina"));
    assert!(r.corps.contains("01/03/2015") || r.corps.contains("2015"));

    // Une organisation désactivée n'est plus proposée ; les inscrits restent.
    admin
        .post(&format!("/organisations/{afa}/active"), &[("active", "0")])
        .await;
    let r = resp
        .post(
            &format!("/personnes/{p}/organisations"),
            &[("organisation_id", &afa.to_string())],
        )
        .await;
    assert_eq!(r.statut, StatusCode::BAD_REQUEST);
    admin
        .post(
            &format!("/organisations/{chorale}/active"),
            &[("active", "0")],
        )
        .await;
    assert!(
        resp.get(&format!("/personnes/{p}"))
            .await
            .corps
            .contains("CHORALE UNISSON")
    );
    assert!(admin.get("/organisations").await.corps.contains("1 membre"));

    // Retrait d'une inscription : gardée dans l'historique avec sa date de fin.
    let r = resp
        .post(
            &format!("/personnes/{p}/organisations/{antily}/retirer"),
            &[("fin", "2024-06-30")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    let (en_cours, total): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE fin IS NULL), count(*) FROM adhesion_organisation WHERE personne_id = $1",
    )
    .bind(p)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((en_cours, total), (1, 2));
    let r = resp.get(&format!("/personnes/{p}")).await;
    assert!(
        r.corps.contains("mpikambana taloha, niala ny 30/06/2024"),
        "{}",
        r.corps
    );
    assert!(admin.get("/organisations").await.corps.contains("1 membre"));
    // Réinscription plus tard : nouvelle inscription, l'ancienne reste.
    let r = resp
        .post(
            &format!("/personnes/{p}/organisations"),
            &[("organisation_id", &antily.to_string())],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    let total: i64 =
        sqlx::query_scalar("SELECT count(*) FROM adhesion_organisation WHERE personne_id = $1")
            .bind(p)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(total, 3);
    resp.post(
        &format!("/personnes/{p}/organisations/{antily}/retirer"),
        &[],
    )
    .await;

    // Nouvelle organisation et catégorie par l'administrateur, en majuscules.
    let cat: Uuid =
        sqlx::query_scalar("SELECT id FROM categorie_organisation WHERE nom = 'VONDROM-BAVAKA'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let r = admin
        .post(
            "/organisations",
            &[("categorie_id", &cat.to_string()), ("nom", "Taize")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    let r = admin
        .post(
            "/organisations",
            &[("categorie_id", &cat.to_string()), ("nom", "taize")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::BAD_REQUEST);
    admin
        .post("/organisations/categories", &[("nom", "Autres")])
        .await;
    let r = admin.get("/organisations").await;
    assert!(r.corps.contains("TAIZE") && r.corps.contains("AUTRES"));
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn organisations_dans_le_questionnaire(pool: PgPool) {
    let t = preparer(&pool).await;
    let id_org = |nom: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM organisation WHERE nom = $1")
                .bind(nom)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let (vmk, mpiservy, afa) = (
        id_org("VMK").await,
        id_org("MPISERVY").await,
        id_org("AFA").await,
    );
    sqlx::query("UPDATE organisation SET active = false WHERE id = $1")
        .bind(afa)
        .execute(&pool)
        .await
        .unwrap();
    let mut c = Client::new(&pool);
    c.connexion("resp1").await;
    let apv = t.apv1.to_string();

    // Les organisations actives sont proposées à cocher, pas les désactivées.
    let r = c.get(&format!("/recensement/nouveau/chef?apv={apv}")).await;
    assert!(r.corps.contains(&format!("org_{vmk}")));
    assert!(!r.corps.contains(&format!("org_{afa}")));

    // Chef inscrit à deux organisations ; la désactivée est ignorée.
    let (cle_vmk, cle_mpiservy, cle_afa) = (
        format!("org_{vmk}"),
        format!("org_{mpiservy}"),
        format!("org_{afa}"),
    );
    let r = c
        .post(
            "/recensement/nouveau/chef",
            &[
                ("foyer_apv", &apv),
                ("role", "chef"),
                ("nom", "Rabe"),
                ("prenoms", "Paul"),
                ("sexe", "M"),
                (&cle_vmk, "1"),
                (&cle_mpiservy, "1"),
                (&cle_afa, "1"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    let famille: Uuid = r
        .location
        .unwrap()
        .trim_start_matches("/recensement/")
        .trim_end_matches("/conjoint")
        .parse()
        .unwrap();
    let orgs: Vec<String> = sqlx::query_scalar(
        "SELECT o.nom FROM adhesion_organisation ad JOIN organisation o ON o.id = ad.organisation_id ORDER BY o.nom",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(orgs, ["MPISERVY", "VMK"]);

    // Une erreur de saisie garde les cases cochées.
    let r = c
        .post(
            &format!("/recensement/{famille}/enfants"),
            &[
                ("role", "enfant"),
                ("nom", ""),
                ("sexe", "F"),
                (&cle_vmk, "1"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(
        r.corps
            .contains(&format!("name=\"org_{vmk}\" value=\"1\" checked"))
    );

    // L'écran de vérification les affiche.
    let r = c.get(&format!("/recensement/{famille}/fin")).await;
    assert!(r.corps.contains("MPISERVY, VMK"), "{}", r.corps);
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn sacrements_de_la_paroisse_en_malgache(pool: PgPool) {
    let t = preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("resp1").await; // compte en malgache
    let r = c
        .get(&format!("/recensement/nouveau/chef?apv={}", t.apv1))
        .await;
    for nom in [
        "Batemy",
        "Katekomena (olon-dehibe)",
        "Konfesy I",
        "Komonio I",
        "Fankaherezana",
        "Mariazy « Disparite de culte »",
    ] {
        assert!(r.corps.contains(nom), "{nom} absent");
    }
    let r = c
        .post(
            "/recensement/nouveau/chef",
            &[
                ("foyer_apv", &t.apv1.to_string()),
                ("role", "chef"),
                ("nom", "Rabe"),
                ("sexe", "M"),
                ("sac_mariage_disparite", "1"),
            ],
        )
        .await;
    let conjoint = r.location.unwrap();
    // Le conjoint reprend le même mariage ; les enfants n'ont ni catéchuménat ni mariage.
    let r = c.get(&conjoint).await;
    assert!(
        r.corps
            .contains(r#"name="sac_mariage_disparite" value="1" checked"#)
    );
    let r = c.get(&conjoint.replace("conjoint", "enfants")).await;
    assert!(r.corps.contains("sac_premiere_confession"));
    assert!(!r.corps.contains("sac_katekomena") && !r.corps.contains("sac_mariage"));
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn liste_des_sacrements_de_la_paroisse(pool: PgPool) {
    let codes: Vec<String> = sqlx::query_scalar("SELECT code FROM sacrement ORDER BY ordre")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(
        codes,
        [
            "bapteme",
            "katekomena",
            "premiere_confession",
            "premiere_communion",
            "confirmation",
            "mariage",
            "mariage_disparite"
        ]
    );
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn qr_code_d_identification_de_la_famille(pool: PgPool) {
    let t = preparer(&pool).await;
    let mut admin = Client::new(&pool);
    admin.connexion("admin").await;
    let f1 = admin.creer_famille("RAKOTO", t.apv1).await;

    // Sans numéro d'APV : pas encore de numéro de famille ni de QR code.
    let r = admin.get(&format!("/familles/{f1}")).await;
    assert!(r.corps.contains("sera attribué"), "{}", r.corps);
    assert!(!r.corps.contains("<svg"));

    sqlx::query("UPDATE quartier SET numero = 2 WHERE id = $1")
        .bind(t.quartier1)
        .execute(&pool)
        .await
        .unwrap();
    for (apv, n) in [(t.apv1, 201), (t.apv2, 401)] {
        sqlx::query("UPDATE apv SET numero = $2 WHERE id = $1")
            .bind(apv)
            .bind(n)
            .execute(&pool)
            .await
            .unwrap();
    }
    let f2 = admin.creer_famille("RABE", t.apv1).await;
    let f3 = admin.creer_famille("RASOA", t.apv2).await;

    // Numéro d'ordre dans l'APV, dans l'ordre de création.
    let r = admin.get(&format!("/familles/{f1}")).await;
    assert!(r.corps.contains("APV 201-001") && r.corps.contains("<svg"));
    assert!(r.corps.contains(&format!("/familles/{f1}/carte")));
    assert!(
        admin
            .get(&format!("/familles/{f2}"))
            .await
            .corps
            .contains("APV 201-002")
    );
    assert!(
        admin
            .get(&format!("/familles/{f3}"))
            .await
            .corps
            .contains("APV 401-001")
    );

    // Carte à imprimer : paroisse, QR code, numéro, Faritra et APV.
    let r = admin.get(&format!("/familles/{f1}/carte")).await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains("APV 201-001") && r.corps.contains("<svg"));
    assert!(r.corps.contains("Paroisse test"));
    assert!(r.corps.contains("Faritra 2 · Quartier 1"));
    assert!(r.corps.contains("APV 201 · APV Saint-Joseph"));

    // Lien du QR code : ouvre la fiche.
    let r = admin.get("/f/201-002").await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    assert_eq!(
        r.location.as_deref(),
        Some(format!("/familles/{f2}").as_str())
    );
    assert_eq!(admin.get("/f/201-099").await.statut, StatusCode::NOT_FOUND);

    // Recherche par numéro dans la liste.
    let r = admin.get("/familles?q=APV%20201-002").await;
    assert!(r.corps.contains("RABE") && !r.corps.contains("RAKOTO"));

    // Changement d'APV le lendemain de l'enregistrement : nouveau numéro,
    // l'ancienne carte mène toujours à la fiche.
    sqlx::query("UPDATE famille_apv SET debut = debut - 1 WHERE famille_id = $1")
        .bind(f2)
        .execute(&pool)
        .await
        .unwrap();
    let aujourd_hui = mangasoavina::web::aujourd_hui().to_string();
    let r = admin
        .post(
            &format!("/familles/{f2}/demenager"),
            &[("apv_id", &t.apv2.to_string()), ("date", &aujourd_hui)],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    assert!(
        admin
            .get(&format!("/familles/{f2}"))
            .await
            .corps
            .contains("APV 401-002")
    );
    let r = admin.get("/f/201-002").await;
    assert_eq!(
        r.location.as_deref(),
        Some(format!("/familles/{f2}").as_str())
    );
    // Le numéro libéré n'est pas réattribué dans l'APV.
    let f4 = admin.creer_famille("RANDRIA", t.apv1).await;
    assert!(
        admin
            .get(&format!("/familles/{f4}"))
            .await
            .corps
            .contains("APV 201-003")
    );
    // Correction de l'APV le jour même : numéro pris dans le nouvel APV.
    let r = admin
        .post(
            &format!("/familles/{f4}/demenager"),
            &[("apv_id", &t.apv2.to_string()), ("date", &aujourd_hui)],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    assert!(
        admin
            .get(&format!("/familles/{f4}"))
            .await
            .corps
            .contains("APV 401-003")
    );

    // Hors connexion : renvoi vers la connexion.
    let mut anonyme = Client::new(&pool);
    let r = anonyme.get("/f/201-001").await;
    assert_eq!(r.location.as_deref(), Some("/connexion"));

    // Hors périmètre : la famille d'un autre quartier reste invisible.
    let mut resp = Client::new(&pool);
    resp.connexion("resp1").await;
    assert_eq!(resp.get("/f/401-001").await.statut, StatusCode::NOT_FOUND);
    assert_eq!(resp.get("/f/201-001").await.statut, StatusCode::SEE_OTHER);

    // Responsable de quartier : ni numéro, ni QR code, ni carte à imprimer.
    let r = resp.get(&format!("/familles/{f1}")).await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(!r.corps.contains("APV 201-001") && !r.corps.contains("<svg"));
    assert!(!r.corps.contains("/carte"));
    assert!(!resp.get("/familles").await.corps.contains("APV 201-001"));
    for f in [f1, f3] {
        assert_eq!(
            resp.get(&format!("/familles/{f}/carte")).await.statut,
            StatusCode::FORBIDDEN
        );
    }
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn numeros_des_faritra_et_apv(pool: PgPool) {
    preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("admin").await;
    // Sans nom, le nom vient du numéro.
    for n in ["4", "2"] {
        let r = c.post("/territoire/quartiers", &[("numero", n)]).await;
        assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    }
    let faritra = |nom: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM quartier WHERE nom = $1")
                .bind(nom)
                .fetch_one(&pool)
                .await
                .unwrap()
                .to_string()
        }
    };
    let (f4, f2) = (faritra("Faritra 4").await, faritra("Faritra 2").await);
    for (q, n) in [(&f4, "402"), (&f4, "401"), (&f2, "215"), (&f2, "208")] {
        let r = c
            .post("/territoire/apv", &[("quartier_id", q), ("numero", n)])
            .await;
        assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    }
    // Numéro déjà utilisé ou invalide : refusé.
    let r = c
        .post(
            "/territoire/apv",
            &[("quartier_id", &f2), ("numero", "401")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::BAD_REQUEST);
    let r = c.post("/territoire/quartiers", &[("numero", "-1")]).await;
    assert_eq!(r.statut, StatusCode::BAD_REQUEST);

    // Classement par numéro : Faritra 2 (208, 215) puis Faritra 4 (401, 402).
    let corps = c.get("/territoire").await.corps;
    let pos = |t: &str| {
        corps
            .find(&format!("value=\"{t}\""))
            .unwrap_or_else(|| panic!("{t} absent"))
    };
    assert!(pos("Faritra 2") < pos("APV 208"));
    assert!(pos("APV 208") < pos("APV 215"));
    assert!(pos("APV 215") < pos("Faritra 4"));
    assert!(pos("APV 401") < pos("APV 402"));
}

/// Cellules chiffrées de la ligne d'un tableau de statistiques.
fn ligne_stat(corps: &str, libelle: &str) -> Vec<String> {
    let debut = corps
        .find(&format!("<th>{libelle}</th>"))
        .unwrap_or_else(|| panic!("ligne « {libelle} » absente"));
    let fin = debut + corps[debut..].find("</tr>").unwrap();
    corps[debut..fin]
        .split(r#"<td class="n">"#)
        .skip(1)
        .map(|c| {
            c.split("</td>")
                .next()
                .unwrap()
                .replace("<strong>", "")
                .replace("</strong>", "")
        })
        .collect()
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn statistiques_de_la_paroisse(pool: PgPool) {
    use chrono::Datelike;
    let t = preparer(&pool).await;
    let annee = chrono::Utc::now().date_naive().year();
    let debut_annee = format!("{annee}-01-01");
    let naissance_bebe = format!("{}-12-01", annee - 1);
    let antily: Uuid = sqlx::query_scalar("SELECT id FROM organisation WHERE nom = 'ANTILY'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let org_antily = format!("org_{antily}");

    let mut c = Client::new(&pool);
    c.connexion("admin").await;

    // Faritra 1 : couple marié cette année avec une conjointe protestante
    // (mariage mixte), un bébé baptisé à un mois.
    let f1 = c.creer_famille("RAKOTO", t.apv1).await;
    let membres = format!("/familles/{f1}/membres");
    for champs in [
        vec![
            ("role", "chef"),
            ("nom", "RAKOTO"),
            ("sexe", "M"),
            ("date_naissance", "1990-01-01"),
            ("pratiquant", "oui"),
            ("sac_bapteme", "1"),
            ("sac_mariage", "1"),
            ("sacdate_mariage", debut_annee.as_str()),
            (org_antily.as_str(), "1"),
        ],
        vec![
            ("role", "conjoint"),
            ("nom", "RASOA"),
            ("sexe", "F"),
            ("confession", "protestante"),
            ("pratiquant", "oui"),
        ],
        vec![
            ("role", "enfant"),
            ("nom", "RAKOTO"),
            ("prenoms", "Bebe"),
            ("sexe", "M"),
            ("date_naissance", naissance_bebe.as_str()),
            ("pratiquant", "non"),
            ("sac_bapteme", "1"),
            ("sacdate_bapteme", debut_annee.as_str()),
        ],
    ] {
        let r = c.post(&membres, &champs).await;
        assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    }
    // Faritra 2 : personne seule, non baptisée, pratique non renseignée.
    let f2 = c.creer_famille("RABE", t.apv2).await;
    let r = c
        .post(
            &format!("/familles/{f2}/membres"),
            &[("role", "chef"), ("nom", "RABE"), ("sexe", "M")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);

    // La fiche affiche la réponse « vient à la prière ».
    let chef: Uuid =
        sqlx::query_scalar("SELECT id FROM personne WHERE nom = 'RAKOTO' AND prenoms IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    let r = c.get(&format!("/personnes/{chef}")).await;
    assert!(r.corps.contains("Vient à la prière (tonga mivavaka) : Oui"));

    let r = c.get("/statistiques").await;
    assert_eq!(r.statut, StatusCode::OK, "{}", r.corps);
    assert!(r.corps.contains("Exporter en PDF"));
    // Résumé : pas encore d'années passées à comparer.
    assert!(
        r.corps
            .contains("Pas encore de chiffres des années passées")
    );
    assert!(r.corps.contains("Paroisse test"));
    let corps = r.corps.replace('\n', "").replace("  ", "");
    // Par Faritra : Quartier 1, Quartier 2, total (la protestante n'est pas comptée).
    assert_eq!(ligne_stat(&corps, "Baptisés"), ["2", "0", "2"]);
    assert_eq!(ligne_stat(&corps, "Non baptisés"), ["0", "1", "1"]);
    assert_eq!(
        ligne_stat(&corps, "Pratiquants (viennent à la prière)"),
        ["1", "0", "1"]
    );
    assert_eq!(
        ligne_stat(&corps, "Pratique non renseignée"),
        ["0", "1", "1"]
    );
    assert_eq!(ligne_stat(&corps, "Foyers"), ["1", "1", "2"]);
    assert_eq!(ligne_stat(&corps, "Mariés à l&#39;église"), ["1", "0", "1"]);
    assert_eq!(
        ligne_stat(&corps, "Personnes seules (tokantena)"),
        ["0", "1", "1"]
    );
    assert_eq!(
        ligne_stat(&corps, "Couples non mariés (tokatrano imaso)"),
        ["0", "0", "0"]
    );
    // Sacrements de l'année : trois colonnes (deux années passées, l'année en cours).
    assert_eq!(ligne_stat(&corps, "Baptême (0 - 1 an)"), ["0", "0", "1"]);
    assert_eq!(ligne_stat(&corps, "Mariage mixte"), ["0", "0", "1"]);
    assert_eq!(
        ligne_stat(&corps, "Mariage entre catholiques"),
        ["0", "0", "0"]
    );
    // Organisations : membres de l'année en cours.
    assert_eq!(ligne_stat(&corps, "ANTILY"), ["—", "—", "1", "—"]);

    // Chiffres d'une année passée recopiés du rapport, et participation.
    let passee = (annee - 1).to_string();
    let r = c.get(&format!("/statistiques/bilan?annee={passee}")).await;
    assert_eq!(r.statut, StatusCode::OK);
    let mbr = format!("mbr_{antily}");
    let taux = format!("taux_{antily}");
    let r = c
        .post(
            "/statistiques/bilan",
            &[
                ("annee", passee.as_str()),
                ("ind_baptises", "7155"),
                ("ind_non_baptises", "585"),
                ("ind_mariage_catholiques", "43"),
                (mbr.as_str(), "82"),
                (taux.as_str(), "45"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    let r = c.get(&format!("/statistiques?annee={passee}")).await;
    let corps = r.corps.replace('\n', "").replace("  ", "");
    let comparaison = &corps[corps
        .find("Statistiques des chrétiens catholiques")
        .unwrap()..];
    let baptises = ligne_stat(comparaison, "Baptisés");
    assert_eq!(baptises[4], "7155");
    assert_eq!(baptises[5], "92,44%");
    assert_eq!(ligne_stat(&corps, "Mariage entre catholiques")[2], "43");
    assert_eq!(ligne_stat(&corps, "ANTILY"), ["—", "—", "82", "45%"]);
    // Le résumé de l'année en cours compare maintenant avec l'année passée.
    let r = c.get("/statistiques").await;
    assert!(
        r.corps.contains("La part des non-baptisés augmente"),
        "{}",
        r.corps
    );

    // Taux invalide refusé.
    let r = c
        .post(
            "/statistiques/bilan",
            &[("annee", passee.as_str()), (taux.as_str(), "150")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::BAD_REQUEST);

    // Photo de l'année en cours : les chiffres calculés sont enregistrés.
    let r = c
        .post(
            "/statistiques/bilan",
            &[("annee", annee.to_string().as_str())],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    let v: i32 = sqlx::query_scalar(
        "SELECT valeur FROM bilan_annuel WHERE annee = $1 AND indicateur = 'familles'",
    )
    .bind(annee)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(v, 2);

    // Réservé aux comptes de toute la paroisse.
    let mut resp = Client::new(&pool);
    resp.connexion("resp1").await;
    assert_eq!(
        resp.get("/statistiques").await.statut,
        StatusCode::FORBIDDEN
    );
    assert!(!resp.get("/").await.corps.contains("/statistiques"));
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn entrees_et_sorties_de_l_annee(pool: PgPool) {
    use chrono::Datelike;
    let t = preparer(&pool).await;
    let annee = chrono::Utc::now().date_naive().year();
    let janvier = format!("{annee}-01-01");
    let mut c = Client::new(&pool);
    c.connexion("admin").await;

    // Famille recensée : le chef n'est pas une entrée.
    let f = c.creer_famille("RAKOTO", t.apv1).await;
    let membres = format!("/familles/{f}/membres");
    for champs in [
        vec![("role", "chef"), ("nom", "RAKOTO"), ("sexe", "M")],
        // Naissance : sans date d'entrée, la date de naissance est prise.
        vec![
            ("role", "enfant"),
            ("nom", "RAKOTO"),
            ("prenoms", "Bebe"),
            ("sexe", "F"),
            ("date_naissance", janvier.as_str()),
            ("motif_entree", "naissance"),
        ],
        vec![
            ("role", "autre_parent"),
            ("nom", "RAKOTO"),
            ("prenoms", "Neny"),
            ("sexe", "F"),
            ("motif_entree", "arrivee"),
            ("date_entree", janvier.as_str()),
        ],
        vec![
            ("role", "enfant"),
            ("nom", "RAKOTO"),
            ("prenoms", "Lahy"),
            ("sexe", "M"),
        ],
    ] {
        let r = c.post(&membres, &champs).await;
        assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    }
    let id = |prenoms: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM personne WHERE prenoms = $1")
                .bind(prenoms)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let (bebe, neny, lahy) = (id("Bebe").await, id("Neny").await, id("Lahy").await);
    let date_bebe: Option<chrono::NaiveDate> =
        sqlx::query_scalar("SELECT date_entree FROM personne WHERE id = $1")
            .bind(bebe)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(date_bebe.unwrap().to_string(), janvier);
    let r = c.get(&format!("/personnes/{neny}")).await;
    assert!(
        r.corps
            .contains("Entrée dans la paroisse : Arrivée dans la paroisse (01/01/")
    );

    // Décès dans l'année.
    let r = c
        .post(
            &format!("/personnes/{neny}/statut"),
            &[("statut", "decede"), ("date", janvier.as_str())],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);

    // L'enfant fonde son foyer (nouveau foyer) ; la famille d'origine change d'APV.
    let foyer = c.creer_famille("RAKOTO Lahy", t.apv2).await;
    let r = c
        .post(
            &format!("/familles/{foyer}/membres/existant"),
            &[("personne_id", &lahy.to_string()), ("role", "chef")],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    sqlx::query("UPDATE famille_apv SET debut = make_date($2 - 1, 12, 31) WHERE famille_id = $1")
        .bind(f)
        .bind(annee)
        .execute(&pool)
        .await
        .unwrap();
    let r = c
        .post(
            &format!("/familles/{f}/demenager"),
            &[("apv_id", &t.apv2.to_string()), ("date", janvier.as_str())],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);

    let r = c.get("/statistiques").await;
    let corps = r.corps.replace('\n', "").replace("  ", "");
    assert_eq!(ligne_stat(&corps, "Naissances"), ["0", "0", "1"]);
    assert_eq!(
        ligne_stat(&corps, "Arrivées dans la paroisse"),
        ["0", "0", "1"]
    );
    assert_eq!(ligne_stat(&corps, "Décès"), ["0", "0", "1"]);
    assert_eq!(
        ligne_stat(&corps, "Solde (entrées − sorties)"),
        ["+0", "+0", "+1"]
    );
    assert_eq!(ligne_stat(&corps, "Nouveaux foyers"), ["0", "0", "1"]);
    assert_eq!(
        ligne_stat(&corps, "Familles ayant changé d&#39;APV"),
        ["0", "0", "1"]
    );
    assert!(corps.contains("La paroisse gagne des membres"));
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn verification_annuelle_et_enregistrement_automatique(pool: PgPool) {
    use chrono::{Datelike, NaiveDate};
    let t = preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("admin").await;
    let f1 = c.creer_famille("RAKOTO", t.apv1).await;
    let f2 = c.creer_famille("RABE", t.apv1).await;
    for (f, nom) in [(f1, "RAKOTO"), (f2, "RABE")] {
        let r = c
            .post(
                &format!("/familles/{f}/membres"),
                &[("role", "chef"), ("nom", nom), ("sexe", "M")],
            )
            .await;
        assert_eq!(r.statut, StatusCode::SEE_OTHER);
    }
    // Vérifiée l'an dernier : à revoir cette année.
    sqlx::query("UPDATE famille SET verifiee_le = current_date - interval '1 year' WHERE id = $1")
        .bind(f1)
        .execute(&pool)
        .await
        .unwrap();
    c.post(&format!("/familles/{f2}/verifier"), &[]).await;
    let r = c.get("/familles?a_verifier=1").await;
    assert!(r.corps.contains(&f1.to_string()) && !r.corps.contains(&f2.to_string()));
    let r = c.get("/familles").await;
    assert!(r.corps.contains(&f1.to_string()) && r.corps.contains(&f2.to_string()));
    let r = c.get("/").await;
    assert!(r.corps.contains("a_verifier=1"));

    // Enregistrement automatique : désactivé par défaut.
    let annee = chrono::Utc::now().date_naive().year();
    let reveillon = NaiveDate::from_ymd_opt(annee, 12, 31).unwrap();
    let auto = |jour| {
        let pool = pool.clone();
        async move {
            mangasoavina::statistiques::bilan_auto_si_besoin(&pool, jour)
                .await
                .unwrap()
        }
    };
    assert_eq!(auto(reveillon).await, None);
    let r = c.post("/statistiques/bilan-auto", &[("actif", "1")]).await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    assert!(
        c.get("/statistiques/bilan")
            .await
            .corps
            .contains(r#"name="actif" value="1" checked"#)
    );
    // Pas en cours d'année ; le 31 décembre une seule fois.
    assert_eq!(
        auto(NaiveDate::from_ymd_opt(annee, 6, 15).unwrap()).await,
        None
    );
    assert_eq!(auto(reveillon).await, Some(annee));
    assert_eq!(auto(reveillon).await, None);
    let familles: i32 = sqlx::query_scalar(
        "SELECT valeur FROM bilan_annuel WHERE annee = $1 AND indicateur = 'familles'",
    )
    .bind(annee)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(familles, 2);
    // Serveur arrêté le 31 : rattrapage en janvier pour l'année écoulée.
    let janvier = NaiveDate::from_ymd_opt(annee + 1, 1, 3).unwrap();
    assert_eq!(auto(janvier).await, None, "année déjà enregistrée");
    let janvier_suivant = NaiveDate::from_ymd_opt(annee + 2, 1, 3).unwrap();
    assert_eq!(auto(janvier_suivant).await, Some(annee + 1));
    // Option désactivée.
    c.post("/statistiques/bilan-auto", &[]).await;
    assert_eq!(
        auto(NaiveDate::from_ymd_opt(annee + 2, 12, 31).unwrap()).await,
        None
    );
}

// ------------------------------------------------------ Doublons de familles

/// Étape du chef du questionnaire ; `extra` ajoute des champs (confirmations).
async fn poster_chef(
    c: &mut Client,
    apv: Uuid,
    nom: &str,
    prenoms: &str,
    naissance: &str,
    telephone: &str,
    extra: &[(&str, &str)],
) -> Rep {
    let apv = apv.to_string();
    let mut champs = vec![
        ("foyer_apv", apv.as_str()),
        ("foyer_telephone", telephone),
        ("role", "chef"),
        ("nom", nom),
        ("prenoms", prenoms),
        ("sexe", "M"),
        ("date_naissance", naissance),
    ];
    champs.extend_from_slice(extra);
    c.post("/recensement/nouveau/chef", &champs).await
}

fn famille_de(r: &Rep) -> Uuid {
    r.location
        .as_deref()
        .expect("redirection attendue")
        .split('/')
        .nth(2)
        .unwrap()
        .parse()
        .unwrap()
}

async fn nombre_familles(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM famille")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn famille_semblable_signalee_avant_creation(pool: PgPool) {
    let t = preparer(&pool).await;
    sqlx::query("UPDATE apv SET numero = 201 WHERE id = $1")
        .bind(t.apv1)
        .execute(&pool)
        .await
        .unwrap();
    let mut admin = Client::new(&pool);
    admin.connexion("admin").await;
    let r = poster_chef(
        &mut admin,
        t.apv1,
        "Rakoto",
        "Jean",
        "1975-03-02",
        "034 00 000 00",
        &[],
    )
    .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    assert_eq!(nombre_familles(&pool).await, 1);

    // Le responsable (en malgache) saisit la même famille : nom proche dans
    // le même APV. Pas de case pour passer outre, même en l'envoyant.
    let mut resp = Client::new(&pool);
    resp.connexion("resp1").await;
    for extra in [&[][..], &[("confirmer_famille", "1")][..]] {
        let r = poster_chef(&mut resp, t.apv1, "RAKOTÓ", "Jean Paul", "", "", extra).await;
        assert_eq!(r.statut, StatusCode::OK);
        assert!(r.corps.contains("Toa efa voasoratra"), "{}", r.corps);
        assert!(r.corps.contains("RAKOTO Jean"));
        assert!(r.corps.contains("anarana mitovitovy"));
        assert!(!r.corps.contains(r#"name="confirmer_famille""#));
        // Pas de numéro de famille pour un responsable.
        assert!(!r.corps.contains("APV 201-001"));
    }
    assert_eq!(nombre_familles(&pool).await, 1);

    // Même téléphone écrit autrement, autre nom.
    let r = poster_chef(
        &mut resp,
        t.apv1,
        "Rabe",
        "Paul",
        "1980-01-01",
        "+261 34 00 000 00",
        &[],
    )
    .await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains("laharan-telefaonina mitovy"));

    // Même chef (nom et date de naissance) inscrit dans un autre APV : la
    // famille est signalée, avec le doublon de personne.
    let r = poster_chef(&mut admin, t.apv2, "Rakoto", "Jean", "1975-03-02", "", &[]).await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains("même chef de famille ou conjoint"));
    assert!(r.corps.contains("APV 201-001"));
    assert!(r.corps.contains(r#"name="confirmer_doublon""#));
    assert!(r.corps.contains(r#"name="confirmer_famille""#));

    // Famille sans ressemblance : créée directement.
    let r = poster_chef(&mut resp, t.apv1, "Randria", "Hery", "1990-05-05", "", &[]).await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    assert_eq!(nombre_familles(&pool).await, 2);

    // L'administrateur peut confirmer qu'il s'agit d'une autre famille.
    let r = poster_chef(
        &mut admin,
        t.apv1,
        "Rakoto",
        "Jean Paul",
        "1990-01-01",
        "",
        &[("confirmer_famille", "1")],
    )
    .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    let f = famille_de(&r);
    let confirme: bool = sqlx::query_scalar(
        "SELECT (details->>'doublon_confirme')::boolean FROM journal_audit
          WHERE entite = 'famille' AND action = 'creation' AND entite_id = $1",
    )
    .bind(f)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(confirme);

    // Ancien formulaire de création : même contrôle.
    let apv = t.apv1.to_string();
    let r = admin
        .post(
            "/familles",
            &[("nom_usuel", "Rakoto Jean"), ("apv_id", &apv)],
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains(r#"name="confirmer_famille""#));
    let r = resp
        .post(
            "/familles",
            &[
                ("nom_usuel", "Rakoto Jean"),
                ("apv_id", &apv),
                ("confirmer_famille", "1"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK);
    let r = admin
        .post(
            "/familles",
            &[
                ("nom_usuel", "Rakoto Jean"),
                ("apv_id", &apv),
                ("confirmer_famille", "1"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    assert_eq!(nombre_familles(&pool).await, 4);
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn fusion_de_deux_familles_saisies_deux_fois(pool: PgPool) {
    let t = preparer(&pool).await;
    sqlx::query("UPDATE apv SET numero = 201 WHERE id = $1")
        .bind(t.apv1)
        .execute(&pool)
        .await
        .unwrap();
    let mut c = Client::new(&pool);
    c.connexion("admin").await;

    // Première saisie : chef baptisé et un enfant.
    let r = poster_chef(
        &mut c,
        t.apv1,
        "Rakoto",
        "Jean",
        "1975-03-02",
        "",
        &[("sac_bapteme", "1")],
    )
    .await;
    let f1 = famille_de(&r);
    let enfant = |prenom: &'static str, naissance: &'static str| {
        vec![
            ("role", "enfant"),
            ("nom", "RAKOTO"),
            ("prenoms", prenom),
            ("sexe", "M"),
            ("date_naissance", naissance),
        ]
    };
    let r = c
        .post(
            &format!("/recensement/{f1}/enfants"),
            &enfant("Hery", "2005-01-01"),
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);

    // Seconde saisie de la même famille (confirmée par erreur) : le chef
    // marié, un autre enfant, et le téléphone.
    let r = poster_chef(
        &mut c,
        t.apv1,
        "Rakoto",
        "Jean",
        "1975-03-02",
        "034 11 222 33",
        &[
            ("confirmer_doublon", "1"),
            ("confirmer_famille", "1"),
            ("sac_mariage", "1"),
        ],
    )
    .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    let f2 = famille_de(&r);
    let r = c
        .post(
            &format!("/recensement/{f2}/enfants"),
            &enfant("Fara", "2008-02-02"),
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    let membre = |f: Uuid, prenoms: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, Uuid>(
                "SELECT p.id FROM personne p JOIN appartenance_famille af ON af.personne_id = p.id
                  WHERE af.famille_id = $1 AND af.fin IS NULL AND p.prenoms = $2",
            )
            .bind(f)
            .bind(prenoms)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    let (chef1, chef2, fara) = (
        membre(f1, "Jean").await,
        membre(f2, "Jean").await,
        membre(f2, "Fara").await,
    );

    // Page des doublons : réservée à l'administrateur et au secrétariat.
    let mut resp = Client::new(&pool);
    resp.connexion("resp1").await;
    assert_eq!(
        resp.get("/familles/doublons").await.statut,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        resp.get(&format!("/familles/fusion?garder={f1}&retirer={f2}"))
            .await
            .statut,
        StatusCode::FORBIDDEN
    );
    let r = c.get("/familles/doublons").await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(
        r.corps.contains(&format!("garder={f1}&amp;retirer={f2}"))
            || r.corps.contains(&format!("garder={f2}&amp;retirer={f1}"))
    );
    assert!(r.corps.contains("même chef de famille ou conjoint"));
    assert!(
        c.get("/familles")
            .await
            .corps
            .contains("/familles/doublons")
    );

    // Comparaison : le chef en double est reconnu, l'enfant Fara est ajouté.
    let r = c
        .get(&format!("/familles/fusion?garder={f1}&retirer={f2}"))
        .await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(
        r.corps
            .contains(&format!(r#"<option value="{chef1}" selected>"#))
    );

    let versions: Vec<(Uuid, i32)> =
        sqlx::query_as("SELECT id, version FROM famille WHERE id = ANY($1)")
            .bind(vec![f1, f2])
            .fetch_all(&pool)
            .await
            .unwrap();
    let version = |f: Uuid| {
        versions
            .iter()
            .find(|(id, _)| *id == f)
            .unwrap()
            .1
            .to_string()
    };
    let (g, rt) = (f1.to_string(), f2.to_string());
    let (vg, vr) = (version(f1), version(f2));
    let (m_chef, m_fara, r_chef, r_fara) = (
        format!("m_{chef2}"),
        format!("m_{fara}"),
        format!("r_{chef2}"),
        format!("r_{fara}"),
    );
    let chef1_s = chef1.to_string();

    // Version périmée : refus.
    let r = c
        .post(
            "/familles/fusion",
            &[
                ("garder", &g),
                ("retirer", &rt),
                ("version_garder", "0"),
                ("version_retirer", &vr),
                (&m_chef, &chef1_s),
                (&m_fara, "nouveau"),
                (&r_fara, "enfant"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::CONFLICT);

    let r = c
        .post(
            "/familles/fusion",
            &[
                ("garder", &g),
                ("retirer", &rt),
                ("version_garder", &vg),
                ("version_retirer", &vr),
                (&m_chef, &chef1_s),
                (&r_chef, "autre_parent"),
                (&m_fara, "nouveau"),
                (&r_fara, "enfant"),
            ],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    assert_eq!(
        r.location.as_deref(),
        Some(format!("/familles/{f1}").as_str())
    );

    // Famille conservée : trois membres, un seul chef, téléphone récupéré.
    let membres: Vec<(String, String)> = sqlx::query_as(
        "SELECT p.prenoms, af.role::text FROM appartenance_famille af JOIN personne p ON p.id = af.personne_id
          WHERE af.famille_id = $1 AND af.fin IS NULL ORDER BY p.prenoms",
    )
    .bind(f1)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        membres,
        vec![
            ("Fara".into(), "enfant".into()),
            ("Hery".into(), "enfant".into()),
            ("Jean".into(), "chef".into()),
        ]
    );
    let tel: Option<String> = sqlx::query_scalar("SELECT telephone FROM famille WHERE id = $1")
        .bind(f1)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(tel.as_deref(), Some("034 11 222 33"));
    // Le chef en double est supprimé, son mariage passe sur la fiche conservée.
    let existe: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM personne WHERE id = $1)")
        .bind(chef2)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!existe);
    let sacrements: Vec<String> = sqlx::query_scalar(
        "SELECT sacrement_code FROM sacrement_recu WHERE personne_id = $1 ORDER BY sacrement_code",
    )
    .bind(chef1)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(sacrements, vec!["bapteme", "mariage"]);

    // La famille retirée sort des listes, ses liens mènent à la famille conservée.
    let liste = c.get("/familles").await.corps;
    assert_eq!(liste.matches(&format!("/familles/{f2}")).count(), 0);
    assert_eq!(
        c.get(&format!("/familles/{f2}")).await.location.as_deref(),
        Some(format!("/familles/{f1}").as_str())
    );
    assert_eq!(
        c.get("/f/201-002").await.location.as_deref(),
        Some(format!("/familles/{f1}").as_str())
    );
    assert!(!c.get("/familles/doublons").await.corps.contains(&rt));
    // Une famille déjà fusionnée ne peut pas l'être une seconde fois.
    assert_eq!(
        c.get(&format!("/familles/fusion?garder={f1}&retirer={f2}"))
            .await
            .statut,
        StatusCode::BAD_REQUEST
    );
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn paire_declaree_distincte(pool: PgPool) {
    let t = preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("admin").await;
    let f1 = c.creer_famille("RAKOTO Jean", t.apv1).await;
    let apv = t.apv1.to_string();
    let r = c
        .post(
            "/familles",
            &[
                ("nom_usuel", "RAKOTO Jeanne"),
                ("apv_id", &apv),
                ("confirmer_famille", "1"),
            ],
        )
        .await;
    let f2: Uuid = r
        .location
        .unwrap()
        .trim_start_matches("/familles/")
        .parse()
        .unwrap();
    let r = c.get("/familles/doublons").await;
    assert!(r.corps.contains("nom proche dans le même APV"));
    let r = c
        .post(
            "/familles/doublons/ignorer",
            &[("a", &f2.to_string()), ("b", &f1.to_string())],
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    let r = c.get("/familles/doublons").await;
    assert!(!r.corps.contains(&f1.to_string()));
    assert!(r.corps.contains("Aucun doublon possible"));
}

/// Nombre de membres actuels de la famille ayant ce rôle, décédés compris.
async fn nombre_role(pool: &PgPool, famille: Uuid, role: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM appartenance_famille
          WHERE famille_id = $1 AND fin IS NULL AND role::text = $2",
    )
    .bind(famille)
    .bind(role)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn personne_nommee(pool: &PgPool, nom: &str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM personne WHERE nom = $1")
        .bind(nom)
        .fetch_one(pool)
        .await
        .unwrap()
}

const OPTION_CHEF: &str = r#"<option value="chef""#;
const OPTION_CONJOINT: &str = r#"<option value="conjoint""#;
const DEJA_CHEF: &str = "Cette famille a déjà un chef de famille.";
const DEJA_CONJOINT: &str = "Cette famille a déjà un conjoint.";

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn un_seul_chef_et_un_seul_conjoint(pool: PgPool) {
    let t = preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("admin").await;
    let f = c.creer_famille("RAKOTO", t.apv1).await;
    let membres = format!("/familles/{f}/membres");
    let nouveau = format!("{membres}/nouveau");
    let membre = |role: &'static str, nom: &'static str, sexe: &'static str| {
        [("role", role), ("nom", nom), ("sexe", sexe)]
    };

    // Le rôle disparaît de la liste dès qu'il est pris.
    let r = c.get(&nouveau).await;
    assert!(r.corps.contains(OPTION_CHEF) && r.corps.contains(OPTION_CONJOINT));
    let r = c.post(&membres, &membre("chef", "RAKOTO", "M")).await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    let r = c.get(&nouveau).await;
    assert!(!r.corps.contains(OPTION_CHEF) && r.corps.contains(OPTION_CONJOINT));
    let r = c.post(&membres, &membre("conjoint", "RASOA", "F")).await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    let r = c.get(&nouveau).await;
    assert!(!r.corps.contains(OPTION_CHEF) && !r.corps.contains(OPTION_CONJOINT));

    // L'enregistrement est refusé même si la page était déjà ouverte.
    let r = c.post(&membres, &membre("chef", "RABE", "M")).await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains(DEJA_CHEF));
    assert!(r.corps.contains(r#"value="enfant" selected"#));
    let r = c.post(&membres, &membre("conjoint", "RAVAO", "F")).await;
    assert!(r.corps.contains(DEJA_CONJOINT));
    let r = c
        .post(
            &format!("/recensement/{f}/conjoint"),
            &membre("conjoint", "RAVAO", "F"),
        )
        .await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains(DEJA_CONJOINT));

    // Rattachement d'une personne d'une autre famille.
    let g = c.creer_famille("RANDRIA", t.apv1).await;
    let r = c
        .post(
            &format!("/familles/{g}/membres"),
            &membre("chef", "RANDRIA", "M"),
        )
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    let randria = personne_nommee(&pool, "RANDRIA").await.to_string();
    let r = c.get(&format!("{membres}/existant?q=randria")).await;
    assert!(r.corps.contains(&randria));
    assert!(!r.corps.contains(OPTION_CHEF) && !r.corps.contains(OPTION_CONJOINT));
    let existant = format!("{membres}/existant");
    let r = c
        .post(&existant, &[("personne_id", &randria), ("role", "chef")])
        .await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains(DEJA_CHEF));
    assert_eq!(nombre_role(&pool, g, "chef").await, 1);
    assert_eq!(nombre_role(&pool, f, "chef").await, 1);
    assert_eq!(nombre_role(&pool, f, "conjoint").await, 1);

    // Un décès libère le rôle ; le défunt ne peut plus redevenir actif
    // comme chef une fois le rôle repris.
    let statut = format!(
        "/personnes/{}/statut",
        personne_nommee(&pool, "RAKOTO").await
    );
    let r = c.post(&statut, &[("statut", "decede")]).await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    let r = c.post(&statut, &[("statut", "actif")]).await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    let r = c.post(&statut, &[("statut", "decede")]).await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    assert!(c.get(&nouveau).await.corps.contains(OPTION_CHEF));
    let r = c
        .post(&existant, &[("personne_id", &randria), ("role", "chef")])
        .await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    let r = c.post(&statut, &[("statut", "actif")]).await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains(DEJA_CHEF));
    let reste: String =
        sqlx::query_scalar("SELECT statut::text FROM personne WHERE nom = 'RAKOTO'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(reste, "decede");
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn saisies_simultanees_d_un_chef(pool: PgPool) {
    let t = preparer(&pool).await;
    let mut a = Client::new(&pool);
    a.connexion("admin").await;
    let mut b = Client::new(&pool);
    b.connexion("admin").await;
    let f = a.creer_famille("RAKOTO", t.apv1).await;
    let membres = format!("/familles/{f}/membres");
    let (ra, rb) = tokio::join!(
        a.post(&membres, &[("role", "chef"), ("nom", "UN"), ("sexe", "M")]),
        b.post(
            &membres,
            &[("role", "chef"), ("nom", "DEUX"), ("sexe", "M")]
        ),
    );
    assert_ne!(ra.statut, rb.statut);
    assert_eq!(nombre_role(&pool, f, "chef").await, 1);
}

#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn fusion_sans_second_chef(pool: PgPool) {
    let t = preparer(&pool).await;
    let mut c = Client::new(&pool);
    c.connexion("admin").await;
    let f1 = c.creer_famille("RAKOTO", t.apv1).await;
    let f2 = c.creer_famille("ANDRIA", t.apv1).await;
    for (f, nom) in [(f1, "RAKOTO"), (f2, "ANDRIA")] {
        let r = c
            .post(
                &format!("/familles/{f}/membres"),
                &[("role", "chef"), ("nom", nom), ("sexe", "M")],
            )
            .await;
        assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    }
    let r = c
        .get(&format!("/familles/fusion?garder={f1}&retirer={f2}"))
        .await;
    assert!(!r.corps.contains(OPTION_CHEF));
    assert!(r.corps.contains(r#"value="autre_parent" selected"#));

    let p = personne_nommee(&pool, "ANDRIA").await;
    let version = |f: Uuid| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i32>("SELECT version FROM famille WHERE id = $1")
                .bind(f)
                .fetch_one(&pool)
                .await
                .unwrap()
                .to_string()
        }
    };
    let (g, rt, vg, vr) = (
        f1.to_string(),
        f2.to_string(),
        version(f1).await,
        version(f2).await,
    );
    let (m, r_) = (format!("m_{p}"), format!("r_{p}"));
    let mut champs: Vec<(&str, &str)> = vec![
        ("garder", &g),
        ("retirer", &rt),
        ("version_garder", &vg),
        ("version_retirer", &vr),
        (&m, "nouveau"),
        (&r_, "chef"),
    ];
    let r = c.post("/familles/fusion", &champs).await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains(DEJA_CHEF));
    assert_eq!(nombre_role(&pool, f2, "chef").await, 1);

    champs[5].1 = "autre_parent";
    let r = c.post("/familles/fusion", &champs).await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER, "{}", r.corps);
    assert_eq!(nombre_role(&pool, f1, "chef").await, 1);
    assert_eq!(nombre_role(&pool, f1, "autre_parent").await, 1);
}

/// Le responsable d'APV saisit et termine le questionnaire, mais ne peut pas
/// marquer une famille « vérifiée » ; le responsable de quartier le peut.
#[sqlx::test(migrator = "mangasoavina::MIGRATOR")]
async fn responsable_d_apv_ne_verifie_pas(pool: PgPool) {
    let t = preparer(&pool).await;
    sqlx::query(
        "INSERT INTO utilisateur (id, identifiant, nom_complet, mot_de_passe_hash, role, apv_id, langue)
         VALUES ($1, 'respapv', 'Responsable APV', $2, 'resp_apv', $3, 'fr')",
    )
    .bind(Uuid::now_v7())
    .bind(mangasoavina::auth::hacher_mot_de_passe(MDP).unwrap())
    .bind(t.apv1)
    .execute(&pool)
    .await
    .unwrap();
    let mut apv = Client::new(&pool);
    apv.connexion("respapv").await;
    let f = apv.creer_famille("RAKOTO", t.apv1).await;
    let (fiche, fin, verifier) = (
        format!("/familles/{f}"),
        format!("/recensement/{f}/fin"),
        format!("/familles/{f}/verifier"),
    );

    // Ni la fiche ni la fin du questionnaire ne proposent la vérification.
    let r = apv.get(&fiche).await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(r.corps.contains(&format!("{fiche}/modifier")));
    assert!(!r.corps.contains(&verifier));
    let r = apv.get(&fin).await;
    assert_eq!(r.statut, StatusCode::OK);
    assert!(!r.corps.contains(&verifier));
    assert!(r.corps.contains("la famille reste « Non vérifiée »"));

    // L'envoi direct est refusé et ne change rien.
    let r = apv.post(&verifier, &[]).await;
    assert_eq!(r.statut, StatusCode::FORBIDDEN);
    let verifiee = "SELECT verifiee_le IS NOT NULL FROM famille WHERE id = $1";
    let v: bool = sqlx::query_scalar(verifiee)
        .bind(f)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!v);

    // Le responsable de quartier garde ce droit.
    let mut quartier = Client::new(&pool);
    quartier.connexion("resp1").await;
    assert!(quartier.get(&fiche).await.corps.contains(&verifier));
    assert!(quartier.get(&fin).await.corps.contains(&verifier));
    let r = quartier.post(&verifier, &[]).await;
    assert_eq!(r.statut, StatusCode::SEE_OTHER);
    let v: bool = sqlx::query_scalar(verifiee)
        .bind(f)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(v);

    // Une famille déjà vérifiée le reste, sans texte contraire.
    let r = apv.get(&fin).await;
    assert!(!r.corps.contains("Non vérifiée"));
}
