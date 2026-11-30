#[path = "../complete.rs"]
mod complete;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    complete::run_complete(&args);
}
