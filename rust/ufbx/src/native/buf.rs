//! Port of the `// -- Memory buffer` banner section (ufbx.c:3822-4362).
//!
//! C comment (ufbx.c:3822-3826):
//! General purpose memory buffer that can be used either as a chunked linear memory
//! allocator or a non-contiguous stack. You can convert the contents of `ufbxi_buf`
//! to a contiguous range of memory by calling `ufbxi_make_array[_all]()`
//!
//! See PORTING.md "Allocator + ufbxi_buf": chunk geometry identical (growth
//! doubling, align rounding); `ufbxi_buf_chunk` flexible array member becomes a
//! header-only struct + pointer arithmetic; `UFBXI_HUGE_MAX_SCAN` and
//! `ator->huge_size` are two different mechanisms — both kept.
// A full `c-abi` + `dev` build requires every ported item to be reachable;
// reduced feature sets legitimately leave gated helpers unused.
#![cfg_attr(not(all(feature = "c-abi", feature = "dev")), allow(dead_code))]
use crate::native::view::view_fields;
use core::ffi::c_void;
use core::mem::size_of;

use crate::native::allocator::{
    align_to_mask, alloc_size, does_overflow, free_size, size_align_mask, Allocator, AllocatorView,
    BUF_CHUNK_IMP_MAGIC, ZERO_SIZE_BUFFER,
};
#[cfg(feature = "regression")]
use crate::native::error::ufbxi_check_return_err_msg;
use crate::native::platform::{ufbx_assert, ufbxi_regression_assert};
use crate::native::view::{view_read, view_write, Run, View};

// ufbx.c:57 `#define UFBXI_HUGE_MAX_SCAN 16` (no UFBX_REGRESSION override)
pub(crate) const HUGE_MAX_SCAN: usize = 16;

// ufbx.c:3831-3834 `ufbxi_buf_padding`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct BufPadding {
    pub original_pos: usize, // < Original position before aligning
    pub prev_padding: usize, // < Starting offset of the previous `ufbxi_buf_padding`
}

// ufbx.c:3836-3854 `ufbxi_buf_chunk`
// C ends with a flexible array member `char data[];` — the Rust struct holds
// the header only; `data` is reached by pointer arithmetic from the header end
// (`chunk_data()` below). `size_of::<BufChunk>()` == C header size, pinned by
// the const asserts after the struct.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct BufChunk {
    // Linked list of nodes
    pub root: *mut BufChunk,
    pub prev: *mut BufChunk,
    pub next: *mut BufChunk,

    // C: union { size_t magic; void *align_0; } (ufbx.c:3843-3846) — the
    // `align_0` member is an alignment device ("Align to 4x pointer size
    // (16/32 bytes)"); `size_t` and `void*` coincide in size/alignment on all
    // supported targets, so a plain `usize` field maps the union.
    pub magic: usize, // < Magic for debugging

    pub size: usize,       // < Size of the chunk `data`, excluding this header
    pub pushed_pos: usize, // < Size of valid data when pushed to the list
    pub next_size: usize,  // < Next geometrically growing chunk size to allocate
    pub padding_pos: usize, // < One past the offset of the most recent `ufbxi_buf_padding`
                           // char data[]; // < Must be aligned to 8 bytes
}

// C header size: 3 pointers + union(size_t/void*) + 4 size_t = 8 words.
const _: () = assert!(size_of::<BufChunk>() == 8 * size_of::<usize>());
// ufbx.c:3856 `ufbx_static_assert(buf_chunk_align, offsetof(ufbxi_buf_chunk, data) % 8 == 0);`
// `data` begins at `size_of::<BufChunk>()` in the Rust mapping.
const _: () = assert!(size_of::<BufChunk>() % 8 == 0);
// The padding record written by `ufbxi_push_size` occupies a hardcoded 16
// bytes (ufbx.c:4064-4066); the struct must fit in it.
const _: () = assert!(size_of::<BufPadding>() <= 16);

// ufbx.c:3853 `char data[]` — flexible-array-member accessor.
// Stays `unsafe fn`: it never dereferences `chunk`, but `.add()` still
// carries the same-allocation/in-bounds invariant on `chunk` that a
// dereference would (offsetting a dangling/undersized pointer is UB even
// without reading through it) — not sound to expose as a safe fn.
#[inline(always)]
pub(crate) unsafe fn chunk_data(chunk: *mut BufChunk) -> *mut u8 {
    // SAFETY: this fn's contract is that `chunk` addresses a live `BufChunk`
    // whose backing allocation is `sizeof(BufChunk) + size` bytes; offsetting by
    // the header size lands at the start of the flexible `data` array (one past
    // the header, in the same allocation — the very start of `data`).
    unsafe { (chunk as *mut u8).add(size_of::<BufChunk>()) }
}

// -- Chunk views and the chunk-list walker (port-local)
//
// Every C loop over a chunk chain is `for (c = head; c; c = c->next)` (or
// `->prev`) whose body reads/writes header fields and may retire or free the
// chunk it holds. `ChunkIter` is that loop shape with ONE vouch at
// construction: it reads the link BEFORE yielding, so a body freeing the chunk
// it was handed is fine, and bodies work through `View<BufChunk>` accessors
// (freeing takes the raw pointer back out with `get()`). Magic asserts stay in
// the bodies exactly where C has them.

view_fields! {
    BufChunk {
        root set_root: *mut BufChunk,
        prev set_prev: *mut BufChunk,
        next set_next: *mut BufChunk,
        magic set_magic: usize,
        size set_size: usize,
        pushed_pos set_pushed_pos: usize,
        next_size set_next_size: usize,
        padding_pos set_padding_pos: usize,
    }
}

/// A live chunk of a buffer's list: the header as a view for field access
/// (deref), plus the ORIGINAL pointer for everything that reaches past the
/// header. A `View<BufChunk>` covers `size_of::<BufChunk>()` bytes only — the
/// flexible `data` array and the allocation as a whole are outside its
/// provenance, so freeing the chunk or addressing its payload must go through
/// `ptr()` / `data()`, never through a pointer derived from the view.
///
/// The links (`next_ref()` and friends) are followed without `unsafe`: every
/// chunk pointer stored in a `Buf` or in a chunk header is null or addresses a
/// live chunk. This module is the only writer of those fields and unlinks a
/// chunk before it frees it (`free_chunk` states that obligation).
#[derive(Clone, Copy)]
pub(crate) struct ChunkRef<'a> {
    ptr: *mut BufChunk,
    view: &'a View<BufChunk>,
}

impl<'a> ChunkRef<'a> {
    /// # Safety
    /// `ptr` is null or carries whole-allocation provenance over a live chunk
    /// (`size_of::<BufChunk>() + size` bytes) that stays live while the result is
    /// used.
    #[inline(always)]
    unsafe fn from_ptr(ptr: *mut BufChunk) -> Option<Self> {
        // SAFETY: the fn contract.
        (!ptr.is_null()).then(|| ChunkRef {
            ptr,
            view: unsafe { View::<BufChunk>::from_ptr(ptr) },
        })
    }
    /// The chunk pointer with whole-allocation provenance (for `free_chunk`,
    /// relinking, and as the `Buf`'s stored chunk pointer).
    #[inline(always)]
    pub(crate) fn ptr(self) -> *mut BufChunk {
        self.ptr
    }
    /// Start of the chunk's flexible `data` array.
    #[inline(always)]
    pub(crate) fn data(self) -> *mut u8 {
        // SAFETY: the chunk is live, so its backing allocation is
        // `sizeof(BufChunk) + size` bytes — `chunk_data`'s contract.
        unsafe { chunk_data(self.ptr) }
    }
    #[inline(always)]
    fn root_ref(self) -> Option<Self> {
        // SAFETY: a stored chunk link, see the type docs.
        unsafe { Self::from_ptr(self.view.root()) }
    }
    #[inline(always)]
    fn next_ref(self) -> Option<Self> {
        // SAFETY: a stored chunk link, see the type docs.
        unsafe { Self::from_ptr(self.view.next()) }
    }
    #[inline(always)]
    fn prev_ref(self) -> Option<Self> {
        // SAFETY: a stored chunk link, see the type docs.
        unsafe { Self::from_ptr(self.view.prev()) }
    }
}

/// The pointer to store for an optional chunk.
#[inline(always)]
fn opt_chunk_ptr(chunk: Option<ChunkRef<'_>>) -> *mut BufChunk {
    chunk.map_or(core::ptr::null_mut(), ChunkRef::ptr)
}

impl<'a> core::ops::Deref for ChunkRef<'a> {
    type Target = View<BufChunk>;
    #[inline(always)]
    fn deref(&self) -> &View<BufChunk> {
        self.view
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ChunkDir {
    Next,
    Prev,
}

/// Walks a chunk chain from `head` following `->next` / `->prev`, yielding
/// [`ChunkRef`]s. The link is read before the yield, so the body may free the
/// chunk it receives; `cursor()` exposes the chunk the next call would yield
/// for the bounded scans that continue past it.
///
/// Reading the link before the yield also means a corrupted chunk has its
/// link read before the body's `magic` assert fires (C's two scan loops
/// assert first); the tripwire is weaker only on already-invalid memory.
pub(crate) struct ChunkIter<'a> {
    cur: Option<ChunkRef<'a>>,
    dir: ChunkDir,
}

impl<'a> ChunkIter<'a> {
    #[inline]
    pub(crate) fn forward(head: Option<ChunkRef<'a>>) -> Self {
        Self {
            cur: head,
            dir: ChunkDir::Next,
        }
    }
    #[inline]
    pub(crate) fn backward(head: Option<ChunkRef<'a>>) -> Self {
        Self {
            cur: head,
            dir: ChunkDir::Prev,
        }
    }
    /// The chunk `next()` would yield (`None` once the chain is exhausted).
    #[inline]
    pub(crate) fn cursor(&self) -> Option<ChunkRef<'a>> {
        self.cur
    }
}

impl<'a> Iterator for ChunkIter<'a> {
    type Item = ChunkRef<'a>;

    #[inline]
    fn next(&mut self) -> Option<ChunkRef<'a>> {
        let cur = self.cur?;
        self.cur = match self.dir {
            ChunkDir::Next => cur.next_ref(),
            ChunkDir::Prev => cur.prev_ref(),
        };
        Some(cur)
    }
}

