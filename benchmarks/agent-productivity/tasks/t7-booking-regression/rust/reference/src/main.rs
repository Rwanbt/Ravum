struct Booking {
    start: i64,
    end: i64,
    active: bool,
}

fn valid(start: i64, end: i64) -> bool {
    start >= 0 && end <= 24 && start < end
}

fn overlaps(b: &Booking, start: i64, end: i64) -> bool {
    b.active && start < b.end && b.start < end
}

fn book(list: &mut Vec<Booking>, start: i64, end: i64) {
    if !valid(start, end) {
        println!("bad");
        return;
    }
    if list.iter().any(|b| overlaps(b, start, end)) {
        println!("busy");
        return;
    }
    list.push(Booking { start, end, active: true });
    println!("ok");
}

fn cancel(list: &mut [Booking], start: i64, end: i64) {
    for b in list {
        if b.active && b.start == start && b.end == end {
            b.active = false;
            println!("cancelled");
            return;
        }
    }
    println!("none");
}

fn summary(list: &[Booking]) {
    let mut count = 0;
    let mut hours = 0;
    for b in list {
        if b.active {
            count += 1;
            hours += b.end - b.start;
        }
    }
    println!("booked {count}");
    println!("hours {hours}");
}

fn fail() -> ! {
    eprintln!("unknown operation");
    std::process::exit(1);
}

fn main() {
    let mut list: Vec<Booking> = Vec::new();
    for arg in std::env::args().skip(1) {
        let parts: Vec<&str> = arg.split(':').collect();
        let (Ok(start), Ok(end)) = (parts[1].parse::<i64>(), parts[2].parse::<i64>()) else {
            fail();
        };
        if parts[0] == "book" {
            book(&mut list, start, end);
        } else if parts[0] == "cancel" {
            cancel(&mut list, start, end);
        } else {
            fail();
        }
    }
    summary(&list);
}
