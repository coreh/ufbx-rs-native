//! Port of the `// -- Allocator` banner section (ufbx.c:3619-3820), plus its
//! two satellites:
//! - the default global allocator `ufbx_malloc`/`ufbx_realloc`/`ufbx_free`
//!   (ufbx.c:370-386 — macros over libc in the default build; the
//!   `UFBX_NO_MALLOC` / `UFBX_EXTERNAL_MALLOC` / user-macro forks are not
//!   exposed as cargo features),
//! - `ufbxi_init_ator` (ufbx.c:6923-6940 — C defines it next to
//!   `ufbxi_context`, but it is pure allocator setup and every non-context
//!   user (`ufbxi_begin_file_context`, caches, baking) reaches it through
//!   this module).
//!
//! See PORTING.md "Allocator + ufbxi_buf": exact size/limit accounting, exact
//! allocation sequence (fuzz-observable), raw pointers throughout.
// A full `c-abi` + `dev` build requires every ported item to be reachable;
// reduced feature sets legitimately leave gated helpers unused.
#![cfg_attr(not(all(feature = "c-abi", feature = "dev")), allow(dead_code))]
use core::ffi::{c_void, CStr};
use core::mem::size_of;

use crate::generated::{Error, RawAllocator, RawAllocatorOpts};
use crate::native::error::{
    ufbxi_check_return_err, ufbxi_check_return_err_msg, ufbxi_fmt_err_info, ufbxi_report_err_msg,
};
use crate::native::platform::{
    is_aligned_mask, max_sz, ufbx_assert, ufbxi_maybe_null, MAXIMUM_ALIGNMENT,
};
use crate::native::view::{view_raw_mut, view_read, view_write, Const, Mode, Run, View};

// -- Default global allocator (ufbx.c:370-386)
//
// C: `#define ufbx_malloc(size) malloc((size))` etc. (ufbx.c:381-386, the
// default branch). Routed through libc so allocation behavior (and interop
// with a C-side `free`) matches the C build exactly. The names keep the
// `ufbx_` prefix because C treats them as (potentially user-overridable)
// global allocator entry points, not `ufbxi_` internals.
mod libc_alloc {
    use core::ffi::c_void;
    extern "C" {
        pub(super) fn malloc(size: usize) -> *mut c_void;
        pub(super) fn realloc(ptr: *mut c_void, new_size: usize) -> *mut c_void;
        pub(super) fn free(ptr: *mut c_void);
    }
}

// ufbx.c:381 `#define ufbx_malloc(size) malloc((size))`
// No raw-pointer parameters to carry an obligation from the caller; the only
// unsafe operation is the FFI call itself, isolated below.
#[inline(always)]
pub(crate) fn ufbx_malloc(size: usize) -> *mut c_void {
    unsafe { libc_alloc::malloc(size) }
}

// ufbx.c:382 `#define ufbx_realloc(ptr, old_size, new_size) realloc((ptr), (new_size))`
#[inline(always)]
pub(crate) unsafe fn ufbx_realloc(
    ptr: *mut c_void,
    old_size: usize,
    new_size: usize,
) -> *mut c_void {
    let _ = old_size; // C macro discards `old_size`

    // SAFETY: `ptr` is null or a live libc-heap block previously returned by
    // `ufbx_malloc`/`ufbx_realloc` — the raw-pointer contract of this `unsafe fn`.
    unsafe { libc_alloc::realloc(ptr, new_size) }
}

// ufbx.c:383 `#define ufbx_free(ptr, old_size) free((ptr))`
#[inline(always)]
pub(crate) unsafe fn ufbx_free(ptr: *mut c_void, old_size: usize) {
    let _ = old_size; // C macro discards `old_size`

    // SAFETY: `ptr` is a live libc-heap block previously returned by
    // `ufbx_malloc`/`ufbx_realloc` — the raw-pointer contract of this `unsafe fn`.
    unsafe { libc_alloc::free(ptr) }
}

// -- Allocator

// ufbx.c:3621-3627
// C comment: Returned for zero size allocations, place in the constant data
// to catch writes to bad allocations.
// C-parity: C returns `(void*)ufbxi_zero_size_buffer` — a const object with
// the constness cast away; writing through the pointer is UB in both trees.
// C-parity (alignment): the C array is `char[]` (align 1) but is handed out
// as the zero-size allocation for EVERY element type; C only ever performs
// zero-count `memset`/`memcpy` through the pointer, which have no alignment
// demand in practice. Rust's `ptr::write_bytes::<T>`/`copy_nonoverlapping::<T>`
// carry an alignment precondition even for count 0 (debug builds abort on it),
// so the static is aligned to `UFBX_MAXIMUM_ALIGNMENT` (ufbx.c:858-860) — the
// strongest alignment the allocator ever provides. Observable behavior is
// unchanged: no bytes are read or written either way.
#[repr(C, align(8))]
pub(crate) struct ZeroSizeBuffer<const N: usize>(pub(crate) [u8; N]);

impl<const N: usize> ZeroSizeBuffer<N> {
    #[inline(always)]
    pub(crate) const fn as_ptr(&self) -> *const u8 {
        self.0.as_ptr()
    }
}

// `#[repr(align(8))]` takes a literal; pin it against `MAXIMUM_ALIGNMENT`.
const _: () = assert!(core::mem::align_of::<ZeroSizeBuffer<64>>() >= MAXIMUM_ALIGNMENT);

#[cfg(feature = "regression")]
pub(crate) static ZERO_SIZE_BUFFER: ZeroSizeBuffer<4096> = ZeroSizeBuffer([0; 4096]);
#[cfg(not(feature = "regression"))]
pub(crate) static ZERO_SIZE_BUFFER: ZeroSizeBuffer<64> = ZeroSizeBuffer([0; 64]);

// ufbx.c:3629-3632 `ufbxi_align_to_mask`
#[inline(always)]
pub(crate) fn align_to_mask(value: usize, align_mask: usize) -> usize {
    // C: `value + (((size_t)0 - value) & align_mask)` — unsigned wrap.
    value.wrapping_add(0usize.wrapping_sub(value) & align_mask)
}

