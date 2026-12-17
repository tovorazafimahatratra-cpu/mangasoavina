//! Résumé des statistiques : points positifs, points d'attention et
//! conclusion, déduits des évolutions d'une année sur l'autre.
//!
//! Règles (seuils choisis pour ne signaler que les évolutions nettes) :
//! - parts de la population et des foyers : évolution d'au moins 1 point
//!   entre la première année connue et l'année affichée ;
//! - sacrements : variation d'au moins 20 % par rapport à l'année précédente,
//!   sur une base d'au moins 5 ;
//! - organisations : hausse d'au moins 30 % (et 5 membres) ou baisse d'au
//!   moins 15 % (et 3 membres) entre la première année connue et l'année
//!   affichée ; les quatre plus fortes de chaque sens.

use std::collections::HashMap;

use crate::i18n::Tr;

/// Chiffres d'une année : indicateur → valeur (absente si inconnue).
pub type Annee = HashMap<String, Option<i64>>;

/// Membres d'une organisation pour chacune des années affichées.
pub struct Organisation {
    pub nom: String,
    pub membres: Vec<Option<i64>>,
}

#[derive(Default)]
pub struct Resume {
    pub positifs: Vec<String>,
    pub attention: Vec<String>,
    pub remarques: Vec<String>,
    pub conclusion: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Theme {
    Pratique,
    Foyers,
    Bapteme,
    Sacrements,
    Organisations,
    Mouvements,
}

impl Theme {
    fn cle(self) -> &'static str {
        match self {
            Theme::Pratique => "stat-theme-pratique",
            Theme::Foyers => "stat-theme-foyers",
            Theme::Bapteme => "stat-theme-bapteme",
            Theme::Sacrements => "stat-theme-sacrements",
            Theme::Organisations => "stat-theme-organisations",
            Theme::Mouvements => "stat-theme-mouvements",
        }
    }
}

const SACREMENTS_SUIVIS: &[&str] = &[
    "bapteme_0_1",
    "bapteme_1_7",
    "bapteme_7_plus",
    "katekomena",
    "premiere_confession",
    "premiere_communion",
    "confirmation",
    "mariage_catholiques",
    "mariage_mixte",
    "mariage_disparite",
];

fn pc(v: f64) -> String {
    format!("{v:.1}%").replace('.', ",")
}

fn valeur(a: &Annee, code: &str) -> Option<i64> {
    a.get(code).copied().flatten()
}

/// Part d'un indicateur, en pourcentage de sa base (chrétiens ou foyers).
fn part(a: &Annee, code: &str) -> Option<f64> {
    let base = if code.starts_with("familles") {
        valeur(a, "familles")?
    } else {
        valeur(a, "baptises")? + valeur(a, "non_baptises")?
    };
    (base > 0).then(|| valeur(a, code).map(|v| v as f64 * 100.0 / base as f64))?
}

struct Constat {
    theme: Theme,
    positif: bool,
    texte: String,
}

