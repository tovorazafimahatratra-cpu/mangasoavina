-- Liste des sacrements de la paroisse et leurs noms malgaches :
-- Batemy, Katekomena (olon-dehibe), Konfesy I, Komonio I, Fankaherezana,
-- Mariazy, Mariazy « Disparite de culte ».

INSERT INTO sacrement (code, libelle_fr, libelle_mg, ordre) VALUES
  ('katekomena',          'Catéchumène (adulte)',              'Katekomena (olon-dehibe)',          2),
  ('premiere_confession', 'Première confession',               'Konfesy I',                         3),
  ('mariage_disparite',   'Mariage « disparité de culte »',    'Mariazy « Disparite de culte »',    7);

UPDATE sacrement s SET libelle_mg = v.libelle_mg, ordre = v.ordre
FROM (VALUES
  ('bapteme',            'Batemy',               1),
  ('premiere_communion', 'Komonio I',            4),
  ('confirmation',       'Fankaherezana',        5),
  ('mariage',            'Mariazy',              6)
) AS v(code, libelle_mg, ordre)
WHERE s.code = v.code;

-- L'Ordre et l'Onction des malades ne font pas partie de la liste de la
-- paroisse (conservés seulement s'ils ont déjà été saisis pour quelqu'un).
DELETE FROM sacrement s
WHERE s.code IN ('ordre', 'onction_malades')
  AND NOT EXISTS (SELECT 1 FROM sacrement_recu r WHERE r.sacrement_code = s.code);
