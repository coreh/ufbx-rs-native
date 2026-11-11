//! Port of the `// -- Memory buffer` banner section (ufbx.c:3821-4361).
//!
//! C comment (ufbx.c:3821-3825):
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
use core::marker::PhantomData;

// ufbx.c:57 `#define UFBXI_HUGE_MAX_SCAN 16` (no UFBX_REGRESSION override)
pub(crate) const HUGE_MAX_SCAN: usize = 16;

// ufbx.c:3830-3833 `ufbxi_buf_padding`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct BufPadding {
    pub original_pos: usize, // < Original position before aligning
    pub prev_padding: usize, // < Starting offset of the previous `ufbxi_buf_padding`
}

// ufbx.c:3835-3853 `ufbxi_buf_chunk`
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

    // C: union { size_t magic; void *align_0; } (ufbx.c:3842-3845) — the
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
// ufbx.c:3855 `ufbx_static_assert(buf_chunk_align, offsetof(ufbxi_buf_chunk, data) % 8 == 0);`
// `data` begins at `size_of::<BufChunk>()` in the Rust mapping.
const _: () = assert!(size_of::<BufChunk>() % 8 == 0);
// The padding record written by `ufbxi_push_size` occupies a hardcoded 16
// bytes (ufbx.c:4063-4065); the struct must fit in it.
const _: () = assert!(size_of::<BufPadding>() <= 16);

// ufbx.c:3852 `char data[]` — flexible-array-member accessor.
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

impl View<BufChunk> {
    #[inline(always)]
    pub(crate) fn prev(&self) -> *mut BufChunk {
        view_read!(self, prev)
    }
    #[inline(always)]
    pub(crate) fn magic(&self) -> usize {
        view_read!(self, magic)
    }
    #[inline(always)]
    pub(crate) fn size(&self) -> usize {
        view_read!(self, size)
    }
    #[inline(always)]
    pub(crate) fn pushed_pos(&self) -> usize {
        view_read!(self, pushed_pos)
    }
    #[inline(always)]
    pub(crate) fn set_pushed_pos(&self, pushed_pos: usize) {
        view_write!(self, pushed_pos, pushed_pos)
    }
}

/// One chunk as the walker yields it: the header as a view for field access
/// (deref), plus the ORIGINAL pointer for everything that reaches past the
/// header. A `View<BufChunk>` covers `size_of::<BufChunk>()` bytes only — the
/// flexible `data` array and the allocation as a whole are outside its
/// provenance, so freeing the chunk or addressing its payload must go through
/// `ptr()` / `data()`, never through a pointer derived from the view.
pub(crate) struct ChunkRef<'a> {
    ptr: *mut BufChunk,
    view: &'a View<BufChunk>,
}

impl<'a> ChunkRef<'a> {
    /// The chunk pointer with whole-allocation provenance (for `free_chunk`,
    /// relinking, and as the `Buf`'s stored chunk pointer).
    #[inline(always)]
    pub(crate) fn ptr(&self) -> *mut BufChunk {
        self.ptr
    }
    /// Start of the chunk's flexible `data` array.
    #[inline(always)]
    pub(crate) fn data(&self) -> *mut u8 {
        // SAFETY: a yielded chunk is live (walker contract), so its backing
        // allocation is `sizeof(BufChunk) + size` bytes — `chunk_data`'s contract.
        unsafe { chunk_data(self.ptr) }
    }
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
/// (null at the end) for the bounded scans that continue past it.
pub(crate) struct ChunkIter<'a> {
    cur: *mut BufChunk,
    dir: ChunkDir,
    _marker: PhantomData<&'a View<BufChunk>>,
}

impl<'a> ChunkIter<'a> {
    /// # Safety
    /// `head` is null or a live `BufChunk` whose chain in `dir` consists of
    /// live chunks ending in null, each staying alive at least until the walk
    /// has yielded it (the link is read before the yield, so a body may free
    /// the chunk it holds but no earlier one). `'a` is unconstrained by the
    /// raw `head`: the caller must not let a `ChunkRef` outlive the chain —
    /// there is no borrow for the compiler to tie it to.
    ///
    /// Reading the link before the yield also means a corrupted chunk has its
    /// link read before the body's `magic` assert fires (C's two scan loops
    /// assert first); the tripwire is weaker only on already-invalid memory.
    ///
    /// `head` stays a RAW pointer rather than a `&View<BufChunk>`: `BufChunk`
    /// is a flexible-array-member struct, so a view over it tags the header
    /// bytes only (PORTING.md "Allocator + ufbxi_buf"). Every `ChunkRef` this
    /// walker yields — the head chunk included — carries `ptr` onward to
    /// `chunk_data()` and to `free_chunk`, both of which reach past the header
    /// and out to the whole allocation; a `head.get()` derived from a header
    /// view would narrow that provenance and make the deallocation invalid.
    #[inline]
    unsafe fn new(head: *mut BufChunk, dir: ChunkDir) -> Self {
        Self {
            cur: head,
            dir,
            _marker: PhantomData,
        }
    }
    /// # Safety
    /// As [`ChunkIter::new`] over the `->next` chain.
    #[inline]
    pub(crate) unsafe fn forward(head: *mut BufChunk) -> Self {
        // SAFETY: forwarded contract.
        unsafe { Self::new(head, ChunkDir::Next) }
    }
    /// # Safety
    /// As [`ChunkIter::new`] over the `->prev` chain.
    #[inline]
    pub(crate) unsafe fn backward(head: *mut BufChunk) -> Self {
        // SAFETY: forwarded contract.
        unsafe { Self::new(head, ChunkDir::Prev) }
    }
    /// The chunk `next()` would yield (null once the chain is exhausted).
    #[inline]
    pub(crate) fn cursor(&self) -> *mut BufChunk {
        self.cur
    }
}

