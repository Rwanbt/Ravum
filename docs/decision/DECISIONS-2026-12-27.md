# Décisions du responsable — 2026-12-27

Elles ne ratifient aucun ADR ni ne changent l'état d'un gate.

| ID | Décision | Suite |
|---|---|---|
| DEC-1227-1 | `watch --reload` ne perd **aucune** mise à jour d'état ni aucun événement : (1) l'hôte garde une copie de l'état et redémarre avec elle un module mort, sans perdre l'événement en cours ni boucler ; (2) un événement qui échoue est gardé et rejoué après la correction suivante, dans l'ordre, file bornée ; les effets externes peuvent se répéter, l'état n'est jamais appliqué deux fois ; (3) Ctrl+C vide la file, un second force la sortie en annonçant les événements non traités. **Remplace** la clause de HR-1.5 qui permettait d'abandonner un événement | Code, tests et spec (HR-1.5, HR-1.10, HR-1.11, HR-2.3) |
| DEC-1227-2 | `ravum-patch-host` : une panique dans un bloc écrit à la main continue d'arrêter le processus hôte ; aucun rattrapage n'est ajouté sur le chemin audio. L'isolation par processus est à étudier en 1.1 | Documentation ([SAFETY.md](../ffi/SAFETY.md) §9) ; aucun changement de code |
| DEC-1227-4 | `watch` borne `.ravum/build/` : il garde les 5 derniers répertoires **créés par sa session**, plus ceux des versions en cours et de repli ; jamais un répertoire d'un autre processus ou d'une autre session, ni utilisé par un build concurrent ; aucun lien symbolique n'est suivi. **Remplace**, pour `watch` seulement, l'absence d'éviction automatique de Core 1.0 | Code (`retention.rs`), tests et documentation |
