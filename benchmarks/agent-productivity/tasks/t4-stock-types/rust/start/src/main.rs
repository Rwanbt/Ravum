struct Item {
    name: String,
    qty: i64,
}

fn find(items: &[Item], name: &str) -> Option<usize> {
    items.iter().position(|item| item.name == name)
}

fn report(name: &str, qty: i64) {
    println!("{name} {qty}");
}

fn add(items: &mut Vec<Item>, name: &str, n: i64) {
    let i = find(items, name);
    if i == items.len() {
        items.push(Item { name: name.to_string(), count: 0 });
    }
    items[i].count += n;
    report(name, items[i].count);
}

fn take(items: &mut [Item], name: &str, n: i64) {
    let i = find(items, name);
    if i == items.len() {
        println!("unknown {name}");
        return;
    }
    if items[i].count < n {
        print!("short ");
    } else {
        items[i].count -= n;
    }
    report(name, items[i].count);
}

fn show(items: &[Item], name: &str) {
    let i = find(items, name);
    if i == items.len() {
        report(name, 0);
        return;
    }
    report(name, items[i].count);
}

fn fail() -> ! {
    eprintln!("unknown operation");
    std::process::exit(1);
}

fn number(text: Option<&&str>) -> i64 {
    match text.and_then(|t| t.parse().ok()) {
        Some(n) => n,
        None => fail(),
    }
}

fn main() {
    let mut items: Vec<Item> = Vec::new();
    for arg in std::env::args().skip(1) {
        let parts: Vec<&str> = arg.split(':').collect();
        if parts[0] == "add" {
            add(&mut items, parts[1], number(parts.get(2)));
        } else if parts[0] == "take" {
            take(&mut items, parts[1], number(parts.get(2)));
        } else if parts[0] == "show" {
            show(&items, parts[1]);
        } else {
            fail();
        }
    }
}