// ufbx.c:3634-3638 `ufbxi_size_align_mask`
#[inline(always)]
pub(crate) fn size_align_mask(size: usize) -> usize {
    // Align to the all bits below the lowest set one in `size` up to the maximum alignment.
    ((size ^ size.wrapping_sub(1)) >> 1) & (MAXIMUM_ALIGNMENT - 1)
}

// ufbx.c:3640-3650 `ufbxi_allocator`
// `Clone, Copy` so C by-value copies (e.g. `ufbxi_release_ref`,
// ufbx.c:30398-30406) stay memcpy-like `=` (PORTING.md checklist #15).
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Allocator {
    pub error: *mut Error,
    pub current_size: usize,
    pub max_size: usize,
    pub num_allocs: usize,
    pub max_allocs: usize,
    pub huge_size: usize,
    pub chunk_max: usize,
    pub ator: RawAllocatorOpts,
    pub name: *const u8,
}

// Typed interior-mutable VIEW over an OWNED `Allocator` field, reinterpreted in
// place. Applies only to owned `Allocator` fields (`ator`/`ator_tmp`/`ator_result`);
// pointer-to-allocator fields (`*mut Allocator`) are reached via their value getter
// + deref instead. Getters read POD bookkeeping leaves; `set_error` wires the error
// slot. The C-ABI `alloc()`/`free()` boundary keeps using the raw `*mut` getter.
pub(crate) type AllocatorView = crate::native::view::View<Allocator>;

impl AllocatorView {
    #[inline(always)]
    pub(crate) fn error(&self) -> *mut Error {
        view_read!(self, error)
    }
    /// C: `ator->error`, for reporting a failure through it. Asserts the slot is
    /// there: the retained free-only allocators store NULL and never report.
    #[inline(always)]
    pub(crate) fn error_view(&self) -> &crate::native::error::ErrorView {
        assert!(!self.error().is_null());
        // SAFETY: `ufbxi_init_ator` only stores a live `ufbx_error` that outlives
        // the allocator, and the only other store is the NULL excluded above.
        unsafe { crate::native::error::ErrorView::from_ptr(self.error()) }
    }
    #[inline(always)]
    pub(crate) fn current_size(&self) -> usize {
        view_read!(self, current_size)
    }
    #[inline(always)]
    pub(crate) fn set_current_size(&self, current_size: usize) {
        view_write!(self, current_size, current_size)
    }
    #[inline(always)]
    pub(crate) fn max_size(&self) -> usize {
        view_read!(self, max_size)
    }
    #[inline(always)]
    pub(crate) fn huge_size(&self) -> usize {
        view_read!(self, huge_size)
    }
    #[inline(always)]
    pub(crate) fn chunk_max(&self) -> usize {
        view_read!(self, chunk_max)
    }
    #[inline(always)]
    pub(crate) fn num_allocs(&self) -> usize {
        view_read!(self, num_allocs)
    }
    #[inline(always)]
    pub(crate) fn set_num_allocs(&self, num_allocs: usize) {
        view_write!(self, num_allocs, num_allocs)
    }
    #[inline(always)]
    pub(crate) fn max_allocs(&self) -> usize {
        view_read!(self, max_allocs)
    }
    #[inline(always)]
    pub(crate) fn name(&self) -> *const u8 {
        view_read!(self, name)
    }

    /// C: `ator->ator.allocator`, the user's callback table.
    #[inline(always)]
    fn callbacks(&self) -> RawAllocator {
        view_read!(self, ator).allocator
    }
    /// C: `ator->name` as a `%s` argument.
    fn name_arg(&self) -> crate::native::printf::PrintArg<'static> {
        // SAFETY: `ufbxi_init_ator` stores a `'static` NUL-terminated string.
        unsafe { crate::native::printf::PrintArg::c_str(self.name()) }
    }

    /// Publish the error sink used by allocator failure paths.
    ///
    /// # Safety
    /// `error` must be null only while this allocator is restricted to paths
    /// that cannot report an error. Otherwise it must address a live, unmoved,
    /// write-capable `Error` for every subsequent use of the allocator.
    #[inline(always)]
    pub(crate) unsafe fn set_error(&self, error: *mut Error) {
        view_write!(self, error, error)
    }
}

// ufbx.c:3652-3659 `ufbxi_does_overflow`
#[inline(always)]
pub(crate) fn does_overflow(total: usize, a: usize, b: usize) -> bool {
    // If `a` and `b` have at most 4 bits per `size_t` byte, the product can't overflow.
    if ((a | b) >> (size_of::<usize>() * 4)) != 0 {
        if a != 0 && total / a != b {
            return true;
        }
    }
    false
}

