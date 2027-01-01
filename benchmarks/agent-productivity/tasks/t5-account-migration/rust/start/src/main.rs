struct Account {
    name: String,
    euros: i64,
}

fn load(text: &str) -> Option<Account> {
    let parts: Vec<&str> = text.split(':').collect();
    if parts[0] == "v1" && parts.len() == 3 {
        let euros = parts[2].parse::<i64>().ok()?;
        return Some(Account { name: parts[1].to_string(), euros });
    }
    None
}

fn main() {
    let mut accounts: Vec<Account> = Vec::new();
    for arg in std::env::args().skip(1) {
        let Some(account) = load(&arg) else {
            eprintln!("unknown record");
            std::process::exit(1);
        };
        accounts.push(account);
    }
    let mut total = 0;
    for account in &accounts {
        println!("{};{}", account.name, account.euros);
        total += account.euros;
    }
    println!("total {total}");
}
