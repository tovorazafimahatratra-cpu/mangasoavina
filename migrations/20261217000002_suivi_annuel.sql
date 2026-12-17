-- Historique des inscriptions aux organisations : un retrait garde la ligne
-- avec sa date de fin (qui a quitté un groupe, et quand). Une personne peut
-- se réinscrire plus tard : une seule inscription en cours par organisation.
ALTER TABLE adhesion_organisation
  ADD COLUMN id uuid NOT NULL DEFAULT gen_random_uuid(),
  ADD COLUMN fin date;
ALTER TABLE adhesion_organisation
  DROP CONSTRAINT adhesion_organisation_pkey,
  ADD PRIMARY KEY (id),
  ADD CONSTRAINT adhesion_organisation_dates CHECK (fin IS NULL OR depuis IS NULL OR fin >= depuis);
CREATE UNIQUE INDEX adhesion_organisation_en_cours
  ON adhesion_organisation (personne_id, organisation_id) WHERE fin IS NULL;
CREATE INDEX adhesion_organisation_personne ON adhesion_organisation (personne_id);

-- Réglages de l'application modifiables par l'administrateur.
CREATE TABLE parametre (
  cle text PRIMARY KEY,
  valeur text NOT NULL
);
