# Interface en français. Toute clé ajoutée ici doit l'être aussi dans locales/mg/main.ftl
# (vérifié par le test i18n::tests::cles_identiques).

## Navigation
nav-menu = Menu principal
nav-accueil = Accueil
nav-familles = Familles
nav-territoire = Quartiers et APV
nav-utilisateurs = Utilisateurs
nav-compte = Mon compte
nav-deconnexion = Déconnexion

## Actions
action-enregistrer = Enregistrer
action-annuler = Annuler
action-modifier = Modifier
action-supprimer = Supprimer
action-ajouter = Ajouter
action-rechercher = Rechercher
action-renommer = Renommer
action-gerer = Gérer
confirmer-suppression = Confirmer la suppression ?
aujourd-hui = aujourd'hui

## Connexion
connexion-titre = Connexion
connexion-identifiant = Identifiant
connexion-mot-de-passe = Mot de passe
connexion-valider = Se connecter
connexion-erreur = Identifiant ou mot de passe incorrect.
connexion-verrouille = Trop d'essais. Compte bloqué 15 minutes.

## Accueil
accueil-titre = Avancement du recensement
accueil-familles = Familles
accueil-familles-verifiees = Familles vérifiées
accueil-personnes = Personnes
accueil-hommes-femmes = Hommes / femmes
accueil-par-apv = Par APV
accueil-aucun-apv = Aucun APV n'est encore créé. L'administrateur doit d'abord saisir les quartiers et les APV.

## Champs
champ-nom = Nom
champ-prenoms = Prénoms
champ-sexe = Sexe
champ-date-naissance = Date de naissance
champ-confession = Confession
champ-telephone = Téléphone
champ-profession = Profession
champ-role = Rôle dans la famille
champ-statut = Statut
champ-date = Date
champ-quartier = Quartier
champ-apv = APV
champ-nom-famille = Nom de la famille
champ-repere-adresse = Repère d'adresse
champ-sacrement = Sacrement
champ-paroisse = Paroisse ou lieu
champ-officiant = Officiant
champ-registre = N° de registre
aide-nom-famille = Le nom sous lequel le foyer est connu, par exemple RAKOTO Jean.
aide-repere-adresse = Lot, rue ou repère qui permet de retrouver le foyer.
aide-confession = Laisser vide pour « catholique ».
aide-date-statut = Date du décès ou du départ, si elle est connue.
aide-mot-de-passe = Au moins { $n } caractères. Une phrase facile à retenir convient.
confession-catholique = catholique
age-ans = { $n ->
    [one] { $n } an
   *[other] { $n } ans
}

## Valeurs
sexe-m = Homme
sexe-f = Femme
statut-actif = Actif
statut-decede = Décédé
statut-parti = Parti
statut-inconnu = Inconnu
role-famille-chef = Chef de famille
role-famille-conjoint = Conjoint
role-famille-enfant = Enfant
role-famille-autre_parent = Autre parent
role-famille-a_charge = Personne à charge
role-utilisateur-admin = Administrateur
role-utilisateur-pretre = Prêtre
role-utilisateur-secretariat = Secrétariat
role-utilisateur-resp_quartier = Responsable de quartier
role-utilisateur-resp_apv = Responsable d'APV

## Familles
familles-titre = Familles
familles-recherche = Rechercher
familles-recherche-aide = Nom de la famille, d'un membre ou n° de famille
familles-tous-apv = Tous les APV
familles-compte = { $n ->
    [one] { $n } famille
   *[other] { $n } familles
}
familles-limite = affinez la recherche pour voir les autres
familles-aucune = Aucune famille trouvée.
famille-nouvelle = Nouvelle famille
famille-modifier = Modifier la famille
famille-verifiee = Vérifiée
famille-non-verifiee = Non vérifiée
famille-marquer-verifiee = Marquer comme vérifiée
famille-membres = Membres
famille-membres-compte = { $n ->
    [one] { $n } membre
   *[other] { $n } membres
}
famille-aucun-membre = Aucun membre. Commencez par le chef de famille.
famille-anciens-membres = Anciens membres
famille-historique-apv = Historique des APV
famille-demenager = Changer d'APV
famille-nouvel-apv = Nouvel APV
famille-numero = N° de famille
famille-numero-sans-apv = Le numéro de la famille sera attribué dès que son APV aura un numéro (page Quartiers et APV).
famille-qr-aide = Scannez ce QR code pour ouvrir directement la fiche de la famille.
famille-carte-qr = Carte QR à imprimer
action-imprimer = Imprimer
action-retour = Retour

