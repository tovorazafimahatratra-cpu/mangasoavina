# Mangasoavina

Gestion des membres d'une paroisse catholique : Église → Quartier → APV → Famille → Personnes,
avec l'historique des rattachements, les décès et départs, et les sacrements reçus.
Interface bilingue malgache / français, pensée pour la saisie du recensement sur tablette.

Stack : Rust (Axum, SQLx, Askama), PostgreSQL 16, pages rendues côté serveur avec htmx,
installable comme application (PWA). Voir le document d'architecture du projet.

## Phase 1 : contenu

- **Comptes et rôles** : administrateur, prêtre, secrétariat, responsable de quartier, responsable d'APV.
  Chaque compte a un périmètre (église, quartier ou APV) appliqué côté serveur à toutes les lectures et écritures.
- **Sécurité** : mots de passe Argon2id (12 caractères au moins), sessions stockées en base,
  cookie `HttpOnly` + `SameSite=Strict` + `Secure`, expiration après 30 minutes d'inactivité,
  blocage 15 minutes après 5 échecs, contrôle d'origine des requêtes d'écriture (CSRF),
  en-têtes de sécurité (CSP stricte, `X-Frame-Options`…), journal d'audit (création, modification,
  consultation de fiche, connexion).
- **Territoire** : saisie des quartiers et APV par l'administrateur.
- **Questionnaire de recensement** : la famille s'enregistre étape par étape (foyer, chef de famille
  et ses sacrements, conjoint, enfants, autres personnes, vérification). Chaque personne est
  enregistrée dès son étape validée ; les sacrements saisis sont marqués « déclarés » jusqu'à
  vérification dans le registre.
