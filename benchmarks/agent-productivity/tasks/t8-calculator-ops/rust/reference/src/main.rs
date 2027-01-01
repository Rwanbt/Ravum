fn binary(stack: &mut Vec<i64>, op: &str) -> bool {
    if stack.len() < 2 {
        return false;
    }
    let b = stack[stack.len() - 1];
    let a = stack[stack.len() - 2];
    if op == "/" && b == 0 {
        return false;
    }
    stack.pop();
    let last = stack.len() - 1;
    if op == "+" {
        stack[last] = a + b;
    } else if op == "-" {
        stack[last] = a - b;
    } else if op == "*" {
        stack[last] = a * b;
    } else {
        stack[last] = a / b;
    }
    true
}

fn dup(stack: &mut Vec<i64>) -> bool {
    match stack.last() {
        Some(&top) => {
            stack.push(top);
            true
        }
        None => false,
    }
}

fn swap(stack: &mut [i64]) -> bool {
    if stack.len() < 2 {
        return false;
    }
    let last = stack.len() - 1;
    stack.swap(last, last - 1);
    true
}

fn step(stack: &mut Vec<i64>, token: &str) -> Option<bool> {
    if token == "+" || token == "-" || token == "*" || token == "/" {
        return Some(binary(stack, token));
    }
    if token == "dup" {
        return Some(dup(stack));
    }
    if token == "swap" {
        return Some(swap(stack));
    }
    stack.push(token.parse().ok()?);
    Some(true)
}

fn main() {
    let mut stack: Vec<i64> = Vec::new();
    for arg in std::env::args().skip(1) {
        let Some(done) = step(&mut stack, &arg) else {
            eprintln!("unknown token");
            std::process::exit(1);
        };
        if !done {
            println!("error");
        } else if let Some(top) = stack.last() {
            println!("{top}");
        } else {
            println!("empty");
        }
    }
    println!("depth {}", stack.len());
}