// ufbx.c:3661-3701 `ufbxi_alloc_size`
//
// The `&AllocatorView` param carries liveness and write-capable provenance of
// the allocator, so the fn is safe; the residual `unsafe` blocks below reach
// the allocator's own slots as raw field places and invoke the user callbacks
// stored in them.
//
// Those residual blocks rest on an `Allocator` TYPE INVARIANT rather than on a
// per-call obligation: every `Allocator` is established by `init_ator`
// (ufbx.c:6923-6940), which wires the `error` slot to a live `ufbx_error`
// outliving the allocator, the `name` slot to a `'static` NUL-terminated
// string, and `ator.allocator` to the caller's `ufbx_allocator` — whose
// callbacks ufbx contracts to be valid for the allocator's lifetime. Every
// minter of an `AllocatorView` owes that invariant, so it holds for all views
// alike and the deref/dispatch sites below need no caller-side promise.
//
// This is why `alloc_size` is safe while the sibling teardown `free_ator`
// stays an `unsafe fn`: `free_ator`'s obligation is about CALL ORDER (this is
// the final teardown, performed at most once), which no type invariant can
// discharge, whereas `alloc_size` may be called any number of times on any
// initialized allocator.
#[inline(never)]
pub(crate) fn alloc_size(ator: &AllocatorView, size: usize, n: usize) -> *mut c_void {
    // Always succeed with an empty non-NULL buffer for empty allocations
    ufbx_assert!(size > 0);
    if n == 0 {
        return ZERO_SIZE_BUFFER.as_ptr() as *mut c_void;
    }

    let total = size.wrapping_mul(n);
    ufbxi_check_return_err!(
        ator.error_view(),
        !does_overflow(total, size, n),
        core::ptr::null_mut(),
        "!ufbxi_does_overflow(total, size, n)"
    );
    // Make sure it's always safe to double allocations
    ufbxi_check_return_err!(
        ator.error_view(),
        total <= usize::MAX / 2,
        core::ptr::null_mut(),
        "total <= SIZE_MAX / 2"
    );
    if !(total < ator.max_size() - ator.current_size()) {
        ufbxi_report_err_msg!(
            ator.error_view(),
            "total <= ator->max_size - ator->current_size",
            "Memory limit exceeded"
        );
        ufbxi_fmt_err_info!(Some(ator.error_view()), "%s", ator.name_arg());
        return core::ptr::null_mut();
    }
    if !(ator.num_allocs() < ator.max_allocs()) {
        ufbxi_report_err_msg!(
            ator.error_view(),
            "ator->num_allocs < ator->max_allocs",
            "Allocation limit exceeded"
        );
        ufbxi_fmt_err_info!(Some(ator.error_view()), "%s", ator.name_arg());
        return core::ptr::null_mut();
    }
    ator.set_num_allocs(ator.num_allocs() + 1);

    let ptr: *mut c_void;
    let cb = ator.callbacks();
    if let Some(alloc_fn) = cb.alloc_fn {
        // SAFETY: `alloc_fn` is invoked with the `user` pointer stored beside it
        // in the same `ufbx_allocator` — the user-callback pairing contract.
        ptr = unsafe { alloc_fn(cb.user, total) };
    } else if let Some(realloc_fn) = cb.realloc_fn {
        // SAFETY: `realloc_fn` paired with its own `user` pointer; a null old
        // block of size 0 is the allocate form of the realloc callback.
        ptr = unsafe { realloc_fn(cb.user, core::ptr::null_mut(), 0, total) };
    } else {
        ptr = ufbx_malloc(total);
    }

    if ptr.is_null() {
        ufbxi_report_err_msg!(ator.error_view(), "ptr", "Out of memory");
        ufbxi_fmt_err_info!(Some(ator.error_view()), "%s", ator.name_arg());
        return core::ptr::null_mut();
    }
    ufbx_assert!(is_aligned_mask(ptr, size_align_mask(total)));

    // Expose the allocation's provenance so address-based widening
    // (`with_exposed_provenance`, e.g. the `as_*` element downcasts and the
    // `get_imp` container-of) is legal from any pointer into it — the
    // arena-wide generalization of the per-`*Imp` G-class expose. Runtime
    // no-op; Miri flags it only under `-Zmiri-strict-provenance`, which the
    // CI gate deliberately leaves off.
    (ptr as *mut u8).expose_provenance();

    ator.set_current_size(ator.current_size() + total);

    ptr
}

// ufbx.c:3704-3745 `ufbxi_realloc_size`
// (C forward-declares `ufbxi_free_size` at 3698; no Rust analogue needed.)
//
// The `&AllocatorView` param carries the allocator's liveness and write-capable
// provenance, and the `Allocator` type invariant established by `init_ator`
// (ufbx.c:6923-6940 — live `error` slot, `'static` NUL-terminated `name`,
// caller-supplied callbacks valid for the allocator's lifetime; see
// `alloc_size`) covers the slot reads and callback dispatch below.
//
// The fn stays `unsafe` for the `old_ptr`/`old_n` pair: a raw block pointer
// plus a count, whose "live block of this allocator" contract no parameter
// type expresses (runs are out of scope for the view layer).
//
// # Safety
//
// When `old_n > 0`, `old_ptr` must point at a live block of `size * old_n`
// bytes obtained from `ator`, readable in full and releasable through the
// allocator's callbacks.
#[inline(never)]
pub(crate) unsafe fn realloc_size(
    ator: &AllocatorView,
    size: usize,
    old_ptr: *mut c_void,
    old_n: usize,
    n: usize,
) -> *mut c_void {
    ufbx_assert!(size > 0);
    // realloc() with zero old/new size is equivalent to alloc()/free()
    if old_n == 0 {
        return alloc_size(ator, size, n);
    }
    if n == 0 {
        // SAFETY: `old_ptr`/`old_n` describe a live block from this same
        // allocator (this fn's `old_ptr` contract), handed over for release.
        unsafe { free_size(ator, size, old_ptr, old_n) };
        return core::ptr::null_mut();
    }

    let old_total = size.wrapping_mul(old_n);
    let total = size.wrapping_mul(n);

    // The old values have been checked by a previous allocate call
    ufbx_assert!(!does_overflow(old_total, size, old_n));
    ufbx_assert!(old_total <= ator.current_size());

    ufbxi_check_return_err!(
        ator.error_view(),
        !does_overflow(total, size, n),
        core::ptr::null_mut(),
        "!ufbxi_does_overflow(total, size, n)"
    );
    // Make sure it's always safe to double allocations
    ufbxi_check_return_err!(
        ator.error_view(),
        total <= usize::MAX / 2,
        core::ptr::null_mut(),
        "total <= SIZE_MAX / 2"
    );
    ufbxi_check_return_err_msg!(
        ator.error_view(),
        total <= ator.max_size() - ator.current_size(),
        core::ptr::null_mut(),
        "Memory limit exceeded",
        "total <= ator->max_size - ator->current_size"
    );
    ufbxi_check_return_err_msg!(
        ator.error_view(),
        ator.num_allocs() < ator.max_allocs(),
        core::ptr::null_mut(),
        "Allocation limit exceeded",
        "ator->num_allocs < ator->max_allocs"
    );
    ator.set_num_allocs(ator.num_allocs() + 1);

    let ptr: *mut c_void;
    let cb = ator.callbacks();
    // SAFETY: each callback is invoked with the `user` pointer stored beside it
    // in the same `ufbx_allocator`. `old_ptr` is a live block of `old_total` bytes
    // that came from the same callbacks (or from libc without any), per this fn's
    // contract, and is not used after its release. In the copy `ptr` is a distinct
    // fresh block of `total` bytes, with `total >= old_total` because the only
    // live caller (`grow_array_size`) never shrinks — a shrinking call through
    // this branch would copy past the new block, mirroring the same latent
    // assumption of the C-parity `memcpy` (ufbx.c:3730).
    unsafe {
        if let Some(realloc_fn) = cb.realloc_fn {
            ptr = realloc_fn(cb.user, old_ptr, old_total, total);
        } else if let Some(alloc_fn) = cb.alloc_fn {
            // Use user-provided alloc_fn() and free_fn()
            ptr = alloc_fn(cb.user, total);
            if !ptr.is_null() {
                core::ptr::copy_nonoverlapping(old_ptr as *const u8, ptr as *mut u8, old_total);
            }
            if let Some(free_fn) = cb.free_fn {
                free_fn(cb.user, old_ptr, old_total);
            }
        } else {
            ptr = ufbx_realloc(old_ptr, old_total, total);
        }
    }

    ufbxi_check_return_err_msg!(
        ator.error_view(),
        !ptr.is_null(),
        core::ptr::null_mut(),
        "Out of memory",
        "ptr"
    );
    ufbx_assert!(is_aligned_mask(ptr, size_align_mask(total)));

    // Same exposure as `alloc_size`: a realloc mints a NEW allocation whose
    // provenance the old block's exposure does not carry over to.
    (ptr as *mut u8).expose_provenance();

    ator.set_current_size(ator.current_size() + total);
    ator.set_current_size(ator.current_size() - old_total);

    ptr
}

