//! A cache of freed blocks by size, in front of an allocator.
//!
//! Every frame the page is built again: thousands of small blocks are
//! asked for (elements' children, strings, ids) and as many freed, of a
//! few sizes. A general allocator does real work for each; here a freed
//! block of up to [`MAX`] bytes goes on a list for its size and the next
//! ask of that size takes it back, a push and a pop. The allocator
//! underneath is asked only when a list is empty, and for larger blocks.
//!
//! Measured with `benches/frames.rs --pool` (2026-12-14, natively, against
//! glibc): 16% of a frame's instructions on the orders list and on the
//! ClickUp tab alike.
//!
//! The lists are never trimmed: memory freed stays the app's, up to the
//! most it has used at once of each size. For a page that is built again
//! every frame that is the memory the next frame takes back.
//!
//! **One thread only.** The lists are not locked. The browser build has
//! one thread (wasm without atomics), which is where this is the global
//! allocator; the bench uses it on its own one thread.

use std::alloc::{GlobalAlloc, Layout};
use std::cell::{Cell, UnsafeCell};

/// The largest block kept, in bytes.
pub const MAX: usize = 1024;
/// Sizes are rounded up to a multiple of this, which is also the most a
/// kept block is aligned to.
const STEP: usize = 16;
const CLASSES: usize = MAX / STEP + 1;

/// `A`, with freed blocks of up to [`MAX`] bytes kept by size.
pub struct Pool<A> {
    under: A,
    /// The head of each size's list; a free block's first word is the
    /// next.
    lists: UnsafeCell<[*mut u8; CLASSES]>,
    /// Off, blocks are rounded up as ever but go straight back to `A`:
    /// for a bench to cost a frame both ways with one build.
    on: Cell<bool>,
}

// SAFETY: not so in general; see the module's "One thread only". The
// global allocator's static has to be `Sync`, and the builds that make a
// `Pool` one have a single thread.
unsafe impl<A: Sync> Sync for Pool<A> {}

impl<A> Pool<A> {
    /// # Safety
    /// The pool must only ever be used from one thread.
    pub const unsafe fn new(under: A, on: bool) -> Self {
        Self {
            under,
            lists: UnsafeCell::new([std::ptr::null_mut(); CLASSES]),
            on: Cell::new(on),
        }
    }

    /// Keeps freed blocks from now on, or stops keeping them. Blocks
    /// already kept are still handed out.
    pub fn keep(&self, on: bool) {
        self.on.set(on);
    }
}

/// The layout a block is really given: its size rounded up to its class,
/// kept or not, so that a block is always as large as its list takes it
/// to be. `None` for a block too large or too aligned to keep.
fn classed(layout: Layout) -> (Layout, Option<usize>) {
    if layout.size() <= MAX && layout.align() <= STEP {
        let class = layout.size().div_ceil(STEP).max(1);
        // SAFETY: a multiple of STEP no larger than MAX, aligned to STEP.
        let real = unsafe { Layout::from_size_align_unchecked(class * STEP, STEP) };
        (real, Some(class))
    } else {
        (layout, None)
    }
}

// SAFETY: every block comes from `A` with the layout `classed` gives and
// goes back to it, or onto the list of its class, with the same; a block
// on a list is free, at least a pointer wide and aligned for one.
unsafe impl<A: GlobalAlloc> GlobalAlloc for Pool<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let (real, class) = classed(layout);
        if let Some(class) = class {
            let lists = unsafe { &mut *self.lists.get() };
            let head = lists[class];
            if !head.is_null() {
                lists[class] = unsafe { head.cast::<*mut u8>().read() };
                return head;
            }
        }
        unsafe { self.under.alloc(real) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { self.alloc(layout) };
        if !ptr.is_null() {
            unsafe { ptr.write_bytes(0, layout.size()) };
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let (real, class) = classed(layout);
        match class {
            Some(class) if self.on.get() => {
                let lists = unsafe { &mut *self.lists.get() };
                unsafe { ptr.cast::<*mut u8>().write(lists[class]) };
                lists[class] = ptr;
            }
            _ => unsafe { self.under.dealloc(ptr, real) },
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: the caller's contract for `realloc`: `new_size` with
        // `layout`'s alignment is a valid layout.
        let new = unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
        let (real, class) = classed(layout);
        let (new_real, new_class) = classed(new);
        match (class, new_class) {
            // Still fits the block it has.
            (Some(a), Some(b)) if a == b => ptr,
            (None, None) => unsafe { self.under.realloc(ptr, real, new_real.size()) },
            _ => {
                let to = unsafe { self.alloc(new) };
                if !to.is_null() {
                    unsafe {
                        std::ptr::copy_nonoverlapping(ptr, to, layout.size().min(new_size));
                        self.dealloc(ptr, layout);
                    }
                }
                to
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::System;

    #[test]
    fn a_freed_block_is_the_next_of_its_size() {
        // SAFETY: this test's own pool, on this thread.
        let pool = unsafe { Pool::new(System, true) };
        let layout = Layout::from_size_align(40, 8).unwrap();
        unsafe {
            let a = pool.alloc(layout);
            a.write_bytes(7, 40);
            pool.dealloc(a, layout);
            // 33 to 48 bytes are one class.
            let b = pool.alloc(Layout::from_size_align(48, 8).unwrap());
            assert_eq!(a, b);
            // Another size is another block.
            let c = pool.alloc(Layout::from_size_align(64, 8).unwrap());
            assert_ne!(c, b);
            pool.keep(false);
            pool.dealloc(b, Layout::from_size_align(48, 8).unwrap());
            pool.dealloc(c, Layout::from_size_align(64, 8).unwrap());
        }
    }

    #[test]
    fn a_block_grows_in_place_within_its_size_and_moves_beyond_it() {
        // SAFETY: this test's own pool, on this thread.
        let pool = unsafe { Pool::new(System, true) };
        unsafe {
            let layout = Layout::from_size_align(20, 4).unwrap();
            let a = pool.alloc(layout);
            for i in 0..20 {
                a.add(i).write(i as u8);
            }
            let same = pool.realloc(a, layout, 30);
            assert_eq!(same, a);
            let layout = Layout::from_size_align(30, 4).unwrap();
            let moved = pool.realloc(same, layout, 2000);
            assert_ne!(moved, a);
            for i in 0..20 {
                assert_eq!(moved.add(i).read(), i as u8);
            }
            // Too large to keep: back to the allocator underneath, and
            // down again into a kept size.
            let layout = Layout::from_size_align(2000, 4).unwrap();
            let small = pool.realloc(moved, layout, 8);
            assert_eq!(small.read(), 0);
            pool.keep(false);
            pool.dealloc(small, Layout::from_size_align(8, 4).unwrap());
        }
    }

    #[test]
    fn large_and_over_aligned_blocks_are_the_allocators_own() {
        // SAFETY: this test's own pool, on this thread.
        let pool = unsafe { Pool::new(System, true) };
        unsafe {
            let wide = Layout::from_size_align(64, 64).unwrap();
            let a = pool.alloc(wide);
            assert_eq!(a as usize % 64, 0);
            pool.dealloc(a, wide);
            let big = Layout::from_size_align(4096, 8).unwrap();
            let b = pool.alloc_zeroed(big);
            assert_eq!(b.add(4095).read(), 0);
            pool.dealloc(b, big);
        }
    }
}