## Membres et personnes
membre-ajouter = Ajouter un membre
membre-existant = Rattacher une personne déjà enregistrée
membre-existant-aide = Par exemple un enfant marié qui fonde son foyer : il quitte sa famille d'origine et garde ses sacrements.
membre-existant-aucun = Aucune personne trouvée (2 lettres au moins).
membre-existant-confirmer = Cette personne quittera sa famille actuelle. Continuer ?
membre-rattacher = Rattacher
doublon-titre = Une personne semblable existe déjà. Vérifiez qu'il ne s'agit pas d'un doublon.
doublon-famille = famille
doublon-confirmer = Ce n'est pas la même personne, enregistrer quand même
personne-modifier = Modifier la personne
personne-autres-infos = Autres informations
personne-nee-le = né(e) le
personne-retour-famille = Retour à la famille
personne-familles = Familles
personne-changer-statut = Décès, départ ou sortie de la famille
personne-quitter-famille = Retirer de la famille
personne-quitter-confirmer = Retirer cette personne de sa famille actuelle ?

## Sacrements
sacrements-titre = Sacrements
sacrements-aucun = Aucun sacrement enregistré
sacrement-ajouter = Ajouter un sacrement

## Territoire
territoire-titre = Quartiers et APV
territoire-nouveau-quartier = Nouveau quartier
territoire-nouvel-apv = Nouvel APV

## Utilisateurs
utilisateurs-titre = Utilisateurs
utilisateur-nouveau = Nouvel utilisateur
utilisateur-nom-complet = Nom complet
utilisateur-role = Rôle
utilisateur-langue = Langue
utilisateur-mot-de-passe-initial = Mot de passe initial
utilisateur-nouveau-mot-de-passe = Nouveau mot de passe
utilisateur-reinitialiser = Réinitialiser
utilisateur-inactif = Désactivé
utilisateur-activer = Réactiver
utilisateur-desactiver = Désactiver
utilisateur-desactiver-confirmer = Désactiver ce compte ? Ses sessions seront fermées.

## Mon compte
compte-titre = Mon compte
compte-changer-mot-de-passe = Changer mon mot de passe
compte-actuel = Mot de passe actuel
compte-nouveau = Nouveau mot de passe
compte-confirmation = Confirmer le nouveau mot de passe
compte-erreur-actuel = Le mot de passe actuel est incorrect.
compte-erreur-confirmation = Les deux mots de passe ne correspondent pas.
compte-mot-de-passe-change = Mot de passe changé.

## Erreurs de saisie
erreur-nom-requis = Le nom est obligatoire.
erreur-nom-famille-requis = Le nom de la famille est obligatoire.
erreur-sexe-requis = Indiquez le sexe.
erreur-role-requis = Indiquez le rôle.
erreur-chef-existant = Cette famille a déjà un chef de famille.
erreur-conjoint-existant = Cette famille a déjà un conjoint.
erreur-apv-requis = Choisissez un APV.
erreur-quartier-requis = Choisissez un quartier.
erreur-date-invalide = Date invalide.
erreur-date-future = La date ne peut pas être dans le futur.
erreur-champs-requis = Remplissez tous les champs obligatoires.
erreur-identifiant-pris = Cet identifiant est déjà utilisé.
erreur-mot-de-passe-court = Le mot de passe doit compter au moins { $n } caractères.

