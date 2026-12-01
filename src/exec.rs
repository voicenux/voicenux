//! A small executor on the UI thread, in place of GLib's main loop: futures, timers and a way
//! to wake the window from other threads. Rune's `poll` runs it once per turn.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

type Task = Pin<Box<dyn Future<Output = ()>>>;

struct Timer {
    id: u64,
    due: Instant,
    every: Option<Duration>,
    f: Box<dyn FnMut() -> bool>,
}

#[derive(Default)]
struct Exec {
    tasks: HashMap<u64, Task>,
    timers: Vec<Timer>,
    next: u64,
    /// Timers removed while they ran.
    gone: Vec<u64>,
}

thread_local! {
    static EXEC: RefCell<Exec> = RefCell::default();
}

/// Tasks that were woken, from any thread.
static READY: Mutex<Vec<u64>> = Mutex::new(Vec::new());
/// Wakes Rune's loop, so `poll` runs.
static WAKE: OnceLock<Arc<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Takes the waker Rune gives at setup. Until then, work waits for the next frame.
pub fn set_waker(w: Arc<dyn Fn() + Send + Sync>) {
    let _ = WAKE.set(w);
}

/// Wakes the window's loop from any thread.
pub fn wake() {
    if let Some(w) = WAKE.get() {
        w();
    }
}

struct TaskWake(u64);

impl Wake for TaskWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        if let Ok(mut r) = READY.lock() {
            r.push(self.0);
        }
        wake();
    }
}

fn next_id() -> u64 {
    EXEC.with(|e| {
        let mut e = e.borrow_mut();
        e.next += 1;
        e.next
    })
}

/// A timer or task that can be stopped.
#[derive(Debug)]
pub struct SourceId(u64);

impl SourceId {
    pub fn remove(self) {
        let id = self.0;
        EXEC.with(|e| {
            let mut e = e.borrow_mut();
            let before = e.timers.len();
            e.timers.retain(|t| t.id != id);
            if e.timers.len() == before {
                e.gone.push(id);
            }
            e.tasks.remove(&id);
        });
    }
}

/// Runs a future on the UI thread.
pub fn spawn(fut: impl Future<Output = ()> + 'static) -> SourceId {
    let id = next_id();
    EXEC.with(|e| e.borrow_mut().tasks.insert(id, Box::pin(fut)));
    if let Ok(mut r) = READY.lock() {
        r.push(id);
    }
    wake();
    SourceId(id)
}

/// Runs `f` once after `after`.
pub fn timeout(after: Duration, f: impl FnOnce() + 'static) -> SourceId {
    let mut f = Some(f);
    add_timer(after, None, move || {
        if let Some(f) = f.take() {
            f();
        }
        false
    })
}

/// Runs `f` every `every` while it gives true.
pub fn interval(every: Duration, f: impl FnMut() -> bool + 'static) -> SourceId {
    add_timer(every, Some(every), f)
}

fn add_timer(after: Duration, every: Option<Duration>, f: impl FnMut() -> bool + 'static) -> SourceId {
    let id = next_id();
    let due = Instant::now() + after;
    EXEC.with(|e| e.borrow_mut().timers.push(Timer { id, due, every, f: Box::new(f) }));
    wake();
    SourceId(id)
}

/// Runs due timers and woken tasks. Gives whether anything ran, and how long until the next
/// timer.
pub fn run() -> (bool, Option<Duration>) {
    let mut any = false;
    for _ in 0..8 {
        let mut did = false;
        // Timers that are due, in the order they are due.
        let now = Instant::now();
        let due: Vec<Timer> = EXEC.with(|e| {
            let mut e = e.borrow_mut();
            let (due, keep): (Vec<_>, Vec<_>) = e.timers.drain(..).partition(|t| t.due <= now);
            e.timers = keep;
            due
        });
        for mut t in due {
            did = true;
            let again = (t.f)();
            let gone = EXEC.with(|e| {
                let mut e = e.borrow_mut();
                let pos = e.gone.iter().position(|g| *g == t.id);
                pos.map(|p| e.gone.swap_remove(p)).is_some()
            });
            if let (true, false, Some(every)) = (again, gone, t.every) {
                t.due = Instant::now() + every;
                EXEC.with(|e| e.borrow_mut().timers.push(t));
            }
        }
        // Woken tasks.
        let ready: Vec<u64> = READY.lock().map(|mut r| std::mem::take(&mut *r)).unwrap_or_default();
        for id in ready {
            let Some(mut task) = EXEC.with(|e| e.borrow_mut().tasks.remove(&id)) else { continue };
            did = true;
            let waker = Waker::from(Arc::new(TaskWake(id)));
            let mut cx = Context::from_waker(&waker);
            if task.as_mut().poll(&mut cx) == Poll::Pending {
                EXEC.with(|e| e.borrow_mut().tasks.insert(id, task));
            }
        }
        if !did {
            break;
        }
        any = true;
    }
    let next = EXEC.with(|e| {
        let e = e.borrow();
        let now = Instant::now();
        e.timers.iter().map(|t| t.due.saturating_duration_since(now)).min()
    });
    (any, next)
}

/// A random number in `0..n`, for picking a voice. Not for anything secret.
pub fn random_below(n: usize) -> usize {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEED: AtomicU64 = AtomicU64::new(0);
    let mut x = SEED.load(Ordering::Relaxed);
    if x == 0 {
        x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    SEED.store(x, Ordering::Relaxed);
    if n == 0 { 0 } else { (x % n as u64) as usize }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn timers_and_tasks_run() {
        let hits = Rc::new(Cell::new(0));
        let h = hits.clone();
        timeout(Duration::ZERO, move || h.set(h.get() + 1));
        let (tx, rx) = async_channel::unbounded::<u32>();
        let h = hits.clone();
        spawn(async move {
            while let Ok(n) = rx.recv().await {
                h.set(h.get() + n as i32);
            }
        });
        run();
        assert_eq!(hits.get(), 1);
        tx.send_blocking(10).unwrap();
        run();
        assert_eq!(hits.get(), 11);
    }

    #[test]
    fn a_removed_interval_stops() {
        let hits = Rc::new(Cell::new(0));
        let h = hits.clone();
        let id = interval(Duration::ZERO, move || {
            h.set(h.get() + 1);
            true
        });
        run();
        let n = hits.get();
        assert!(n >= 1);
        id.remove();
        run();
        assert_eq!(hits.get(), n);
    }
}
