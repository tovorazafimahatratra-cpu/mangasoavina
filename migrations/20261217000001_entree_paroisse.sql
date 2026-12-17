-- Entrée d'une personne dans la paroisse, pour suivre les mouvements après le
-- recensement : « recensement » pour la population de départ, sinon naissance,
-- arrivée dans la paroisse ou mariage avec un paroissien, et la date réelle.
ALTER TABLE personne
  ADD COLUMN motif_entree text NOT NULL DEFAULT 'recensement'
    CHECK (motif_entree IN ('recensement', 'naissance', 'arrivee', 'mariage')),
  ADD COLUMN date_entree date;