impl<'a> Iterator for ChunkIter<'a> {
    type Item = ChunkRef<'a>;

    #[inline]
    fn next(&mut self) -> Option<ChunkRef<'a>> {
        let cur = self.cur;
        if cur.is_null() {
            return None;
        }
        // SAFETY: `cur` is a live chunk of the vouched chain (construction
        // contract), so reading its link and minting a header view over it are
        // valid; the link is read now so the body may free `cur`.
        unsafe {
            self.cur = match self.dir {
                ChunkDir::Next => (*cur).next,
                ChunkDir::Prev => (*cur).prev,
            };
            Some(ChunkRef {
                ptr: cur,
                view: View::<BufChunk>::from_ptr(cur),
            })
        }
    }
}

// The one place a chunk is retired and returned to its allocator.
// C at every site: `ufbx_assert(chunk->magic == MAGIC); chunk->magic = 0;
// ufbxi_free_size(ator, 1, chunk, sizeof(ufbxi_buf_chunk) + chunk->size);`.
// Takes the `ChunkRef` by value: after the free the body cannot touch the
// chunk through its (now dangling) accessors without a compile error.
//
// The `&AllocatorView` param discharges the allocator's liveness and
// write-provenance; the chunk side stays a declared obligation, `ChunkRef`
// being a header view plus a raw pointer that can express neither "allocated
// from THIS allocator" nor "not already freed".
//
// # Safety
// `chunk` was yielded by a `ChunkIter` whose chain is allocated from `ator`
// (each chunk `size_of::<BufChunk>() + size` bytes) and is live at this point.
#[inline]
unsafe fn free_chunk(ator: &AllocatorView, chunk: ChunkRef<'_>) {
    let chunk: *mut BufChunk = chunk.ptr();
    // SAFETY: the fn contract above — a live chunk of exactly that allocation,
    // reached through its whole-allocation pointer; `ator` views the live,
    // unmoved `Allocator` the chain was allocated from (the `View::from_ptr`
    // mint invariant), which is `free_size`'s contract.
    unsafe {
        ufbx_assert!((*chunk).magic == BUF_CHUNK_IMP_MAGIC as usize);
        (*chunk).magic = 0;
        free_size(
            ator,
            1,
            chunk as *mut c_void,
            size_of::<BufChunk>() + (*chunk).size,
        );
    }
}