// The one place a chunk is retired and returned to its allocator.
// C at every site: `ufbx_assert(chunk->magic == MAGIC); chunk->magic = 0;
// ufbxi_free_size(ator, 1, chunk, sizeof(ufbxi_buf_chunk) + chunk->size);`.
//
// The `&AllocatorView` param discharges the allocator's liveness and
// write-provenance; the chunk side stays a declared obligation, `ChunkRef`
// being unable to express "allocated from THIS allocator" or "not already
// freed".
//
// # Safety
// `chunk` is a live chunk allocated from `ator`. No copy of the `ChunkRef` is
// used afterwards, and the caller unlinks the chunk (from its neighbours and
// from the `Buf`) before anything follows those links again.
#[inline]
unsafe fn free_chunk(ator: &AllocatorView, chunk: ChunkRef<'_>) {
    ufbx_assert!(chunk.magic() == BUF_CHUNK_IMP_MAGIC as usize);
    chunk.set_magic(0);
    // SAFETY: the fn contract above — a live chunk of exactly that allocation,
    // reached through its whole-allocation pointer.
    unsafe {
        free_size(
            ator,
            1,
            chunk.ptr() as *mut c_void,
            size_of::<BufChunk>() + chunk.size(),
        );
    }
}

// ufbx.c:3858-3875 `ufbxi_buf`
// NOT `Copy`/`Clone`: a `Buf` owns its chunk lists (freed via `free_all_chunks`
// / `buf_free`), so a by-value copy aliases ownership — a latent double-free.
// C copies the struct freely; the ported sites that genuinely move one
// (ownership transfer into a `Refcount`, `release_ref` stack copies) use
// explicit `ptr::read`. See PORTING.md "Copy vs non-Copy structs".
#[repr(C)]
pub(crate) struct Buf {
    pub ator: *mut Allocator,

    // Current chunks for normal and huge allocations.
    // Ordered buffers (`!ufbxi_buf.unordered`) never use `chunks[1]`
    pub chunks: [*mut BufChunk; 2],

    // Inline state for non-huge chunks
    pub pos: usize,  // < Next offset to allocate from
    pub size: usize, // < Size of the current chunk ie. `chunks[0]->size` (or 0 if `chunks[0] == NULL`)

    pub num_items: usize, // < Number of individual items pushed to the buffer

    pub pushed_size: usize, // < Cumulative size of pushed chunks, not tracked across pops

    pub unordered: bool, // < Does not support popping from the buffer
    pub clearable: bool, // < Supports clearing the whole buffer even if `unordered`
}

// Typed interior-mutable VIEW over a `Buf` field, reinterpreted in place. `Buf` is
// large + Copy, and its subfields are written, so a value getter is wrong (would
// copy 88 bytes and drop write-backs). Getters + setters for the accessed subfields.
pub(crate) type BufView = crate::native::view::View<Buf>;

// Safe typed push family (mirrors `MapView::grow/find/insert`). The safety
// argument, written once for every method below:
//
// - `self.get()` yields a write-provenance `*mut Buf` (view invariant: a
//   `BufView` is minted only over a live, initialized `Buf` embedded in
//   context/arena-owned memory).
// - `(*b).ator` is the buf's stored allocator back-pointer into the same
//   context (construction invariant — the same standing as `Map`'s stored
//   `ator` in `MapView`'s methods).
// - The push/pop imps write only the buf header and chunk memory they
//   allocate/own; they dereference no caller pointers except where a method
//   takes `&T`/`&[T]`, which carries the validity in the type.
//
// Allocation failure returns null — the caller's `ufbxi_check` pattern is
// unchanged. The returned region is uninitialized (`push`), zeroed
// (`push_zero`), or copied-from-src; DEREFERENCING the returned pointer is the
// caller's obligation, under its own narrow `unsafe`.
impl BufView {
    #[inline(always)]
    #[must_use]
    pub(crate) fn push<T>(&self, n: usize) -> *mut T {
        push::<T>(self, n)
    }
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_fast<T>(&self, n: usize) -> *mut T {
        push_fast::<T>(self, n)
    }
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_zero<T>(&self, n: usize) -> *mut T {
        push_zero::<T>(self, n)
    }
    // Copy-in from a borrow. Raw-pointer sources (arena runs reached by
    // pointer arithmetic) stay on the free `unsafe fn push_copy` —
    // pointer-carrying-param rule.
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_copy_ref<T>(&self, src: &T) -> *mut T {
        unsafe { push_copy::<T>(self, 1, src) }
    }
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_copy_slice<T>(&self, src: &[T]) -> *mut T {
        unsafe { push_copy::<T>(self, src.len(), src.as_ptr()) }
    }
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_copy_fast_ref<T>(&self, src: &T) -> *mut T {
        unsafe { push_copy_fast::<T>(self, 1, src) }
    }
    /// Copy-in from a RAW source run (arena pointers reached by pointer
    /// arithmetic, where no borrow exists to carry validity) — the buf-side
    /// vouch lives in the view like the rest of the family; only the
    /// source-run validity stays on the caller.
    ///
    /// # Safety
    /// `src` must be readable for `n` `T`s, and the run must not overlap the
    /// chunk memory the push writes.
    #[inline(always)]
    #[must_use]
    pub(crate) unsafe fn push_copy_raw<T>(&self, n: usize, src: *const T) -> *mut T {
        // SAFETY: buf side per the view invariant (family comment above); the
        // source run is the caller's vouch (fn contract).
        unsafe { push_copy::<T>(self, n, src) }
    }
    // Two-buf transfer: pop `n` items off the top of `src` and push them onto
    // `self`. The bufs must be distinct (C call sites always pair
    // result ← tmp_stack); same-buf transfer would interleave header updates.
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_pop<T>(&self, src: &BufView, n: usize) -> *mut T {
        debug_assert!(!core::ptr::eq(self, src));
        push_pop::<T>(self, src, n)
    }
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_peek<T>(&self, src: &BufView, n: usize) -> *mut T {
        debug_assert!(!core::ptr::eq(self, src));
        push_peek::<T>(self, src, n)
    }

    /// [`Self::push`] as a bounded run; `None` if the allocation failed. The slots
    /// are uninitialized until written.
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_run<T>(&self, n: usize) -> Option<Run<'_, T>> {
        let data = self.push::<T>(n);
        // SAFETY: a non-null result is `n` contiguous, writable, arena-stable
        // slots.
        (!data.is_null()).then(|| unsafe { Run::from_raw_parts(data, n) })
    }

    /// C: `ufbxi_push_fast(buf, T, n)` + null check, as a bounded [`Run`].
    #[cfg_attr(not(feature = "obj"), allow(dead_code))]
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_fast_run<T>(&self, n: usize) -> Option<Run<'_, T>> {
        let data = self.push_fast::<T>(n);
        // SAFETY: a non-null result is `n` contiguous, writable, arena-stable slots.
        (!data.is_null()).then(|| unsafe { Run::from_raw_parts(data, n) })
    }

    /// [`Self::push_zero`] as a bounded run; `None` if the allocation failed.
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_zero_run<T>(&self, n: usize) -> Option<Run<'_, T>> {
        let data = self.push_zero::<T>(n);
        // SAFETY: a non-null result is `n` contiguous, writable, arena-stable
        // slots.
        (!data.is_null()).then(|| unsafe { Run::from_raw_parts(data, n) })
    }

    /// [`Self::push_pop`] as a bounded run; `None` if the allocation failed.
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_pop_run<T>(&self, src: &BufView, n: usize) -> Option<Run<'_, T>> {
        let data = self.push_pop::<T>(src, n);
        // SAFETY: a non-null result is `n` contiguous, writable, arena-stable
        // slots.
        (!data.is_null()).then(|| unsafe { Run::from_raw_parts(data, n) })
    }

    /// [`Self::push_peek`] as a bounded run; `None` if the allocation failed.
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_peek_run<T>(&self, src: &BufView, n: usize) -> Option<Run<'_, T>> {
        let data = self.push_peek::<T>(src, n);
        // SAFETY: a non-null result is `n` contiguous, writable, arena-stable
        // slots.
        (!data.is_null()).then(|| unsafe { Run::from_raw_parts(data, n) })
    }

    /// C: `ufbxi_push_copy(buf, T, n, data)` from a bounded run; `None` if the
    /// allocation failed.
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_copy_run<T, M: crate::native::view::Mode>(
        &self,
        src: Run<'_, T, M>,
    ) -> Option<Run<'_, T>> {
        // SAFETY: the run is `len` readable slots, and the push writes a separate
        // fresh allocation.
        let data = unsafe { self.push_copy_raw::<T>(src.len(), src.as_ptr()) };
        // SAFETY: a non-null result is that many contiguous, writable,
        // arena-stable slots.
        (!data.is_null()).then(|| unsafe { Run::from_raw_parts(data, src.len()) })
    }

    /// C: `ufbxi_pop(buf, T, n, NULL)`. The stack depth is asserted by
    /// [`pop_size`].
    #[inline(always)]
    pub(crate) fn pop_discard<T>(&self, n: usize) {
        // SAFETY: a null destination discards the items.
        unsafe { pop::<T>(self, n, core::ptr::null_mut()) }
    }

    /// C: `ufbxi_pop(b, T, 1, &value)` into a caller local: the popped value itself.
    #[inline(always)]
    #[must_use]
    pub(crate) fn pop_one<T: Copy>(&self) -> T {
        let mut value = core::mem::MaybeUninit::<T>::uninit();
        // SAFETY: `value` is one writable `T` slot, which the one-item pop fills
        // from the buffer's top item (the same typed-stack convention as `pop_run`).
        unsafe {
            pop::<T>(self, 1, value.as_mut_ptr());
            value.assume_init()
        }
    }

    /// C: `ufbxi_pop(buf, T, n, dst)` with `n == dst.len()`. The stack depth is
    /// asserted by [`pop_size`].
    #[inline(always)]
    pub(crate) fn pop_run<T>(&self, dst: Run<'_, T>) {
        // SAFETY: the run is `dst.len()` contiguous writable slots.
        unsafe { pop::<T>(self, dst.len(), dst.as_mut_ptr()) }
    }

    /// C: `ufbxi_push(buf, T, 1)`; `None` if the allocation failed. The value is
    /// uninitialized until its fields are written.
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_one<T>(&self) -> Option<&View<T>> {
        self.push_run::<T>(1).map(|run| run.at(0))
    }

    /// C: `ufbxi_push_fast(buf, T, 1)`; `None` if the allocation failed. As for
    /// [`Self::push_one`].
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_fast_one<T>(&self) -> Option<&View<T>> {
        let data = self.push_fast::<T>(1);
        // SAFETY: a non-null result is one fresh, writable arena slot.
        (!data.is_null()).then(|| unsafe { View::<T>::from_ptr(data) })
    }

    /// C: `ufbxi_pop_size(buf, size, n, NULL, false)`
    #[inline(always)]
    pub(crate) fn pop_size_discard(&self, size: usize, n: usize) {
        // SAFETY: a null destination drops the items; `pop_size` asserts the depth.
        unsafe { pop_size(self, size, n, core::ptr::null_mut(), false) }
    }

    /// C: `ufbxi_push_zero(buf, T, 1)`; `None` if the allocation failed.
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_zero_one<T>(&self) -> Option<&View<T>> {
        self.push_zero_run::<T>(1).map(|run| run.at(0))
    }

    /// C: `ufbxi_push_copy(buf, char, str.length + 1, str.data)`: the string copied to this
    /// buffer with its NUL. Published under the same trust as `ListView::set_run`: the
    /// string must not outlive the buffer.
    #[inline(always)]
    #[must_use]
    pub(crate) fn push_copy_string<M: crate::native::view::Mode>(
        &self,
        str_: &View<crate::prelude::String, M>,
    ) -> Option<crate::prelude::String> {
        let length = str_.length();
        let copy = self.push_run::<u8>(length + 1)?;
        copy.subrun(0, length).copy_from_slice(str_.bytes());
        copy.write_at(length, b'\0');
        // SAFETY: the `length` bytes just copied from a valid string.
        Some(unsafe { crate::prelude::String::new_c(copy.as_ptr(), length) })
    }
}

