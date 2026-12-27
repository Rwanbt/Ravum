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
    match find(items, name) {
        Some(i) => {
            items[i].qty += n;
            report(name, items[i].qty);
        }
        None => {
            items.push(Item { name: name.to_string(), qty: n });
            report(name, n);
        }
    }
}

fn take(items: &mut [Item], name: &str, n: i64) {
    match find(items, name) {
        Some(i) => {
            if items[i].qty < n {
                print!("short ");
                report(name, items[i].qty);
            } else {
                items[i].qty -= n;
                report(name, items[i].qty);
            }
        }
        None => println!("unknown {name}"),
    }
}

fn show(items: &[Item], name: &str) {
    match find(items, name) {
        Some(i) => report(name, items[i].qty),
        None => report(name, 0),
    }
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