// ufbx.c:3857-3874 `ufbxi_buf`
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
    /// `push_copy_fast` flavor of [`Self::push_copy_raw`] (same contract).
    #[inline(always)]
    #[must_use]
    pub(crate) unsafe fn push_copy_fast_raw<T>(&self, n: usize, src: *const T) -> *mut T {
        // SAFETY: as for `push_copy_raw`.
        unsafe { push_copy_fast::<T>(self, n, src) }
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

// ufbx.c:3876-3880 `ufbxi_buf_state`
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

// ufbx.c:3882-4024 `ufbxi_push_size_new_block`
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
    let b: *mut Buf = view.get();
    // SAFETY: `b` is the view's write-provenance pointer to a live `Buf` (the
    // mint) and `(*b).ator` is its live stored allocator back-pointer; reading
    // `huge_size` off that allocator.
    let huge = size >= unsafe { (*(*b).ator).huge_size };

    // Use the second chunk "list" for huge unordered chunks.
    // The state of these chunks is not tracked by `ufbxi_buf.pos/size`.
    // SAFETY: `b` is the live `Buf`; reading its `unordered` flag.
    let list_ix: u32 = (unsafe { (*b).unordered } as u32) & (huge as u32);

    // SAFETY: `b` is the live `Buf`; reading the head of the selected chunk list.
    let mut chunk = unsafe { (*b).chunks[list_ix as usize] };
    if !chunk.is_null() {
        // SAFETY (every `(*b)`/`(*chunk)`/`(*next)`/`(*best_chunk)` access in
        // this reuse-scan block, incl. the `chunk_data(...).add(pos)` early
        // return): `b` is the live `Buf`; `chunk`/`next`/`best_chunk` are live
        // `BufChunk`s of the selected `chunks[list_ix]` list, walked through
        // their own `->next` links (for `list_ix == 1` the swap HACK leaves the
        // list's `->root` pointers inconsistent, so only `->next` is relied on
        // here). Each is backed by `sizeof(BufChunk) + chunk->size` bytes; the
        // best-fit check (`size <= space`) established `pos + size <=
        // best_chunk->size`, keeping the early-return `.add(pos)` in-bounds.
        if list_ix == 0 {
            // Store the final position for the retired chunk and scan free
            // chunks in case we find one the allocation fits in.
            unsafe {
                (*b).pushed_size += (*b).pos;
                (*chunk).pushed_pos = (*b).pos;
            }
            // SAFETY: `chunk->next` heads the live `->next` chain of this list.
            for c in unsafe { ChunkIter::forward((*chunk).next) } {
                ufbx_assert!(c.magic() == BUF_CHUNK_IMP_MAGIC as usize);
                chunk = c.ptr();
                ufbx_assert!(unsafe { (*b).unordered } || c.pushed_pos() == 0);
                c.set_pushed_pos(0);
                if size <= c.size() {
                    unsafe {
                        (*b).chunks[0] = chunk;
                        // C-parity: C truncates through `(uint32_t)size` here (ufbx.c:3905).
                        (*b).pos = size as u32 as usize;
                        (*b).size = c.size();
                    }
                    return c.data() as *mut c_void;
                }
            }
        } else if unsafe { (*b).clearable } {
            // Keep track of the `UFBXI_HUGE_MAX_SCAN` largest chunks and
            // retain them. Overflowing chunks are freed in `ufbxi_buf_clear()`
            let align_mask = size_align_mask(size);

            let mut best_chunk: *mut BufChunk = core::ptr::null_mut();
            let mut best_space = usize::MAX;

            // Clearable huge chunks are sorted by descending size. Check the first N
            // chunks for reuse and find the place a new block should be inserted if
            // no suitable space is found. Chunk ordering in the tail doesn't matter
            // as those chunks are never reused.
            // Unreachable chunks in the tail are freed in `ufbxi_buf_clear()`.
            let mut i = 0usize;
            // SAFETY: `chunk` heads the live `->next` chain of the huge list.
            let mut chunks = unsafe { ChunkIter::forward(chunk) };
            // C: `for (; next && i < UFBXI_HUGE_MAX_SCAN; i++)`
            while i < HUGE_MAX_SCAN {
                let Some(c) = chunks.next() else {
                    break;
                };
                ufbx_assert!(c.magic() == BUF_CHUNK_IMP_MAGIC as usize);
                if c.size() < size {
                    break;
                }
                chunk = c.ptr();

                // Try to reuse chunks using a best-fit strategy.
                let pos = align_to_mask(c.pushed_pos(), align_mask);
                // C-parity: unsigned wrap when `pos > chunk->size` (over-aligned
                // position past the chunk end) would yield a huge `space`, making
                // the `size <= space` check below PASS — identical to C
                // (ufbx.c:3932-3933). Unreachable in practice: chunk sizes are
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
            if !best_chunk.is_null() {
                let pos = align_to_mask(unsafe { (*best_chunk).pushed_pos }, align_mask);
                unsafe {
                    (*best_chunk).pushed_pos = pos + size;
                    (*b).pushed_size += size;
                }
                return unsafe { chunk_data(best_chunk).add(pos) } as *mut c_void;
            }
        }
    }

    // Allocate a new chunk, grow `next_size` geometrically but don't double
    // the current or previous user sizes if they are larger.
    let mut chunk_size: usize;
    let mut next_size: usize;

    // If `size` is larger than `huge_size` don't grow `next_size` geometrically,
    // but use a dedicated allocation.
    // SAFETY (this if/else): `chunk` is either null or a live `BufChunk` of
    // `b`'s list; `(*b).ator` is the buf's live allocator. Reads of
    // `(*chunk).next_size` are guarded by `!chunk.is_null()`.
    if huge {
        next_size = if !chunk.is_null() {
            unsafe { (*chunk).next_size }
        } else {
            4096
        };
        if next_size > unsafe { (*(*b).ator).chunk_max } {
            next_size = unsafe { (*(*b).ator).chunk_max };
        }
        chunk_size = size;
    } else {
        next_size = if !chunk.is_null() {
            unsafe { (*chunk).next_size }.wrapping_mul(2)
        } else {
            4096
        };
        if next_size > unsafe { (*(*b).ator).chunk_max } {
            next_size = unsafe { (*(*b).ator).chunk_max };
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

    // SAFETY: `(*b).ator` is the buf's live, unmoved allocator; the mint hands
    // that vouch to `alloc_size`.
    let ator = unsafe { AllocatorView::from_ptr((*b).ator) };
    let new_chunk =
        alloc_size(ator, 1, size_of::<BufChunk>().wrapping_add(chunk_size)) as *mut BufChunk;
    if new_chunk.is_null() {
        return core::ptr::null_mut();
    }

    // SAFETY: `new_chunk` is the freshly allocated live `BufChunk` (checked
    // non-null above) with `sizeof(BufChunk) + chunk_size` writable bytes;
    // initializing its header fields. `chunk` is the prior link, null or live.
    unsafe {
        (*new_chunk).prev = chunk;
        (*new_chunk).size = chunk_size;
        (*new_chunk).next_size = next_size;
        (*new_chunk).magic = BUF_CHUNK_IMP_MAGIC as usize;
        (*new_chunk).padding_pos = 0;
        (*new_chunk).pushed_pos = 0;
    }

    // Link the chunk to the list and set it as the active one
    // SAFETY (this if/else and the `list_ix` block below): `new_chunk` is the
    // live new chunk; `chunk`/`next`/`root` are null or live `BufChunk`s of
    // `b`'s list, and `b` is the live `Buf`. All accesses read/write header
    // fields of these live chunks or `b`'s own fields.
    if !chunk.is_null() {
        let next = unsafe { (*chunk).next };
        if !next.is_null() {
            unsafe { (*next).prev = new_chunk };
        }
        unsafe {
            (*new_chunk).next = next;
            (*chunk).next = new_chunk;
            (*new_chunk).root = (*chunk).root;
        }
    } else {
        unsafe {
            (*new_chunk).next = core::ptr::null_mut();
            (*new_chunk).root = new_chunk;
        }
    }

    if list_ix == 0 {
        unsafe {
            (*b).chunks[0] = new_chunk;
            (*b).pos = size;
            (*b).size = chunk_size;
        }
    } else {
        let root = unsafe { (*b).chunks[1] };
        unsafe { (*b).pushed_size += size };
        if root.is_null() {
            unsafe { (*b).chunks[1] = new_chunk };
        } else if unsafe { (*root).size } < chunk_size {
            // Swap root and self if necessary, we should have bailed out
            // in the search loop in the first iteration so `new_chunk` should
            // directly follow `root`.
            // HACK: This ends up with `chunks[1]` entries having inconsistent
            // `ufbxi_buf_chunk.root` pointers but other code only reads `chunks[1].root`
            // TODO: Move roots out of the chunks?
            ufbx_assert!(unsafe { (*root).next } == new_chunk);
            ufbx_assert!(unsafe { (*new_chunk).prev } == root);
            if !unsafe { (*new_chunk).next }.is_null() {
                unsafe { (*(*new_chunk).next).prev = root };
            }
            unsafe {
                (*root).next = (*new_chunk).next;
                (*new_chunk).next = root;
                (*new_chunk).prev = core::ptr::null_mut();
                (*new_chunk).root = new_chunk;
                (*b).chunks[1] = new_chunk;
            }
        }
        unsafe { (*new_chunk).pushed_pos = size };
    }

    (unsafe { chunk_data(new_chunk) }) as *mut c_void
}

// ufbx.c:4026-4079 `ufbxi_push_size`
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
    let b: *mut Buf = view.get();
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
        // SAFETY: `b` is the view's write-provenance pointer to a live `Buf`
        // (the mint); reading its live stored allocator back-pointer.
        let ator = unsafe { (*b).ator };
        ufbxi_check_return_err_msg!(
            unsafe { crate::native::error::ErrorView::from_ptr((*ator).error) },
            // SAFETY: `ator` is the buf's live allocator; reading its alloc
            // counters.
            unsafe { (*ator).num_allocs < (*ator).max_allocs },
            core::ptr::null_mut(),
            "Allocation limit exceeded",
            "ator->num_allocs < ator->max_allocs"
        );
        // SAFETY: `ator` is the buf's live allocator; bumping its alloc count.
        unsafe { (*ator).num_allocs += 1 };
    }

    // C-parity: size_t add wraps in C; keep wrapping semantics (checklist #2).
    // SAFETY: `b` is the live `Buf`; updating its item count.
    unsafe { (*b).num_items = (*b).num_items.wrapping_add(n) };

    // Align to the natural alignment based on the size
    let align_mask = size_align_mask(size);
    // SAFETY: `b` is the live `Buf`; reading its current push position.
    let pos = align_to_mask(unsafe { (*b).pos }, align_mask);

    // SAFETY: `b` is the live `Buf`; reading its `unordered` flag and position.
    if !unsafe { (*b).unordered } && pos != unsafe { (*b).pos } {
        // Alignment mismatch in an unordered block. Align to 16 bytes to guarantee
        // sufficient alignment for anything afterwards and mark the padding.
        // If we overflow the current block we don't need to care as the block
        // boundaries are not contiguous.
        // NOTE(ufbx-rs-native): the C comment says "unordered"; the guarded path
        // is the `!b->unordered` (ordered) one.
        // SAFETY: `b` is the live `Buf`; reading its current position.
        let pos = align_to_mask(unsafe { (*b).pos }, 0xf);
        // C-parity: `b->size - pos` (ufbx.c:4058) wraps if the 16-aligned
        // position passed the chunk end, yielding a huge value that would make
        // the `<=` check PASS — identical to C. Unreachable in practice: chunk
        // sizes are 16-aligned, so `pos <= b->size` always. Do not replace this
        // with a checked subtraction: that would diverge from C.
        // SAFETY: `b` is the live `Buf`; reading its current chunk size.
        if total < usize::MAX - 16 && total + 16 <= unsafe { (*b).size }.wrapping_sub(pos) {
            // SAFETY: `b` is the live `Buf`; `chunks[0]` is its live active
            // chunk (`pos != b.pos` means `b.pos` is unaligned hence nonzero,
            // so a prior push installed `chunks[0]`).
            let chunk = unsafe { (*b).chunks[0] };
            // C reserves `16 + total` bytes at `pos`: the `ufbxi_buf_padding`
            // record first, then the block it returns. Carrying that span as
            // one run makes both the record placement and C's `+ 16` skip
            // bounds-checked projections of it.
            // SAFETY: `chunk_data(chunk).add(pos)` lands inside the active
            // chunk's `data` array — `pos` is 16-aligned and `pos + 16 + total
            // <= b.size == chunk->size` by the check above (which also rules
            // out the `16 + total` overflow) — so the run covers `16 + total`
            // allocated, write-capable bytes of that array. Nothing here
            // allocates from or frees the buffer, so the chunk stays live and
            // unmoved for the run's whole use.
            let region =
                unsafe { Run::<u8>::from_raw_parts(chunk_data(chunk).add(pos), 16 + total) };
            let padding = region.subrun(0, 16).as_mut_ptr() as *mut BufPadding;
            // SAFETY: `padding` is the run's first 16 bytes, `BufPadding`-sized
            // (const-asserted above) and 8-aligned (`chunk_data` is 8-aligned
            // and `pos` is 16-aligned); `b`/`chunk` are the live `Buf` and its
            // active chunk.
            unsafe {
                (*padding).original_pos = (*b).pos;
                (*padding).prev_padding = (*chunk).padding_pos;
                (*chunk).padding_pos = pos + 16 + 1;
                (*b).pos = pos + 16 + total;
            }
            region.subrun(16, total).as_mut_ptr() as *mut c_void
        } else {
            push_size_new_block(view, total)
        }
    } else {
        // Try to push to the current block. Allocate a new block
        // if the aligned size doesn't fit.
        // C-parity: `b->size - pos` (ufbx.c:4072) wraps when `pos > b->size`
        // (aligned past the chunk end), yielding a huge value that would make
        // the `<=` check PASS — identical to C. Unreachable in practice: chunk
        // sizes are 16-aligned and `align_mask <= 15`, so `pos <= b->size`
        // always. Do not replace this with a checked subtraction: that would
        // diverge from C.
        // SAFETY: `b` is the live `Buf`; reading its current chunk size.
        if total <= unsafe { (*b).size }.wrapping_sub(pos) {
            // SAFETY: `b` is the live `Buf`; `total >= 1` (size > 0, n > 0) and
            // the check above force `b.size >= 1`, so `chunks[0]` is the live
            // active chunk (`b.size == chunks[0]->size`, 0 only when null), and
            // `pos + total <= b.size` keeps the returned pointer in-bounds of
            // its `data` array.
            unsafe { (*b).pos = pos + total };
            (unsafe { chunk_data((*b).chunks[0]).add(pos) }) as *mut c_void
        } else {
            push_size_new_block(view, total)
        }
    }
}

// ufbx.c:4081-4112 `ufbxi_push_size_fast`
//
// Safe fn: the buf handle carries its own liveness and write-provenance in the
// type (the `BufView` mint invariant), and the allocator this reaches is the
// buf's stored back-pointer — the same standing `push_size` and the `BufView`
// push family rely on. The returned block is uninitialized memory handed back
// as a raw pointer; DEREFERENCING it is the caller's obligation, under its own
// narrow `unsafe`. The raw field ops below carry their own per-leaf vouches.
//
// The `size > 0 && n > 0` domain (ufbx.c:4084-4085) is a CALLER contract that
// the signature cannot carry: C states it with `ufbxi_regression_assert`, so
// outside `UFBX_REGRESSION` a `size == 0` / `n == 0` call reaches
// `b->chunks[0]->data + pos` with `total == 0`, and on a buf that owns no chunk
// yet (`b.size == 0`, `chunks[0] == NULL`) that is C's own `NULL + 16`.
// `ufbxi_push_size` is the entry point that tolerates `n == 0` (ufbx.c:4029, it
// returns the shared zero-size buffer); the fast path deliberately does not.
// Since the safe signature admits those arguments, the fast-path return below
// forms its pointer with wrapping arithmetic instead of `chunk_data`'s
// in-bounds `add`: inside the domain the two are the same address, and outside
// it the Rust stays defined (and bit-identical to what C computes) rather than
// resting on an unenforced precondition. The result is still never
// dereferenced there — a zero-item push has no items to write.
#[inline(always)]
pub(crate) fn push_size_fast(view: &BufView, size: usize, n: usize) -> *mut c_void {
    let b: *mut Buf = view.get();
    // Always succeed with an empty non-NULL buffer for empty allocations
    ufbxi_regression_assert!(size > 0);
    ufbxi_regression_assert!(n > 0);

    let total = size.wrapping_mul(n);
    ufbxi_regression_assert!(!does_overflow(total, size, n));

    #[cfg(feature = "regression")]
    {
        // SAFETY: `b` is the view's write-provenance pointer to a live `Buf`
        // (the mint); reading its live stored allocator back-pointer.
        let ator = unsafe { (*b).ator };
        ufbxi_check_return_err_msg!(
            unsafe { crate::native::error::ErrorView::from_ptr((*ator).error) },
            // SAFETY: `ator` is the buf's live allocator; reading its alloc
            // counters.
            unsafe { (*ator).num_allocs < (*ator).max_allocs },
            core::ptr::null_mut(),
            "Allocation limit exceeded",
            "ator->num_allocs < ator->max_allocs"
        );
        // SAFETY: `ator` is the buf's live allocator; bumping its alloc count.
        unsafe { (*ator).num_allocs += 1 };
    }

    // C-parity: size_t add wraps in C; keep wrapping semantics (checklist #2).
    // SAFETY: `b` is the live `Buf`; updating its item count.
    unsafe { (*b).num_items = (*b).num_items.wrapping_add(n) };

    // Homogeneous arrays should always be aligned
    // SAFETY: `b` is the live `Buf`; reading its current push position.
    let pos = unsafe { (*b).pos };
    ufbxi_regression_assert!((pos & size_align_mask(size)) == 0);

    // Try to push to the current block. Allocate a new block
    // if the aligned size doesn't fit.
    // C-parity: `b->size - pos` unsigned arithmetic as in `ufbxi_push_size`
    // (see the comment there: a wrap would make the `<=` check PASS, as in C;
    // unreachable since `pos <= b->size` always holds).
    // SAFETY: `b` is the live `Buf`; reading its current chunk size.
    if total <= unsafe { (*b).size }.wrapping_sub(pos) {
        // SAFETY: `b` is the live `Buf`; updating its push position and reading
        // its active chunk pointer. In the documented domain (size > 0, n > 0)
        // `total >= 1`, so the check above forces `b.size >= 1` and `chunks[0]`
        // is the live active chunk (`b.size == chunks[0]->size`, 0 only when
        // null), `pos + total <= b.size` keeps the address in-bounds of its
        // `data` array, and the offsets below are `chunk_data(..).add(pos)`.
        // Outside the domain the wrapping form keeps this defined (see the
        // header comment) — no chunk is dereferenced either way.
        unsafe { (*b).pos = pos + total };
        (unsafe { (*b).chunks[0] } as *mut u8)
            .wrapping_add(size_of::<BufChunk>())
            .wrapping_add(pos) as *mut c_void
    } else {
        push_size_new_block(view, total)
    }
}

// ufbx.c:4114-4119 `ufbxi_push_size_zero`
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

// ufbx.c:4121-4131 `ufbxi_push_size_copy`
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

// ufbx.c:4133-4143 `ufbxi_push_size_copy_fast`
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

// ufbx.c:4145-4178 `ufbxi_buf_free_unused`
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
    let b: *mut Buf = view.get();
    // SAFETY: `b` is the view's write-provenance pointer to a live `Buf` (the
    // mint); its `unordered` flag and `chunks[0]` head are initialized, every
    // `Buf` reaching this fn being one the port constructed (context init /
    // zeroed construction), which is the same per-field assertion each
    // generated read accessor makes.
    ufbx_assert!(!unsafe { (*b).unordered });

    // SAFETY: `b` is the live `Buf`; reading its active chunk.
    let chunk = unsafe { (*b).chunks[0] };
    if chunk.is_null() {
        return;
    }

    // SAFETY: `(*b).ator` is `b`'s live stored allocator back-pointer (the
    // `Buf` construction invariant, the same standing the `BufView` push family
    // relies on), owned by the enclosing context — write-capable provenance
    // alive for the rest of this call.
    let ator = unsafe { AllocatorView::from_ptr((*b).ator) };

    // SAFETY: `chunk` is `b`'s non-null active chunk (checked above); its
    // `->next` chain holds live chunks allocated from `ator` — the
    // `free_chunk` contract for each, freed on its own iteration only.
    for c in unsafe { ChunkIter::forward((*chunk).next) } {
        unsafe { free_chunk(ator, c) };
    }
    // SAFETY: `chunk` is `b`'s live active chunk; unlinking its freed tail.
    unsafe { (*chunk).next = core::ptr::null_mut() };

    // SAFETY: `chunk` and its `->prev` chain are live chunks of `b` allocated
    // from `ator` (the `free_chunk` contract); `b` is the live `Buf` whose
    // own fields the loop rewinds.
    // C: `while (b->pos == 0 && chunk)` — the link is read before the free.
    let mut chunks = unsafe { ChunkIter::backward(chunk) };
    while unsafe { (*b).pos } == 0 {
        let Some(c) = chunks.next() else {
            break;
        };
        let prev = c.prev();
        unsafe { free_chunk(ator, c) };
        unsafe { (*b).chunks[0] = prev };
        if !prev.is_null() {
            unsafe {
                (*prev).next = core::ptr::null_mut();
                (*b).pos = (*prev).pushed_pos;
                (*b).size = (*prev).size;
            }
        } else {
            unsafe {
                (*b).pos = 0;
                (*b).size = 0;
            }
        }
    }
}

