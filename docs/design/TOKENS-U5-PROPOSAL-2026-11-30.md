# Conception proposée — jetons nommés dans les vues `std::ui` (U5)

Statut : **PROPOSED**. Ce document ne ratifie rien, ne crée aucun identifiant
de décision et n'engage aucun code. Il décrit ce qui existe, ce qui manque et
les options, pour que le responsable tranche U5.

## Où en est le dépôt, au 2026-11-30

- **Registre v2** (UI-D26, #264) : couleurs brutes `0xRRGGBBAA`, dimensions,
  ombres, transformations — transport fidèle, aucun nom.
- **Charte** (`ui_core::tokens`, #268) : jetons **nommés** (`color.primary`,
  `space.m`), résolution par thème (défaut / `dense` / `dark`), cycles refusés,
  `allowed_dimensions` et `allowed_colors` alimentent la règle Verify
  `design.off-charter`.
- **Fossé actuel** : la vue Ravum émet des **octets**. Le nom `color.primary`
  n'existe que dans le banc ; `audit` compare donc des octets de la charte à des
  octets peints. Conséquence concrète : changer le thème (mode sombre) ne change
  aucune vue — il faudrait réécrire chaque couleur dans le source Ravum.

## Ce que U5 doit décider

1. **Un nom dans la vue.** Une vue écrit-elle `ui::emit_token(id, prop, "color.primary")`,
   la couleur littérale, ou les deux ? Un nom crée une dépendance de la vue à la
   charte, donc une **résolution** (quand ? par qui ?) et un traitement du nom
   inconnu (refus fixe, pas de repli silencieux).
2. **Où vit la charte.** Un fichier DTCG de l'application, lu par l'hôte ? Un
   module Ravum généré ? Le protocole d'événements ne doit pas dépendre d'un
   fichier absent au moment du rendu.
3. **Vérification.** `design.off-charter` devient exacte si la vue nomme ses
   jetons (le vérificateur n'a plus à deviner), ou reste une comparaison
   d'octets si la vue les porte en clair.
4. **Contraste et lisibilité.** Les sous-scores du plan §4 incluent
   « lisibilité et contraste ». Une règle de contraste demande une sémantique
   de couleur **et** un seuil — décision humaine, jamais fixée par un agent.

## Options

### A. Jeton résolu par l'hôte (le moins invasif)

La vue émet `ui::emit_token(id, prop, nom)`. L'hôte (et l'adaptateur) résout le
nom dans la charte du thème courant ; un nom inconnu est un **refus** (panic fixe),
jamais une couleur par défaut. Le protocole d'événements garde des couleurs
brutes : la résolution se fait entre la vue et `ui-core`.

- Coût : un événement de plus, une résolution par nœud et par rendu (mesurable
  contre la baseline publiée) ; `allowed_colors` devient inutile pour les vues
  qui nomment (le vérificateur voit le nom).
- Avantage : changer de thème ne réécrit aucune vue ; la charte reste hors `dev`
  applicatif.

### B. Jeton résolu à la compilation

Le compilateur Ravum lit la charte et remplace `color.primary` par ses octets.

- Coût : la sortie dépend d'un fichier externe ⇒ publication non reproductible
  sans la charte ; et le thème sombre redevient une réécriture.
- **À écarter** pour la publication `rustc` (reproductibilité), sauf décision
  contraire explicite.

### C. Pas de nom : la vue porte des octets (statut actuel)

- Coût : aucun changement de langage ; mais les thèmes restent inapplicables et
  Verify doit continuer à comparer des octets.
- Avantage : rien à décider maintenant.

## Ce que je recommande

Réserver le choix à votre arbitrage, mais poser **A** comme option par défaut :
il ne touche pas la sémantique du langage (aucun type ni mot-clé nouveau), reste
compatible avec le protocole v2 (un événement additif, versionné v3 si vous le
souhaitez), et rend `design.off-charter` exact.

## Ce qui est prêt, et ce qui ne l'est pas

- Prêt : la charte, ses thèmes, la résolution, l'audit de conformité.
- Pas prêt, et bloqué par la décision : le nom dans la vue, l'événement
  `emit_token`, la résolution au rendu, la gestion d'un nom inconnu, la règle de
  contraste.
- Aucun code ne sera écrit avant la décision : le registre v2 reste la référence.
