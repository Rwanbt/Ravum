# G2 — productivité agentique, Ravum contre Rust

Protocole : [`PROTOCOL.md`](PROTOCOL.md). Python 3 (bibliothèque standard), `bwrap`, `cargo`,
`ravum-lang` construit (`cargo build -p ravum-lang-cli`). Aucun runner n'appelle d'API payante.
Définir `TMPDIR` hors du dépôt si `/tmp` est petit.

```sh
cd benchmarks/agent-productivity
python3 run.py verify      # l'état initial échoue, la référence passe, les mutants échouent
python3 run.py campaign --runner "python3 runners/fake.py" --model-label fake \
    --reps 2 --out results/dryrun-fake.jsonl   # essai à blanc, PAS un résultat
G2_RAW_DIR=/chemin/hors-depot/brut python3 run.py campaign --runner "python3 runners/openai_local.py" \
    --model-label local-A --out results/pilot.jsonl   # serveur local : runners/openai_local.py
G2_LOCAL_MODEL=... python3 run.py campaign --runner "python3 runners/ollama.py" \
    --model-label local-A --out /chemin/hors-depot/pilot-ollama.jsonl
python3 run.py report <fichier.jsonl>
python3 run.py prepare <tâche> <condition> <dossier>   # agent interactif
python3 run.py grade <tâche> <condition> <dossier>
```

**Bac à sable** : le code produit par le modèle est compilé et exécuté sous `bwrap` avec une
racine en liste blanche (répertoires système et toolchain Rust en lecture seule, binaire
`ravum-lang` pour la compilation Ravum), sans réseau ; seul le dossier temporaire de l'essai est
accessible en écriture, et uniquement pendant la compilation. Le dépôt, le dossier personnel et les
tâches n'y existent pas. Sans `bwrap`, le harnais s'arrête. `python3 run.py selftest` (rejoué par
`verify` et `campaign`) contrôle ces refus. Ni CPU, ni mémoire, ni disque ne sont plafonnés.

Le runner, lui, **n'est pas isolé** : c'est un processus de confiance de l'opérateur. Le harnais ne
lui transmet pas l'emplacement des tâches, mais un runner ayant accès au disque peut le trouver ;
un agent de ce type doit être isolé par l'opérateur. `fake.py` lit les références : essai à blanc
uniquement.

Runner « chat » : commande qui lit `{messages, meta}` en JSON sur stdin et écrit
`{text, usage, runner}` ; une métrique inconnue vaut `null`. Jeu de tâches retenu hors dépôt :
`--tasks DOSSIER` (même structure que `tasks/`).
