fn line_total(item: &str) -> i64 {
    let (qty, unit) = item.split_once(':').expect("item");
    qty.parse::<i64>().expect("qty") * unit.parse::<i64>().expect("unit")
}

fn discount(subtotal: i64) -> i64 {
    if subtotal >= 10000 {
        return subtotal / 10;
    }
    0
}

fn shipping(net: i64) -> i64 {
    if net < 9500 {
        return 500;
    }
    0
}

fn main() {
    let subtotal: i64 = std::env::args().skip(1).map(|a| line_total(&a)).sum();
    let off = discount(subtotal);
    let net = subtotal - off;
    let ship = shipping(net);
    println!("{subtotal}");
    println!("{off}");
    println!("{ship}");
    println!("{}", net + ship);
}
