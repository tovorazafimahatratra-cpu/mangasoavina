-- Numéro d'identification des familles, imprimé avec leur QR code :
-- numéro de l'APV et numéro d'ordre de la famille dans cet APV (APV 201-001).
-- Le numéro d'ordre est porté par le rattachement à l'APV : une famille qui
-- change d'APV reçoit un nouveau numéro, et un numéro n'est jamais réattribué
-- dans un même APV (l'ancienne carte mène toujours à la même famille).
ALTER TABLE famille_apv ADD COLUMN numero int;
UPDATE famille_apv fa SET numero = n.rang
  FROM (SELECT fa2.famille_id, fa2.debut,
               row_number() OVER (PARTITION BY fa2.apv_id ORDER BY fa2.debut, f.cree_le, f.id) AS rang
          FROM famille_apv fa2 JOIN famille f ON f.id = fa2.famille_id) n
 WHERE n.famille_id = fa.famille_id AND n.debut = fa.debut;

-- Attribution automatique à chaque rattachement (création, déménagement) et
-- quand l'APV d'un rattachement est corrigé le jour même.
CREATE FUNCTION famille_apv_numeroter() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  IF (TG_OP = 'INSERT' AND NEW.numero IS NULL)
     OR (TG_OP = 'UPDATE' AND NEW.apv_id <> OLD.apv_id) THEN
    -- Verrou sur l'APV : deux saisies simultanées n'obtiennent pas le même numéro.
    PERFORM 1 FROM apv WHERE id = NEW.apv_id FOR UPDATE;
    SELECT coalesce(max(numero), 0) + 1 INTO NEW.numero FROM famille_apv WHERE apv_id = NEW.apv_id;
  END IF;
  RETURN NEW;
END $$;
CREATE TRIGGER famille_apv_numero BEFORE INSERT OR UPDATE OF apv_id ON famille_apv
  FOR EACH ROW EXECUTE FUNCTION famille_apv_numeroter();

ALTER TABLE famille_apv
  ALTER COLUMN numero SET NOT NULL,
  ADD CONSTRAINT famille_apv_numero_unique UNIQUE (apv_id, numero),
  ADD CONSTRAINT famille_apv_numero_positif CHECK (numero > 0);

-- Nom officiel de la paroisse, imprimé sur les cartes (installation à une seule église).
UPDATE eglise SET nom = 'PAROISSE TRINITE MASINA MANGASOAVINA'
 WHERE (SELECT count(*) FROM eglise) = 1;
