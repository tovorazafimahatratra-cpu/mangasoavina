-- Doublons de familles : une famille saisie deux fois est fusionnée dans
-- l'autre. Elle n'est pas supprimée : son numéro (et sa carte QR) reste
-- attribué et mène à la famille conservée.
ALTER TABLE famille
  ADD COLUMN fusionnee_dans uuid REFERENCES famille,
  ADD COLUMN fusionnee_le timestamptz,
  ADD CONSTRAINT famille_fusion_pas_elle_meme CHECK (fusionnee_dans IS NULL OR fusionnee_dans <> id);
CREATE INDEX famille_fusionnee_dans ON famille (fusionnee_dans) WHERE fusionnee_dans IS NOT NULL;

-- Paires signalées comme doublons possibles mais qui sont bien deux familles
-- distinctes : elles ne sont plus proposées.
CREATE TABLE famille_pas_doublon (
  famille_a uuid NOT NULL REFERENCES famille ON DELETE CASCADE,
  famille_b uuid NOT NULL REFERENCES famille ON DELETE CASCADE,
  par uuid REFERENCES utilisateur ON DELETE SET NULL,
  le timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (famille_a, famille_b),
  CHECK (famille_a < famille_b)
);

-- Clé de comparaison d'un numéro de téléphone : ses 9 derniers chiffres
-- (034 12 345 67 et +261 34 12 345 67 donnent la même clé). Absente pour
-- un numéro trop court.
CREATE FUNCTION telephone_cle(text) RETURNS text
  LANGUAGE sql IMMUTABLE PARALLEL SAFE
  AS $$ SELECT CASE WHEN length(regexp_replace(coalesce($1, ''), '\D', '', 'g')) >= 9
                    THEN right(regexp_replace($1, '\D', '', 'g'), 9) END $$;
