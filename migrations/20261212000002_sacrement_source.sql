-- Origine d'un sacrement reçu : déclaré par la famille lors du recensement,
-- ou relevé dans un registre sacramentel (prêtre, secrétariat).
ALTER TABLE sacrement_recu
  ADD COLUMN source text NOT NULL DEFAULT 'registre' CHECK (source IN ('registre', 'declaration'));