// ufbx.c:4180-4267 `ufbxi_pop_size`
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
// dereferences the null `chunks[0]`/`->prev` (ufbx.c:4206, 4212) and crashes;
// here the same condition is a panic.
#[inline(never)]
pub(crate) unsafe fn pop_size(view: &BufView, size: usize, n: usize, dst: *mut c_void, peek: bool) {
    let b: *mut Buf = view.get();
    // SAFETY: `b` is the view's write-provenance pointer to a live `Buf` (the
    // mint); reading its `unordered` flag and `num_items`.
    ufbx_assert!(!unsafe { (*b).unordered });
    ufbx_assert!(size > 0);
    ufbx_assert!(unsafe { (*b).num_items } >= n);
    if !peek {
        // C-parity: size_t sub wraps in C; keep wrapping semantics (checklist #2).
        // SAFETY: `b` is the live `Buf`; decrementing its item count.
        unsafe { (*b).num_items = (*b).num_items.wrapping_sub(n) };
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
        // SAFETY (every access in this copying pop loop): `b` is the live `Buf`;
        // `chunk` starts at its active `chunks[0]` and walks the `->prev` chain,
        // each a live `BufChunk` whose `data` array holds `pushed_pos`/`pos`
        // valid bytes; `chunk_data(chunk).add(pos)` reads inside that array, and
        // the destination of each `copy_nonoverlapping` is a checked sub-run of
        // `out`, so every copy stays in bounds of two distinct objects. The
        // asserts in the whole-chunk arm keep the walk off a null chunk.
        let mut pos = unsafe { (*b).pos };
        let mut chunk = unsafe { (*b).chunks[0] };
        loop {
            if bytes_left <= pos {
                // Rest of the data is in this single chunk
                pos -= bytes_left;
                if !peek {
                    unsafe { (*b).pos = pos };
                }
                // C: `ptr -= bytes_left` — the remaining bytes are the run's
                // leading `bytes_left`.
                if bytes_left > 0 {
                    let dst_ptr = out.subrun(0, bytes_left).as_mut_ptr();
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            chunk_data(chunk).add(pos),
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
                ufbx_assert!(!chunk.is_null());
                ufbx_assert!(!unsafe { (*chunk).prev }.is_null());
                // C: `ptr -= chunk_pos; bytes_left -= chunk_pos;` — this
                // chunk's bytes land at the new `bytes_left` offset.
                bytes_left -= pos;
                let dst_ptr = out.subrun(bytes_left, pos).as_mut_ptr();
                unsafe { core::ptr::copy_nonoverlapping(chunk_data(chunk), dst_ptr, pos) };
                if !peek {
                    unsafe {
                        (*chunk).pushed_pos = 0;
                        chunk = (*chunk).prev;
                        (*b).chunks[0] = chunk;
                        (*b).size = (*chunk).size;
                    }
                } else {
                    chunk = unsafe { (*chunk).prev };
                }
                pos = unsafe { (*chunk).pushed_pos };
            }
        }
    } else {
        // SAFETY (every access in this discarding pop loop): `b` is the live
        // `Buf`; `chunk` starts at its active `chunks[0]` and walks the `->prev`
        // chain of live `BufChunk`s. No data is copied (null `dst`). The
        // asserts in the whole-chunk arm keep the walk off a null chunk.
        let mut pos = unsafe { (*b).pos };
        let mut chunk = unsafe { (*b).chunks[0] };
        loop {
            if bytes_left <= pos {
                // Rest of the data is in this single chunk
                pos -= bytes_left;
                if !peek {
                    unsafe { (*b).pos = pos };
                }
                break;
            } else {
                // Pop the whole chunk
                // As in the copying loop: this chunk and its predecessor
                // must exist.
                ufbx_assert!(!chunk.is_null());
                ufbx_assert!(!unsafe { (*chunk).prev }.is_null());
                bytes_left -= pos;
                if !peek {
                    unsafe {
                        (*chunk).pushed_pos = 0;
                        chunk = (*chunk).prev;
                        (*b).chunks[0] = chunk;
                        (*b).size = (*chunk).size;
                    }
                } else {
                    chunk = unsafe { (*chunk).prev };
                }
                pos = unsafe { (*chunk).pushed_pos };
            }
        }
    }

    if !peek {
        // Check if we need to rewind past some alignment padding
        // SAFETY: `b` is the live `Buf`; reading its active chunk.
        let chunk = unsafe { (*b).chunks[0] };
        if !chunk.is_null() {
            // SAFETY: `b` is the live `Buf` and `chunk` is its non-null active
            // `BufChunk`; reading the current position and padding offset.
            let pos = unsafe { (*b).pos };
            let padding_pos = unsafe { (*chunk).padding_pos };
            if pos < padding_pos {
                ufbx_assert!(pos + 1 == padding_pos);
                // SAFETY: `padding_pos - 1` is one past the END of the 16-byte
                // `BufPadding` record `push_size` wrote (it set `padding_pos =
                // pos + 16 + 1` with the record at `pos`), so
                // `chunk_data(chunk).add(padding_pos - 1 - 16)` addresses the
                // record's in-bounds start inside `chunk`'s `data` array;
                // reading its saved fields and writing them back into
                // `b`/`chunk`.
                let padding =
                    unsafe { chunk_data(chunk).add(padding_pos - 1 - 16) } as *mut BufPadding;
                unsafe {
                    (*b).pos = (*padding).original_pos;
                    (*chunk).padding_pos = (*padding).prev_padding;
                }
            }
        }

        // Immediately free popped items if all the allocations are huge
        // as it means we want to have dedicated allocations for each push.
        // SAFETY: `b` is the live `Buf` and `(*b).ator` its live allocator;
        // reading `huge_size`.
        if unsafe { (*(*b).ator).huge_size } <= 1 {
            buf_free_unused(view);
        }
    }
}

// ufbx.c:4269-4275 `ufbxi_push_pop_size`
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

// ufbx.c:4277-4283 `ufbxi_push_peek_size`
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

// ufbx.c:4285-4304 `ufbxi_buf_free`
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
    let buf: *mut Buf = buf.get();
    // C: `ufbxi_nounroll` — optimizer pragma, no Rust analogue (platform.rs).
    // SAFETY: `buf` is the view's write-provenance pointer to a live `Buf`
    // (the mint); the fields touched here — `chunks` and `ator` — are
    // initialized, every `Buf` reaching this fn being one the port constructed
    // (context init / zeroed construction), which is the same per-field
    // assertion each generated read accessor makes. Each `chunks[i]` head and
    // the chain from its `->root` are live chunks allocated from `(*buf).ator`
    // (the `Buf` construction invariant, the same standing the `BufView` push
    // family relies on) — the `free_chunk` contract for each. That stored
    // allocator back-pointer addresses an `Allocator` alive and write-capable
    // for the duration of this call: a context field, or the caller's own stack
    // copy, as in `release_ref`, which rewrites `buf.ator` to a stack
    // `Allocator` precisely because the `Refcount` holding the original is
    // allocated from the very buffer being freed — the `AllocatorView` mint. It
    // is reached only where a chunk list is non-empty, matching C, which touches
    // `buf->ator` only through the `ufbxi_free_size` calls in the loop body.
    for i in 0..2usize {
        let chunk = unsafe { (*buf).chunks[i] };
        if !chunk.is_null() {
            let ator = unsafe { AllocatorView::from_ptr((*buf).ator) };
            for c in unsafe { ChunkIter::forward((*chunk).root) } {
                unsafe { free_chunk(ator, c) };
            }
        }
        unsafe { (*buf).chunks[i] = core::ptr::null_mut() };
    }
    // SAFETY: `buf` is the live `Buf`; resetting its inline state fields.
    unsafe {
        (*buf).pos = 0;
        (*buf).size = 0;
        (*buf).num_items = 0;
    }
}

