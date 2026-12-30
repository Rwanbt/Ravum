# Écrire un service en Ravum : un suivi de tâches

> **Core 1.0 DRAFT, expérimental.** Aucune version publiée, aucun audit externe,
> aucune promesse de stabilité. Lisez les [limites connues](../../KNOWN-LIMITATIONS.md)
> avant d'y confier des données. Testé sous Linux x86-64.

L'application complète est dans
[`examples/task-tracker`](../../examples/task-tracker). Les trois fichiers
reproduits ci-dessous sont comparés à ce dossier par
`cargo test -p ravum-lang-cli --test task_tracker_guide`, qui teste, compile en
`--release` et fait tourner le service.

## 1. Installer

Il faut Git, un compilateur C (éditeur de liens) et `rustup` ; la version de Rust
est fixée par `rust-toolchain.toml`. `ravum-lang` appelle `rustc` à chaque
compilation : Rust doit rester installé.

```sh
git clone https://github.com/Rwanbt/Ravum.git
cd Ravum
bash scripts/install.sh --add-to-path   # affiche la ligne PATH à ajouter
export PATH="$HOME/.local/share/ravum/bin:$PATH"
ravum-lang doctor
```

Options, mise à jour et désinstallation : [INSTALL-LINUX.md](../release/INSTALL-LINUX.md).

## 2. Ce que fait le service

Il travaille dans un dossier. Un client publie une requête, le service la traite,
enregistre, répond, puis supprime la requête.

| Fichier | Contenu |
|---|---|
| `request` | une requête : `add TITRE`, `done NUMÉRO` ou `list` |
| `response` | la réponse à la dernière requête |
| `tasks` | les tâches, une par ligne |
| `tasks.backup` | copie écrite par un second thread |
| `journal` | heure et texte de chaque requête |
| `stop` | sa présence arrête le service |

Il n'y a ni réseau ni signaux : un fichier publié par renommage suffit et ne
demande aucune dépendance.

## 3. Créer le paquet

`ravum-lang init task-tracker` crée la structure. Le manifeste :

<!-- file: ravum.toml -->
```toml
[package]
name = "task-tracker"
version = "0.1.0"
edition = "core-1.0"
```

## 4. Les tâches : `src/tasks.rv`

La logique ne touche aucun fichier, elle se teste donc directement. Trois points :

- chaque fonction déclare ses effets (`effects(alloc)`) ;
- une erreur est une valeur : `Result`, `?`, `Error::new`. Il n'y a pas de
  `format!`, on assemble le texte avec `push_str` ;
- quand on tient un `&mut Vec<Task>` et qu'une fonction attend `&Vec<Task>`, on
  écrit le réemprunt `&*tasks`.

<!-- file: src/tasks.rv -->
```rv
// The tasks and their text form. No file is touched here, so `test fn` covers
// all of it.
pub struct Task {
    pub title: String,
    pub done: bool,
}

fn joined(first: &str, second: &str) -> String effects(alloc) {
    let mut out = first.to_string();
    out.push_str(second);
    out
}

// One line per task: `open|title` or `done|title`.
pub fn encode(tasks: &Vec<Task>) -> String effects(alloc) {
    let mut out = String::new();
    for i in 0..tasks.len() {
        if tasks[i].done {
            out.push_str("done|");
        } else {
            out.push_str("open|");
        }
        out.push_str(tasks[i].title.as_str());
        out.push_str("\n");
    }
    out
}

// Refuses a file it does not understand rather than dropping a task.
pub fn decode(text: &str) -> Result<Vec<Task>, Error> effects(alloc) {
    let mut tasks = Vec::new();
    for line in &text.to_string().lines() {
        match line.strip_prefix("open|") {
            Some(title) => tasks.push(Task {
                title: title,
                done: false
            }),
            None => match line.strip_prefix("done|") {
                Some(title) => tasks.push(Task {
                    title: title,
                    done: true
                }),
                None => return Err(Error::new(joined("corrupt line: ", line.as_str()).as_str())),
            },
        }
    }
    Ok(tasks)
}

// The number of a task is its rank, from 1. Tasks are never removed, so a
// number stays valid.
fn find(tasks: &Vec<Task>, number: &str) -> Result<usize, Error> effects(alloc) {
    let wanted = number.to_string().parse_i64()?;
    for i in 0..tasks.len() {
        if (i as i64) + 1 == wanted {
            return Ok(i);
        }
    }
    Err(Error::new(joined("no such task: ", number).as_str()))
}

// Applies `add TITLE`, `done NUMBER` or `list` and returns the answer.
pub fn apply(tasks: &mut Vec<Task>, request: &str) -> Result<String, Error> effects(alloc) {
    let text = request.to_string();
    match text.strip_prefix("add ") {
        Some(title) => {
            if title.trim().is_empty() {
                return Err(Error::new("empty title"));
            }
            // One task per line in the file: a second line would corrupt it.
            if title.trim().contains("\n") {
                return Err(Error::new("title must be one line"));
            }
            tasks.push(Task {
                title: title.trim(),
                done: false
            });
            return Ok(joined("added ", tasks.len().to_string().as_str()));
        }
        None => {}
    }
    match text.strip_prefix("done ") {
        Some(number) => {
            let i = find(&*tasks, number.as_str())?;
            tasks[i].done = true;
            return Ok(joined("closed ", number.as_str()));
        }
        None => {}
    }
    if request == "list" {
        return Ok(encode(&*tasks));
    }
    Err(Error::new(joined("unknown request: ", request).as_str()))
}

test fn a_task_is_added_then_closed() {
    let mut tasks = Vec::new();
    match apply(&mut tasks, "add write the guide") {
        Ok(answer) => assert_eq(answer.as_str(), "added 1"),
        Err(e) => panic(e.message.as_str()),
    }
    let _ = apply(&mut tasks, "done 1");
    assert_eq(encode(&tasks).as_str(), "done|write the guide\n");
}

test fn a_refused_request_changes_nothing() {
    let mut tasks = Vec::new();
    assert(apply(&mut tasks, "done 1").is_err());
    assert(apply(&mut tasks, "add  ").is_err());
    assert(apply(&mut tasks, "add two\nlines").is_err());
    assert(apply(&mut tasks, "erase").is_err());
    assert_eq(tasks.len(), 0);
}

test fn the_saved_form_reads_back() -> Result<(), Error> {
    let tasks = decode("open|a|b\ndone|c\n")?;
    assert_eq(tasks.len(), 2);
    assert_eq(encode(&tasks).as_str(), "open|a|b\ndone|c\n");
    assert(decode("oops\n").is_err());
    Ok(())
}
```