// ufbx.c:3747-3771 `ufbxi_free_size`
//
// The `&AllocatorView` param carries the allocator's liveness and write-capable
// provenance, and the `Allocator` type invariant established by `init_ator`
// (ufbx.c:6923-6940 — caller-supplied callbacks valid for the allocator's
// lifetime; see `alloc_size`) covers the slot reads and callback dispatch
// below.
//
// The fn stays `unsafe` for the `ptr`/`n` pair: a raw block pointer plus a
// count, whose "live block of this allocator" contract no parameter type
// expresses (runs are out of scope for the view layer).
//
// # Safety
//
// When `n > 0`, `ptr` must point at a live block of `size * n` bytes obtained
// from `ator`, releasable through the allocator's callbacks, and this must be
// its last use.
#[inline(never)]
pub(crate) unsafe fn free_size(ator: &AllocatorView, size: usize, ptr: *mut c_void, n: usize) {
    ufbx_assert!(size > 0);
    if n == 0 {
        return;
    }
    ufbx_assert!(!ptr.is_null());

    let total = size.wrapping_mul(n);

    // The old values have been checked by a previous allocate call
    ufbx_assert!(!does_overflow(total, size, n));
    ufbx_assert!(total <= ator.current_size());

    ator.set_current_size(ator.current_size() - total);

    let cb = ator.callbacks();
    // SAFETY: each callback is invoked with the `user` pointer stored beside it
    // in the same `ufbx_allocator`, and `ptr`/`total` describe the live block the
    // caller hands over for release, which came from the same callbacks, or from
    // libc if there are none.
    unsafe {
        if cb.alloc_fn.is_some() || cb.realloc_fn.is_some() {
            // Don't call default free() if there is an user-provided `alloc_fn()`
            if let Some(free_fn) = cb.free_fn {
                free_fn(cb.user, ptr, total);
            } else if let Some(realloc_fn) = cb.realloc_fn {
                realloc_fn(cb.user, ptr, total, 0);
            }
        } else {
            ufbx_free(ptr, total);
        }
    }
}

// ufbx.c:3773-3792 `ufbxi_grow_array_size`
// C: `ufbxi_noinline ufbxi_nodiscard static bool`; `p_ptr` is a `void *`
// pointing at the caller's `T *` slot, read/written via `*(void**)p_ptr`.
//
// The `&AllocatorView` param carries the allocator's liveness and write-capable
// provenance for the bookkeeping leaves and the `realloc_size` hand-off.
//
// The fn stays `unsafe` for `p_ptr`/`p_cap`: a pair of raw slots in caller
// memory, read and written together, whose "these two describe one array" and
// "the block they name belongs to `ator`" contracts no parameter type
// expresses.
//
// # Safety
//
// `p_ptr` must point at a live, writable `T *` slot and `p_cap` at the live,
// writable `usize` capacity beside it, together describing either a block of
// `size * *p_cap` bytes allocated through `ator` or `(null, 0)`.
#[inline(never)]
#[must_use]
pub(crate) unsafe fn grow_array_size(
    ator: &AllocatorView,
    size: usize,
    p_ptr: *mut c_void,
    p_cap: *mut usize,
    n: usize,
) -> bool {
    #[cfg(feature = "regression")]
    {
        ufbxi_check_return_err_msg!(
            ator.error_view(),
            ator.num_allocs() < ator.max_allocs(),
            false,
            "Allocation limit exceeded",
            "ator->num_allocs < ator->max_allocs"
        );
        ator.set_num_allocs(ator.num_allocs() + 1);
    }

    // SAFETY: `p_ptr`/`p_cap` are the caller's live, writable slots (C: `void
    // *p_ptr` accessed as `*(void**)p_ptr`). Their values are either a live block
    // of this allocator or `(null, 0)`, which is the `old_ptr`/`old_n` contract of
    // `realloc_size`, and they are updated together.
    unsafe {
        if n <= *p_cap {
            return true;
        }
        let ptr: *mut c_void = *(p_ptr as *mut *mut c_void);
        let old_n = *p_cap;
        if old_n >= n {
            return true;
        }
        let new_n = max_sz(old_n.wrapping_mul(2), n);
        let new_ptr = realloc_size(ator, size, ptr, old_n, new_n);
        if new_ptr.is_null() {
            return false;
        }
        *(p_ptr as *mut *mut c_void) = new_ptr;
        *p_cap = new_n;
    }
    true
}

// ufbx.c:3794-3803 `ufbxi_free_ator`
//
// The `&AllocatorView` param discharges liveness and provenance, but the view
// is a freely copied, interior-mutable handle mintable from safe accessors
// (`uc.ator_tmp_view()`, …), so it cannot carry the remaining obligation: that
// this is the allocator's FINAL teardown. The body invokes the user's
// `free_allocator_fn` (ufbx.c:3801), which ufbx contracts to call exactly once
// per allocator — a second call is a user-side double free. That obligation
// stays declared on the signature, as on the sibling teardowns `buf_free`,
// `map_free` and `string_pool_temp_free`.
//
// # Safety
//
// The caller must own this allocator's teardown: no live blocks remain (C
// asserts `current_size == 0`), this is the last use of the allocator and of
// any view handle to it, and `free_ator` is called at most once for it.
#[inline(never)]
pub(crate) unsafe fn free_ator(ator: &AllocatorView) {
    ufbx_assert!(ator.current_size() == 0);

    let cb = ator.callbacks();
    if let Some(free_fn) = cb.free_allocator_fn {
        // SAFETY: `free_allocator_fn` is invoked with the `user` pointer stored
        // beside it in the same `ufbx_allocator` — the callback pairing contract.
        unsafe { free_fn(cb.user) };
    }
}

