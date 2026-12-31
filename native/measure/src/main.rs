//! measure <program or process number> [seconds]
//! One line of JSON for each process found, over that time (10 seconds unless told otherwise).

use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(what) = args.first() else {
        eprintln!("usage: measure <program or process number> [seconds]");
        std::process::exit(2);
    };
    let seconds = args.get(1).and_then(|s| s.parse::<f64>().ok()).unwrap_or(10.0);
    let pids: Vec<u32> = measure::find(what).iter().map(|p| p.pid).collect();
    if pids.is_empty() {
        eprintln!("nothing called {what} is running");
        std::process::exit(1);
    }
    for cost in measure::over(&pids, Duration::from_secs_f64(seconds)) {
        println!("{}", cost.json());
    }
}
