# RFC-IR-NATIVE-HOST — `extern "C"` dans l'IR et le JIT, par l'hôte

| Champ | Valeur |
|---|---|
| Identifiant | `RFC-IR-NATIVE-HOST` (numéro d'ADR seulement après acceptation) |
| Statut | **`PROPOSED`** — seul le lot 1 est implémenté (accord du responsable, limité à ce lot) ; aucune acceptation de la RFC, D1a inchangée, lots 2 à 4 non implémentés |
| Portée 1.0 | DEC-1223-8 (2026-12-23) : la 1.0 reste au lot 1 ; la suite n'est pas rejetée, elle est reportée après 1.0 |
| Date | 2026-12-22 |
| Auteur | agent de développement |
| Modifierait | D1a (DECISIONS-2026-12-06) : « pas de FFI directe depuis l'IR/JIT » |
| Ne touche pas | la syntaxe, la surface FFI admise (ABI-3.4, `SAFETY.md` C-FFI-1 à 10), la publication rustc, le profil `rt` |

## 1. Problème

166 programmes `run-pass` sur 170 passent identiquement sur les trois moteurs.
Les quatre autres déclarent `extern "C"`. Un projet qui utilise une
bibliothèque native est publiable mais perd la boucle de développement (JIT,
remplacement à chaud) pour **tout** le module.

## 2. Proposition

Un appel `extern` devient une **opération hôte** : l'IR porte le nom du symbole
et sa signature ; il ne porte aucune adresse.

| Règle | Contenu |
|---|---|
| NH-1 | La table hôte d'un module liste ses symboles natifs et leurs signatures (types d'ABI-3.4 seulement). Un hôte sans capacité native refuse le module avant exécution. |
| NH-2 | La capacité est **désactivée par défaut** et activée explicitement par le projet. Sans elle, le refus actuel est inchangé. |
| NH-3 | Les symboles sont résolus avant le début de l'exécution ; un symbole absent refuse le module. |
| NH-4 | Un module natif est refusé sur toute entrée temps réel, sous `det`, et en rejeu. |
| NH-5 | Remplacement à chaud : une bibliothèque n'est jamais déchargée pendant le processus. Une édition qui change une signature ou la liste des symboles est refusée, l'ancienne version reste active. |
| NH-6 | Un `CHandle` obtenu reste un mot opaque ; aucune durée de vie n'est déduite ni garantie. Un état (`State`) contenant un `CHandle` est refusé à la migration. |
| NH-7 | Le code `unsafe` vit dans un seul module, hors de `ravum-lang-ir` (qui reste `forbid(unsafe_code)`), inventorié et soumis à l'audit externe. |

## 3. Ce que cela ne garantit pas

Une fonction native peut corrompre la mémoire du processus de développement,
dérouler, bloquer ou terminer le processus (C-FFI-4, hors contrat). La table
hôte contrôle **quels** symboles sont appelés et avec **quels** types déclarés,
pas ce qu'ils font. La signature déclarée n'est pas vérifiable contre le
binaire : une déclaration fausse reste un comportement indéfini, comme en
publication.

## 4. Lots

| Lot | Contenu | Preuve attendue |
|---|---|---|
| 1 | Accepter les `extern` **déclarés mais jamais appelés** (`CHandle`, `ffi::null`) : aucun code natif | 1 programme de plus ; aucun `unsafe` |
| 2 | Signatures scalaires, symboles de la bibliothèque C du système | `ffi-abs`, `ffi-width-boundary`, `extern-in-dependency` sur trois moteurs, trois OS |
| 3 | `CHandle`, `&str` en paramètre, `Option<String>` en retour, bibliothèques de `[native]` (forme partagée, avec leur digest épinglé) | oracles avec une bibliothèque de test C |
| 4 | Remplacement à chaud (NH-5, NH-6) | négatifs : signature changée, état avec handle |

Le lot 1 ne demande pas de modifier D1a : il ne donne aucun accès au système.

## 5. Alternatives

- **Statu quo** : aucun risque nouveau ; limite d'usage décrite en §1.
- **Appel direct par le JIT** : moins de code, mais aucun point de contrôle ni
  de refus commun avec l'interpréteur.
- **Processus séparé** : isole les pannes natives ; coût par appel, sémantique
  des pointeurs et des handles à redéfinir. Reste possible derrière NH-1.

## 6. Questions au responsable

1. Lot 1 seul, sans toucher D1a ? (recommandé)
2. Lever D1a pour le lot 2, sous NH-1 à NH-7 ?
3. La capacité (NH-2) se déclare-t-elle dans `ravum.toml` ou sur la ligne de
   commande ? Recommandation : ligne de commande, pour qu'un dépôt cloné ne
   puisse pas l'activer seul.
4. Ces moteurs sont-ils des outils de développement de confiance pour du code
   natif de dépendances tierces ? Sinon, le processus séparé doit précéder le
   lot 2.
## 7. État d'implémentation

Seul le **lot 1** est implémenté
([rapport](../archive/reports/T14-T15-IR-EXTERN-DECLARED-2026-12-22.md)). §1 décrit
l'état antérieur. NH-1 à NH-7 ne sont pas implémentées : il n'existe ni table
hôte, ni capacité, ni code natif. La question 1 du §6 a reçu l'accord du
responsable ; les questions 2 à 4 restent ouvertes.