// -- Typed wrappers (ufbx.c:3805-3811)
//
// C: `#define ufbxi_alloc(ator, type, n) ufbxi_maybe_null((type*)ufbxi_alloc_size((ator), sizeof(type), (n)))`
// The `sizeof(type)` argument becomes a generic parameter.
//
// NOTE: `ufbxi_alloc_zero` (ufbx.c:3806) and `ufbxi_realloc_zero` (ufbx.c:3808)
// are DEAD macros upstream: they expand to `ufbxi_alloc_zero_size` /
// `ufbxi_realloc_zero_size`, which are not defined anywhere in ufbx.c, and the
// macros have zero call sites (any use would fail to compile in C too). Not
// ported; revisit if an upstream sync adds the backing functions.

// ufbx.c:3805 `ufbxi_alloc(ator, type, n)`
//
// The `&AllocatorView` param carries the allocator's liveness and write-capable
// provenance, which is the whole contract `alloc_size` needs, so the fn is safe.
#[inline(always)]
pub(crate) fn alloc<T>(ator: &AllocatorView, n: usize) -> *mut T {
    ufbxi_maybe_null!(alloc_size(ator, size_of::<T>(), n) as *mut T)
}

// ufbx.c:3807 `ufbxi_realloc(ator, type, old_ptr, old_n, n)`
// C-parity: the `ufbxi_realloc` macro has zero call sites in ufbx.c (C never
// warns about an unexpanded macro); kept for 1:1 coverage of the alloc family.
//
// The `&AllocatorView` param carries the allocator's liveness and write-capable
// provenance, but the fn stays `unsafe` for the `old_ptr`/`old_n` pair: a raw
// block pointer plus a count, whose "live block of this allocator" contract no
// parameter type expresses (runs are out of scope for the view layer) — the
// same obligation `realloc_size` declares.
//
// # Safety
//
// When `old_n > 0`, `old_ptr` must point at a live block of `old_n` `T`s
// obtained from `ator`, readable in full and releasable through the
// allocator's callbacks.
#[allow(dead_code)]
#[inline(always)]
pub(crate) unsafe fn realloc<T>(
    ator: &AllocatorView,
    old_ptr: *mut T,
    old_n: usize,
    n: usize,
) -> *mut T {
    // SAFETY: the caller's `old_ptr`/`old_n` live-block obligation on this
    // `unsafe fn` is exactly the `old_ptr`/`old_n` contract of `realloc_size`.
    ufbxi_maybe_null!(unsafe {
        realloc_size(ator, size_of::<T>(), old_ptr as *mut c_void, old_n, n)
    } as *mut T)
}

// ufbx.c:3809 `ufbxi_free(ator, type, ptr, n)`
//
// The `Option<&AllocatorView>` param carries the allocator's liveness and
// write-capable provenance; `None` is C's NULL allocator slot, which the
// `n == 0` return below tolerates exactly as C does.
//
// The fn stays `unsafe` for the `ptr`/`n` pair: a raw block pointer plus a
// count, whose "live block of this allocator" contract no parameter type
// expresses (runs are out of scope for the view layer) — the same obligation
// `free_size` declares.
//
// # Safety
//
// When `n > 0`, `ptr` must point at a live block of `n` `T`s obtained from
// `ator`, releasable through the allocator's callbacks, and this must be its
// last use; `ator` must be `Some` (C dereferences it past the `n == 0` return).
#[inline(always)]
pub(crate) unsafe fn free<T>(ator: Option<&AllocatorView>, ptr: *mut T, n: usize) {
    ufbx_assert!(size_of::<T>() > 0);
    // C-parity: `ufbxi_free_size` returns before it reads `ator` when `n == 0`,
    // and `ufbxi_map_free` (ufbx.c:4429) relies on that — a never-grown map
    // releases its zero-length entry block through a NULL `ator` slot, which
    // arrives here as `None`; `free_size` takes the same `n == 0` return.
    if n == 0 {
        return;
    }
    // Past that return C dereferences `ator`, so the handle is `Some` on every
    // path reaching here — the `n > 0` half of this fn's safety contract.
    ufbx_assert!(ator.is_some());
    if let Some(ator) = ator {
        // SAFETY: the caller's `ptr`/`n` live-block obligation on this
        // `unsafe fn` is exactly the `ptr`/`n` contract of `free_size`.
        unsafe { free_size(ator, size_of::<T>(), ptr as *mut c_void, n) }
    }
}

// ufbx.c:3811 `ufbxi_grow_array(ator, p_ptr, p_cap, n)` — `sizeof(**(p_ptr))`
//
// The `&AllocatorView` param carries the allocator's liveness and write-capable
// provenance; the fn stays `unsafe` for `p_ptr`/`p_cap`, the same pair of raw
// caller-memory slots `grow_array_size` declares.
//
// # Safety
//
// `p_ptr` must point at a live, writable `*mut T` slot and `p_cap` at the live,
// writable `usize` capacity beside it, together describing either a block of
// `*p_cap` `T`s allocated through `ator` or `(null, 0)`.
#[inline(always)]
#[must_use]
pub(crate) unsafe fn grow_array<T>(
    ator: &AllocatorView,
    p_ptr: *mut *mut T,
    p_cap: *mut usize,
    n: usize,
) -> bool {
    // SAFETY: the caller's live pointer/capacity slots are exactly the
    // `p_ptr`/`p_cap` contract of `grow_array_size`.
    unsafe { grow_array_size(ator, size_of::<T>(), p_ptr as *mut c_void, p_cap, n) }
}