impl BufView {
    /// Publish the allocator back-pointer used by all allocating and teardown
    /// operations on this buffer.
    ///
    /// # Safety
    ///
    /// Normally `ator` must be non-null, retain write-capable provenance, and
    /// address a live, unmoved `Allocator` for every later buffer operation
    /// that may dereference it. Every existing chunk must have been allocated
    /// by that allocator. Retargeting a populated buffer is only valid when
    /// ownership of those chunks and the corresponding allocator state are
    /// deliberately translated together.
    ///
    /// A null pointer is permitted only while the buffer owns no chunks and is
    /// restricted to paths that do not dereference the allocator, such as
    /// `buf_free()`/`buf_free_unused()` on an empty buffer. In particular,
    /// `buf_clear()` requires a live allocator even for an empty buffer.
    #[inline(always)]
    pub(crate) unsafe fn set_ator(&self, ator: *mut Allocator) {
        view_write!(self, ator, ator)
    }
    /// The stored allocator back-pointer as a view.
    ///
    /// `set_ator`'s contract keeps a non-null `ator` live, unmoved and
    /// write-capable; null, allowed for a buffer that never allocates, is a
    /// panic here where C would dereference it.
    #[inline(always)]
    pub(crate) fn ator_view(&self) -> &AllocatorView {
        let ator: *mut Allocator = view_read!(self, ator);
        ufbx_assert!(!ator.is_null());
        // SAFETY: non-null (checked), so `set_ator`'s contract vouches for it.
        unsafe { AllocatorView::from_ptr(ator) }
    }
    /// C: `b->chunks[list_ix]`, `None` for `NULL`.
    #[inline(always)]
    fn chunk(&self, list_ix: usize) -> Option<ChunkRef<'_>> {
        let chunk = view_read!(self, chunks)[list_ix];
        // SAFETY: a stored chunk link, see `ChunkRef`.
        unsafe { ChunkRef::from_ptr(chunk) }
    }
    #[inline(always)]
    fn set_chunk(&self, list_ix: usize, chunk: Option<ChunkRef<'_>>) {
        let mut chunks = view_read!(self, chunks);
        chunks[list_ix] = opt_chunk_ptr(chunk);
        view_write!(self, chunks, chunks)
    }
    /// C: `b->chunks[0]->data + pos`.
    ///
    /// Computed with wrapping arithmetic, so it is defined without a chunk too
    /// (see `push_size_fast`); in bounds whenever `pos <= b->size`.
    #[inline(always)]
    fn data_at(&self, pos: usize) -> *mut u8 {
        (view_read!(self, chunks)[0] as *mut u8)
            .wrapping_add(size_of::<BufChunk>())
            .wrapping_add(pos)
    }
    #[inline(always)]
    fn set_pos(&self, pos: usize) {
        view_write!(self, pos, pos)
    }
    #[inline(always)]
    fn size(&self) -> usize {
        view_read!(self, size)
    }
    #[inline(always)]
    fn set_size(&self, size: usize) {
        view_write!(self, size, size)
    }
    #[inline(always)]
    fn set_num_items(&self, num_items: usize) {
        view_write!(self, num_items, num_items)
    }
    #[inline(always)]
    fn set_pushed_size(&self, pushed_size: usize) {
        view_write!(self, pushed_size, pushed_size)
    }
    #[inline(always)]
    fn unordered(&self) -> bool {
        view_read!(self, unordered)
    }
    #[inline(always)]
    fn clearable(&self) -> bool {
        view_read!(self, clearable)
    }
    #[inline(always)]
    pub(crate) fn num_items(&self) -> usize {
        view_read!(self, num_items)
    }
    #[inline(always)]
    pub(crate) fn pos(&self) -> usize {
        view_read!(self, pos)
    }
    #[inline(always)]
    pub(crate) fn pushed_size(&self) -> usize {
        view_read!(self, pushed_size)
    }
    #[inline(always)]
    pub(crate) fn set_unordered(&self, unordered: bool) {
        view_write!(self, unordered, unordered)
    }
    #[inline(always)]
    pub(crate) fn set_clearable(&self, clearable: bool) {
        view_write!(self, clearable, clearable)
    }
}

// ufbx.c:3877-3881 `ufbxi_buf_state`
// C-parity: `ufbxi_buf_state` has no users in ufbx.c either (C does not warn on
// an unreferenced typedef); kept so the `ufbxi_buf` type family is complete.
#[allow(dead_code)]
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct BufState {
    pub chunk: *mut BufChunk,
    pub pos: usize,
    pub num_items: usize,
}

// ufbx.c:3883-4025 `ufbxi_push_size_new_block`
//
// Safe fn: the buf handle carries its own liveness and write-provenance in the
// type (the `BufView` mint invariant), and the chunk this allocates is reached
// through the buf's stored allocator back-pointer — the same standing the
// `BufView` push family relies on. The returned block is uninitialized memory
// handed back as a raw pointer; DEREFERENCING it is the caller's obligation,
// under its own narrow `unsafe`. The raw field and chunk ops below carry their
// own per-leaf vouches.
#[inline(never)]
pub(crate) fn push_size_new_block(view: &BufView, size: usize) -> *mut c_void {
    let b: &BufView = view;
    let huge = size >= b.ator_view().huge_size();

    // Use the second chunk "list" for huge unordered chunks.
    // The state of these chunks is not tracked by `ufbxi_buf.pos/size`.
    let list_ix: u32 = (b.unordered() as u32) & (huge as u32);

    let mut chunk = b.chunk(list_ix as usize);
    if let Some(head) = chunk {
        if list_ix == 0 {
            // Store the final position for the retired chunk and scan free
            // chunks in case we find one the allocation fits in.
            b.set_pushed_size(b.pushed_size() + b.pos());
            head.set_pushed_pos(b.pos());
            for c in ChunkIter::forward(head.next_ref()) {
                ufbx_assert!(c.magic() == BUF_CHUNK_IMP_MAGIC as usize);
                chunk = Some(c);
                ufbx_assert!(b.unordered() || c.pushed_pos() == 0);
                c.set_pushed_pos(0);
                if size <= c.size() {
                    b.set_chunk(0, chunk);
                    // C-parity: C truncates through `(uint32_t)size` here (ufbx.c:3906).
                    b.set_pos(size as u32 as usize);
                    b.set_size(c.size());
                    return c.data() as *mut c_void;
                }
            }
        } else if b.clearable() {
            // Keep track of the `UFBXI_HUGE_MAX_SCAN` largest chunks and
            // retain them. Overflowing chunks are freed in `ufbxi_buf_clear()`
            let align_mask = size_align_mask(size);

            let mut best_chunk: Option<ChunkRef<'_>> = None;
            let mut best_space = usize::MAX;

            // Clearable huge chunks are sorted by descending size. Check the first N
            // chunks for reuse and find the place a new block should be inserted if
            // no suitable space is found. Chunk ordering in the tail doesn't matter
            // as those chunks are never reused.
            // Unreachable chunks in the tail are freed in `ufbxi_buf_clear()`.
            let mut i = 0usize;
            let mut chunks = ChunkIter::forward(chunk);
            // C: `for (; next && i < UFBXI_HUGE_MAX_SCAN; i++)`
            while i < HUGE_MAX_SCAN {
                let Some(c) = chunks.next() else {
                    break;
                };
                ufbx_assert!(c.magic() == BUF_CHUNK_IMP_MAGIC as usize);
                if c.size() < size {
                    break;
                }
                chunk = Some(c);

                // Try to reuse chunks using a best-fit strategy.
                let pos = align_to_mask(c.pushed_pos(), align_mask);
                // C-parity: unsigned wrap when `pos > chunk->size` (over-aligned
                // position past the chunk end) would yield a huge `space`, making
                // the `size <= space` check below PASS — identical to C
                // (ufbx.c:3933-3934). Unreachable in practice: chunk sizes are
                // 16-aligned and `align_mask <= 15`, so `pos <= chunk->size`
                // always. Do not replace this with `checked_sub`: that would
                // diverge from C.
                let space = c.size().wrapping_sub(pos);
                if size <= space {
                    if space < best_space {
                        best_chunk = chunk;
                        best_space = space;
                    }
                }

                i += 1;
            }

            // Early return if we found a slot.
            if let Some(best_chunk) = best_chunk {
                let pos = align_to_mask(best_chunk.pushed_pos(), align_mask);
                best_chunk.set_pushed_pos(pos + size);
                b.set_pushed_size(b.pushed_size() + size);
                // SAFETY: the best-fit check (`size <= space`) keeps `pos + size`
                // within the chunk's data.
                return unsafe { best_chunk.data().add(pos) } as *mut c_void;
            }
        }
    }

    // Allocate a new chunk, grow `next_size` geometrically but don't double
    // the current or previous user sizes if they are larger.
    let mut chunk_size: usize;
    let mut next_size: usize;

    // If `size` is larger than `huge_size` don't grow `next_size` geometrically,
    // but use a dedicated allocation.
    if huge {
        next_size = if let Some(chunk) = chunk {
            chunk.next_size()
        } else {
            4096
        };
        if next_size > b.ator_view().chunk_max() {
            next_size = b.ator_view().chunk_max();
        }
        chunk_size = size;
    } else {
        next_size = if let Some(chunk) = chunk {
            chunk.next_size().wrapping_mul(2)
        } else {
            4096
        };
        if next_size > b.ator_view().chunk_max() {
            next_size = b.ator_view().chunk_max();
        }
        // C-parity: unsigned wrap if `next_size < sizeof(ufbxi_buf_chunk)`
        // (tiny user-provided `max_chunk_size`); the `< size` fix-up below and
        // the overflow checks in `ufbxi_alloc_size` behave as in C.
        chunk_size = next_size.wrapping_sub(size_of::<BufChunk>());
        if chunk_size < size {
            chunk_size = size;
        }
    }

    // Align chunk sizes to 16 bytes
    chunk_size = align_to_mask(chunk_size, 0xf);

    let ator = b.ator_view();
    let new_chunk =
        alloc_size(ator, 1, size_of::<BufChunk>().wrapping_add(chunk_size)) as *mut BufChunk;
    // SAFETY: a fresh allocation with room for the header, null on failure. The
    // header fields are written before they are read.
    let Some(new_chunk) = (unsafe { ChunkRef::from_ptr(new_chunk) }) else {
        return core::ptr::null_mut();
    };

    new_chunk.set_prev(opt_chunk_ptr(chunk));
    new_chunk.set_size(chunk_size);
    new_chunk.set_next_size(next_size);
    new_chunk.set_magic(BUF_CHUNK_IMP_MAGIC as usize);
    new_chunk.set_padding_pos(0);
    new_chunk.set_pushed_pos(0);

    // Link the chunk to the list and set it as the active one
    if let Some(chunk) = chunk {
        let next = chunk.next_ref();
        if let Some(next) = next {
            next.set_prev(new_chunk.ptr());
        }
        new_chunk.set_next(opt_chunk_ptr(next));
        chunk.set_next(new_chunk.ptr());
        new_chunk.set_root(chunk.root());
    } else {
        new_chunk.set_next(core::ptr::null_mut());
        new_chunk.set_root(new_chunk.ptr());
    }

    if list_ix == 0 {
        b.set_chunk(0, Some(new_chunk));
        b.set_pos(size);
        b.set_size(chunk_size);
    } else {
        let root = b.chunk(1);
        b.set_pushed_size(b.pushed_size() + size);
        match root {
            None => b.set_chunk(1, Some(new_chunk)),
            Some(root) if root.size() < chunk_size => {
                // Swap root and self if necessary, we should have bailed out
                // in the search loop in the first iteration so `new_chunk` should
                // directly follow `root`.
                // HACK: This ends up with `chunks[1]` entries having inconsistent
                // `ufbxi_buf_chunk.root` pointers but other code only reads `chunks[1].root`
                // TODO: Move roots out of the chunks?
                ufbx_assert!(root.next() == new_chunk.ptr());
                ufbx_assert!(new_chunk.prev() == root.ptr());
                if let Some(next) = new_chunk.next_ref() {
                    next.set_prev(root.ptr());
                }
                root.set_next(new_chunk.next());
                new_chunk.set_next(root.ptr());
                new_chunk.set_prev(core::ptr::null_mut());
                new_chunk.set_root(new_chunk.ptr());
                b.set_chunk(1, Some(new_chunk));
            }
            Some(_) => {}
        }
        new_chunk.set_pushed_pos(size);
    }

    new_chunk.data() as *mut c_void
}

