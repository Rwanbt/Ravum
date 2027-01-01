struct Account {
    name: String,
    cents: i64,
    tier: String,
}

fn tier_for(cents: i64) -> String {
    if cents >= 10000 {
        return "gold".to_string();
    }
    "std".to_string()
}

fn load(text: &str) -> Option<Account> {
    let parts: Vec<&str> = text.split(':').collect();
    if parts[0] == "v1" && parts.len() == 3 {
        let cents = parts[2].parse::<i64>().ok()? * 100;
        return Some(Account { name: parts[1].to_string(), cents, tier: tier_for(cents) });
    }
    if parts[0] == "v2" && parts.len() == 3 {
        let cents = parts[2].parse::<i64>().ok()?;
        return Some(Account { name: parts[1].to_string(), cents, tier: tier_for(cents) });
    }
    if parts[0] == "v3" && parts.len() == 4 {
        let cents = parts[2].parse::<i64>().ok()?;
        return Some(Account { name: parts[1].to_string(), cents, tier: parts[3].to_string() });
    }
    None
}

fn store(accounts: &mut Vec<Account>, account: Account) {
    match accounts.iter().position(|a| a.name == account.name) {
        Some(i) => accounts[i] = account,
        None => accounts.push(account),
    }
}

fn main() {
    let mut accounts: Vec<Account> = Vec::new();
    for arg in std::env::args().skip(1) {
        let Some(account) = load(&arg) else {
            eprintln!("unknown record");
            std::process::exit(1);
        };
        store(&mut accounts, account);
    }
    let mut total = 0;
    for account in &accounts {
        println!("{};{};{}", account.name, account.cents, account.tier);
        total += account.cents;
    }
    println!("total {total}");
}