// ufbx.c:4306-4351 `ufbxi_buf_clear`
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
    let buf: *mut Buf = view.get();
    // Only unordered or clearable buffers can be cleared
    // SAFETY: `buf` is the view's write-provenance pointer to a live `Buf`
    // (the mint); its `unordered`/`clearable` flags are initialized, every
    // `Buf` reaching this fn being one the port constructed (context init /
    // zeroed construction).
    ufbx_assert!(!unsafe { (*buf).unordered } || unsafe { (*buf).clearable });

    // Free the memory if using ASAN
    // SAFETY: `buf` is the live `Buf` and `(*buf).ator` its live allocator,
    // both initialized by the port's `Buf` construction; reading `huge_size`.
    if unsafe { (*(*buf).ator).huge_size } <= 1 {
        buf_free(view);
        return;
    }

    // Reset the non-huge chunks as `chunk->next` is always free.
    // SAFETY: `buf` is the live `Buf`; `chunks[0]` and its `->root` are live
    // `BufChunk`s of the non-huge list. Resetting the buf to its root chunk.
    let chunk = unsafe { (*buf).chunks[0] };
    if !chunk.is_null() {
        let root = unsafe { (*chunk).root };
        unsafe {
            (*buf).chunks[0] = root;
            (*buf).pos = 0;
            (*buf).size = (*root).size;
        }
    }
    // SAFETY: `buf` is the live `Buf`; resetting its item/pushed counters.
    unsafe {
        (*buf).num_items = 0;
        (*buf).pushed_size = 0;
    }

    // Huge chunks are always sorted by descending size and
    // `chunks[1]` points to the largest one.
    // SAFETY: `buf` is the live `Buf`; reading the huge-list head.
    let huge = unsafe { (*buf).chunks[1] };
    if !huge.is_null() {
        // Reset the first N ones that are tracked.
        // SAFETY: `huge` heads the live `->next` chain of `buf`'s huge list,
        // allocated from `(*buf).ator` (the `free_chunk` contract below).
        let mut chunks = unsafe { ChunkIter::forward(huge) };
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
        if !huge.is_null() {
            // SAFETY: `huge` is non-null here only because the reset loop ran
            // the full `HUGE_MAX_SCAN` iterations, so its `->prev` is the last
            // tracked live `BufChunk` (non-null); unlinking the tail from it.
            unsafe { (*(*huge).prev).next = core::ptr::null_mut() };
            // SAFETY: `(*buf).ator` is the buf's live stored allocator
            // back-pointer into the enclosing context (the `Buf` construction
            // invariant) — write-capable provenance, alive for this call.
            let ator = unsafe { AllocatorView::from_ptr((*buf).ator) };
            // SAFETY: the unreachable tail is a live chain allocated from
            // `ator`; each chunk is freed on its own iteration only.
            for c in unsafe { ChunkIter::forward(huge) } {
                unsafe { free_chunk(ator, c) };
            }
        }
    }
}

