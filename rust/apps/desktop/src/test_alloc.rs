//! Test-only counting allocator: proves a closure does not allocate or free.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

struct CountingAlloc;

#[derive(Clone, Copy)]
struct Counts {
    allocations: usize,
    reallocations: usize,
    deallocations: usize,
}

impl Counts {
    const ZERO: Self = Self {
        allocations: 0,
        reallocations: 0,
        deallocations: 0,
    };
}

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static COUNTS: Cell<Counts> = const { Cell::new(Counts::ZERO) };
}

enum Operation {
    Alloc,
    Realloc,
    Dealloc,
}

fn note(operation: Operation) {
    let _ = ARMED.try_with(|armed| {
        if armed.get() {
            let _ = COUNTS.try_with(|counts| {
                let mut next = counts.get();
                match operation {
                    Operation::Alloc => next.allocations += 1,
                    Operation::Realloc => next.reallocations += 1,
                    Operation::Dealloc => next.deallocations += 1,
                }
                counts.set(next);
            });
        }
    });
}

// SAFETY: every method forwards to `System` with its arguments unchanged.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(Operation::Alloc);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(Operation::Alloc);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(Operation::Realloc);
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note(Operation::Dealloc);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAlloc = CountingAlloc;

/// Run `f` and panic with the allocator counts if it allocated or freed.
pub(crate) fn assert_no_alloc<R>(f: impl FnOnce() -> R) -> R {
    COUNTS.with(|counts| counts.set(Counts::ZERO));
    ARMED.with(|armed| {
        debug_assert!(!armed.get(), "nested assert_no_alloc");
        armed.set(true);
    });
    let outcome = catch_unwind(AssertUnwindSafe(f));
    ARMED.with(|armed| armed.set(false));
    match outcome {
        Ok(value) => {
            let counts = COUNTS.with(Cell::get);
            assert!(
                counts.allocations == 0
                    && counts.reallocations == 0
                    && counts.deallocations == 0,
                "realtime callback allocated or freed memory: {} allocations, {} reallocations, {} deallocations",
                counts.allocations,
                counts.reallocations,
                counts.deallocations
            );
            value
        }
        Err(payload) => resume_unwind(payload),
    }
}