## 5. Le service : `src/main.rv`

- **Sauvegarde.** `fs::write_atomic` laisse l'ancien contenu entier ou le
  nouveau, jamais un mélange. La requête n'est supprimée qu'après
  l'enregistrement.
- **Thread et canal.** Le thread `back_up` reçoit des valeurs déplacées, sans
  état partagé. `serve` prend le `Sender` par valeur : à son retour, le canal se
  ferme, `back_up` termine et `join` rend son résultat.
- **Temps.** `time::sleep_ms` fait attendre la boucle, `time::now_ms` date le
  journal.
- **Arrêt.** Le fichier `stop` n'est regardé qu'entre deux requêtes : celle en
  cours est toujours terminée.
- **Erreurs.** Une requête refusée reçoit une réponse ; un enregistrement qui
  échoue arrête le service avec le code 1.

<!-- file: src/main.rv -->
```rv
// A task tracker run as a service. It takes one request at a time from a file
// in its directory, saves the tasks before it answers, keeps a backup from a
// second thread, and stops when a file named `stop` appears.
mod tasks;

use crate::tasks::Task;
use crate::tasks::apply;
use crate::tasks::decode;
use crate::tasks::encode;
use std::env;
use std::fs;
use std::io;
use std::process;
use std::sync;
use std::thread;
use std::time;

fn inside(dir: &str, name: &str) -> String effects(alloc) {
    let mut path = dir.to_string();
    path.push_str("/");
    path.push_str(name);
    path
}

// Writes each snapshot it receives. Ends when the sender is dropped, and
// returns how many backups failed.
fn back_up(queue: Receiver<Snapshot>) -> i64 effects(io, fs, thread, alloc) {
    let mut failures = 0i64;
    loop {
        match sync::recv(&queue) {
            Some(snapshot) => {
                match fs::write_atomic(snapshot.path.as_str(), snapshot.content.as_str()) {
                    Ok(_) => {}
                    Err(e) => {
                        io::eprintln(e.message.as_str());
                        failures += 1;
                    }
                }
            }
            None => break,
        }
    }
    failures
}

struct Snapshot {
    path: String,
    content: String,
}

fn load(path: &str) -> Result<Vec<Task>, Error> effects(fs, alloc) {
    if !fs::exists(path) {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(path)?;
    decode(text.as_str())
}

// One request. A refused request is answered; a failed save ends the service.
fn handle(
    dir: &str,
    tasks: &mut Vec<Task>,
    backups: &Sender<Snapshot>,
) -> Result<(), Error> effects(io, fs, thread, alloc, nondet) {
    let request = inside(dir, "request");
    let text = fs::read_to_string(request.as_str())?;
    let mut answer = String::new();
    match apply(tasks, text.trim().as_str()) {
        Ok(done) => answer.push_str(done.as_str()),
        Err(e) => {
            answer.push_str("error: ");
            answer.push_str(e.message.as_str());
        }
    }
    answer.push_str("\n");
    let content = encode(&*tasks);
    fs::write_atomic(inside(dir, "tasks").as_str(), content.as_str())?;
    let snapshot = Snapshot { path: inside(dir, "tasks.backup"), content: content };
    let _ = sync::send(backups, snapshot);
    let mut entry = time::now_ms().to_string();
    entry.push_str(" ");
    entry.push_str(text.trim().as_str());
    entry.push_str("\n");
    fs::append_string(inside(dir, "journal").as_str(), entry.as_str())?;
    fs::write_atomic(inside(dir, "response").as_str(), answer.as_str())?;
    fs::remove_file(request.as_str())?;
    Ok(())
}

// Takes the sender by value: it is dropped on return, which ends the backup
// thread.
fn serve(dir: &str, backups: Sender<Snapshot>) -> Result<(), Error> effects(io, fs, thread, alloc, nondet) {
    let mut tasks = load(inside(dir, "tasks").as_str())?;
    let stop = inside(dir, "stop");
    let request = inside(dir, "request");
    io::println("ready");
    while !fs::exists(stop.as_str()) {
        if fs::exists(request.as_str()) {
            handle(dir, &mut tasks, &backups)?;
        } else {
            time::sleep_ms(50);
        }
    }
    fs::remove_file(stop.as_str())?;
    Ok(())
}

fn main() -> () effects(io, fs, thread, alloc, nondet) {
    let args = env::args();
    if args.len() != 2 {
        io::eprintln("usage: task-tracker DIRECTORY");
        process::exit(2);
    }
    let channel: Channel<Snapshot> = sync::channel();
    let sender = sync::sender(&channel);
    let backup: JoinHandle<i64> = thread::spawn(back_up, sync::receiver(channel));
    let result = serve(args[1].as_str(), sender);
    let failures = thread::join(backup);
    match result {
        Ok(_) => {}
        Err(e) => {
            io::eprintln(e.message.as_str());
            process::exit(1);
        }
    }
    if failures > 0 {
        process::exit(1);
    }
    io::println("stopped");
}
```