/// C's `T *arr; size_t arr_cap;` field pair, the scratch arrays that only
/// `ufbxi_grow_array()` resizes. The pair, and the allocator it came from, stay
/// private here, so `ufbxi_grow_array(ator, &arr, &arr_cap, n)` and
/// `ufbxi_free(ator, T, arr, arr_cap)` need no contract of their own.
#[repr(C)]
pub(crate) struct GrowArray<T> {
    data: *mut T,
    cap: usize,
    /// The allocator `data` belongs to, or null while `cap` is zero.
    ator: *mut Allocator,
}

// SAFETY: `(null, 0)` is the empty array.
unsafe impl<T> crate::native::zeroed::Zeroable for GrowArray<T> {}

impl<T: 'static> View<GrowArray<T>> {
    /// C: `arr_cap`
    #[inline(always)]
    pub(crate) fn cap(&self) -> usize {
        view_read!(self, cap)
    }

    /// C: `arr`. Stale after a `grow()`, like the C pointer.
    #[inline(always)]
    pub(crate) fn as_mut_ptr(&self) -> *mut T {
        view_read!(self, data)
    }

    /// C: `arr`, all `arr_cap` slots of it. As for any run, a slot must be written
    /// before it is read, and the run is stale after a `grow()`.
    #[inline(always)]
    pub(crate) fn run(&self) -> Run<'_, T> {
        if self.cap() == 0 {
            return Run::empty();
        }
        // SAFETY: `grow` keeps `data` pointing at `cap` slots.
        unsafe { Run::from_raw_parts(self.as_mut_ptr(), self.cap()) }
    }

    /// C: `ufbxi_grow_array(ator, &arr, &arr_cap, n)`
    #[inline(always)]
    #[must_use]
    pub(crate) fn grow(&self, ator: &AllocatorView, n: usize) -> bool {
        assert!(self.cap() == 0 || view_read!(self, ator) == ator.get());
        view_write!(self, ator, ator.get());
        let (p_ptr, p_cap) = (view_raw_mut!(self, data), view_raw_mut!(self, cap));
        // SAFETY: the private pair is `(null, 0)` or a block of `ator`, checked above.
        unsafe { grow_array::<T>(ator, p_ptr, p_cap, n) }
    }

    /// C: `ufbxi_free(ator, T, arr, arr_cap)`. Leaves the array empty.
    #[inline(always)]
    pub(crate) fn free(&self, ator: &AllocatorView) {
        assert!(self.cap() == 0 || view_read!(self, ator) == ator.get());
        let (data, cap) = (self.as_mut_ptr(), self.cap());
        view_write!(self, data, core::ptr::null_mut());
        view_write!(self, cap, 0usize);
        // SAFETY: the pair was a block of `ator`, checked above, and is forgotten now.
        unsafe { free::<T>(Some(ator), data, cap) };
    }

    /// C: `new_arr = ufbxi_alloc(ator, T, n)`, with the old block moved into the empty
    /// `old` for a deferred `ufbxi_free()`. False if the allocation failed.
    #[must_use]
    pub(crate) fn alloc_new(&self, ator: &AllocatorView, n: usize, old: &Self) -> bool {
        assert!(old.cap() == 0);
        let data: *mut T = alloc::<T>(ator, n);
        if data.is_null() {
            return false;
        }
        self.swap(old);
        view_write!(self, data, data);
        view_write!(self, cap, n);
        view_write!(self, ator, ator.get());
        true
    }

    /// Exchange two arrays, like C's copies through a `swap_data`/`swap_cap` pair.
    #[inline(always)]
    pub(crate) fn swap(&self, other: &Self) {
        // SAFETY: both views address live arrays, or the same one.
        unsafe { core::ptr::swap(self.get(), other.get()) };
    }
}

// ufbx.c:3813-3820 implementation-header magic values
pub(crate) const SCENE_IMP_MAGIC: u32 = 0x58424655;
pub(crate) const MESH_IMP_MAGIC: u32 = 0x48534d55;
pub(crate) const LINE_CURVE_IMP_MAGIC: u32 = 0x55434c55;
pub(crate) const CACHE_IMP_MAGIC: u32 = 0x48434355;
pub(crate) const ANIM_IMP_MAGIC: u32 = 0x494e4155;
pub(crate) const BAKED_ANIM_IMP_MAGIC: u32 = 0x4b414255;
pub(crate) const REFCOUNT_IMP_MAGIC: u32 = 0x46455255;
pub(crate) const BUF_CHUNK_IMP_MAGIC: u32 = 0x46554255;

/// C's `NULL` `opts` argument to [`init_ator`], typed so the mode generic
/// resolves where no options are passed (`init_ator` only READS `opts`, so the
/// mode is immaterial there). The library's own `NULL`-opts sites reach the
/// same branch through a runtime `Option` (`begin_file_context`), so the
/// spelled-out constant is used by tests alone.
#[allow(dead_code)]
pub(crate) const NO_ATOR_OPTS: Option<&'static View<RawAllocatorOpts, Const>> = None;