// ufbx.c:4027-4080 `ufbxi_push_size`
//
// Safe fn: the buf handle carries its own liveness and write-provenance in the
// type (the `BufView` mint invariant), and the allocator this reaches is the
// buf's stored back-pointer — the same standing `push_size_new_block` and the
// `BufView` push family rely on. The returned block is uninitialized memory
// handed back as a raw pointer; DEREFERENCING it is the caller's obligation,
// under its own narrow `unsafe`. The raw field ops below carry their own
// per-leaf vouches.
#[inline(never)]
pub(crate) fn push_size(view: &BufView, size: usize, n: usize) -> *mut c_void {
    let b: &BufView = view;
    // Always succeed with an empty non-NULL buffer for empty allocations
    ufbx_assert!(size > 0);
    if n == 0 {
        return ZERO_SIZE_BUFFER.as_ptr() as *mut c_void;
    }

    let total = size.wrapping_mul(n);
    if does_overflow(total, size, n) {
        return core::ptr::null_mut();
    }

    // Keep some slack to avoid overflows
    if total >= usize::MAX / 2 {
        return core::ptr::null_mut();
    }

    #[cfg(feature = "regression")]
    {
        let ator = b.ator_view();
        ufbxi_check_return_err_msg!(
            ator.error_view(),
            ator.num_allocs() < ator.max_allocs(),
            core::ptr::null_mut(),
            "Allocation limit exceeded",
            "ator->num_allocs < ator->max_allocs"
        );
        ator.set_num_allocs(ator.num_allocs() + 1);
    }

    // C-parity: size_t add wraps in C; keep wrapping semantics (checklist #2).
    b.set_num_items(b.num_items().wrapping_add(n));

    // Align to the natural alignment based on the size
    let align_mask = size_align_mask(size);
    let pos = align_to_mask(b.pos(), align_mask);

    if !b.unordered() && pos != b.pos() {
        // Alignment mismatch in an unordered block. Align to 16 bytes to guarantee
        // sufficient alignment for anything afterwards and mark the padding.
        // If we overflow the current block we don't need to care as the block
        // boundaries are not contiguous.
        // NOTE(ufbx-rs-native): the C comment says "unordered"; the guarded path
        // is the `!b->unordered` (ordered) one.
        let pos = align_to_mask(b.pos(), 0xf);
        // C-parity: `b->size - pos` (ufbx.c:4059) wraps if the 16-aligned
        // position passed the chunk end, yielding a huge value that would make
        // the `<=` check PASS — identical to C. Unreachable in practice: chunk
        // sizes are 16-aligned, so `pos <= b->size` always. Do not replace this
        // with a checked subtraction: that would diverge from C.
        if total < usize::MAX - 16 && total + 16 <= b.size().wrapping_sub(pos) {
            // `total > 0`, so `b.size() > pos` and there is an active chunk.
            let chunk = b.chunk(0).unwrap();
            // C reserves `16 + total` bytes at `pos`: the `ufbxi_buf_padding`
            // record first, then the block it returns.
            let padding = b.data_at(pos) as *mut BufPadding;
            // SAFETY: `pos + 16 + total <= b->size` by the check above, so the
            // record is inside the active chunk's data. It is `BufPadding`-sized
            // (const-asserted above) and 8-aligned.
            unsafe {
                padding.write(BufPadding {
                    original_pos: b.pos(),
                    prev_padding: chunk.padding_pos(),
                });
            }
            chunk.set_padding_pos(pos + 16 + 1);
            b.set_pos(pos + 16 + total);
            b.data_at(pos + 16) as *mut c_void
        } else {
            push_size_new_block(view, total)
        }
    } else {
        // Try to push to the current block. Allocate a new block
        // if the aligned size doesn't fit.
        // C-parity: `b->size - pos` (ufbx.c:4073) wraps when `pos > b->size`
        // (aligned past the chunk end), yielding a huge value that would make
        // the `<=` check PASS — identical to C. Unreachable in practice: chunk
        // sizes are 16-aligned and `align_mask <= 15`, so `pos <= b->size`
        // always. Do not replace this with a checked subtraction: that would
        // diverge from C.
        if total <= b.size().wrapping_sub(pos) {
            b.set_pos(pos + total);
            b.data_at(pos) as *mut c_void
        } else {
            push_size_new_block(view, total)
        }
    }
}

// ufbx.c:4082-4113 `ufbxi_push_size_fast`
//
// Safe fn: the buf handle carries its own liveness and write-provenance in the
// type (the `BufView` mint invariant), and the allocator this reaches is the
// buf's stored back-pointer — the same standing `push_size` and the `BufView`
// push family rely on. The returned block is uninitialized memory handed back
// as a raw pointer; DEREFERENCING it is the caller's obligation, under its own
// narrow `unsafe`. The raw field ops below carry their own per-leaf vouches.
//
// The `size > 0 && n > 0` domain (ufbx.c:4085-4086) is a CALLER contract that
// the signature cannot carry: C states it with `ufbxi_regression_assert`, so
// outside `UFBX_REGRESSION` a `size == 0` / `n == 0` call reaches
// `b->chunks[0]->data + pos` with `total == 0`, and on a buf that owns no chunk
// yet (`b.size == 0`, `chunks[0] == NULL`) that is C's own `NULL + 16`.
// `ufbxi_push_size` is the entry point that tolerates `n == 0` (ufbx.c:4030, it
// returns the shared zero-size buffer); the fast path deliberately does not.
// Since the safe signature admits those arguments, the fast-path return below
// forms its pointer with wrapping arithmetic instead of `chunk_data`'s
// in-bounds `add`: inside the domain the two are the same address, and outside
// it the Rust stays defined (and bit-identical to what C computes) rather than
// resting on an unenforced precondition. The result is still never
// dereferenced there — a zero-item push has no items to write.
#[inline(always)]
pub(crate) fn push_size_fast(view: &BufView, size: usize, n: usize) -> *mut c_void {
    let b: &BufView = view;
    // Always succeed with an empty non-NULL buffer for empty allocations
    ufbxi_regression_assert!(size > 0);
    ufbxi_regression_assert!(n > 0);

    let total = size.wrapping_mul(n);
    ufbxi_regression_assert!(!does_overflow(total, size, n));

    #[cfg(feature = "regression")]
    {
        let ator = b.ator_view();
        ufbxi_check_return_err_msg!(
            ator.error_view(),
            ator.num_allocs() < ator.max_allocs(),
            core::ptr::null_mut(),
            "Allocation limit exceeded",
            "ator->num_allocs < ator->max_allocs"
        );
        ator.set_num_allocs(ator.num_allocs() + 1);
    }

    // C-parity: size_t add wraps in C; keep wrapping semantics (checklist #2).
    b.set_num_items(b.num_items().wrapping_add(n));

    // Homogeneous arrays should always be aligned
    let pos = b.pos();
    ufbxi_regression_assert!((pos & size_align_mask(size)) == 0);

    // Try to push to the current block. Allocate a new block
    // if the aligned size doesn't fit.
    // C-parity: `b->size - pos` unsigned arithmetic as in `ufbxi_push_size`
    // (see the comment there: a wrap would make the `<=` check PASS, as in C;
    // unreachable since `pos <= b->size` always holds).
    if total <= b.size().wrapping_sub(pos) {
        b.set_pos(pos + total);
        b.data_at(pos) as *mut c_void
    } else {
        push_size_new_block(view, total)
    }
}