## Questionnaire de recensement
questionnaire-titre = Recensement d'une famille
questionnaire-progression = Étapes du questionnaire
questionnaire-etape-foyer = Foyer
questionnaire-etape-chef = Chef de famille
questionnaire-etape-conjoint = Conjoint
questionnaire-etape-enfants = Enfants
questionnaire-etape-autres = Autres personnes
questionnaire-etape-verification = Vérification
questionnaire-question-foyer = Où habite la famille ?
questionnaire-question-chef = Qui est le chef de famille ?
questionnaire-question-conjoint = Le chef de famille a-t-il un conjoint qui vit dans le foyer ?
questionnaire-question-enfant = Quels enfants vivent dans le foyer ? Commencez par l'aîné.
questionnaire-question-autre = D'autres personnes vivent-elles dans le foyer (grands-parents, enfants confiés…) ?
questionnaire-question-encore = Y a-t-il une autre personne à ajouter ?
questionnaire-question-verification = Relisez la famille avec eux avant de terminer.
questionnaire-sacrements-recus = Sacrements reçus
questionnaire-sacrements-aide = Cochez les sacrements reçus. La date et la paroisse sont facultatives.
questionnaire-suivant = Suivant
questionnaire-enregistrer-autre = Enregistrer et ajouter une autre personne
questionnaire-enregistrer-suivant = Enregistrer et passer à la suite
questionnaire-plus-personne = Personne d'autre, continuer
questionnaire-passer-conjoint = Pas de conjoint, continuer
questionnaire-passer-enfants = Pas d'enfant, continuer
questionnaire-passer-autres = Personne d'autre, continuer
questionnaire-deja-saisis = Déjà enregistrés à cette étape :
questionnaire-verification-aide = En terminant, la famille est marquée comme vérifiée à la date d'aujourd'hui.
questionnaire-terminer = Terminer : la famille est vérifiée
questionnaire-fin-sans-verification-aide = En terminant, la famille reste « Non vérifiée » : le responsable de quartier ou le secrétariat la vérifiera.
questionnaire-terminer-sans-verification = Terminer
questionnaire-ajouter-oubli = Ajouter une personne oubliée
questionnaire-voir-fiche = Voir la fiche famille
sacrement-declare = déclaré
sacrement-declare-aide = Le sacrement sera marqué « déclaré » jusqu'à vérification dans le registre par le secrétariat.

## Organisations chrétiennes
nav-organisations = Organisations
organisations-titre = Organisations chrétiennes
organisations-aide = Les catégories et organisations proposées à l'inscription des chrétiens.
organisations-aucune = Inscrit à aucune organisation
organisations-inscrire = Inscrire à une organisation
organisations-toutes-inscrites = Inscrit à toutes les organisations proposées.
organisations-nouvelle-categorie = Nouvelle catégorie
organisations-nouvelle = Nouvelle organisation
organisations-membres = { $n ->
    [one] { $n } membre
   *[other] { $n } membres
}
organisation-desactivee = désactivée
organisation-retirer-confirmer = Retirer cette inscription ?
champ-organisation = Organisation
champ-categorie = Catégorie
champ-inscrit-depuis = Inscrit depuis
action-retirer = Retirer
action-desactiver = Désactiver
action-reactiver = Réactiver
questionnaire-facultatif = facultatif
questionnaire-organisations-aide = Cochez les organisations auxquelles la personne est inscrite.
champ-numero = N°
territoire-numero-aide = Le numéro (par exemple Faritra 4, APV 401) sert à classer les listes. Sans nom, le nom est formé à partir du numéro.

