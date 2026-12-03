//! That the phase vocoder asks for no memory once it is made: every request
//! the test's thread makes of the allocator while it processes is counted.
//!
//! The one test here has the allocator to itself, which is why it is in a
//! file of its own.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use softaux_tempo_vocoder::{Rate, Stretcher};

thread_local! {
    /// Requests this thread has made while it was counting, or `None` while
    /// it is not counting.
    static REQUESTS: Cell<Option<u64>> = const { Cell::new(None) };
}

/// The system's allocator, which counts the requests of a thread that asks
/// it to.
struct Counting;

fn count() {
    // A thread that is being torn down has no count to add to.
    let _ = REQUESTS.try_with(|requests| requests.set(requests.get().map(|count| count + 1)));
}

#[allow(
    unsafe_code,
    reason = "implementing GlobalAlloc, the boundary between Rust and its allocator, cannot be done without unsafe"
)]
// SAFETY: every request is passed on to `System` unchanged, which upholds
// the contract of `GlobalAlloc`; counting touches no memory an allocation
// owns.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller upholds the contract of `alloc` for `layout`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: `pointer` came from `System` with this layout, by `alloc`
        // or `realloc` above.
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        // SAFETY: `pointer` came from `System` with this layout, and the
        // caller upholds the rest of the contract of `realloc`.
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

// nornheim: SOFT-78/AC3
#[test]
fn stereo_processed_at_every_extreme_of_tempo_and_pitch_asks_the_allocator_for_nothing() {
    const BLOCK: usize = 1024;
    // Miri runs this many thousand times slower. It is there to check the
    // allocator, for which a few calls that reach every request are enough.
    const ROUNDS: usize = if cfg!(miri) { 1 } else { 200 };
    let mut stretcher = Stretcher::new(48_000, 2);
    let block: Vec<f32> = (0..2 * BLOCK)
        .map(|index| (index as f32 * 0.05).sin() * 0.5)
        .collect();
    let mut output = Vec::with_capacity(2 * BLOCK);
    let rates = [
        (1.0, 1.0),
        (0.5, 2.0),
        (2.0, 0.5),
        (0.5, 0.5),
        (2.0, 2.0),
        (1.3, 0.9),
    ];

    let rates = if cfg!(miri) { &rates[..2] } else { &rates[..] };

    REQUESTS.set(Some(0));
    for &(tempo, pitch) in rates {
        for _ in 0..ROUNDS {
            stretcher.process(&block, Rate { tempo, pitch }, BLOCK, &mut output);
        }
    }
    let requests = REQUESTS.replace(None);

    assert_eq!(requests, Some(0));
}
