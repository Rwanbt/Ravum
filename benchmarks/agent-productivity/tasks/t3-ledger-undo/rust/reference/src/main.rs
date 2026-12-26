#[derive(Default)]
struct Account {
    balance: i64,
    applied: i64,
    rejected: i64,
    history: Vec<i64>,
}

fn apply(account: &mut Account, delta: i64) {
    if account.balance + delta < 0 {
        account.rejected += 1;
        return;
    }
    account.balance += delta;
    account.applied += 1;
    account.history.push(delta);
}

fn undo(account: &mut Account) {
    match account.history.pop() {
        Some(delta) => {
            account.balance -= delta;
            account.applied -= 1;
        }
        None => account.rejected += 1,
    }
}

fn handle(account: &mut Account, op: &str) -> Option<()> {
    if op == "undo" {
        undo(account);
        return Some(());
    }
    if let Some(n) = op.strip_prefix("dep:") {
        apply(account, n.parse().ok()?);
    } else {
        apply(account, -op.strip_prefix("wd:")?.parse::<i64>().ok()?);
    }
    Some(())
}

fn main() {
    let mut account = Account::default();
    for arg in std::env::args().skip(1) {
        if handle(&mut account, &arg).is_none() {
            eprintln!("unknown operation");
            std::process::exit(1);
        }
        println!("{}", account.balance);
    }
    println!("applied {}", account.applied);
    println!("rejected {}", account.rejected);
}
