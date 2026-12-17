use std::sync::Arc;

use anyhow::Context;
use mangasoavina::config::Config;
use mangasoavina::init::{ParamsInit, initialiser};
use mangasoavina::{AppState, MIGRATOR, app};
use sqlx::postgres::PgPoolOptions;
use tokio::io::AsyncBufReadExt;
use tracing_subscriber::EnvFilter;

const AIDE: &str = "Utilisation :
  mangasoavina serve
      Applique les migrations puis démarre le serveur web.
  mangasoavina init --eglise NOM --code CODE --identifiant LOGIN --nom \"NOM COMPLET\"
      Crée l'église (si absente) et un compte administrateur. Le mot de passe
      est lu dans INIT_MOT_DE_PASSE ou sur l'entrée standard.

Variables : DATABASE_URL (obligatoire), ADRESSE_ECOUTE (0.0.0.0:8080),
COOKIE_SECURE (true), SESSION_INACTIVITE_MINUTES (30), RUST_LOG, LOG_JSON.";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let filtre =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,sqlx=warn"));
    if std::env::var("LOG_JSON").is_ok_and(|v| v == "1" || v == "true") {
        tracing_subscriber::fmt()
            .with_env_filter(filtre)
            .json()
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filtre).init();
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    let commande = args.first().map(String::as_str).unwrap_or("serve");
    if !matches!(commande, "serve" | "init") {
        println!("{AIDE}");
        return Ok(());
    }

    let config = Config::depuis_env()?;
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect(&config.database_url)
        .await
        .context("connexion à PostgreSQL impossible")?;
    MIGRATOR.run(&pool).await.context("échec des migrations")?;

    if commande == "init" {
        let valeur = |nom: &str| -> anyhow::Result<String> {
            args.windows(2)
                .find(|w| w[0] == nom)
                .map(|w| w[1].clone())
                .with_context(|| format!("argument {nom} manquant\n\n{AIDE}"))
        };
        let mot_de_passe = match std::env::var("INIT_MOT_DE_PASSE") {
            Ok(m) => m,
            Err(_) => {
                eprintln!("Mot de passe de l'administrateur (12 caractères au moins) :");
                let mut ligne = String::new();
                tokio::io::BufReader::new(tokio::io::stdin())
                    .read_line(&mut ligne)
                    .await?;
                ligne.trim_end_matches(['\r', '\n']).to_owned()
            }
        };
        initialiser(
            &pool,
            &ParamsInit {
                eglise: valeur("--eglise")?,
                code: valeur("--code")?,
                identifiant: valeur("--identifiant")?,
                nom_complet: valeur("--nom")?,
                mot_de_passe,
            },
        )
        .await?;
        println!("Installation initialisée.");
        return Ok(());
    }

    let adresse = config.adresse_ecoute.clone();
    let etat = AppState {
        pool,
        config: Arc::new(config),
    };
    tokio::spawn(mangasoavina::statistiques::tache_bilan_auto(
        etat.pool.clone(),
    ));
    let ecoute = tokio::net::TcpListener::bind(&adresse).await?;
    tracing::info!(%adresse, "serveur démarré");
    axum::serve(ecoute, app(etat))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