## Statistiques
nav-statistiques = Statistiques
stat-titre = Statistiques de la paroisse
stat-annee = Année
stat-exporter-pdf = Exporter en PDF
stat-exporter-pdf-aide = Dans la fenêtre qui s'ouvre, choisissez « Enregistrer au format PDF » comme imprimante.
stat-edite-le = Édité le { $date }
action-afficher = Afficher
stat-saisir-bilan = Enregistrer les chiffres de l'année
stat-par-faritra = Chrétiens par Faritra
stat-etat-au = D'après le recensement au { $date }.
stat-kristianina = Chrétiens
stat-total = Total
stat-comparaison = Statistiques des chrétiens catholiques
stat-comparaison-aide = L'année en cours est calculée à partir du recensement. Les années passées sont les chiffres enregistrés (photo de fin d'année ou chiffres repris des anciens rapports).
stat-isa = Nombre
stat-isan-jato = Pourcentage
stat-sacrements = Sacrements reçus
stat-sakramenta = Sacrement
stat-sacrements-aide = Calculé d'après la date de réception des sacrements enregistrés. Un sacrement sans date n'est pas compté.
stat-organisations = Organisations chrétiennes
stat-karazany = Organisation
stat-fahavitrihana = Participation
stat-mpikambana = Membres
stat-bilan-titre = Chiffres enregistrés pour
stat-bilan-courante-aide = Les chiffres calculés aujourd'hui par l'application seront enregistrés pour être comparés les années suivantes : à faire en fin d'année. Saisissez le taux de participation de chaque organisation.
stat-bilan-passee-aide = Saisissez les chiffres du rapport de cette année. Un sacrement laissé vide est recompté d'après le registre.
stat-baptises = Baptisés
stat-non_baptises = Non baptisés
stat-pratiquants = Pratiquants (viennent à la prière)
stat-non_pratiquants = Non pratiquants
stat-pratique_inconnue = Pratique non renseignée
stat-familles = Foyers
stat-familles_mariees = Mariés à l'église
stat-familles_seul = Personnes seules (tokantena)
stat-familles_union_libre = Couples non mariés (tokatrano imaso)
stat-bapteme_0_1 = Baptême (0 - 1 an)
stat-bapteme_1_7 = Baptême (1 - 7 ans)
stat-bapteme_7_plus = Baptême en âge de raison (7 ans et plus)
stat-bapteme_age_inconnu = Baptême (âge inconnu)
stat-katekomena = Catéchumènes (adultes)
stat-premiere_confession = Première confession
stat-premiere_communion = Première communion
stat-confirmation = Confirmation
stat-mariage_catholiques = Mariage entre catholiques
stat-mariage_mixte = Mariage mixte
stat-mariage_disparite = Mariage « disparité de culte »
champ-pratiquant = Vient à la prière (tonga mivavaka)
pratiquant-inconnu = Non renseigné
oui = Oui
non = Non
mot-et = et
stat-resume = Résumé
stat-points-positifs = Points positifs
stat-points-attention = Points d'attention
stat-theme-pratique = la pratique religieuse
stat-theme-foyers = les foyers et le mariage
stat-theme-bapteme = le baptême
stat-theme-sacrements = les sacrements reçus
stat-theme-organisations = les organisations
stat-r-pratiquants-hausse = La pratique progresse : les « tonga mivavaka » passent de { $debut } des chrétiens en { $a0 } à { $fin } en { $a1 }.
stat-r-pratiquants-baisse = La pratique recule : les « tonga mivavaka » passent de { $debut } des chrétiens en { $a0 } à { $fin } en { $a1 }.
stat-r-non_baptises-hausse = La part des non-baptisés augmente : de { $debut } en { $a0 } à { $fin } en { $a1 }.
stat-r-non_baptises-baisse = La part des non-baptisés diminue : de { $debut } en { $a0 } à { $fin } en { $a1 }.
stat-r-familles_mariees-hausse = La part des foyers vita mariazy augmente : de { $debut } en { $a0 } à { $fin } en { $a1 }.
stat-r-familles_mariees-baisse = La part des foyers vita mariazy diminue : de { $debut } en { $a0 } à { $fin } en { $a1 }.
stat-r-familles_union_libre-hausse = Les tokatrano imaso augmentent : de { $debut } des foyers en { $a0 } à { $fin } en { $a1 }.
stat-r-familles_union_libre-baisse = Les tokatrano imaso reculent : de { $debut } des foyers en { $a0 } à { $fin } en { $a1 }.
stat-r-familles-hausse = Le nombre de foyers augmente : { $debut } en { $a0 }, { $fin } en { $a1 }.
stat-r-familles-baisse = Le nombre de foyers diminue : { $debut } en { $a0 }, { $fin } en { $a1 }.
stat-r-pratique-inconnue = { $part } des chrétiens n'ont pas encore de réponse à « tonga mivavaka » : les chiffres de la pratique sont incomplets.
stat-r-sacrements-hausse = Sacrements en hausse entre { $a0 } et { $a1 } : { $liste }.
stat-r-sacrements-baisse = Sacrements en baisse entre { $a0 } et { $a1 } : { $liste }.
stat-r-annee-en-cours = L'année { $annee } n'est pas terminée : les sacrements sont comptés jusqu'au { $date }.
stat-r-organisations-hausse = Organisations qui grandissent : { $liste }.
stat-r-organisations-baisse = Organisations qui perdent des membres : { $liste }.
stat-r-conclusion-positive = En résumé, progrès pour { $positifs }.
stat-r-conclusion-attention = En résumé, à surveiller : { $attention }.
stat-r-conclusion-mixte = En résumé, progrès pour { $positifs } ; à surveiller : { $attention }.
stat-r-stable = En résumé, pas d'évolution marquée sur la période.
stat-r-pas-assez = Pas encore de chiffres des années passées pour comparer : saisissez-les dans « Enregistrer les chiffres de l'année ».
champ-motif-entree = Entrée dans la paroisse
champ-date-entree = Date d'entrée
aide-motif-entree = « Recensement » pour les paroissiens déjà là. Après le recensement, indiquez une naissance, une arrivée ou un mariage, avec la date (sans date : naissance ou jour de la saisie).
entree-recensement = Recensement
entree-naissance = Naissance
entree-arrivee = Arrivée dans la paroisse
entree-mariage = Mariage avec un paroissien
stat-mouvements = Entrées et sorties
stat-mouvements-aide = Entrées d'après le motif et la date d'entrée des personnes ; sorties d'après les dates de décès et de départ. Les paroissiens enregistrés au recensement ne sont pas des entrées.
stat-entrees_naissance = Naissances
stat-entrees_arrivee = Arrivées dans la paroisse
stat-entrees_mariage = Entrées par mariage
stat-sorties_deces = Décès
stat-sorties_depart = Départs
stat-solde = Solde (entrées − sorties)
stat-nouveaux_foyers = Nouveaux foyers
stat-demenagements = Familles ayant changé d'APV
stat-theme-mouvements = le nombre de paroissiens
stat-r-mouvements-hausse = La paroisse gagne des membres en { $a1 } : { $entrees } entrées pour { $sorties } sorties.
stat-r-mouvements-baisse = La paroisse perd des membres en { $a1 } : { $entrees } entrées pour { $sorties } sorties.
organisation-ancien-membre = ancien membre, sorti le
champ-date-sortie = Date de sortie
familles-a-verifier = À vérifier cette année
accueil-a-verifier-annee = À vérifier cette année
stat-bilan-auto = Enregistrer automatiquement les chiffres de l'année le 31 décembre
stat-bilan-auto-aide = L'application enregistre seule la photo de l'année le 31 décembre (ou début janvier si le serveur était arrêté ce jour-là), une fois par an. Les taux de participation déjà saisis sont gardés.