// ufbx.c:6923-6940 `ufbxi_init_ator`
//
// The `&AllocatorView` param carries liveness and write-capable provenance of
// the allocator this fn fills in, and `Option<&View<RawAllocatorOpts, M>>` is
// C's nullable, read-only `opts` (`None` — spelled `NO_ATOR_OPTS` — selects the
// zeroed defaults). `opts` is mode-generic because the same read serves both a
// `Mut` context field (every internal caller, via
// `uc/ec/ac/bc/tc/sc.opts_view().temp_allocator_view()`) and a `Const` mint
// over a public caller's options struct.
//
// `error` stays a RAW pointer, matching `AllocatorView::set_error`: it is
// STORED into `ator->error` and dereferenced long after any borrow taken here
// would end, so a reference param would silently promise a lifetime the type
// cannot carry.
//
// # Safety
// `error` must be null, or point to an `Error` slot that stays live, unmoved
// and write-capable for as long as `ator` can allocate or fail: the safe
// allocation fns write the failure into it (the `Allocator` type invariant
// documented on `alloc_size`).
#[inline(never)]
pub(crate) unsafe fn init_ator<M: Mode>(
    error: *mut Error,
    ator: &AllocatorView,
    opts: Option<&View<RawAllocatorOpts, M>>,
    name: &'static CStr,
) {
    // C: `ufbx_allocator_opts zero_opts;` + `memset` in the null branch only.
    let opts: RawAllocatorOpts = match opts {
        Some(opts) => opts.copied(),
        None => crate::native::zeroed::zeroed(),
    };

    // `opts` is either passed in or `zero_opts`.
    // cppcheck-suppress uninitvar
    view_write!(ator, ator, opts);
    view_write!(ator, error, error);
    view_write!(
        ator,
        max_size,
        if opts.memory_limit != 0 {
            opts.memory_limit
        } else {
            usize::MAX
        }
    );
    view_write!(
        ator,
        max_allocs,
        if opts.allocation_limit != 0 {
            opts.allocation_limit
        } else {
            usize::MAX
        }
    );
    view_write!(
        ator,
        huge_size,
        if opts.huge_threshold != 0 {
            opts.huge_threshold
        } else {
            0x100000
        }
    );
    view_write!(
        ator,
        chunk_max,
        if opts.max_chunk_size != 0 {
            opts.max_chunk_size
        } else {
            0x1000000
        }
    );
    // The `%s` reads in `alloc_size`/`realloc_size` walk to the literal's
    // terminating NUL, which `&'static CStr` guarantees by construction.
    view_write!(ator, name, name.as_ptr().cast::<u8>());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated::ErrorType;
    use crate::native::error::ErrorView;
    use core::mem::MaybeUninit;

    fn make_ator(error: &ErrorView, opts: Option<&View<RawAllocatorOpts, Const>>) -> Allocator {
        let mut ator = MaybeUninit::<Allocator>::zeroed();
        unsafe {
            init_ator(
                error.get(),
                // SAFETY: `ator.as_mut_ptr()` addresses this frame's own
                // `Allocator` slot, live and unmoved for the call.
                AllocatorView::from_ptr(ator.as_mut_ptr()),
                opts,
                c"test",
            );
        }
        // SAFETY: the slot is zero-initialized above and `init_ator` writes
        // every remaining field (`current_size`/`num_allocs` stay 0, matching
        // the memset of the containing C context), so all fields are
        // initialized.
        unsafe { ator.assume_init() }
    }

    #[test]
    fn test_align_helpers() {
        assert_eq!(align_to_mask(0, 7), 0);
        assert_eq!(align_to_mask(1, 7), 8);
        assert_eq!(align_to_mask(8, 7), 8);
        assert_eq!(align_to_mask(9, 3), 12);
        assert_eq!(align_to_mask(usize::MAX, 0), usize::MAX);
        // size_align_mask: all bits below the lowest set bit, capped at max alignment
        assert_eq!(size_align_mask(1), 0);
        assert_eq!(size_align_mask(2), 1);
        assert_eq!(size_align_mask(4), 3);
        assert_eq!(size_align_mask(8), 7);
        assert_eq!(size_align_mask(16), MAXIMUM_ALIGNMENT - 1);
        assert_eq!(size_align_mask(12), 3);
        assert_eq!(size_align_mask(0), MAXIMUM_ALIGNMENT - 1); // size==0 wraps: 0 ^ SIZE_MAX
    }

    #[test]
    fn test_does_overflow() {
        assert!(!does_overflow(6, 2, 3));
        let a = usize::MAX / 2;
        assert!(does_overflow(a.wrapping_mul(4), a, 4));
        assert!(!does_overflow(0, 0, usize::MAX));
    }

    #[test]
    fn test_init_ator_defaults() {
        unsafe {
            let mut err = Error::default();
            // SAFETY: `err` is this frame's live, unmoved `Error` local.
            let err_view = ErrorView::from_ptr(&raw mut err);
            let ator = make_ator(err_view, None);
            assert_eq!(ator.max_size, usize::MAX);
            assert_eq!(ator.max_allocs, usize::MAX);
            assert_eq!(ator.huge_size, 0x100000);
            assert_eq!(ator.chunk_max, 0x1000000);
        }
    }

    #[test]
    fn test_alloc_free_accounting() {
        unsafe {
            let mut err = Error::default();
            // SAFETY: `err` is this frame's live, unmoved `Error` local.
            let err_view = ErrorView::from_ptr(&raw mut err);
            let mut ator = make_ator(err_view, None);

            // Zero-size allocation returns the shared zero-size buffer, no accounting.
            let z = alloc_size(AllocatorView::from_mut(&mut ator), 4, 0);
            assert_eq!(z as *const u8, ZERO_SIZE_BUFFER.as_ptr());
            assert_eq!(ator.num_allocs, 0);
            assert_eq!(ator.current_size, 0);

            let p = alloc::<u32>(AllocatorView::from_mut(&mut ator), 16);
            assert!(!p.is_null());
            assert_eq!(ator.num_allocs, 1);
            assert_eq!(ator.current_size, 64);

            // SAFETY: `p` is the 16-`u32` block this allocator just handed out.
            let p = realloc::<u32>(AllocatorView::from_mut(&mut ator), p, 16, 32);
            assert!(!p.is_null());
            assert_eq!(ator.num_allocs, 2);
            assert_eq!(ator.current_size, 128);

            // SAFETY: `p` is the 32-`u32` block this allocator handed out.
            free::<u32>(Some(AllocatorView::from_mut(&mut ator)), p, 32);
            assert_eq!(ator.current_size, 0);
            // SAFETY: single teardown — this test's own allocator, released once here.
            free_ator(AllocatorView::from_mut(&mut ator));
        }
    }

    #[test]
    fn test_allocation_limit() {
        unsafe {
            let mut err = Error::default();
            let opts = RawAllocatorOpts {
                allocation_limit: 1,
                ..Default::default()
            };
            // SAFETY: `err` is this frame's live, unmoved local.
            let err_view = ErrorView::from_ptr(&raw mut err);
            let opts_view = View::<RawAllocatorOpts, Const>::from_ref(&opts);
            let mut ator = make_ator(err_view, Some(opts_view));

            let p = alloc::<u8>(AllocatorView::from_mut(&mut ator), 8);
            assert!(!p.is_null());
            let q = alloc::<u8>(AllocatorView::from_mut(&mut ator), 8);
            assert!(q.is_null());
            // The description is recorded here; the type is resolved by the
            // `fix_error_type` strcmp ladder at top-level entry points.
            // SAFETY: `err` is a live, write-capable `Error` local of this
            // frame, unmoved for the mint's borrow.
            crate::native::error::fix_error_type(
                crate::native::error::ErrorView::from_ptr(&raw mut err),
                b"Failed to load\0",
                None,
            );
            assert_eq!(err.type_, ErrorType::AllocationLimit);
            // info carries the allocator name via `%s`
            assert_eq!(err.info(), "test");

            // SAFETY: `p` is the 8-byte block this allocator handed out.
            free::<u8>(Some(AllocatorView::from_mut(&mut ator)), p, 8);
            assert_eq!(ator.current_size, 0);
        }
    }

    #[test]
    fn test_memory_limit() {
        unsafe {
            let mut err = Error::default();
            let opts = RawAllocatorOpts {
                memory_limit: 100,
                ..Default::default()
            };
            // SAFETY: `err` is this frame's live, unmoved `Error` local.
            let err_view = ErrorView::from_ptr(&raw mut err);
            let opts_view = View::<RawAllocatorOpts, Const>::from_ref(&opts);
            let mut ator = make_ator(err_view, Some(opts_view));

            // C check is `total < max_size - current_size`: exactly-at-limit fails.
            let p = alloc_size(AllocatorView::from_mut(&mut ator), 1, 100);
            assert!(p.is_null());
            // SAFETY: `err` is a live, write-capable `Error` local of this
            // frame, unmoved for the mint's borrow.
            crate::native::error::fix_error_type(
                crate::native::error::ErrorView::from_ptr(&raw mut err),
                b"Failed to load\0",
                None,
            );
            assert_eq!(err.type_, ErrorType::MemoryLimit);

            let p = alloc_size(AllocatorView::from_mut(&mut ator), 1, 99);
            assert!(!p.is_null());
            // SAFETY: `p` is the 99-byte block this allocator just handed out, freed
            // once here.
            free_size(AllocatorView::from_mut(&mut ator), 1, p, 99);
        }
    }

    #[test]
    fn test_overflow_check() {
        unsafe {
            let mut err = Error::default();
            // SAFETY: `err` is this frame's live, unmoved `Error` local.
            let err_view = ErrorView::from_ptr(&raw mut err);
            let mut ator = make_ator(err_view, None);
            let p = alloc_size(AllocatorView::from_mut(&mut ator), 8, usize::MAX / 4);
            assert!(p.is_null());
            let p = alloc_size(AllocatorView::from_mut(&mut ator), 1, usize::MAX / 2 + 1);
            assert!(p.is_null());
            assert_eq!(ator.num_allocs, 0);
        }
    }

    #[test]
    fn test_grow_array() {
        unsafe {
            let mut err = Error::default();
            // SAFETY: `err` is this frame's live, unmoved `Error` local.
            let err_view = ErrorView::from_ptr(&raw mut err);
            let mut ator = make_ator(err_view, None);

            let mut ptr: *mut u32 = core::ptr::null_mut();
            let mut cap: usize = 0;
            assert!(grow_array::<u32>(
                AllocatorView::from_mut(&mut ator),
                &mut ptr,
                &mut cap,
                4
            ));
            assert!(!ptr.is_null());
            assert_eq!(cap, 4);
            // Growth doubles: n=5 with cap 4 grows to max(8, 5) = 8.
            assert!(grow_array::<u32>(
                AllocatorView::from_mut(&mut ator),
                &mut ptr,
                &mut cap,
                5
            ));
            assert_eq!(cap, 8);
            // No-op growth.
            let before = ptr;
            assert!(grow_array::<u32>(
                AllocatorView::from_mut(&mut ator),
                &mut ptr,
                &mut cap,
                8
            ));
            assert_eq!(ptr, before);
            assert_eq!(cap, 8);

            // SAFETY: `ptr`/`cap` are the block this allocator grew.
            free::<u32>(Some(AllocatorView::from_mut(&mut ator)), ptr, cap);
            assert_eq!(ator.current_size, 0);
        }
    }

    #[test]
    fn test_user_callbacks_dispatch() {
        // alloc through alloc_fn, realloc via alloc+memcpy+free_fn, free via free_fn.
        use core::sync::atomic::{AtomicUsize, Ordering};
        static ALLOCS: AtomicUsize = AtomicUsize::new(0);
        static FREES: AtomicUsize = AtomicUsize::new(0);

        unsafe extern "C" fn my_alloc(_user: *mut c_void, size: usize) -> *mut c_void {
            ALLOCS.fetch_add(1, Ordering::SeqCst);
            ufbx_malloc(size)
        }
        unsafe extern "C" fn my_free(_user: *mut c_void, ptr: *mut c_void, old_size: usize) {
            FREES.fetch_add(1, Ordering::SeqCst);
            // SAFETY: the allocator calls `free_fn` with a block this callback
            // set produced through `my_alloc`, i.e. a live libc-heap block.
            unsafe { ufbx_free(ptr, old_size) }
        }

        unsafe {
            let mut err = Error::default();
            let mut opts = RawAllocatorOpts::default();
            opts.allocator.alloc_fn = Some(my_alloc);
            opts.allocator.free_fn = Some(my_free);
            // SAFETY: `err` is this frame's live, unmoved `Error` local.
            let err_view = ErrorView::from_ptr(&raw mut err);
            let opts_view = View::<RawAllocatorOpts, Const>::from_ref(&opts);
            let mut ator = make_ator(err_view, Some(opts_view));

            let p = alloc::<u64>(AllocatorView::from_mut(&mut ator), 4);
            assert!(!p.is_null());
            *p = 0x1122334455667788;
            assert_eq!(ALLOCS.load(Ordering::SeqCst), 1);

            // No realloc_fn: realloc dispatches to alloc_fn + memcpy + free_fn.
            // SAFETY: `p` is the 4-`u64` block this allocator just handed out.
            let q = realloc::<u64>(AllocatorView::from_mut(&mut ator), p, 4, 8);
            assert!(!q.is_null());
            assert_eq!(*q, 0x1122334455667788);
            assert_eq!(ALLOCS.load(Ordering::SeqCst), 2);
            assert_eq!(FREES.load(Ordering::SeqCst), 1);

            // SAFETY: `q` is the 8-`u64` block this allocator handed out.
            free::<u64>(Some(AllocatorView::from_mut(&mut ator)), q, 8);
            assert_eq!(FREES.load(Ordering::SeqCst), 2);
            assert_eq!(ator.current_size, 0);
        }
    }
}