/// `annees` et `chiffres` vont de la plus ancienne à l'année affichée.
/// `en_cours` : date du jour si l'année affichée n'est pas terminée.
pub fn resumer(
    tr: &Tr,
    annees: &[i32],
    chiffres: &[Annee],
    organisations: &[Organisation],
    en_cours: Option<&str>,
) -> Resume {
    let mut constats: Vec<Constat> = vec![];
    let mut remarques = vec![];
    let n = chiffres.len();
    let Some(fin) = chiffres.last() else {
        return Resume::default();
    };
    let annee_fin = annees[n - 1].to_string();

    // Parts de la population et des foyers : première année connue → année affichée.
    // (indicateur, thème, hausse favorable)
    for (code, theme, hausse_favorable) in [
        ("pratiquants", Theme::Pratique, true),
        ("non_baptises", Theme::Bapteme, false),
        ("familles_mariees", Theme::Foyers, true),
        ("familles_union_libre", Theme::Foyers, false),
    ] {
        let Some(fin_part) = part(fin, code) else {
            continue;
        };
        let Some((i, debut_part)) = chiffres[..n - 1]
            .iter()
            .enumerate()
            .find_map(|(i, a)| part(a, code).map(|p| (i, p)))
        else {
            continue;
        };
        let ecart = fin_part - debut_part;
        if ecart.abs() < 1.0 {
            continue;
        }
        let hausse = ecart > 0.0;
        constats.push(Constat {
            theme,
            positif: hausse == hausse_favorable,
            texte: tr.tn(
                &format!("stat-r-{code}-{}", if hausse { "hausse" } else { "baisse" }),
                &[
                    ("debut", pc(debut_part)),
                    ("fin", pc(fin_part)),
                    ("a0", annees[i].to_string()),
                    ("a1", annee_fin.clone()),
                ],
            ),
        });
    }

    // Nombre de foyers.
    if let Some(f) = valeur(fin, "familles")
        && let Some((i, d)) = chiffres[..n - 1]
            .iter()
            .enumerate()
            .find_map(|(i, a)| valeur(a, "familles").map(|v| (i, v)))
        && d > 0
        && f != d
    {
        constats.push(Constat {
            theme: Theme::Foyers,
            positif: f > d,
            texte: tr.tn(
                if f > d {
                    "stat-r-familles-hausse"
                } else {
                    "stat-r-familles-baisse"
                },
                &[
                    ("debut", d.to_string()),
                    ("fin", f.to_string()),
                    ("a0", annees[i].to_string()),
                    ("a1", annee_fin.clone()),
                ],
            ),
        });
    }

    // Entrées et sorties de l'année affichée.
    let entrees: i64 = ["entrees_naissance", "entrees_arrivee", "entrees_mariage"]
        .iter()
        .filter_map(|c| valeur(fin, c))
        .sum();
    let sorties: i64 = ["sorties_deces", "sorties_depart"]
        .iter()
        .filter_map(|c| valeur(fin, c))
        .sum();
    if entrees != sorties {
        constats.push(Constat {
            theme: Theme::Mouvements,
            positif: entrees > sorties,
            texte: tr.tn(
                if entrees > sorties {
                    "stat-r-mouvements-hausse"
                } else {
                    "stat-r-mouvements-baisse"
                },
                &[
                    ("entrees", entrees.to_string()),
                    ("sorties", sorties.to_string()),
                    ("a1", annee_fin.clone()),
                ],
            ),
        });
    }

    // Réponses manquantes à « tonga mivavaka ».
    if let Some(p) = part(fin, "pratique_inconnue")
        && p >= 10.0
    {
        remarques.push(tr.tn("stat-r-pratique-inconnue", &[("part", pc(p))]));
    }

    // Sacrements : année affichée par rapport à l'année précédente.
    if n >= 2 {
        let prec = &chiffres[n - 2];
        let (mut hausses, mut baisses) = (vec![], vec![]);
        for code in SACREMENTS_SUIVIS {
            let (Some(a), Some(b)) = (valeur(prec, code), valeur(fin, code)) else {
                continue;
            };
            if a < 5 {
                continue;
            }
            let variation = (b - a) as f64 / a as f64;
            let element = format!("{} ({a} → {b})", tr.t(&format!("stat-{code}")));
            if variation <= -0.2 {
                baisses.push(element);
            } else if variation >= 0.2 {
                hausses.push(element);
            }
        }
        let args = |liste: &[String]| {
            vec![
                ("liste", tr.liste(liste)),
                ("a0", annees[n - 2].to_string()),
                ("a1", annee_fin.clone()),
            ]
        };
        if !hausses.is_empty() {
            constats.push(Constat {
                theme: Theme::Sacrements,
                positif: true,
                texte: tr.tn("stat-r-sacrements-hausse", &args(&hausses)),
            });
        }
        if !baisses.is_empty() {
            constats.push(Constat {
                theme: Theme::Sacrements,
                positif: false,
                texte: tr.tn("stat-r-sacrements-baisse", &args(&baisses)),
            });
        }
        if let Some(date) = en_cours {
            remarques.push(tr.tn(
                "stat-r-annee-en-cours",
                &[("annee", annee_fin.clone()), ("date", date.to_string())],
            ));
        }
    }

    // Organisations.
    let mut croissance: Vec<(i64, String)> = vec![];
    let mut recul: Vec<(i64, String)> = vec![];
    for o in organisations {
        let Some(Some(b)) = o.membres.last().copied() else {
            continue;
        };
        let Some(a) = o.membres[..o.membres.len() - 1]
            .iter()
            .find_map(|v| *v)
            .filter(|a| *a > 0)
        else {
            continue;
        };
        let variation = (b - a) as f64 / a as f64;
        let element = format!("{} ({a} → {b})", o.nom);
        if variation >= 0.3 && b - a >= 5 {
            croissance.push((b - a, element));
        } else if variation <= -0.15 && a - b >= 3 {
            recul.push((a - b, element));
        }
    }
    for (liste, positif, cle) in [
        (&mut croissance, true, "stat-r-organisations-hausse"),
        (&mut recul, false, "stat-r-organisations-baisse"),
    ] {
        if liste.is_empty() {
            continue;
        }
        liste.sort_by_key(|x| std::cmp::Reverse(x.0));
        let noms: Vec<String> = liste.iter().take(4).map(|(_, e)| e.clone()).collect();
        constats.push(Constat {
            theme: Theme::Organisations,
            positif,
            texte: tr.tn(cle, &[("liste", tr.liste(&noms))]),
        });
    }

    // Conclusion : thèmes en progrès et thèmes à surveiller.
    let themes = |positif: bool| {
        let mut t: Vec<Theme> = vec![];
        for c in constats.iter().filter(|c| c.positif == positif) {
            if !t.contains(&c.theme) {
                t.push(c.theme);
            }
        }
        t.into_iter().map(|t| tr.t(t.cle())).collect::<Vec<_>>()
    };
    // Un thème qui a des deux (organisations qui grandissent et d'autres qui
    // reculent) n'est pas cité dans la conclusion.
    let (mut bons, mut a_suivre) = (themes(true), themes(false));
    let communs: Vec<String> = bons
        .iter()
        .filter(|t| a_suivre.contains(t))
        .cloned()
        .collect();
    bons.retain(|t| !communs.contains(t));
    a_suivre.retain(|t| !communs.contains(t));
    let conclusion = if n < 2
        || chiffres[..n - 1]
            .iter()
            .all(|a| valeur(a, "baptises").is_none())
    {
        tr.t("stat-r-pas-assez")
    } else {
        match (bons.is_empty(), a_suivre.is_empty()) {
            (true, true) => tr.t("stat-r-stable"),
            (false, true) => tr.tn(
                "stat-r-conclusion-positive",
                &[("positifs", tr.liste(&bons))],
            ),
            (true, false) => tr.tn(
                "stat-r-conclusion-attention",
                &[("attention", tr.liste(&a_suivre))],
            ),
            (false, false) => tr.tn(
                "stat-r-conclusion-mixte",
                &[
                    ("positifs", tr.liste(&bons)),
                    ("attention", tr.liste(&a_suivre)),
                ],
            ),
        }
    };

    let (positifs, attention): (Vec<Constat>, Vec<Constat>) =
        constats.into_iter().partition(|c| c.positif);
    Resume {
        positifs: positifs.into_iter().map(|c| c.texte).collect(),
        attention: attention.into_iter().map(|c| c.texte).collect(),
        remarques,
        conclusion,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Langue;

    fn annee(valeurs: &[(&str, i64)]) -> Annee {
        valeurs
            .iter()
            .map(|(k, v)| (k.to_string(), Some(*v)))
            .collect()
    }

    /// Chiffres du rapport de la paroisse, 2024 à 2026.
    #[test]
    fn resume_du_rapport() {
        let c = [
            annee(&[
                ("baptises", 7155),
                ("non_baptises", 585),
                ("pratiquants", 2400),
                ("non_pratiquants", 5340),
                ("familles", 1980),
                ("familles_mariees", 1287),
                ("familles_seul", 285),
                ("familles_union_libre", 408),
                ("confirmation", 116),
                ("mariage_catholiques", 43),
            ]),
            annee(&[
                ("baptises", 6619),
                ("non_baptises", 716),
                ("pratiquants", 2737),
                ("familles", 2031),
                ("familles_mariees", 1339),
                ("familles_union_libre", 390),
                ("confirmation", 105),
                ("mariage_catholiques", 31),
                ("katekomena", 48),
            ]),
            annee(&[
                ("baptises", 6763),
                ("non_baptises", 683),
                ("pratiquants", 3068),
                ("familles", 2105),
                ("familles_mariees", 1422),
                ("familles_union_libre", 372),
                ("confirmation", 59),
                ("mariage_catholiques", 19),
                ("katekomena", 6),
            ]),
        ];
        let orgs = [
            Organisation {
                nom: "VMK".into(),
                membres: vec![Some(57), Some(60), Some(130)],
            },
            Organisation {
                nom: "FANILO".into(),
                membres: vec![Some(52), Some(40), Some(35)],
            },
            Organisation {
                nom: "AVE MARIA".into(),
                membres: vec![Some(15), Some(16), Some(16)],
            },
        ];
        let r = resumer(&Tr::new(Langue::Fr), &[2024, 2025, 2026], &c, &orgs, None);
        let positifs = r.positifs.join("\n");
        let attention = r.attention.join("\n");
        assert!(
            positifs.contains("31,0%") && positifs.contains("41,2%"),
            "{positifs}"
        );
        assert!(positifs.contains("1980") && positifs.contains("2105"));
        assert!(positifs.contains("VMK (57 → 130)"));
        assert!(!positifs.contains("AVE MARIA") && !attention.contains("AVE MARIA"));
        assert!(attention.contains("Confirmation (105 → 59)"), "{attention}");
        assert!(attention.contains("Catéchumènes (adultes) (48 → 6)"));
        assert!(attention.contains("FANILO (52 → 35)"));
        assert!(attention.contains("non-baptisés augmente"), "{attention}");
        assert!(r.conclusion.contains("pratique"), "{}", r.conclusion);
        assert!(r.conclusion.contains("sacrements"), "{}", r.conclusion);

        // Sans années passées, pas de comparaison possible.
        let r = resumer(
            &Tr::new(Langue::Mg),
            &[2024, 2025, 2026],
            &[Annee::new(), Annee::new(), c[2].clone()],
            &[],
            None,
        );
        assert!(r.positifs.is_empty() && r.attention.is_empty());
        assert_eq!(r.conclusion, Tr::new(Langue::Mg).t("stat-r-pas-assez"));
    }
}
