# RFC-STATIC-WORK-BUDGET — budget de travail vérifié avant publication

- **Statut : `PROPOSED`.** Rien n'est implémenté ; aucune garantie actuelle ne
  change.
- Date : 2026-12-27.

## Problème

Sous le JIT à chaud, `process_sample` et `migrate` s'exécutent sur le fil
audio. Le carburant (DEC-1225-10) arrête un travail sans fin, mais seulement à
l'exécution, après l'avoir consommé. Au budget par défaut, une faute a coûté
environ 240 µs (p50) et jusqu'à 670 µs sur la machine mesurée
([mesures](../archive/reports/DSP-REALTIME-MEASURES-2026-12-27.md)), plus qu'une
période de 32 ou 64 trames à 192 kHz. Les blocs natifs n'ont aucune borne.

## Proposition

1. Quand toutes les boucles atteignables ont un nombre d'itérations constant à
   la compilation (`for` sur des bornes constantes), l'éditeur calcule une
   borne supérieure du carburant de `process_sample` et de `migrate`, avec le
   même modèle de coût que l'instrumentation.
2. L'hôte peut déclarer un budget par échantillon et un budget de migration.
   Une version dont la borne dépasse le budget, ou dont la borne est inconnue,
   est refusée avant publication ; l'ancienne continue.
3. Sans budget déclaré, rien ne change.

## Ce que cela ne garantit pas

Aucune borne de temps : le coût d'une unité dépend de la machine, du cache et
du code émis. Ce n'est pas un WCET. La terminaison des blocs natifs reste à la
charge de l'hôte (DEC-1225-1).

## Alternatives

- Baisser `RT_FUEL` selon la taille de bloc : simple, mais refuse toujours
  après coup.
- Points sûrs dans `migrate` pour l'étaler sur plusieurs blocs : contredit
  HR-1.9 tant que l'ancienne version écrit l'état (mises à jour perdues).

## Coût et retrait

Une analyse sur l'IR et deux réglages d'hôte, sans dépendance. Retrait : ne pas
déclarer de budget.
