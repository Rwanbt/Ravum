#[derive(Clone, Copy)]
enum State {
    Created,
    Paid(i64),
    Shipped(i64),
    Cancelled,
    Refunded(i64),
}

enum Event {
    Pay(i64),
    Ship,
    Cancel,
    Refund,
}

fn step(state: State, event: Event) -> State {
    match state {
        State::Created => match event {
            Event::Pay(n) => State::Paid(n),
            Event::Ship => State::Created,
            Event::Cancel => State::Cancelled,
            Event::Refund => State::Created,
        },
        State::Paid(amount) => match event {
            Event::Pay(_) => State::Paid(amount),
            Event::Ship => State::Shipped(amount),
            Event::Cancel => State::Cancelled,
            Event::Refund => State::Refunded(amount),
        },
        State::Shipped(amount) => match event {
            Event::Refund => State::Refunded(amount),
            _ => State::Shipped(amount),
        },
        State::Cancelled => State::Cancelled,
        State::Refunded(amount) => State::Refunded(amount),
    }
}

fn describe(state: &State) -> String {
    match state {
        State::Created => "created".to_string(),
        State::Paid(n) => format!("paid {n}"),
        State::Shipped(n) => format!("shipped {n}"),
        State::Cancelled => "cancelled".to_string(),
        State::Refunded(n) => format!("refunded {n}"),
    }
}

fn parse(text: &str) -> Option<Event> {
    if text == "ship" {
        return Some(Event::Ship);
    }
    if text == "cancel" {
        return Some(Event::Cancel);
    }
    if text == "refund" {
        return Some(Event::Refund);
    }
    text.strip_prefix("pay:")?.parse().ok().map(Event::Pay)
}

fn main() {
    let mut state = State::Created;
    for arg in std::env::args().skip(1) {
        let Some(event) = parse(&arg) else {
            eprintln!("unknown event");
            std::process::exit(1);
        };
        state = step(state, event);
        println!("{}", describe(&state));
    }
}