// ufbx.c:4353-4361 typed wrappers. The C macros cast `ufbxi_push_size` &co to
// `type*` with `sizeof(type)`; the Rust mapping is generic `#[inline(always)]`
// fns (PORTING.md "Macros & feature gates": expression macros → inline fns).
// `ufbxi_maybe_null` is a clang-analyzer annotation — no Rust analogue.

// ufbx.c:4353 `#define ufbxi_push(b, type, n)`
#[inline(always)]
pub(crate) fn push<T>(b: &BufView, n: usize) -> *mut T {
    (push_size(b, size_of::<T>(), n)) as *mut T
}

// ufbx.c:4354 `#define ufbxi_push_zero(b, type, n)`
#[inline(always)]
pub(crate) fn push_zero<T>(b: &BufView, n: usize) -> *mut T {
    (push_size_zero(b, size_of::<T>(), n)) as *mut T
}

// ufbx.c:4355 `#define ufbxi_push_copy(b, type, n, data)`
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

// ufbx.c:4356 `#define ufbxi_push_copy_fast(b, type, n, data)`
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

// ufbx.c:4357 `#define ufbxi_push_fast(b, type, n)`
#[inline(always)]
pub(crate) fn push_fast<T>(b: &BufView, n: usize) -> *mut T {
    push_size_fast(b, size_of::<T>(), n) as *mut T
}

// ufbx.c:4358 `#define ufbxi_pop(b, type, n, dst)`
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

// ufbx.c:4359 `#define ufbxi_peek(b, type, n, dst)`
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

// ufbx.c:4360 `#define ufbxi_push_pop(dst, src, type, n)`
//
// The returned run holds whatever bytes were popped: reading it as `T` is the
// caller's (raw-pointer) obligation, as for any push result.
#[inline(always)]
pub(crate) fn push_pop<T>(dst: &BufView, src: &BufView, n: usize) -> *mut T {
    push_pop_size(dst, src, size_of::<T>(), n) as *mut T
}

// ufbx.c:4361 `#define ufbxi_push_peek(dst, src, type, n)`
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
                for c in ChunkIter::forward((*chunk).root) {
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
