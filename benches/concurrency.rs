use halo::validator::prelude::*;
use std::hint::black_box;
use std::sync::Barrier;
use std::thread;
use std::time::Instant;

#[derive(Validate)]
struct Row {
    #[validate(required, length(min = 2, max = 12))]
    name: String,
}

#[derive(Clone, Copy, Debug)]
enum Case {
    Hot,
    Mixed,
    Struct,
    Alias,
}

fn measure(case: Case, workers: usize, calls: usize) {
    let mut validator = Validator::new();
    let mut alias = "required".to_owned();
    for i in 0..6 {
        let next = format!("layer{i}");
        validator = validator.alias(&next, format!("{alias},{alias}")).unwrap();
        alias = next;
    }
    let rules: Vec<_> = (1..=64).map(|i| format!("min={i}")).collect();
    let row = Row {
        name: "hello".into(),
    };
    let start = Barrier::new(workers);
    let run = |worker: usize| {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt.block_on(async {
            let check = async |i: usize| {
                match case {
                    Case::Hot => validator.value(black_box(&100u32), "required").await,
                    Case::Mixed => {
                        validator
                            .value(black_box(&100u32), &rules[(i + worker) % rules.len()])
                            .await
                    }
                    Case::Struct => validator.validate(black_box(&row)).await,
                    Case::Alias => validator.value(black_box(&100u32), &alias).await,
                }
                .unwrap();
            };
            let mut samples = Vec::with_capacity(calls);
            for i in 0..64 {
                check(i).await;
            }
            start.wait();
            let begin = Instant::now();
            for i in 0..calls {
                let t = Instant::now();
                check(i).await;
                samples.push(t.elapsed().as_nanos() as u64);
            }
            (begin, Instant::now(), samples)
        })
    };
    let results = thread::scope(|scope| {
        let threads: Vec<_> = (0..workers)
            .map(|worker| scope.spawn(move || run(worker)))
            .collect();
        threads
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    let begin = results.iter().map(|r| r.0).min().unwrap();
    let end = results.iter().map(|r| r.1).max().unwrap();
    let mut times: Vec<_> = results.into_iter().flat_map(|r| r.2).collect();
    times.sort_unstable();
    let rate = times.len() as f64 / (end - begin).as_secs_f64();
    println!(
        "{case:?} {workers} {rate:.0} {} {}",
        times[times.len() / 2],
        times[times.len() * 99 / 100]
    );
}

// Rotate more rules than the default cache holds, then repeat with room
// for every rule. Time whole batches to keep the timer off the hit path.
fn rotation(capacity: usize) {
    const CALLS: usize = 8192;
    let rules: Vec<_> = (1..=512).map(|i| format!("min={i}")).collect();
    let validator = Validator::from(Config::new().cache(capacity));
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(async {
        for rule in &rules {
            validator.value(&1024u32, rule).await.unwrap();
        }
        let mut samples = [0; 5];
        for sample in &mut samples {
            let start = Instant::now();
            for rule in rules.iter().cycle().take(CALLS) {
                validator.value(black_box(&1024u32), rule).await.unwrap();
            }
            *sample = start.elapsed().as_nanos() / CALLS as u128;
        }
        samples.sort_unstable();
        let expected = if capacity < rules.len() {
            0
        } else {
            CALLS * samples.as_slice().len()
        };
        assert_eq!(validator.stats().compiled_hits, expected as u64);
        println!("Rotation {capacity} {}", samples[2]);
    });
}

fn main() {
    println!("case workers calls/s p50_ns p99_ns");
    for case in [Case::Hot, Case::Mixed, Case::Struct, Case::Alias] {
        for workers in [1, 8, 32, 64] {
            let total = if cfg!(debug_assertions) {
                1024
            } else if matches!(case, Case::Alias) {
                16384
            } else {
                131072
            };
            measure(case, workers, total / workers);
        }
    }
    println!("Rotation capacity ns/call");
    for capacity in [256, 512] {
        rotation(capacity);
    }
}