// ufbx.c:4115-4120 `ufbxi_push_size_zero`
//
// Safe fn: the buf handle carries its own liveness and write-provenance in the
// type (the `BufView` mint invariant), and the region zeroed below is the one
// `push_size` just returned — its size is `size * n` by that call's own
// contract, not something the caller promises. The returned block is handed
// back as a raw pointer; DEREFERENCING it is the caller's obligation, under its
// own narrow `unsafe`.
#[inline(never)]
pub(crate) fn push_size_zero(view: &BufView, size: usize, n: usize) -> *mut c_void {
    let ptr = push_size(view, size, n);
    if !ptr.is_null() {
        // SAFETY: on a non-null return `push_size` handed back a region of at
        // least `size * n` writable bytes (its allocation size); zeroing it.
        unsafe { core::ptr::write_bytes(ptr as *mut u8, 0, size.wrapping_mul(n)) };
    }
    ptr
}

// ufbx.c:4122-4132 `ufbxi_push_size_copy`
//
// # Safety
//
// `data` is a run (`*const c_void` + the `size * n` byte count): when `n != 0`
// it must address `size * n` readable, initialized bytes that do not overlap
// the freshly pushed block. That length is a caller promise the signature
// cannot carry, so the fn stays `unsafe`. The buf handle itself is typed.
#[inline(never)]
#[must_use]
pub(crate) unsafe fn push_size_copy(
    view: &BufView,
    size: usize,
    n: usize,
    data: *const c_void,
) -> *mut c_void {
    // Always succeed with an empty non-NULL buffer for empty allocations, even if `data == NULL`
    ufbx_assert!(size > 0);
    if n == 0 {
        return ZERO_SIZE_BUFFER.as_ptr() as *mut c_void;
    }

    ufbx_assert!(!data.is_null());
    let ptr = push_size(view, size, n);
    if !ptr.is_null() {
        // SAFETY: on a non-null return `push_size` handed back a fresh region of
        // `size * n` writable bytes, and `data` is the caller's readable source
        // of the same `size * n` bytes (non-null, asserted above; C:
        // `memcpy(ptr, data, size*n)`); the two regions are distinct.
        unsafe {
            core::ptr::copy_nonoverlapping(data as *const u8, ptr as *mut u8, size.wrapping_mul(n))
        };
    }
    ptr
}

// ufbx.c:4134-4144 `ufbxi_push_size_copy_fast`
//
// # Safety
//
// `data` is a run (`*const c_void` + the `size * n` byte count): when `n != 0`
// it must address `size * n` readable, initialized bytes that do not overlap
// the freshly pushed block. That length is a caller promise the signature
// cannot carry, so the fn stays `unsafe`. The buf handle itself is typed.
#[inline(always)]
#[must_use]
pub(crate) unsafe fn push_size_copy_fast(
    view: &BufView,
    size: usize,
    n: usize,
    data: *const c_void,
) -> *mut c_void {
    // Always succeed with an empty non-NULL buffer for empty allocations, even if `data == NULL`
    ufbx_assert!(size > 0);
    if n == 0 {
        return ZERO_SIZE_BUFFER.as_ptr() as *mut c_void;
    }

    ufbx_assert!(!data.is_null());
    let ptr = push_size_fast(view, size, n);
    if !ptr.is_null() {
        // SAFETY: on a non-null return `push_size_fast` handed back a fresh
        // region of `size * n` writable bytes, and `data` is the caller's
        // readable source of the same `size * n` bytes (non-null, asserted
        // above; C: `memcpy(ptr, data, size*n)`); the two regions are distinct.
        unsafe {
            core::ptr::copy_nonoverlapping(data as *const u8, ptr as *mut u8, size.wrapping_mul(n))
        };
    }
    ptr
}

// ufbx.c:4146-4179 `ufbxi_buf_free_unused`
//
// Idempotent teardown like `buf_free`/`buf_clear`, hence a safe fn: the C nulls
// what it frees — the retired `->next` tail is unlinked from the active chunk,
// and each rewound chunk is dropped from `b->chunks[0]` — so a second call
// finds either a null chunk head or an active chunk with no `->next` and a
// non-zero `pos`, and does nothing. Dangling of pointers or views the push
// family handed out of the freed chunks is NOT this fn's obligation: every raw
// deref sits under its own `SAFETY:` vouch, and every view minted out of the
// buffer promised liveness for its own lifetime only (the `View::from_ptr`
// contract) — exactly as `drop(Box)` is a safe call in Rust while a raw pointer
// into the box may still exist. The raw field and chunk ops below carry their
// own per-leaf vouches.
#[inline(never)]
pub(crate) fn buf_free_unused(view: &BufView) {
    let b: &BufView = view;
    ufbx_assert!(!b.unordered());

    let Some(chunk) = b.chunk(0) else {
        return;
    };

    let ator = b.ator_view();

    for c in ChunkIter::forward(chunk.next_ref()) {
        // SAFETY: a chunk of `b`, allocated from `b->ator`, freed on its own
        // iteration only and unlinked just below.
        unsafe { free_chunk(ator, c) };
    }
    chunk.set_next(core::ptr::null_mut());

    // C: `while (b->pos == 0 && chunk)` — the link is read before the free.
    let mut chunks = ChunkIter::backward(Some(chunk));
    while b.pos() == 0 {
        let Some(c) = chunks.next() else {
            break;
        };
        let prev = c.prev_ref();
        // SAFETY: as above; `chunks[0]` and `prev->next` are rewound below.
        unsafe { free_chunk(ator, c) };
        b.set_chunk(0, prev);
        if let Some(prev) = prev {
            prev.set_next(core::ptr::null_mut());
            b.set_pos(prev.pushed_pos());
            b.set_size(prev.size());
        } else {
            b.set_pos(0);
            b.set_size(0);
        }
    }
}

// Rust-port helper for the two loops of `pop_size`: the chunk to pop whole and
// its predecessor. More bytes are needed than the buf's position holds, so both
// must exist (C dereferences them unchecked).
#[inline(always)]
fn pop_chunk_pair(chunk: Option<ChunkRef<'_>>) -> (ChunkRef<'_>, ChunkRef<'_>) {
    let prev = chunk.and_then(ChunkRef::prev_ref);
    ufbx_assert!(prev.is_some());
    (chunk.unwrap(), prev.unwrap())
}

// ufbx.c:4181-4268 `ufbxi_pop_size`
//
// # Safety
//
// One obligation, not carried by the parameter types, keeps this an
// `unsafe fn`: `dst` is either null or a writable run of `size * n` bytes —
// an untyped destination whose length is a promise the caller makes.
//
// Stack depth is NOT an obligation: the buf must be ordered and hold what is
// popped (`num_items >= n`, backed by `size * n` pushed bytes), and every
// step of that is asserted. `ufbx_assert!` is always on in this port, and the
// chunk walk asserts each chunk it is about to touch is non-null — on an
// over-pop (or a pop with a different item size than was pushed) C
// dereferences the null `chunks[0]`/`->prev` (ufbx.c:4207, 4212) and crashes;
// here the same condition is a panic.
#[inline(never)]
pub(crate) unsafe fn pop_size(view: &BufView, size: usize, n: usize, dst: *mut c_void, peek: bool) {
    let b: &BufView = view;
    ufbx_assert!(!b.unordered());
    ufbx_assert!(size > 0);
    ufbx_assert!(b.num_items() >= n);
    if !peek {
        // C-parity: size_t sub wraps in C; keep wrapping semantics (checklist #2).
        b.set_num_items(b.num_items().wrapping_sub(n));
    }

    let ptr = dst as *mut u8;
    let mut bytes_left = size.wrapping_mul(n);

    // We've already pushed this, it better not overflow
    ufbx_assert!(!does_overflow(bytes_left, size, n));

    if !ptr.is_null() {
        // C walks a retreating `ptr` from the destination's one-past-the-end,
        // filling it back-to-front. Carrying the destination as one run turns
        // that cursor into a bounds-checked offset: C keeps `ptr - dst ==
        // bytes_left` on every iteration, so a copy of `k` bytes fills exactly
        // `[bytes_left - k, bytes_left)` of the run.
        // SAFETY: `ptr` is non-null (checked) and, by this fn's `dst`
        // obligation, a writable run of exactly `size * n == bytes_left`
        // bytes. It is the caller's own destination — nothing in this fn
        // allocates from or frees it — so it stays live and unmoved for the
        // whole walk below.
        let out = unsafe { Run::<u8>::from_raw_parts(ptr, bytes_left) };
        let mut pos = b.pos();
        let mut chunk = b.chunk(0);
        loop {
            if bytes_left <= pos {
                // Rest of the data is in this single chunk
                pos -= bytes_left;
                if !peek {
                    b.set_pos(pos);
                }
                // C: `ptr -= bytes_left` — the remaining bytes are the run's
                // leading `bytes_left`.
                if bytes_left > 0 {
                    let dst_ptr = out.subrun(0, bytes_left).as_mut_ptr();
                    // SAFETY: `pos >= bytes_left > 0` bytes were pushed to this
                    // chunk, so it exists and holds the copied range.
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            chunk.unwrap().data().add(pos),
                            dst_ptr,
                            bytes_left,
                        );
                    }
                }
                break;
            } else {
                // Pop the whole chunk
                // More bytes are needed than the buf's position holds, so
                // this chunk and its predecessor must exist (see fn docs).
                let (cur, prev) = pop_chunk_pair(chunk);
                // C: `ptr -= chunk_pos; bytes_left -= chunk_pos;` — this
                // chunk's bytes land at the new `bytes_left` offset.
                bytes_left -= pos;
                let dst_ptr = out.subrun(bytes_left, pos).as_mut_ptr();
                // SAFETY: `pos` bytes were pushed to this chunk, and `dst_ptr` is a
                // `pos`-byte part of the destination.
                unsafe { core::ptr::copy_nonoverlapping(cur.data(), dst_ptr, pos) };
                chunk = Some(prev);
                if !peek {
                    cur.set_pushed_pos(0);
                    b.set_chunk(0, chunk);
                    b.set_size(prev.size());
                }
                pos = prev.pushed_pos();
            }
        }
    } else {
        let mut pos = b.pos();
        let mut chunk = b.chunk(0);
        loop {
            if bytes_left <= pos {
                // Rest of the data is in this single chunk
                pos -= bytes_left;
                if !peek {
                    b.set_pos(pos);
                }
                break;
            } else {
                // Pop the whole chunk
                // As in the copying loop: this chunk and its predecessor
                // must exist.
                let (cur, prev) = pop_chunk_pair(chunk);
                bytes_left -= pos;
                chunk = Some(prev);
                if !peek {
                    cur.set_pushed_pos(0);
                    b.set_chunk(0, chunk);
                    b.set_size(prev.size());
                }
                pos = prev.pushed_pos();
            }
        }
    }

    if !peek {
        // Check if we need to rewind past some alignment padding
        if let Some(chunk) = b.chunk(0) {
            let pos = b.pos();
            let padding_pos = chunk.padding_pos();
            if pos < padding_pos {
                ufbx_assert!(pos + 1 == padding_pos);
                // SAFETY: `padding_pos - 1` is one past the END of the 16-byte
                // `BufPadding` record `push_size` wrote (it set `padding_pos =
                // pos + 16 + 1` with the record at `pos`), so this reads that
                // record inside `chunk`'s `data` array.
                let padding =
                    unsafe { *(chunk.data().add(padding_pos - 1 - 16) as *mut BufPadding) };
                b.set_pos(padding.original_pos);
                chunk.set_padding_pos(padding.prev_padding);
            }
        }

        // Immediately free popped items if all the allocations are huge
        // as it means we want to have dedicated allocations for each push.
        if b.ator_view().huge_size() <= 1 {
            buf_free_unused(view);
        }
    }
}

