-- Numéro d'identification de chaque famille, imprimé avec son QR code.
-- Attribué automatiquement à la création ; les familles existantes sont
-- numérotées dans l'ordre de leur enregistrement.
CREATE SEQUENCE famille_numero_seq;
ALTER TABLE famille ADD COLUMN numero bigint;
UPDATE famille f SET numero = n.rang
  FROM (SELECT id, row_number() OVER (ORDER BY cree_le, id) AS rang FROM famille) n
 WHERE n.id = f.id;
SELECT setval('famille_numero_seq', coalesce(max(numero), 0) + 1, false) FROM famille;
ALTER TABLE famille
  ALTER COLUMN numero SET DEFAULT nextval('famille_numero_seq'),
  ALTER COLUMN numero SET NOT NULL,
  ADD CONSTRAINT famille_numero_unique UNIQUE (numero);
ALTER SEQUENCE famille_numero_seq OWNED BY famille.numero;
