-- Schéma initial : territoire, familles, personnes, sacrements, recensement,
-- comptes, sessions et audit. Les identifiants sont des UUID v7 générés par
-- l'application (création hors-ligne sans conflit en phase 2).

CREATE EXTENSION IF NOT EXISTS unaccent;
CREATE EXTENSION IF NOT EXISTS pg_trgm;

-- unaccent() n'est pas IMMUTABLE : on l'enveloppe pour pouvoir l'indexer.
CREATE FUNCTION f_unaccent(text) RETURNS text
  LANGUAGE sql IMMUTABLE PARALLEL SAFE STRICT
  AS $$ SELECT public.unaccent('public.unaccent'::regdictionary, $1) $$;

CREATE TYPE sexe AS ENUM ('M', 'F');
CREATE TYPE statut_personne AS ENUM ('actif', 'decede', 'parti', 'inconnu');
CREATE TYPE role_famille AS ENUM ('chef', 'conjoint', 'enfant', 'autre_parent', 'a_charge');
CREATE TYPE role_utilisateur AS ENUM ('admin', 'pretre', 'secretariat', 'resp_quartier', 'resp_apv');

-- ---------------------------------------------------------------- Territoire

CREATE TABLE eglise (
  id uuid PRIMARY KEY,
  nom text NOT NULL,
  code text NOT NULL UNIQUE,
  localite text
);

CREATE TABLE quartier (
  id uuid PRIMARY KEY,
  eglise_id uuid NOT NULL REFERENCES eglise,
  nom text NOT NULL,
  UNIQUE (eglise_id, nom)
);

CREATE TABLE apv (
  id uuid PRIMARY KEY,
  quartier_id uuid NOT NULL REFERENCES quartier,
  nom text NOT NULL,
  UNIQUE (quartier_id, nom)
);

-- ---------------------------------------------------- Familles et personnes

CREATE TABLE famille (
  id uuid PRIMARY KEY,
  nom_usuel text NOT NULL,
  repere_adresse text,
  telephone text,
  verifiee_le date,
  cree_le timestamptz NOT NULL DEFAULT now(),
  modifie_le timestamptz NOT NULL DEFAULT now(),
  version int NOT NULL DEFAULT 1
);
CREATE INDEX famille_nom_trgm ON famille USING gin (f_unaccent(lower(nom_usuel)) gin_trgm_ops);

-- Rattachement historisé famille -> APV.
CREATE TABLE famille_apv (
  famille_id uuid NOT NULL REFERENCES famille ON DELETE CASCADE,
  apv_id uuid NOT NULL REFERENCES apv,
  debut date NOT NULL,
  fin date,
  PRIMARY KEY (famille_id, debut),
  CHECK (fin IS NULL OR fin >= debut)
);
CREATE UNIQUE INDEX famille_apv_courante ON famille_apv (famille_id) WHERE fin IS NULL;
CREATE INDEX famille_apv_apv ON famille_apv (apv_id) WHERE fin IS NULL;

CREATE TABLE personne (
  id uuid PRIMARY KEY,
  nom text NOT NULL,
  prenoms text,
  sexe sexe NOT NULL,
  date_naissance date,
  confession text NOT NULL DEFAULT 'catholique',
  statut statut_personne NOT NULL DEFAULT 'actif',
  date_deces date,
  date_depart date,
  telephone text,
  profession text,
  cree_le timestamptz NOT NULL DEFAULT now(),
  modifie_le timestamptz NOT NULL DEFAULT now(),
  version int NOT NULL DEFAULT 1,
  CHECK (date_deces IS NULL OR statut = 'decede'),
  CHECK (date_depart IS NULL OR statut = 'parti')
);
CREATE INDEX personne_nom_trgm ON personne
  USING gin (f_unaccent(lower(nom || ' ' || coalesce(prenoms, ''))) gin_trgm_ops);

-- Rôle d'une personne dans une famille, historisé.
CREATE TABLE appartenance_famille (
  personne_id uuid NOT NULL REFERENCES personne ON DELETE CASCADE,
  famille_id uuid NOT NULL REFERENCES famille ON DELETE CASCADE,
  role role_famille NOT NULL,
  debut date NOT NULL DEFAULT current_date,
  fin date,
  PRIMARY KEY (personne_id, famille_id, debut),
  CHECK (fin IS NULL OR fin >= debut)
);
CREATE UNIQUE INDEX une_famille_courante ON appartenance_famille (personne_id) WHERE fin IS NULL;
CREATE INDEX appartenance_famille_famille ON appartenance_famille (famille_id) WHERE fin IS NULL;