## 6. Tester, compiler

Depuis la racine du dépôt :

```sh
ravum-lang check examples/task-tracker
ravum-lang test examples/task-tracker
ravum-lang build --release examples/task-tracker
```

Le binaire est `examples/task-tracker/.ravum/bin/task_tracker`. Il est autonome
vis-à-vis de Ravum : copiez-le sur la machine d'exploitation (même système, même
architecture et libc compatible).

## 7. Exploiter

```sh
mkdir -p /tmp/taches
examples/task-tracker/.ravum/bin/task_tracker /tmp/taches &

# publier une requête : écrire à côté, puis renommer
echo "add écrire la doc" > /tmp/taches/request.tmp
mv /tmp/taches/request.tmp /tmp/taches/request
while [ -e /tmp/taches/request ]; do sleep 0.1; done
cat /tmp/taches/response      # added 1

touch /tmp/taches/stop        # arrêt propre
wait
```

Un seul client à la fois : attendre la disparition de `request` avant la
suivante. Une seule instance par dossier : rien ne le vérifie.

**Arrêt.** `SIGTERM`, `SIGINT` et Ctrl-C tuent le processus sur-le-champ. Un
superviseur doit créer `stop`, attendre la sortie, et seulement ensuite signaler.
Avec systemd, l'esquisse suivante n'est **pas testée** :

```ini
[Service]
ExecStart=/opt/taches/task_tracker /var/lib/taches
ExecStop=/bin/sh -c 'touch /var/lib/taches/stop; while kill -0 $MAINPID 2>/dev/null; do sleep 0.2; done'
Restart=on-failure
```

**Reprise.** Si le service est tué après l'enregistrement mais avant la
suppression de `request`, la requête est rejouée au redémarrage : un `add` crée
alors un doublon. Vérifiez `tasks` et `journal` après un arrêt brutal.

**Fichier abîmé.** Le service refuse de démarrer (`corrupt line: …`) plutôt que
de perdre des tâches. Gardez une copie du fichier abîmé, puis
`cp tasks.backup tasks`. La copie suit le fichier principal et vit sur le même
disque : elle ne remplace pas une vraie sauvegarde. Copiez `tasks` ailleurs à
intervalle régulier.

**Requête illisible.** Une requête qui n'est pas de l'UTF-8 arrête le service et
reste en place : supprimez-la avant de relancer.

**Croissance.** `journal` n'est jamais tronqué, et `tasks` est réécrit en entier à
chaque requête. Faites tourner le journal et surveillez sa taille.

## 8. Aller plus loin

- [`examples/kv-server`](../../examples/kv-server) : un pool de threads ;
- [bibliothèque standard](../../spec/language/stdlib.md) : fichiers (§3), `Vec`
  (§10), threads et canaux (§18), heure (§23), réseau (§17, §19) ;
- [ce qui est refusé](../../spec/language/unsupported.md).