// ufbx.c:4270-4276 `ufbxi_push_pop_size`
//
// Safe: the destination is the fresh `size * n` push, and `src`'s depth is
// asserted by `pop_size` itself.
#[inline(never)]
pub(crate) fn push_pop_size(dst: &BufView, src: &BufView, size: usize, n: usize) -> *mut c_void {
    // The fresh push must not be part of what is popped: the copy below
    // requires distinct buffers (C call sites always transfer between two).
    ufbx_assert!(!core::ptr::eq(dst, src));
    let data = push_size(dst, size, n);
    if data.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: `data` is non-null and valid as `pop_size`'s destination for `size * n` bytes —
    // the fresh region `push_size` allocated in `dst`, or, when `n == 0`, the
    // static `ZERO_SIZE_BUFFER` into which `pop_size` writes zero bytes.
    unsafe { pop_size(src, size, n, data, false) };
    data
}

// ufbx.c:4278-4284 `ufbxi_push_peek_size`
//
// Safe for the same reason as [`push_pop_size`].
#[inline(never)]
pub(crate) fn push_peek_size(dst: &BufView, src: &BufView, size: usize, n: usize) -> *mut c_void {
    // Distinct buffers, as for `push_pop_size`.
    ufbx_assert!(!core::ptr::eq(dst, src));
    let data = push_size(dst, size, n);
    if data.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: as for `push_pop_size`, peeking instead of popping.
    unsafe { pop_size(src, size, n, data, true) };
    data
}

// ufbx.c:4286-4305 `ufbxi_buf_free`
//
// Idempotent teardown, hence a safe fn: the C nulls `buf->chunks[i]` and
// zeroes `pos`/`size`/`num_items`, so a second call walks two null chunk
// heads and does nothing. Dangling of pointers or views the push family
// handed out of the freed arena is NOT this fn's obligation: every raw deref
// sits under its own `SAFETY:` vouch, and every view minted out of the arena
// promised liveness for its own lifetime only (the `View::from_ptr`
// contract) — exactly as `drop(Box)` is a safe call in Rust while a raw
// pointer into the box may still exist. The raw field ops below carry their
// own per-leaf vouches.
#[inline(never)]
pub(crate) fn buf_free(buf: &BufView) {
    // C: `ufbxi_nounroll` — optimizer pragma, no Rust analogue (platform.rs).
    for i in 0..2usize {
        if let Some(chunk) = buf.chunk(i) {
            let ator = buf.ator_view();
            for c in ChunkIter::forward(chunk.root_ref()) {
                // SAFETY: a chunk of `buf`, allocated from `buf->ator`, freed on
                // its own iteration only; the list head is dropped just below. The
                // allocator is alive for this call: a context field, or the
                // caller's own stack copy, as in `release_ref`.
                unsafe { free_chunk(ator, c) };
            }
        }
        buf.set_chunk(i, None);
    }
    buf.set_pos(0);
    buf.set_size(0);
    buf.set_num_items(0);
}

// ufbx.c:4307-4352 `ufbxi_buf_clear`
//
// Idempotent like `buf_free`, hence a safe fn too: this either delegates to it
// or resets the chunk list in place, so a second call finds an already-cleared
// buf. Pointers and views handed out of the buffer before the clear are no
// more this fn's obligation than they are `buf_free`'s — each raw deref
// carries its own `SAFETY:` vouch, and each view mint promised liveness for
// its own lifetime only (the `View::from_ptr` contract). The
// `ufbx_assert(!buf->unordered || buf->clearable)` below is C parity, a debug
// assert rather than a safety precondition. The raw field ops carry their own
// per-leaf vouches.
#[inline(never)]
pub(crate) fn buf_clear(view: &BufView) {
    let buf: &BufView = view;
    // Only unordered or clearable buffers can be cleared
    ufbx_assert!(!buf.unordered() || buf.clearable());

    // Free the memory if using ASAN
    if buf.ator_view().huge_size() <= 1 {
        buf_free(view);
        return;
    }

    // Reset the non-huge chunks as `chunk->next` is always free.
    if let Some(chunk) = buf.chunk(0) {
        let root = chunk.root_ref().unwrap();
        buf.set_chunk(0, Some(root));
        buf.set_pos(0);
        buf.set_size(root.size());
    }
    buf.set_num_items(0);
    buf.set_pushed_size(0);

    // Huge chunks are always sorted by descending size and
    // `chunks[1]` points to the largest one.
    let huge = buf.chunk(1);
    if huge.is_some() {
        // Reset the first N ones that are tracked.
        let mut chunks = ChunkIter::forward(huge);
        let mut i = 0usize;
        // C: `for (size_t i = 0; huge && i < UFBXI_HUGE_MAX_SCAN; i++)`
        while i < HUGE_MAX_SCAN {
            let Some(c) = chunks.next() else {
                break;
            };
            c.set_pushed_pos(0);
            i += 1;
        }

        // Got unreachable tail that should be freed: Unlink from the last
        // tracked chunk and free the rest.
        let huge = chunks.cursor();
        if let Some(huge) = huge {
            // The loop above ran `HUGE_MAX_SCAN` iterations, so `huge->prev` is the
            // last tracked chunk.
            huge.prev_ref().unwrap().set_next(core::ptr::null_mut());
            let ator = buf.ator_view();
            for c in ChunkIter::forward(Some(huge)) {
                // SAFETY: a chunk of the unlinked tail, allocated from `buf->ator`
                // and freed on its own iteration only.
                unsafe { free_chunk(ator, c) };
            }
        }
    }
}

// ufbx.c:4354-4362 typed wrappers. The C macros cast `ufbxi_push_size` &co to
// `type*` with `sizeof(type)`; the Rust mapping is generic `#[inline(always)]`
// fns (PORTING.md "Macros & feature gates": expression macros → inline fns).
// `ufbxi_maybe_null` is a clang-analyzer annotation — no Rust analogue.

// ufbx.c:4354 `#define ufbxi_push(b, type, n)`
#[inline(always)]
pub(crate) fn push<T>(b: &BufView, n: usize) -> *mut T {
    (push_size(b, size_of::<T>(), n)) as *mut T
}

// ufbx.c:4355 `#define ufbxi_push_zero(b, type, n)`
#[inline(always)]
pub(crate) fn push_zero<T>(b: &BufView, n: usize) -> *mut T {
    (push_size_zero(b, size_of::<T>(), n)) as *mut T
}

// ufbx.c:4356 `#define ufbxi_push_copy(b, type, n, data)`
#[inline(always)]
#[must_use]
/// # Safety
/// `data` must be readable for `n` `T`s, and the run must not overlap the
/// chunk memory the push writes.
pub(crate) unsafe fn push_copy<T>(b: &BufView, n: usize, data: *const T) -> *mut T {
    // SAFETY: this fn's readable-`data` contract is `push_size_copy`'s run
    // contract for `size_of::<T>() * n` bytes.
    (unsafe { push_size_copy(b, size_of::<T>(), n, data as *const c_void) }) as *mut T
}

// ufbx.c:4357 `#define ufbxi_push_copy_fast(b, type, n, data)`
#[inline(always)]
#[must_use]
/// # Safety
/// `data` must be readable for `n` `T`s, and the run must not overlap the
/// chunk memory the push writes.
pub(crate) unsafe fn push_copy_fast<T>(b: &BufView, n: usize, data: *const T) -> *mut T {
    // SAFETY: this fn's readable-`data` contract is `push_size_copy_fast`'s run
    // contract for `size_of::<T>() * n` bytes.
    (unsafe { push_size_copy_fast(b, size_of::<T>(), n, data as *const c_void) }) as *mut T
}

// ufbx.c:4358 `#define ufbxi_push_fast(b, type, n)`
#[inline(always)]
pub(crate) fn push_fast<T>(b: &BufView, n: usize) -> *mut T {
    push_size_fast(b, size_of::<T>(), n) as *mut T
}

