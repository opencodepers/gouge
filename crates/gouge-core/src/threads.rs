//! Thread count control for parallel field edits, remeshing and mesh extraction.
//!
//! Results never depend on the thread count: work is split into independent per-block jobs and
//! combined in a fixed order. `GOUGE_THREADS=1` forces serial execution.

use std::sync::atomic::{AtomicUsize, Ordering};

static THREADS: AtomicUsize = AtomicUsize::new(0);

/// Number of worker threads to use. `0` means automatic: the available parallelism, capped at 16,
/// or the `GOUGE_THREADS` environment variable when it is set to a positive integer.
pub fn count() -> usize {
    let set = THREADS.load(Ordering::Relaxed);
    if set > 0 {
        return set;
    }
    if let Ok(text) = std::env::var("GOUGE_THREADS") {
        if let Ok(n) = text.trim().parse::<usize>() {
            if n > 0 {
                return n.min(64);
            }
        }
    }
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(16)
}

/// Force a thread count (clamped to `0..=64`). Pass `0` to restore automatic selection.
pub fn set(n: usize) {
    THREADS.store(n.min(64), Ordering::Relaxed);
}

/// Split `items` into at most `threads` contiguous slices and run `f` on each in a scoped thread.
/// The results are returned in the original item order.
pub fn map_chunks<T, R, F>(items: &[T], f: F) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(&[T]) -> Vec<R> + Sync,
{
    let n = count();
    if n <= 1 || items.len() < 64 {
        return f(items);
    }
    let chunk = items.len().div_ceil(n);
    let f = &f;
    std::thread::scope(|scope| {
        let handles: Vec<_> = items
            .chunks(chunk)
            .map(|part| scope.spawn(move || f(part)))
            .collect();
        let mut out = Vec::with_capacity(items.len());
        for handle in handles {
            out.extend(handle.join().unwrap_or_default());
        }
        out
    })
}
