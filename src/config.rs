//! Configuration lue dans les variables d'environnement.

use std::env;

#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub adresse_ecoute: String,
    /// Ajoute l'attribut `Secure` au cookie de session (désactiver seulement en local, sans HTTPS).
    pub cookie_secure: bool,
    /// Durée d'inactivité, en minutes, au-delà de laquelle la session expire.
    pub inactivite_minutes: i64,
}

impl Config {
    pub fn depuis_env() -> anyhow::Result<Config> {
        Ok(Config {
            database_url: env::var("DATABASE_URL")
                .map_err(|_| anyhow::anyhow!("la variable DATABASE_URL est obligatoire"))?,
            adresse_ecoute: env::var("ADRESSE_ECOUTE").unwrap_or_else(|_| "0.0.0.0:8080".into()),
            cookie_secure: env::var("COOKIE_SECURE")
                .map(|v| v != "false" && v != "0")
                .unwrap_or(true),
            inactivite_minutes: env::var("SESSION_INACTIVITE_MINUTES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(30),
        })
    }

    /// Configuration pour les tests.
    pub fn test() -> Config {
        Config {
            database_url: String::new(),
            adresse_ecoute: "127.0.0.1:0".into(),
            cookie_secure: false,
            inactivite_minutes: 30,
        }
    }
}
