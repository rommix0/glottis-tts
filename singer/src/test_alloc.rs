/*

ALLOCATION COUNTER

counts what each thread of the tests allocates and frees, to prove that the
audio callback does neither.

*/
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
	static COUNT: Cell<usize> = const { Cell::new(0) };
}

pub fn count() -> usize { COUNT.get() }

struct Counting;

// SAFETY: every call goes on to the system's allocator unchanged
unsafe impl GlobalAlloc for Counting {
	unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
		let _ = COUNT.try_with(|c| c.set(c.get() + 1));
		unsafe { System.alloc(layout) }
	}
	unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
		let _ = COUNT.try_with(|c| c.set(c.get() + 1));
		unsafe { System.dealloc(p, layout) }
	}
}

#[global_allocator]
static COUNTING: Counting = Counting;
