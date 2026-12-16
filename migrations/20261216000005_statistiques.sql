-- Statistiques de la paroisse (rapport annuel).

-- « Tonga mivavaka » : la personne vient-elle régulièrement à la prière
-- (messe du dimanche) ? NULL = pas encore renseigné.
ALTER TABLE personne ADD COLUMN pratiquant boolean;

-- Confession catholique (champ libre, vide ou « catholique » par défaut).
CREATE FUNCTION est_catholique(text) RETURNS boolean
  LANGUAGE sql IMMUTABLE PARALLEL SAFE
  AS $$ SELECT lower(f_unaccent(trim(coalesce($1, '')))) IN ('', 'catholique', 'katolika', 'katolika romana') $$;

-- Chiffres d'une année enregistrés pour comparaison d'une année sur l'autre :
-- photo de l'année en cours enregistrée par l'administrateur, ou chiffres des
-- années précédentes recopiés des rapports papier.
CREATE TABLE bilan_annuel (
  annee int NOT NULL CHECK (annee BETWEEN 1900 AND 2200),
  indicateur text NOT NULL,
  valeur int NOT NULL CHECK (valeur >= 0),
  PRIMARY KEY (annee, indicateur)
);

-- Organisations : nombre de membres d'une année passée et taux de
-- participation (« fahavitrihana ») estimé par l'organisation.
CREATE TABLE organisation_annee (
  organisation_id uuid NOT NULL REFERENCES organisation ON DELETE CASCADE,
  annee int NOT NULL CHECK (annee BETWEEN 1900 AND 2200),
  membres int CHECK (membres >= 0),
  fahavitrihana smallint CHECK (fahavitrihana BETWEEN 0 AND 100),
  PRIMARY KEY (organisation_id, annee)
);