## Doublons de familles
famille-semblable-titre = Cette famille semble déjà enregistrée. Vérifiez avant d'en créer une nouvelle.
famille-semblable-chef = chef :
famille-semblable-confirmer = C'est bien une autre famille, la créer quand même
famille-semblable-bloque = Ouvrez la fiche de la famille existante pour la compléter. S'il s'agit vraiment d'une autre famille, demandez au secrétariat ou à l'administrateur de l'enregistrer.
doublon-raison-nom = nom proche dans le même APV
doublon-raison-telephone = même numéro de téléphone
doublon-raison-personne = même chef de famille ou conjoint
doublons-titre = Doublons possibles
doublons-aide = Familles qui se ressemblent : nom proche dans le même APV, même téléphone, ou même chef de famille ou conjoint. Comparez-les puis fusionnez celles qui ont été saisies deux fois.
doublons-aucun = Aucun doublon possible.
doublons-comparer = Comparer et fusionner
doublons-pas-doublon = Ce ne sont pas des doublons
doublons-pas-doublon-confirmer = Ces deux familles ne seront plus proposées comme doublons. Continuer ?
doublons-limite = Seules les 200 premières paires sont affichées : fusionnez-les pour voir les suivantes.
fusion-titre = Fusionner deux familles
fusion-aide = La famille de droite est réunie dans celle de gauche, qui garde son numéro. L'ancienne carte QR de la famille retirée mène à la famille conservée.
fusion-garder = Famille conservée
fusion-retirer = Famille retirée
fusion-inverser = Conserver plutôt cette famille
fusion-membres = Membres de la famille retirée
fusion-devient = Devient
fusion-ajouter = Ajouté à la famille conservée
fusion-meme-personne = Même personne que
fusion-role = Rôle s'il est ajouté
fusion-effet = « Même personne » : les sacrements et organisations de la fiche en double passent sur la fiche conservée, puis la fiche en double est supprimée.
fusion-confirmer = La fusion ne peut pas être annulée. Continuer ?
fusion-action = Fusionner
fusion-erreur-meme-personne = Deux membres ne peuvent pas être la même personne de la famille conservée.