// ufbx.c:4359 `#define ufbxi_pop(b, type, n, dst)`
//
// # Safety
//
// `dst` is null or a writable run of `n` `T`s, and `b` holds the `n` items
// being popped — `pop_size`'s two obligations, forwarded.
#[inline(always)]
pub(crate) unsafe fn pop<T>(b: &BufView, n: usize, dst: *mut T) {
    // SAFETY: this fn's `dst`-run and buf-depth contract IS `pop_size`'s, at
    // `size_of::<T>() * n` bytes.
    unsafe { pop_size(b, size_of::<T>(), n, dst as *mut c_void, false) }
}

// ufbx.c:4360 `#define ufbxi_peek(b, type, n, dst)`
// C-parity: the `ufbxi_peek` macro has zero call sites in ufbx.c (only its
// sibling `ufbxi_pop` is used); kept for 1:1 coverage of the pop/peek family.
//
// # Safety
//
// As for [`pop`], reading the items instead of consuming them.
#[allow(dead_code)]
#[inline(always)]
pub(crate) unsafe fn peek<T>(b: &BufView, n: usize, dst: *mut T) {
    // SAFETY: as for `pop`, peeking instead of popping.
    unsafe { pop_size(b, size_of::<T>(), n, dst as *mut c_void, true) }
}

// ufbx.c:4361 `#define ufbxi_push_pop(dst, src, type, n)`
//
// The returned run holds whatever bytes were popped: reading it as `T` is the
// caller's (raw-pointer) obligation, as for any push result.
#[inline(always)]
pub(crate) fn push_pop<T>(dst: &BufView, src: &BufView, n: usize) -> *mut T {
    push_pop_size(dst, src, size_of::<T>(), n) as *mut T
}

