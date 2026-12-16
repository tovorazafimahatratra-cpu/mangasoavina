-- Organisations chrétiennes de la paroisse (associations pieuses, commissions,
-- groupes de prière...) regroupées par catégorie. Un chrétien peut être
-- inscrit à plusieurs organisations.

CREATE TABLE categorie_organisation (
  id uuid PRIMARY KEY,
  nom text NOT NULL,
  ordre smallint NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX categorie_organisation_nom ON categorie_organisation (lower(nom));

CREATE TABLE organisation (
  id uuid PRIMARY KEY,
  categorie_id uuid NOT NULL REFERENCES categorie_organisation,
  nom text NOT NULL,
  -- Une organisation désactivée n'est plus proposée, mais ses inscrits restent.
  active boolean NOT NULL DEFAULT true
);
CREATE UNIQUE INDEX organisation_nom ON organisation (categorie_id, lower(nom));

CREATE TABLE adhesion_organisation (
  personne_id uuid NOT NULL REFERENCES personne ON DELETE CASCADE,
  organisation_id uuid NOT NULL REFERENCES organisation,
  depuis date,
  cree_le timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (personne_id, organisation_id)
);
CREATE INDEX adhesion_organisation_organisation ON adhesion_organisation (organisation_id);

-- Liste initiale de la paroisse.
WITH categories (ordre, nom, organisations) AS (VALUES
  (1, 'FIKAMBANANA MASINA', ARRAY['AFAFI-FET', 'ANTILY', 'AVE MARIA', 'CROIX D''OR', 'MDMK',
      'EKIPAN''NY RAOZERY', 'FANILO', 'GARDE D''HONNEUR', 'MB GENEVIEVE', 'MAMPIKOLO', 'SASEM', 'VMK']),
  (2, 'VAOMIRAN''ASA', ARRAY['SEFADA', 'FIFAKRI', 'MPISERVY', 'VVF', 'VAOFAFIA', 'FAHASALAMANA',
      'MPITENDRY', 'MPIZARA KOMONIO', 'CHORALE FAFISOA', 'CHORALE MAITIMOLALY', 'CHORALE UNISSON']),
  (3, 'VONDROM-BAVAKA', ARRAY['AFA', 'KARISMATIKA']),
  (4, 'ANKOHONANA', ARRAY['LAHIKA VOKASIONISTA', 'ORDRE FRANCISCAIN SECULIER', 'FAMILLE IMMACULEE',
      'FAMILLE TRINITAIRE'])
), cat AS (
  INSERT INTO categorie_organisation (id, nom, ordre)
  SELECT gen_random_uuid(), nom, ordre FROM categories
  RETURNING id, nom
)
INSERT INTO organisation (id, categorie_id, nom)
SELECT gen_random_uuid(), cat.id, o.nom
FROM cat JOIN categories c ON c.nom = cat.nom, unnest(c.organisations) AS o(nom);
