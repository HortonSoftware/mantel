//! How even the clicks are, and what that takes: `cargo run -p mantel-clicker --example clicker-measure`. The timer is the real one, the
//! output only writes down the time.
use mantel_clicker::brake::{Brake, Clock};
use mantel_clicker::engine::{run, Chance, Hand};
use mantel_clicker::plan::{Button, End, Plan};
use std::time::Instant;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

#[derive(Default)]
struct Paper(Vec<Instant>);
impl Hand for Paper {
    fn go(&mut self, _: i32, _: i32) -> bool {
        true
    }
    fn press(&mut self, _: Button) -> bool {
        self.0.push(Instant::now());
        true
    }
    fn release(&mut self, _: Button) -> bool {
        true
    }
}
/// Milliseconds of the processor that this thread has had.
fn used() -> f64 {
    let mut t = [FILETIME::default(); 4];
    let [a, b, c, d] = &mut t;
    // SAFETY: the four times live through the call.
    unsafe { GetThreadTimes(GetCurrentThread(), a, b, c, d).expect("our own thread") };
    [t[2], t[3]].iter().map(|f| (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) as f64 / 1e4).sum()
}

fn main() {
    // SAFETY: only this thread, as in a real run.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    println!("asked/s   got/s   median ms   off by, 95 of 100   worst   processor");
    for rate in [10.0, 50.0, 100.0, 250.0, 500.0] {
        let mut out = Paper::default();
        let mut clock = Clock::new(Brake::new().expect("an event"), Box::new(|| None)).expect("a timer");
        let (before, begin) = (used(), Instant::now());
        run(&Plan { rate, end: End::Seconds(5), ..Plan::default() }, &mut out, &mut clock, &mut Chance::new(1));
        let (took, busy) = (begin.elapsed().as_secs_f64(), used() - before);
        let gaps: Vec<f64> = out.0.windows(2).map(|w| (w[1] - w[0]).as_secs_f64() * 1000.0).collect();
        let sorted = |mut v: Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v
        };
        let off = sorted(gaps.iter().map(|g| (g - 1000.0 / rate).abs()).collect());
        let got = (out.0.len() - 1) as f64 / (out.0[out.0.len() - 1] - out.0[0]).as_secs_f64();
        println!("{rate:7}  {got:6.1}   {:9.3}   {:14.3} ms   {:.2} ms   {:.2} %", sorted(gaps.clone())[gaps.len() / 2], off[off.len() * 95 / 100], off[off.len() - 1], busy / took / 10.0);
    }
}