// ufbx.c:4362 `#define ufbxi_push_peek(dst, src, type, n)`
#[inline(always)]
pub(crate) fn push_peek<T>(dst: &BufView, src: &BufView, n: usize) -> *mut T {
    push_peek_size(dst, src, size_of::<T>(), n) as *mut T
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated::Error;
    use crate::native::allocator::{init_ator, NO_ATOR_OPTS};
    use core::mem::MaybeUninit;

    fn make_buf(ator: *mut Allocator, unordered: bool, clearable: bool) -> Buf {
        // SAFETY: `Buf` is all pointers/usizes/bools; the all-zero bit
        // pattern is a valid value for every field (null pointers, zero
        // sizes, `false`). No `chunk`/`ator` dereference happens here.
        let mut buf = unsafe { MaybeUninit::<Buf>::zeroed().assume_init() };
        buf.ator = ator;
        buf.unordered = unordered;
        buf.clearable = clearable;
        buf
    }

    fn free_all_chunks(b: &mut Buf) {
        // Test-only teardown (separate from `buf_free` above so these tests
        // don't depend on it, sharing only `free_chunk`): walk both chunk
        // lists from their roots and free every chunk.
        for list_ix in 0..2 {
            let chunk = b.chunks[list_ix];
            if chunk.is_null() {
                continue;
            }
            // SAFETY: `b` is a test fixture the caller owns exclusively
            // (`&mut Buf`); its `chunks[list_ix]` entry is a live chunk of the
            // `root`-linked list this buf pushed, each chunk allocated from
            // `b.ator` with `sizeof(BufChunk) + size` bytes. Nothing else
            // holds these chunks, so freeing them here is the last use.
            // `b.ator` is the fixture's live, exclusively-owned allocator —
            // write-capable provenance for the `AllocatorView` mint.
            unsafe {
                let ator = AllocatorView::from_ptr(b.ator);
                for c in ChunkIter::forward(ChunkRef::from_ptr((*chunk).root)) {
                    free_chunk(ator, c);
                }
            }
            b.chunks[list_ix] = core::ptr::null_mut();
        }
    }

    #[test]
    fn test_chunk_header_layout() {
        assert_eq!(size_of::<BufChunk>(), 8 * size_of::<usize>());
        assert_eq!(size_of::<BufChunk>() % 8, 0);
    }

    #[test]
    fn test_buf_free_empty_without_allocator() {
        // SAFETY: `Buf` is a pointer/integer/bool aggregate, so all-zero is a
        // valid empty buffer. This pins the narrow null-allocator exception in
        // `BufView::set_ator`'s contract: teardown observes no chunk and must
        // not dereference the null back-pointer.
        let mut buf = unsafe { MaybeUninit::<Buf>::zeroed().assume_init() };
        buf_free(BufView::from_mut(&mut buf));
        assert!(buf.chunks.iter().all(|chunk| chunk.is_null()));
        assert_eq!(buf.pos, 0);
        assert_eq!(buf.size, 0);
        assert_eq!(buf.num_items, 0);
    }

    #[test]
    fn test_push_basic_geometry() {
        let mut err = Error::default();
        let mut ator = MaybeUninit::<Allocator>::zeroed();
        // SAFETY: `err` and the `ator` slot are this frame's live, unmoved
        // locals; the mints are the one vouch for them.
        unsafe {
            init_ator(
                &raw mut err,
                AllocatorView::from_ptr(ator.as_mut_ptr()),
                NO_ATOR_OPTS,
                c"test",
            );
        }
        let ator = ator.as_mut_ptr();
        let mut buf = make_buf(ator, false, false);

        // Zero-count push returns the shared zero-size buffer.
        let z = push_size(BufView::from_mut(&mut buf), 4, 0);
        assert_eq!(z as *const u8, ZERO_SIZE_BUFFER.as_ptr());
        assert_eq!(buf.num_items, 0);

        let p = push_size(BufView::from_mut(&mut buf), 4, 3) as *mut u32;
        assert!(!p.is_null());
        assert_eq!(buf.num_items, 3);
        // First chunk: next_size 4096, chunk_size = 4096 - header, 16-aligned.
        let expect_size = align_to_mask(4096 - size_of::<BufChunk>(), 0xf);
        assert_eq!(buf.size, expect_size);
        assert_eq!(buf.pos, 12);
        assert_eq!(
            unsafe { (*buf.chunks[0]).magic },
            BUF_CHUNK_IMP_MAGIC as usize
        );

        // Aligned follow-up push in the same chunk (u64 after 12 bytes pads to 16,
        // ordered buffer writes a 16-byte padding record).
        let q = push_size(BufView::from_mut(&mut buf), 8, 1) as *mut u64;
        assert!(!q.is_null());
        unsafe {
            *q = 0x1122334455667788;
        }
        assert_eq!(buf.pos, 16 + 16 + 8);
        assert_eq!(unsafe { (*buf.chunks[0]).padding_pos }, 16 + 16 + 1);

        free_all_chunks(&mut buf);
        assert_eq!(unsafe { (*ator).current_size }, 0);
    }

    #[test]
    fn test_new_block_growth_doubling() {
        let mut err = Error::default();
        let mut ator = MaybeUninit::<Allocator>::zeroed();
        // SAFETY: `err` and the `ator` slot are this frame's live, unmoved
        // locals; the mints are the one vouch for them.
        unsafe {
            init_ator(
                &raw mut err,
                AllocatorView::from_ptr(ator.as_mut_ptr()),
                NO_ATOR_OPTS,
                c"test",
            );
        }
        let ator = ator.as_mut_ptr();
        let mut buf = make_buf(ator, false, false);

        let p = push_size(BufView::from_mut(&mut buf), 1, 100);
        assert!(!p.is_null());
        assert_eq!(unsafe { (*buf.chunks[0]).next_size }, 4096);

        // Overflow the first chunk: next chunk doubles next_size.
        let big = buf.size; // larger than remaining space
        let q = push_size(BufView::from_mut(&mut buf), 1, big);
        assert!(!q.is_null());
        assert_eq!(unsafe { (*buf.chunks[0]).next_size }, 8192);
        // Retired chunk stored its final position.
        assert_eq!(unsafe { (*(*buf.chunks[0]).prev).pushed_pos }, 100);
        assert_eq!(buf.pushed_size, 100);

        free_all_chunks(&mut buf);
        assert_eq!(unsafe { (*ator).current_size }, 0);
    }

    #[test]
    fn test_huge_unordered_second_list() {
        let mut err = Error::default();
        let mut ator = MaybeUninit::<Allocator>::zeroed();
        // SAFETY: `err` and the `ator` slot are this frame's live, unmoved
        // locals; the mints are the one vouch for them.
        unsafe {
            init_ator(
                &raw mut err,
                AllocatorView::from_ptr(ator.as_mut_ptr()),
                NO_ATOR_OPTS,
                c"test",
            );
        }
        let ator = ator.as_mut_ptr();
        let mut buf = make_buf(ator, true, false);

        let huge = unsafe { (*ator).huge_size }; // 0x100000
        let p = push_size(BufView::from_mut(&mut buf), 1, huge);
        assert!(!p.is_null());
        // Huge unordered pushes go to chunks[1]; chunks[0]/pos/size untouched.
        assert!(buf.chunks[0].is_null());
        assert!(!buf.chunks[1].is_null());
        assert_eq!(buf.pos, 0);
        assert_eq!(unsafe { (*buf.chunks[1]).pushed_pos }, huge);
        assert_eq!(buf.pushed_size, huge);

        free_all_chunks(&mut buf);
        assert_eq!(unsafe { (*ator).current_size }, 0);
    }

    #[test]
    fn test_push_zero_and_copy() {
        let mut err = Error::default();
        let mut ator = MaybeUninit::<Allocator>::zeroed();
        // SAFETY: `err` and the `ator` slot are this frame's live, unmoved
        // locals; the mints are the one vouch for them.
        unsafe {
            init_ator(
                &raw mut err,
                AllocatorView::from_ptr(ator.as_mut_ptr()),
                NO_ATOR_OPTS,
                c"test",
            );
        }
        let ator = ator.as_mut_ptr();
        let mut buf = make_buf(ator, false, false);

        let bv = BufView::from_mut(&mut buf);

        let p = push_size_zero(bv, 1, 32) as *mut u8;
        assert!(!p.is_null());
        for i in 0..32 {
            assert_eq!(unsafe { *p.add(i) }, 0);
        }

        let src: [u32; 4] = [1, 2, 3, 4];
        // SAFETY: `src` is 4 initialized `u32`s = the `4 * 4` readable bytes
        // `push_size_copy`'s run contract asks for, distinct from the buf.
        let q = unsafe { push_size_copy(bv, 4, 4, src.as_ptr() as *const core::ffi::c_void) }
            as *mut u32;
        assert!(!q.is_null());
        for i in 0..4 {
            assert_eq!(unsafe { *q.add(i) }, src[i]);
        }

        // Copy with n == 0 succeeds even with NULL data.
        // SAFETY: `n == 0`, so the run contract asks for no readable bytes.
        let z = unsafe { push_size_copy(bv, 4, 0, core::ptr::null()) };
        assert_eq!(z as *const u8, ZERO_SIZE_BUFFER.as_ptr());

        free_all_chunks(&mut buf);
        assert_eq!(unsafe { (*ator).current_size }, 0);
    }

    #[test]
    fn test_pop_and_peek_across_chunks() {
        let mut err = Error::default();
        let mut ator = MaybeUninit::<Allocator>::zeroed();
        // SAFETY: `err` and the `ator` slot are this frame's live, unmoved
        // locals; the mints are the one vouch for them.
        unsafe {
            init_ator(
                &raw mut err,
                AllocatorView::from_ptr(ator.as_mut_ptr()),
                NO_ATOR_OPTS,
                c"test",
            );
        }
        let ator = ator.as_mut_ptr();
        let mut buf = make_buf(ator, false, false);

        // Push enough u32 items to span multiple chunks (first chunk holds
        // ~4032 bytes; 4096 items = 16384 bytes).
        const N: usize = 4096;
        for i in 0..N {
            let p = push::<u32>(BufView::from_mut(&mut buf), 1);
            assert!(!p.is_null());
            unsafe {
                *p = i as u32;
            }
        }
        assert_eq!(buf.num_items, N);
        assert!(
            unsafe { !(*buf.chunks[0]).prev.is_null() },
            "must span chunks"
        );

        // Peek the last 100 items — non-destructive; flattening walks the
        // chunk chain backwards.
        let mut out = [0u32; 100];
        // SAFETY: the buf holds well over 100 items, and `out` is the
        // 100-element destination run the peek writes.
        unsafe {
            peek::<u32>(BufView::from_mut(&mut buf), 100, out.as_mut_ptr());
        }
        for i in 0..100 {
            assert_eq!(out[i], (N - 100 + i) as u32);
        }
        assert_eq!(buf.num_items, N);

        // Pop all items in chunks of 300, spanning chunk boundaries.
        let mut remaining = N;
        let mut dst = [0u32; 300];
        while remaining > 0 {
            let take = remaining.min(300);
            // SAFETY: the buf holds `remaining >= take` items, and `dst` is the
            // `take`-element destination run the pop writes.
            unsafe {
                pop::<u32>(BufView::from_mut(&mut buf), take, dst.as_mut_ptr());
            }
            for i in 0..take {
                assert_eq!(dst[i], (remaining - take + i) as u32);
            }
            remaining -= take;
        }
        assert_eq!(buf.num_items, 0);
        assert_eq!(buf.pos, 0);

        buf_free(BufView::from_mut(&mut buf));
        assert_eq!(unsafe { (*ator).current_size }, 0);
    }

    #[test]
    fn test_pop_null_dst_rewinds_padding() {
        let mut err = Error::default();
        let mut ator = MaybeUninit::<Allocator>::zeroed();
        // SAFETY: `err` and the `ator` slot are this frame's live, unmoved
        // locals; the mints are the one vouch for them.
        unsafe {
            init_ator(
                &raw mut err,
                AllocatorView::from_ptr(ator.as_mut_ptr()),
                NO_ATOR_OPTS,
                c"test",
            );
        }
        let ator = ator.as_mut_ptr();
        let mut buf = make_buf(ator, false, false);

        // 12 bytes, then an 8-aligned push forces a padding record.
        let _ = push_size(BufView::from_mut(&mut buf), 4, 3);
        let q = push_size(BufView::from_mut(&mut buf), 8, 1);
        assert!(!q.is_null());
        assert_eq!(buf.pos, 16 + 16 + 8);
        assert_eq!(unsafe { (*buf.chunks[0]).padding_pos }, 16 + 16 + 1);

        // Discarding pop (dst == NULL) rewinds through the padding record.
        // SAFETY: the pop takes a null destination run.
        unsafe {
            pop_size(
                BufView::from_mut(&mut buf),
                8,
                1,
                core::ptr::null_mut(),
                false,
            );
        }
        assert_eq!(buf.pos, 12);
        assert_eq!(unsafe { (*buf.chunks[0]).padding_pos }, 0);

        buf_free(BufView::from_mut(&mut buf));
        assert_eq!(unsafe { (*ator).current_size }, 0);
    }

    #[test]
    fn test_push_pop_flatten() {
        let mut err = Error::default();
        let mut ator = MaybeUninit::<Allocator>::zeroed();
        // SAFETY: `err` and the `ator` slot are this frame's live, unmoved
        // locals; the mints are the one vouch for them.
        unsafe {
            init_ator(
                &raw mut err,
                AllocatorView::from_ptr(ator.as_mut_ptr()),
                NO_ATOR_OPTS,
                c"test",
            );
        }
        let ator = ator.as_mut_ptr();
        let mut stack = make_buf(ator, false, false);
        let mut result = make_buf(ator, false, false);

        const N: usize = 3000;
        for i in 0..N {
            let p = push::<u64>(BufView::from_mut(&mut stack), 1);
            assert!(!p.is_null());
            unsafe {
                *p = i as u64;
            }
        }
        assert!(
            unsafe { !(*stack.chunks[0]).prev.is_null() },
            "must span chunks"
        );

        // Flatten the non-contiguous stack into a contiguous array.
        let arr = push_pop::<u64>(
            BufView::from_mut(&mut result),
            BufView::from_mut(&mut stack),
            N,
        );
        assert!(!arr.is_null());
        for i in 0..N {
            assert_eq!(unsafe { *arr.add(i) }, i as u64);
        }
        assert_eq!(stack.num_items, 0);
        assert_eq!(result.num_items, N);

        buf_free(BufView::from_mut(&mut stack));
        buf_free(BufView::from_mut(&mut result));
        assert_eq!(unsafe { (*ator).current_size }, 0);
    }

    // A pop wider than what was pushed (same item count, larger item size)
    // must stop at the depth asserts instead of walking off the chunk chain.
    #[test]
    #[should_panic]
    fn test_push_pop_wider_than_pushed_panics() {
        let mut err = Error::default();
        let mut ator = MaybeUninit::<Allocator>::zeroed();
        // SAFETY: `err` and the `ator` slot are this frame's live, unmoved
        // locals; the mints are the one vouch for them.
        unsafe {
            init_ator(
                &raw mut err,
                AllocatorView::from_ptr(ator.as_mut_ptr()),
                NO_ATOR_OPTS,
                c"test",
            );
        }
        let ator = ator.as_mut_ptr();
        let mut stack = make_buf(ator, false, false);
        let mut result = make_buf(ator, false, false);

        for _ in 0..4 {
            let p = push::<u32>(BufView::from_mut(&mut stack), 1);
            assert!(!p.is_null());
        }
        let _ = push_pop::<u64>(
            BufView::from_mut(&mut result),
            BufView::from_mut(&mut stack),
            4,
        );
    }

    #[test]
    fn test_buf_free_unused_frees_forward_chunks() {
        let mut err = Error::default();
        let mut ator = MaybeUninit::<Allocator>::zeroed();
        // SAFETY: `err` and the `ator` slot are this frame's live, unmoved
        // locals; the mints are the one vouch for them.
        unsafe {
            init_ator(
                &raw mut err,
                AllocatorView::from_ptr(ator.as_mut_ptr()),
                NO_ATOR_OPTS,
                c"test",
            );
        }
        let ator = ator.as_mut_ptr();
        let mut buf = make_buf(ator, false, false);

        // Span two chunks, then pop everything back to zero.
        let n1 = 4000usize;
        let _ = push_size(BufView::from_mut(&mut buf), 1, n1);
        let _ = push_size(BufView::from_mut(&mut buf), 1, 1000);
        assert!(unsafe { !(*buf.chunks[0]).prev.is_null() });
        // SAFETY: the pops take null destination runs.
        unsafe {
            pop_size(
                BufView::from_mut(&mut buf),
                1,
                1000,
                core::ptr::null_mut(),
                false,
            );
            pop_size(
                BufView::from_mut(&mut buf),
                1,
                n1,
                core::ptr::null_mut(),
                false,
            );
        }
        assert_eq!(buf.pos, 0);

        // Frees the empty head chunks and the retired next-chain entirely.
        buf_free_unused(BufView::from_mut(&mut buf));
        assert!(buf.chunks[0].is_null());
        assert_eq!(buf.size, 0);
        assert_eq!(unsafe { (*ator).current_size }, 0);

        buf_free(BufView::from_mut(&mut buf));
    }

    #[test]
    fn test_buf_clear_resets_and_trims_huge() {
        let mut err = Error::default();
        let mut ator = MaybeUninit::<Allocator>::zeroed();
        // SAFETY: `err` and the `ator` slot are this frame's live, unmoved
        // locals; the mints are the one vouch for them.
        unsafe {
            init_ator(
                &raw mut err,
                AllocatorView::from_ptr(ator.as_mut_ptr()),
                NO_ATOR_OPTS,
                c"test",
            );
        }
        let ator = ator.as_mut_ptr();
        let mut buf = make_buf(ator, true, true);

        // Normal chunks plus more huge chunks than UFBXI_HUGE_MAX_SCAN.
        let _ = push_size(BufView::from_mut(&mut buf), 1, 100);
        let huge = unsafe { (*ator).huge_size };
        for i in 0..(HUGE_MAX_SCAN + 4) {
            let p = push_size(BufView::from_mut(&mut buf), 1, huge + i);
            assert!(!p.is_null());
        }
        assert!(!buf.chunks[1].is_null());

        buf_clear(BufView::from_mut(&mut buf));
        assert_eq!(buf.pos, 0);
        assert_eq!(buf.num_items, 0);
        assert_eq!(buf.pushed_size, 0);
        // chunks[0] rewound to root.
        assert_eq!(buf.chunks[0], unsafe { (*buf.chunks[0]).root });
        // Exactly HUGE_MAX_SCAN huge chunks remain, each reset.
        let mut count = 0usize;
        let mut c = buf.chunks[1];
        while !c.is_null() {
            assert_eq!(unsafe { (*c).pushed_pos }, 0);
            count += 1;
            c = unsafe { (*c).next };
        }
        assert_eq!(count, HUGE_MAX_SCAN);

        buf_free(BufView::from_mut(&mut buf));
        assert_eq!(unsafe { (*ator).current_size }, 0);
    }
}