-- ---------------------------------------------------------------- Sacrements

CREATE TABLE sacrement (
  code text PRIMARY KEY,
  libelle_fr text NOT NULL,
  libelle_mg text NOT NULL,
  ordre smallint NOT NULL
);

INSERT INTO sacrement (code, libelle_fr, libelle_mg, ordre) VALUES
  ('bapteme',            'Baptême',                 'Batisa',                 1),
  ('premiere_communion', 'Première communion',      'Komonio voalohany',      2),
  ('confirmation',       'Confirmation',            'Fankaherezana',          3),
  ('mariage',            'Mariage',                 'Mariazy',                4),
  ('ordre',              'Ordre',                   'Filaharana masina',      5),
  ('onction_malades',    'Onction des malades',     'Fanosorana ny marary',   6);

CREATE TABLE acte_mariage (
  id uuid PRIMARY KEY,
  date_mariage date,
  paroisse_lieu text,
  numero_registre text
);

CREATE TABLE sacrement_recu (
  id uuid PRIMARY KEY,
  personne_id uuid NOT NULL REFERENCES personne ON DELETE CASCADE,
  sacrement_code text NOT NULL REFERENCES sacrement,
  date_reception date,
  paroisse_lieu text,
  officiant text,
  numero_registre text,
  acte_mariage_id uuid REFERENCES acte_mariage,
  cree_le timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX sacrement_recu_personne ON sacrement_recu (personne_id);

-- --------------------------------------------------------------- Recensement

CREATE TABLE campagne_recensement (
  id uuid PRIMARY KEY,
  libelle text NOT NULL,
  debut date NOT NULL,
  fin date,
  CHECK (fin IS NULL OR fin >= debut)
);

-- ---------------------------------------------------- Comptes et sécurité

CREATE TABLE utilisateur (
  id uuid PRIMARY KEY,
  identifiant text NOT NULL,
  nom_complet text NOT NULL,
  mot_de_passe_hash text NOT NULL,
  role role_utilisateur NOT NULL,
  -- périmètre : NULL/NULL = toute l'église ; quartier ou APV sinon
  quartier_id uuid REFERENCES quartier,
  apv_id uuid REFERENCES apv,
  langue text NOT NULL DEFAULT 'fr' CHECK (langue IN ('fr', 'mg')),
  actif boolean NOT NULL DEFAULT true,
  echecs_connexion int NOT NULL DEFAULT 0,
  verrouille_jusqua timestamptz,
  cree_le timestamptz NOT NULL DEFAULT now(),
  CHECK (role <> 'resp_quartier' OR (quartier_id IS NOT NULL AND apv_id IS NULL)),
  CHECK (role <> 'resp_apv' OR (apv_id IS NOT NULL AND quartier_id IS NULL)),
  CHECK (role IN ('resp_quartier', 'resp_apv') OR (quartier_id IS NULL AND apv_id IS NULL))
);
CREATE UNIQUE INDEX utilisateur_identifiant ON utilisateur (lower(identifiant));

CREATE TABLE session (
  jeton_hash text PRIMARY KEY,           -- SHA-256 du jeton du cookie
  utilisateur_id uuid NOT NULL REFERENCES utilisateur ON DELETE CASCADE,
  cree_le timestamptz NOT NULL DEFAULT now(),
  derniere_activite timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX session_utilisateur ON session (utilisateur_id);

CREATE TABLE journal_audit (
  id bigserial PRIMARY KEY,
  quand timestamptz NOT NULL DEFAULT now(),
  utilisateur_id uuid REFERENCES utilisateur ON DELETE SET NULL,
  action text NOT NULL,                  -- creation, modification, suppression, connexion...
  entite text NOT NULL,                  -- famille, personne, sacrement_recu...
  entite_id uuid,
  details jsonb
);
CREATE INDEX journal_audit_entite ON journal_audit (entite, entite_id);