- **Recensement** : création de famille, ajout des membres (rôle, sexe, date de naissance…),
  détection des doublons (nom sans accents + date de naissance), rattachement d'une personne déjà
  enregistrée à un nouveau foyer (l'enfant qui se marie garde ses sacrements), déménagement
  historisé vers un autre APV, décès / départ, marquage « famille vérifiée », verrou optimiste
  (une fiche modifiée entre-temps n'est jamais écrasée).
- **Identification des familles** : chaque famille reçoit un numéro formé du numéro de son APV et de son
  numéro d'ordre dans l'APV (`APV 201-001`), attribué automatiquement dès que l'APV a un numéro. Sa fiche affiche
  un QR code qui, scanné avec une tablette ou un téléphone, ouvre la fiche (connexion et périmètre exigés).
  La carte à imprimer porte le nom de la paroisse, le QR code, le numéro et le Faritra / APV. Une famille qui
  change d'APV reçoit un nouveau numéro ; son ancienne carte mène toujours à sa fiche. La liste des familles se
  recherche aussi par numéro.
- **Doublons de familles** : avant de créer une famille (questionnaire ou ancien formulaire), l'application
  affiche les familles qui lui ressemblent : nom proche dans le même APV (sans accents, par trigrammes), même
  numéro de téléphone (famille, chef ou conjoint ; `034 12 345 67` = `+261 34 12 345 67`), ou même chef / conjoint
  déjà inscrit dans une autre famille. Seuls l'administrateur et le secrétariat peuvent confirmer qu'il s'agit
  d'une autre famille ; les responsables de quartier et d'APV complètent la fiche existante. La page
  « Doublons possibles » (administrateur, secrétariat) liste les paires suspectes : on peut les déclarer distinctes,
  ou les fusionner en indiquant pour chaque membre s'il est la même personne qu'un membre de la famille conservée
  (sacrements, organisations et historique réunis sur une seule fiche) ou s'il y est ajouté. La famille retirée
  garde son numéro : son ancienne carte QR mène à la famille conservée.
- **Sacrements** : référentiel bilingue en base (Batemy, Katekomena, Konfesy I, Komonio I,
  Fankaherezana, Mariazy, Mariazy « Disparite de culte »…), saisie des sacrements reçus (date, paroisse,
  officiant, n° de registre). Le prêtre, le secrétariat et l'administrateur saisissent les registres ;
  les responsables du recensement enregistrent des sacrements « déclarés ».
- **Organisations chrétiennes** : référentiel par catégorie (FIKAMBANANA MASINA, VAOMIRAN'ASA,
  VONDROM-BAVAKA, ANKOHONANA…) géré par l'administrateur ; un chrétien peut être inscrit à plusieurs
  organisations depuis sa fiche (date d'inscription facultative) ou en cochant
  ses organisations dans le questionnaire de recensement. Une organisation désactivée n'est plus
  proposée mais garde ses inscrits.
- **Tableau de bord** : avancement du recensement par APV (familles, familles vérifiées, personnes, hommes / femmes).
- **Bilinguisme** : textes dans `locales/fr/main.ftl` et `locales/mg/main.ftl` (format Fluent).
  Chaque utilisateur choisit sa langue ; un test vérifie que les deux fichiers ont les mêmes clés.

Prévu ensuite : statistiques détaillées et exports (fin de phase 1), hors-ligne du recensement
(phase 2), certificats (phase 3), double facteur et code PIN tablette.

## Développement

Prérequis : Rust stable, PostgreSQL 16 avec les extensions `unaccent` et `pg_trgm` (paquet `postgresql-contrib`).

```sh
createdb mangasoavina
export DATABASE_URL=postgres://localhost/mangasoavina
export COOKIE_SECURE=false            # pas de HTTPS en local
# Église et premier administrateur (les migrations s'appliquent automatiquement)
cargo run -- init --eglise "PAROISSE TRINITE MASINA MANGASOAVINA" --code MGS --identifiant admin --nom "Administrateur"
cargo run -- serve                    # http://localhost:8080
```

Tests (unitaires et de bout en bout ; chaque test crée sa propre base temporaire) :

```sh
DATABASE_URL=postgres://localhost/postgres cargo test
cargo fmt --check && cargo clippy --all-targets -- -D warnings
```

Organisation du code :

| Fichier | Rôle |
|---|---|
| `migrations/` | Schéma PostgreSQL (SQLx, appliqué au démarrage) |
| `src/auth.rs` | Connexion, sessions, droits par rôle, protection CSRF |
| `src/perimetre.rs` | Filtrage par périmètre (quartier, APV) |
| `src/familles.rs`, `src/personnes.rs` | Saisie du recensement et sacrements |
| `src/doublons.rs` | Familles semblables, doublons possibles et fusion |
| `src/organisations.rs` | Organisations chrétiennes et inscriptions |
| `src/territoire.rs`, `src/utilisateurs.rs` | Administration |
| `src/i18n.rs`, `locales/` | Traductions Fluent fr / mg |
| `templates/` | Gabarits HTML Askama |
| `static/` | CSS, htmx, service worker (intégrés au binaire) |

## Déploiement

Un VPS avec Docker : `cp .env.example .env`, renseigner `POSTGRES_PASSWORD` et `DOMAINE`, puis
`docker compose up -d --build`. Caddy obtient le certificat HTTPS. Initialiser ensuite :

```sh
docker compose run --rm -e INIT_MOT_DE_PASSE='…' app init --eglise "…" --code … --identifiant admin --nom "…"
```

Le service `sauvegarde` copie la base chaque jour dans `./sauvegardes/` (`mangasoavina-AAAA-MM-JJ.dump`,
30 jours gardés). Ces copies restent sur le serveur : en rapatrier une régulièrement ailleurs. Restauration :

```sh
docker compose stop app
docker compose exec -T db pg_restore -U mangasoavina -d mangasoavina --clean --if-exists < sauvegardes/mangasoavina-AAAA-MM-JJ.dump
docker compose start app
```

Mise à jour : `git pull && docker compose up -d --build` (les migrations s'appliquent au démarrage).
Prévoir 4 Go de mémoire sur le VPS pour la compilation.

Variables : `DATABASE_URL` (obligatoire), `ADRESSE_ECOUTE` (`0.0.0.0:8080`), `COOKIE_SECURE` (`true`),
`SESSION_INACTIVITE_MINUTES` (`30`), `RUST_LOG`, `LOG_JSON`.
