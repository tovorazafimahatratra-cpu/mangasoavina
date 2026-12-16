-- Numéro du Faritra (quartier) et de l'APV, par exemple Faritra 4 et APV 401.
-- Sert au tri ; facultatif pour les données déjà saisies.
ALTER TABLE quartier ADD COLUMN numero int CHECK (numero > 0);
ALTER TABLE apv ADD COLUMN numero int CHECK (numero > 0);
CREATE UNIQUE INDEX quartier_numero ON quartier (eglise_id, numero);
CREATE UNIQUE INDEX apv_numero ON apv (numero);
