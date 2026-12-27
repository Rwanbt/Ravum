use std::sync::mpsc::{channel, Sender};
use std::thread::{spawn, JoinHandle};

struct Job {
    index: usize,
    values: Vec<i64>,
    out: Sender<Answer>,
}

struct Answer {
    index: usize,
    sum: i64,
}

fn work(job: Job) {
    let sum = job.values.iter().map(|v| v * v).sum();
    let _ = job.out.send(Answer { index: job.index, sum });
}

fn split_jobs(args: &[String], size: usize, root: &Sender<Answer>) -> Vec<JoinHandle<()>> {
    let mut handles = Vec::new();
    let mut values = Vec::new();
    let mut i = 1;
    while i < args.len() {
        values.push(args[i].parse::<i64>().expect("number"));
        if values.len() == size || i + 1 == args.len() {
            let job = Job { index: handles.len(), values, out: root.clone() };
            handles.push(spawn(move || work(job)));
            values = Vec::new();
        }
        i += 1;
    }
    handles
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let size: usize = args[0].parse().expect("size");
    let (root, receiver) = channel::<Answer>();
    let handles = split_jobs(&args, size, &root);
    drop(root);
    let mut sums = vec![0i64; handles.len()];
    for answer in receiver.iter() {
        sums[answer.index] = answer.sum;
    }
    let mut total = 0;
    let mut best = 0;
    for i in 0..sums.len() {
        println!("chunk {i} {}", sums[i]);
        total += sums[i];
        if sums[i] > sums[best] {
            best = i;
        }
    }
    println!("total {total}");
    if !sums.is_empty() {
        println!("max {best}");
    }
}
