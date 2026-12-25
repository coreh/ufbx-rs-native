//! Port of the `// -- Hash functions` banner section (ufbx.c:4710-4829) and
//! the `// -- Hash map` banner section (ufbx.c:4364-4708: ufbxi_map struct,
//! AA-tree overflow storage, open-addressing Robin Hood grow/find/insert, the
//! `ufbxi_map_cmp_*` comparators). The hash functions are kept first in this
//! module; the hash map follows below them.
#![allow(dead_code, unused_macros, unused_imports)]
use crate::native::view::{view_project_mut, View};
use core::ffi::c_void;
use core::mem::size_of;

use crate::native::allocator::{
    alloc, free, free_ator, ufbx_free, ufbx_malloc, Allocator, AllocatorView,
};
use crate::native::buf::{buf_free, push, Buf, BufView};
use crate::native::error::{ufbxi_check_return_err, ufbxi_check_return_err_msg};
use crate::native::platform::{
    ufbx_assert, ufbxi_maybe_null, ufbxi_regression_assert, MAP_MAX_SCAN,
};
use crate::native::view::{view_project, view_read, view_write, Run};
use crate::prelude::Ref;

// ufbx.c:4696-4699 `ufbxi_ptr_id` — key type of the hash-map unit; kept up
// here (out of C declaration order) because `ufbxi_hash_ptr_id` takes it by
// value. The comparator
// `ufbxi_map_cmp_ptr_id` (ufbx.c:4701-4708) lives with the map port below.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PtrId {
    pub ptr: usize,
    pub id: u64,
}

// ufbx.c:4712-4737 `ufbxi_hash_string`
#[inline(never)]
pub(crate) fn hash_string(str_: &[u8]) -> u32 {
    let mut length = str_.len();
    let mut offset = 0usize;
    let mut hash = length as u32;
    let seed = 0x9e3779b9u32;
    if length >= 4 {
        loop {
            let word = u32::from_le_bytes([
                str_[offset],
                str_[offset + 1],
                str_[offset + 2],
                str_[offset + 3],
            ]);
            hash = ((hash << 5 | hash >> 27) ^ word).wrapping_mul(seed);
            offset += 4;
            length -= 4;
            if !(length >= 4) {
                break;
            }
        }

        let tail = str_.len() - 4;
        let word = u32::from_le_bytes([str_[tail], str_[tail + 1], str_[tail + 2], str_[tail + 3]]);
        hash = ((hash << 5 | hash >> 27) ^ word).wrapping_mul(seed);
    } else {
        let mut word = 0u32;
        if length >= 1 {
            word |= (str_[0] as u32) << 0;
        }
        if length >= 2 {
            word |= (str_[1] as u32) << 8;
        }
        if length >= 3 {
            word |= (str_[2] as u32) << 16;
        }
        hash = ((hash << 5 | hash >> 27) ^ word).wrapping_mul(seed);
    }
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x7feb352d);
    hash ^= hash >> 15;
    hash
}

// ufbx.c:4740-4787 `ufbxi_hash_string_check_ascii`
// NOTE: _Must_ match `ufbxi_hash_string()`
#[inline(never)]
pub(crate) fn hash_string_check_ascii(str_: &[u8], p_non_ascii: &mut bool) -> u32 {
    let mut length = str_.len();
    let mut offset = 0usize;
    let mut ascii_mask = 0u32;
    let mut zero_mask = 0u32;

    ufbx_assert!(length > 0);

    let mut hash = length as u32;
    let seed = 0x9e3779b9u32;
    if length >= 4 {
        loop {
            let word = u32::from_le_bytes([
                str_[offset],
                str_[offset + 1],
                str_[offset + 2],
                str_[offset + 3],
            ]);
            ascii_mask |= word;
            zero_mask |= 0x80808080u32.wrapping_sub(word);

            hash = ((hash << 5 | hash >> 27) ^ word).wrapping_mul(seed);
            offset += 4;
            length -= 4;
            if !(length >= 4) {
                break;
            }
        }

        let tail = str_.len() - 4;
        let word = u32::from_le_bytes([str_[tail], str_[tail + 1], str_[tail + 2], str_[tail + 3]]);
        ascii_mask |= word;
        zero_mask |= 0x80808080u32.wrapping_sub(word);

        hash = ((hash << 5 | hash >> 27) ^ word).wrapping_mul(seed);
    } else {
        let mut word = 0u32;
        if length >= 1 {
            word |= (str_[0] as u32) << 0;
        }
        if length >= 2 {
            word |= (str_[1] as u32) << 8;
        }
        if length >= 3 {
            word |= (str_[2] as u32) << 16;
        }

        ascii_mask |= word;
        // C-parity: at length == 0 the C shift amount is 32 (UB in C,
        // ufbx.c:4772; masks to `>> 0` on x86/ARM) and would be a debug-build
        // overflow panic here. Unreachable today via the unconditional
        // `ufbx_assert!(length > 0)` above; if that assert is ever feature-
        // gated off (no-assert), this shift must gain a `& 31` mask.
        zero_mask |= (0x80808080u32 >> ((4 - length) * 8)).wrapping_sub(word);

        hash = ((hash << 5 | hash >> 27) ^ word).wrapping_mul(seed);
    }

    // If any character has high bit set or is zero we're not ASCII
    if ((ascii_mask | zero_mask) & 0x80808080u32) != 0 {
        *p_non_ascii = true;
    }

    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x7feb352d);
    hash ^= hash >> 15;

    hash
}

// ufbx.c:4789-4797 `ufbxi_hash32`
#[inline(always)]
pub(crate) fn hash32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    x ^= x >> 16;
    x
}

// ufbx.c:4799-4807 `ufbxi_hash64`
#[inline(always)]
pub(crate) fn hash64(mut x: u64) -> u32 {
    x ^= x >> 32;
    x = x.wrapping_mul(0xd6e8feb86659fd93);
    x ^= x >> 32;
    x = x.wrapping_mul(0xd6e8feb86659fd93);
    x ^= x >> 32;
    x as u32
}

// ufbx.c:4809-4820 `ufbxi_hash_uptr`
// The C three-way `UFBXI_UINTPTR_SIZE` fork (8 / 4 / unknown-at-preprocess)
// maps to `target_pointer_width` cfgs; the runtime-sizeof fallback branch
// (CHERI targets, ufbx.c:862) has no rustc analogue — the byte-hash arm below
// preserves its behavior for any other pointer width.
#[inline(always)]
pub(crate) fn hash_uptr(ptr: usize) -> u32 {
    #[cfg(target_pointer_width = "64")]
    {
        hash64(ptr as u64)
    }
    #[cfg(target_pointer_width = "32")]
    {
        hash32(ptr as u32)
    }
    #[cfg(not(any(target_pointer_width = "64", target_pointer_width = "32")))]
    {
        // C fallback: hash the pointer's bytes.
        hash_string(&ptr.to_ne_bytes())
    }
}

// ufbx.c:4822-4826 `ufbxi_hash_ptr_id`
#[inline(always)]
pub(crate) fn hash_ptr_id(id: PtrId) -> u32 {
    // Trivial reduction is fine: Only `ptr` or `id` is defined.
    hash_uptr(id.ptr) ^ hash64(id.id)
}

// ufbx.c:4828 `#define ufbxi_hash_ptr(ptr) ufbxi_hash_uptr((uintptr_t)(ptr))`
macro_rules! hash_ptr {
    ($ptr:expr) => {
        $crate::native::hash::hash_uptr(($ptr) as usize)
    };
}
pub(crate) use hash_ptr;

// -- Hash map (ufbx.c:4364-4708)
//
// The actual element comparison is left to the user of `ufbxi_map`, see usage below.
//
// NOTES:
//   ufbxi_map_insert() does not support duplicate values, use find first if duplicates are possible!
//   Inserting duplicate elements fails with an assertion if `UFBX_REGRESSION` is enabled.

// ufbx.c:4374 `typedef int ufbxi_cmp_fn(void *user, const void *a, const void *b);`
pub(crate) type CmpFn =
    unsafe extern "C" fn(user: *mut c_void, a: *const c_void, b: *const c_void) -> i32;

// ufbx.c:4372-4379 `ufbxi_aa_node`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct AaNode {
    left: Option<Ref<AaNode>>,
    right: Option<Ref<AaNode>>,
    pub level: u32,
    pub index: u32,
}

// Typed interior-mutable VIEW over an `AaNode` living in a map's `aa_buf`
// arena, reinterpreted in place.
pub(crate) type AaNodeView = crate::native::view::View<AaNode>;

impl AaNodeView {
    #[inline(always)]
    fn left_ref(&self) -> Option<Ref<AaNode>> {
        view_read!(self, left)
    }
    #[inline(always)]
    fn right_ref(&self) -> Option<Ref<AaNode>> {
        view_read!(self, right)
    }
    #[inline(always)]
    pub(crate) fn level(&self) -> u32 {
        view_read!(self, level)
    }
    #[inline(always)]
    pub(crate) fn index(&self) -> u32 {
        view_read!(self, index)
    }
    #[inline(always)]
    fn set_left(&self, left: Option<Ref<AaNode>>) {
        view_write!(self, left, left)
    }
    #[inline(always)]
    fn set_right(&self, right: Option<Ref<AaNode>>) {
        view_write!(self, right, right)
    }
    #[inline(always)]
    pub(crate) fn set_level(&self, level: u32) {
        view_write!(self, level, level)
    }
    #[inline(always)]
    pub(crate) fn set_index(&self, index: u32) {
        view_write!(self, index, index)
    }

    // The nullable child links as views: a link is null or points at another
    // node of the same AA tree, pushed into the same `aa_buf` arena, so it
    // stays alive and unmoved for as long as the receiver's own view does.
    #[inline(always)]
    fn left_view(&self) -> Option<&AaNodeView> {
        self.left_ref().map(Ref::view)
    }
    #[inline(always)]
    fn right_view(&self) -> Option<&AaNodeView> {
        self.right_ref().map(Ref::view)
    }
}

// ufbx.c:4381-4399 `ufbxi_map`
// C-parity: `cmp_fn` is a plain (never-null after `ufbxi_map_init`) function
// pointer in C; `Option` here only so a zero-initialized map (C callers memset
// the containing context) is representable — call sites `expect` it: where C
// would call through a null pointer, the port panics.
// NOT `Copy`/`Clone`: owns its allocations (`items`/`entries`, freed by
// `map_free`) — see PORTING.md "Copy vs non-Copy structs".
#[repr(C)]
pub(crate) struct Map {
    pub ator: *mut Allocator,
    pub data_size: usize,

    pub items: *mut c_void,
    pub entries: *mut u64,
    pub mask: u32,

    pub capacity: u32,
    pub size: u32,

    pub cmp_fn: Option<CmpFn>,
    pub cmp_user: *mut c_void,

    aa_buf: Buf,
    aa_root: Option<Ref<AaNode>>,
}

crate::native::zeroed::zeroable_struct! {
    Map { ator, data_size, items, entries, mask, capacity, size, cmp_fn, cmp_user, aa_buf, aa_root }
}

// Typed interior-mutable VIEW over an owned `Map` field, reinterpreted in place.
// Read-only leaf getters for the sites that inspect an owned map's size/items.
pub(crate) type MapView = crate::native::view::View<Map>;

impl MapView {
    #[inline(always)]
    pub(crate) fn size(&self) -> u32 {
        view_read!(self, size)
    }
    #[inline(always)]
    pub(crate) fn capacity(&self) -> u32 {
        view_read!(self, capacity)
    }
    #[inline(always)]
    pub(crate) fn items(&self) -> *mut core::ffi::c_void {
        view_read!(self, items)
    }
    #[inline(always)]
    pub(crate) fn entries(&self) -> *mut u64 {
        view_read!(self, entries)
    }
    #[inline(always)]
    pub(crate) fn mask(&self) -> u32 {
        view_read!(self, mask)
    }
    /// The allocator the map was initialized with.
    #[inline(always)]
    pub(crate) fn ator_view(&self) -> &AllocatorView {
        // SAFETY: `ufbxi_map_init` stores a live allocator that outlives the map.
        unsafe { AllocatorView::from_ptr(self.ator()) }
    }
    #[inline(always)]
    pub(crate) fn ator(&self) -> *mut Allocator {
        view_read!(self, ator)
    }
    #[inline(always)]
    pub(crate) fn cmp_fn(&self) -> Option<CmpFn> {
        view_read!(self, cmp_fn)
    }
    #[inline(always)]
    pub(crate) fn cmp_user(&self) -> *mut c_void {
        view_read!(self, cmp_user)
    }
    #[inline(always)]
    pub(crate) fn data_size(&self) -> usize {
        view_read!(self, data_size)
    }
    #[inline(always)]
    pub(crate) fn set_size(&self, size: u32) {
        view_write!(self, size, size)
    }
    /// The allocator back-pointer of the map's own AA-tree overflow buffer
    /// (the private allocator `map_init` installs under regression).
    #[cfg(feature = "regression")]
    #[inline(always)]
    fn aa_buf_ator(&self) -> *mut Allocator {
        // SAFETY: the receiver views a live `Map` (its mint invariant);
        // `aa_buf` is the map's own `ufbxi_buf` field and this reads exactly
        // that buffer's allocator back-pointer.
        unsafe { (*self.get()).aa_buf.ator }
    }
    /// Publish the entry/item window of a freshly built block.
    ///
    /// # Safety
    /// `items` has room for `capacity` items, the first `size()` of them copied over,
    /// and `entries` holds `mask + 1` initialized slots, both within one block of
    /// `data_size` bytes from the map's allocator. The previous block is freed.
    #[inline(always)]
    unsafe fn set_storage(
        &self,
        items: *mut c_void,
        data_size: usize,
        entries: *mut u64,
        mask: u32,
        capacity: u32,
    ) {
        view_write!(self, items, items);
        view_write!(self, data_size, data_size);
        view_write!(self, entries, entries);
        view_write!(self, mask, mask);
        view_write!(self, capacity, capacity);
    }
    /// Drop the map's entry/item window (`ufbxi_map_free` teardown).
    ///
    /// # Safety
    /// The entry/item block this map named must already have been freed (or
    /// otherwise handed off): this drops the map's last reference to it.
    /// `entries`/`items`/`mask`/`capacity`/`size` are a window safe readers
    /// (`find`/`insert`) trust jointly, so they are reset together here.
    #[inline(always)]
    pub(crate) unsafe fn reset_storage(&self) {
        view_write!(self, entries, core::ptr::null_mut());
        view_write!(self, items, core::ptr::null_mut());
        // C: `map->mask = map->capacity = map->size = 0;` — decomposed, C
        // assignment order (rightmost first).
        view_write!(self, size, 0u32);
        view_write!(self, capacity, 0u32);
        view_write!(self, mask, 0u32);
    }
    /// Publish the allocator back-pointer used for map entry allocation and
    /// teardown.
    ///
    /// # Safety
    ///
    /// `ator` must be non-null, retain write-capable provenance, and address a
    /// live, initialized, unmoved `Allocator` through every later map
    /// operation and the final `map_free()`. Every entry/item block reachable
    /// through this map must have been allocated by that allocator. The
    /// overflow-node buffer stores its own allocator pointer, which may differ
    /// from this one in regression builds.
    #[inline(always)]
    pub(crate) unsafe fn set_ator(&self, ator: *mut Allocator) {
        view_write!(self, ator, ator)
    }
    /// Publish the comparator and its user pointer together.
    ///
    /// # Safety
    /// `cmp_user` must be null or address a live value of the type `cmp_fn`
    /// dereferences it as, for as long as the map performs lookups; every
    /// later `find`/`insert` calls `cmp_fn` with exactly this pointer. The pair
    /// is only meaningful jointly, so it has no split leaf setters.
    #[inline(always)]
    pub(crate) unsafe fn set_cmp(&self, cmp_fn: Option<CmpFn>, cmp_user: *mut c_void) {
        view_write!(self, cmp_fn, cmp_fn);
        view_write!(self, cmp_user, cmp_user)
    }
    // `aa_root` — the AA-tree overflow root, nullable, as a typed arena ref.
    #[inline(always)]
    fn aa_root_ref(&self) -> Option<Ref<AaNode>> {
        view_read!(self, aa_root)
    }
    #[inline(always)]
    fn aa_root_view(&self) -> Option<&AaNodeView> {
        self.aa_root_ref().map(Ref::view)
    }
    #[inline(always)]
    fn set_aa_root(&self, aa_root: Option<Ref<AaNode>>) {
        view_write!(self, aa_root, aa_root)
    }
    // `aa_buf` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    fn aa_buf_view(&self) -> &BufView {
        view_project!(self, aa_buf)
    }

    /// The item `ufbxi_map_grow_size_imp` placed at `index`, and `cmp_fn(user, value,
    /// item)` for it.
    ///
    /// # Safety
    /// `index` is an item of the map, `item_size` its element stride, and `value` a
    /// key of the map's own key discipline (see `map_find_size`).
    #[inline(always)]
    unsafe fn cmp_item(
        &self,
        value: *const c_void,
        index: u32,
        item_size: usize,
    ) -> (i32, *mut c_void) {
        // C-parity: C calls through the raw `cmp_fn` pointer without a null check.
        let cmp_fn = self.cmp_fn().expect("map cmp_fn");
        // SAFETY: the item is inside `items` (fn contract), and `cmp_fn` is called
        // with the `cmp_user` stored beside it and two keys of its discipline.
        unsafe {
            let item = (self.items() as *mut u8).add(item_size * index as usize) as *mut c_void;
            (cmp_fn(self.cmp_user(), value, item), item)
        }
    }
}

/// The item type of a [`TypedMap`], with the comparator C gives `ufbxi_map_init()`.
pub(crate) trait MapItem: Copy {
    /// What `ufbxi_map_find()` takes for this map.
    type Key;
    /// C: `cmp_fn(NULL, key, item)`, where C's items start with their key.
    fn cmp(key: &Self::Key, item: &Self) -> i32;
}

/// `const char*` items, compared by address: the strings are interned.
impl MapItem for *const u8 {
    type Key = *const u8;
    #[inline(always)]
    fn cmp(key: &Self::Key, item: &Self) -> i32 {
        map_cmp_const_char_ptr(*key, *item)
    }
}

/// The `ufbxi_cmp_fn` of a [`TypedMap`].
unsafe extern "C" fn map_cmp_item<T: MapItem>(
    user: *mut c_void,
    va: *const c_void,
    vb: *const c_void,
) -> i32 {
    let _ = user; // (void)user
                  // SAFETY: a `TypedMap` is searched with `T::Key` keys only (`KeyedMap`), and
                  // its items are written before they are searched.
    unsafe { T::cmp(&*(va as *const T::Key), &*(vb as *const T)) }
}

/// A [`Map`] that is only ever initialized for, and only ever holds, `T` items: the
/// type C names in the comment next to the field.
#[repr(transparent)]
pub(crate) struct TypedMap<T> {
    map: Map,
    _marker: core::marker::PhantomData<fn() -> T>,
}

impl<T: MapItem> View<TypedMap<T>> {
    /// C: `ufbxi_map_init(map, ator, &ufbxi_map_cmp_*, NULL)`
    ///
    /// # Safety
    /// As for [`map_init`], whose comparator needs no user pointer here.
    #[inline(always)]
    pub(crate) unsafe fn init(&self, ator: &AllocatorView) {
        // SAFETY: forwarded from this fn's contract; the comparator ignores `user`.
        unsafe {
            map_init(
                self.map_view(),
                ator,
                map_cmp_item::<T>,
                core::ptr::null_mut(),
            )
        }
    }
    /// The untyped map, for `map_free()`.
    #[inline(always)]
    pub(crate) fn map_view(&self) -> &MapView {
        view_project_mut!(self, map)
    }
    #[inline(always)]
    pub(crate) fn size(&self) -> u32 {
        self.map_view().size()
    }
    #[inline(always)]
    pub(crate) fn keyed(&self) -> KeyedMap<'_, T, T::Key> {
        // SAFETY: `init` is the only way to give the private map a comparator, and
        // items are only added through the result of this fn.
        unsafe { KeyedMap::new(self.map_view()) }
    }
}

/// A [`MapView`] with its item type and key type attached: C's
/// `ufbxi_map_find(&uc->some_map, type, hash, &key)` names both at every call.
/// The owner states the pairing once, next to the field.
pub(crate) struct KeyedMap<'a, T, K> {
    map: &'a MapView,
    _marker: core::marker::PhantomData<fn(&K) -> T>,
}

impl<T, K> Copy for KeyedMap<'_, T, K> {}

impl<T, K> Clone for KeyedMap<'_, T, K> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<'a, T: Copy, K> KeyedMap<'a, T, K> {
    /// # Safety
    /// `map` must hold only `T` items and be initialized with a comparator that
    /// accepts any `K` value, reading nothing beyond the `K` itself and the bytes
    /// a `String` in it describes. An item that has been written must be a valid
    /// `T`.
    #[inline(always)]
    unsafe fn new(map: &'a MapView) -> Self {
        Self {
            map,
            _marker: core::marker::PhantomData,
        }
    }

    /// C: `ufbxi_map_grow(map, T, min_size)`
    #[inline(always)]
    pub(crate) fn grow(self, min_size: usize) -> bool {
        // SAFETY: `T` is the map's item type (`new`).
        unsafe { map_grow::<T>(self.map, min_size) }
    }

    /// C: `ufbxi_map_find(map, T, hash, key)`; `None` is C's `NULL`.
    #[inline(always)]
    pub(crate) fn find(self, hash: u32, key: &K) -> Option<MapSlot<'a, T, K>> {
        // SAFETY: `T` is the map's item type and `key` is what its comparator
        // expects (`new`).
        let item: *mut T =
            unsafe { map_find::<T>(self.map, hash, key as *const K as *const c_void) };
        self.slot_of(item)
    }

    /// C: `ufbxi_map_insert(map, T, hash, key)`; `None` if the allocation
    /// failed. The item is uninitialized until [`NewMapSlot::set`].
    #[inline(always)]
    #[must_use]
    pub(crate) fn insert(self, hash: u32, key: &K) -> Option<NewMapSlot<'a, T, K>> {
        // SAFETY: as for `find`.
        let item: *mut T =
            unsafe { map_insert::<T>(self.map, hash, key as *const K as *const c_void) };
        self.slot_of(item).map(NewMapSlot)
    }

    /// C: `(T*)map->items` with `map->size` items, in insertion order. As for any run,
    /// every inserted slot must have been [`set`](NewMapSlot::set) before it is read.
    #[inline(always)]
    pub(crate) fn items_run(self) -> crate::native::view::Run<'a, T> {
        // SAFETY: the item array holds `size` slots of the map's item type (`new`).
        unsafe {
            crate::native::view::Run::from_raw_parts(
                self.map.items() as *mut T,
                self.map.size() as usize,
            )
        }
    }

    #[inline(always)]
    fn slot_of(self, item: *mut T) -> Option<MapSlot<'a, T, K>> {
        const { assert!(size_of::<T>() > 0) };
        if item.is_null() {
            return None;
        }
        let index = (item as usize - self.map.items() as usize) / size_of::<T>();
        Some(MapSlot { map: self, index })
    }
}

/// An item of a [`KeyedMap`], as its index: growing the map moves the items, so
/// the address C keeps in `entry` is recomputed on every access.
pub(crate) struct MapSlot<'a, T, K> {
    map: KeyedMap<'a, T, K>,
    index: usize,
}

impl<T, K> Copy for MapSlot<'_, T, K> {}

impl<T, K> Clone for MapSlot<'_, T, K> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<'a, T: Copy, K> MapSlot<'a, T, K> {
    #[inline(always)]
    fn view(self) -> &'a View<T> {
        let map = self.map.map;
        assert!(self.index < map.size() as usize);
        // SAFETY: the map's `items` hold `size` contiguous `T`s, and the
        // assertion bounds the index.
        unsafe { View::<T>::from_ptr((map.items() as *mut T).add(self.index)) }
    }

    /// C: reading `entry->field`, as `entry.get().field`. The item is initialized:
    /// slots come from `find`, or from `NewMapSlot::set`.
    #[inline(always)]
    pub(crate) fn get(self) -> T {
        self.view().copied()
    }

    /// C: assigning the fields of `*entry`.
    #[inline(always)]
    pub(crate) fn set(self, value: T) {
        self.view().write_value(value);
    }
}

/// A freshly inserted, still uninitialized [`MapSlot`].
#[must_use]
pub(crate) struct NewMapSlot<'a, T, K>(MapSlot<'a, T, K>);

impl<'a, T: Copy, K> NewMapSlot<'a, T, K> {
    /// C: assigning the fields of the new `*entry`.
    #[inline(always)]
    pub(crate) fn set(self, value: T) -> MapSlot<'a, T, K> {
        self.0.set(value);
        self.0
    }
}

// ufbx.c:4401-4427 `ufbxi_map_init`
//
// `map` and `ator` are borrows, but `cmp_user` stays an untyped `void *` (C:
// `map->cmp_user`, ufbx.c:4426): it is stored verbatim and handed back to
// `cmp_fn` on every later `find`/`insert`, which may DEREFERENCE it (e.g.
// `map_cmp_vertex` reads a `usize` through it, ufbx.c:30198). No Rust type
// carries that pointee-and-liveness contract, so the obligation is declared
// here rather than silently dropped.
//
// # Safety
//
// `map` must contain no live entry, item, or AA-buffer allocations: it is
// either in its fresh zero-initialized state or has completed `map_free()`.
// Initialization replaces both allocator back-pointers.
//
// `ator` must be initialized and retain write-capable provenance, remain live
// and unmoved through every map operation and the final `map_free()`, and own
// every entry/item allocation the map publishes. Outside regression builds
// its `aa_buf` stores the same pointer for overflow nodes. In regression builds
// the separately allocated AA-buffer allocator has that lifetime established
// internally below.
//
// `cmp_user` must be null or address a live value of the type `cmp_fn`
// dereferences it as, valid for reads for as long as the map is used.
#[inline(never)]
pub(crate) unsafe fn map_init(
    map: &MapView,
    ator: &AllocatorView,
    cmp_fn: CmpFn,
    cmp_user: *mut c_void,
) {
    // SAFETY: `map` has no live allocations and `ator` meets this function's
    // provenance, ownership, and through-`map_free()` lifetime contract. This
    // publication precedes every entry allocation and the AA-buffer allocator
    // selection.
    unsafe { map.set_ator(ator.get()) };
    #[cfg(feature = "regression")]
    {
        // HACK: Maps contain pointers that are not stable between runs, in regression
        // mode this causes instability in allocation patterns due to different AA trees
        // being built, which is a problem in fuzz checks that need to have deterministic
        // allocation counts. We can work around this using a local allocator that doesn't
        // count the allocations.
        {
            let regression_ator = ufbx_malloc(size_of::<Allocator>()) as *mut Allocator;
            ufbx_assert!(!regression_ator.is_null());
            // SAFETY: a fresh, non-null (asserted above) block of
            // `size_of::<Allocator>()` bytes.
            unsafe {
                regression_ator.write(Allocator {
                    name: b"regression\0".as_ptr(),
                    error: ator.error(),
                    huge_size: ator.huge_size(),
                    max_size: usize::MAX,
                    max_allocs: usize::MAX,
                    chunk_max: 0x1000000,
                    ..crate::native::zeroed::zeroed()
                });
            }
            // SAFETY: the freshly allocated regression allocator remains live
            // until `map_free()`, which frees `aa_buf` before freeing it; the
            // zeroed buffer owns no chunks at publication time.
            unsafe { map.aa_buf_view().set_ator(regression_ator) };
        }
    }
    #[cfg(not(feature = "regression"))]
    {
        // SAFETY: `ator` is the map's live allocator and must outlive the map
        // by `map_init`'s construction contract; `aa_buf` is empty here and
        // every later chunk is allocated and freed through this pointer.
        unsafe { map.aa_buf_view().set_ator(ator.get()) };
    }
    // SAFETY: `cmp_user` meets this function's own key/user contract, which is
    // exactly `set_cmp`'s; nothing has looked the map up yet.
    unsafe { map.set_cmp(Some(cmp_fn), cmp_user) };
}

// ufbx.c:4429-4448 `ufbxi_map_free`
#[inline(never)]
pub(crate) fn map_free(map: &MapView) {
    // The typed root is live exactly while its backing `aa_buf` arena is live,
    // so its null reset precedes C's remaining teardown sequence. This keeps
    // it invalid during allocator callbacks dispatched while releasing the
    // arena's chunks; all later field resets retain their C order.
    map.set_aa_root(None);

    #[cfg(feature = "regression")]
    let regression_ator: *mut Allocator = map.aa_buf_ator();

    // `aa_buf` is the map's own AA-tree buffer, freed through the allocator it
    // was allocated from.
    buf_free(map.aa_buf_view());
    // SAFETY: `entries` is the combined entry/item block `map_grow_size_imp`
    // allocated from `map`'s own live allocator with byte length `data_size`
    // (0/null for a never-grown map, whose null `ator` slot mints `None` and
    // which `free` tolerates).
    unsafe {
        free::<u8>(
            AllocatorView::from_ptr_opt(map.ator()),
            map.entries() as *mut u8,
            map.data_size(),
        )
    };
    // SAFETY: the entry/item block was just freed, so dropping the map's last
    // reference to it is the `reset_storage` contract; the resets match C's
    // `map_free` teardown.
    unsafe { map.reset_storage() };

    #[cfg(feature = "regression")]
    {
        if !regression_ator.is_null() {
            // SAFETY: `regression_ator` is the private allocator `map_init`
            // installed under regression, non-null here; freeing then releasing
            // its own backing block matches `map_init`'s `ufbx_malloc`.
            unsafe {
                free_ator(crate::native::allocator::AllocatorView::from_ptr(
                    regression_ator,
                ));
                ufbx_free(regression_ator as *mut c_void, size_of::<Allocator>());
            }
        }
    }
}

// Recursion limit: log2(2^64 / sizeof(ufbxi_aa_node))
// ufbx.c:4451-4489 `ufbxi_aa_tree_insert`
// `ufbxi_recursive_function(..., 59, ...)` (ufbx.c:4452-4453): under
// regression, a thread-local depth guard wraps the recursive body (which C
// splits into `ufbxi_aa_tree_insert_rec`); otherwise the macro is empty and
// the wrapper is a plain call.
//
// # Safety
// `node` must be `None` or the root of this map's own `aa_buf` tree, whose
// links name nodes in that same live arena and whose indices address live map
// items. `value` points at a key of the map's own key discipline — the untyped
// `const void *` the map's `cmp_fn` was initialized for, whose pointees the
// comparator may follow — and `item_size` is that map's element stride. Neither
// is expressible in the signature: the map is key-type-erased in C and stays so
// here (PORTING.md "Fn boundaries take borrows": map key pointees are a
// declared obligation, not safety theater).
#[inline(never)]
pub(crate) unsafe fn aa_tree_insert(
    map: &MapView,
    node: Option<Ref<AaNode>>,
    value: *const c_void,
    index: u32,
    item_size: usize,
) -> Option<Ref<AaNode>> {
    #[cfg(feature = "regression")]
    {
        std::thread_local! {
            static UFBXI_RECURSION_DEPTH: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
        }
        UFBXI_RECURSION_DEPTH.with(|depth| {
            ufbx_assert!(depth.get() < 59);
            depth.set(depth.get() + 1);
        });
        // SAFETY: forwards this fn's key contract (`value` pointing at a key
        // of the map's own key discipline, `item_size` its element stride) to
        // the recursive body.
        let ret = unsafe { aa_tree_insert_rec(map, node, value, index, item_size) };
        UFBXI_RECURSION_DEPTH.with(|depth| depth.set(depth.get() - 1));
        ret
    }
    #[cfg(not(feature = "regression"))]
    {
        // SAFETY: forwards this fn's key contract (`value` pointing at a key
        // of the map's own key discipline, `item_size` its element stride) to
        // the recursive body.
        unsafe { aa_tree_insert_rec(map, node, value, index, item_size) }
    }
}

// The recursive body (attached directly to `ufbxi_aa_tree_insert` in
// non-regression C builds; recursive calls go through the guarded wrapper).
//
// # Safety
// As `aa_tree_insert`: `value` points at a key of the map's own key discipline
// and `item_size` is that map's element stride.
unsafe fn aa_tree_insert_rec(
    map: &MapView,
    node_ref: Option<Ref<AaNode>>,
    value: *const c_void,
    index: u32,
    item_size: usize,
) -> Option<Ref<AaNode>> {
    // C: `if (!node) { ... }` — the null check is the `None` arm.
    let Some(mut node_ref) = node_ref else {
        // `aa_buf` is the map's own AA-tree buffer, reached as a view over the
        // field in place; the push allocates one `AaNode`.
        let new_node = map.aa_buf_view().push::<AaNode>(1);
        if new_node.is_null() {
            return None;
        }
        // SAFETY: `new_node` is the freshly pushed `AaNode`, just proven
        // non-null, so it is a live, stable, writable slot in the map's arena.
        let new_node_ref = unsafe { Ref::from_ptr(new_node) };
        let new_node_view: &AaNodeView = new_node_ref.view();
        new_node_view.set_left(None);
        new_node_view.set_right(None);
        new_node_view.set_level(1);
        new_node_view.set_index(index);
        return Some(new_node_ref);
    };
    let mut node: &AaNodeView = node_ref.view();

    // SAFETY: `node`'s `index` is one of the map's items, and the recursive calls
    // forward this fn's key contract.
    unsafe {
        let (cmp, _) = map.cmp_item(value, node.index(), item_size);
        if cmp < 0 {
            node.set_left(aa_tree_insert(
                map,
                node.left_ref(),
                value,
                index,
                item_size,
            ));
        } else if cmp >= 0 {
            node.set_right(aa_tree_insert(
                map,
                node.right_ref(),
                value,
                index,
                item_size,
            ));
        }
    }

    // C: `if (node->left && node->left->level == node->level)` — the non-null
    // guard is the `Some` arm, the level compare the `filter` predicate,
    // evaluated in the same order and only on the non-null link.
    if let Some(left_ref) = node
        .left_ref()
        .filter(|left_ref| left_ref.view::<crate::native::view::Mut>().level() == node.level())
    {
        let left: &AaNodeView = left_ref.view();
        node.set_left(left.right_ref());
        left.set_right(Some(node_ref));
        node_ref = left_ref;
        node = left;
    }

    // C: `if (node->right && node->right->right && node->right->right->level
    // == node->level)` — same shape, the grandchild guard nested in the
    // predicate.
    if let Some(right_ref) = node.right_ref().filter(|right_ref| {
        right_ref
            .view::<crate::native::view::Mut>()
            .right_view()
            .is_some_and(|rr| rr.level() == node.level())
    }) {
        let right: &AaNodeView = right_ref.view();
        node.set_right(right.left_ref());
        right.set_left(Some(node_ref));
        right.set_level(right.level() + 1);
        node_ref = right_ref;
    }

    Some(node_ref)
}

// ufbx.c:4491-4506 `ufbxi_aa_tree_find`
//
// # Safety
// As `aa_tree_insert`: `value` points at a key of the map's own key discipline
// — the untyped `const void *` the map's `cmp_fn` was initialized for, whose
// pointees the comparator may follow — and `item_size` is that map's element
// stride. Neither is expressible in the signature: the map is key-type-erased
// in C and stays so here.
#[inline(never)]
pub(crate) unsafe fn aa_tree_find(
    map: &MapView,
    value: *const c_void,
    item_size: usize,
) -> *mut c_void {
    let mut node = map.aa_root_view();
    // C: `while (node)` — the null check is the `Some` arm.
    while let Some(n) = node {
        // SAFETY: `n`'s `index` is one of the map's items; the rest is this fn's
        // contract.
        let (cmp, entry) = unsafe { map.cmp_item(value, n.index(), item_size) };
        if cmp < 0 {
            node = n.left_view();
        } else if cmp > 0 {
            node = n.right_view();
        } else {
            return entry;
        }
    }
    core::ptr::null_mut()
}

// ufbx.c:4508-4582 `ufbxi_map_grow_size_imp`
//
// # Safety
// `item_size` is the map's element stride — the size the map's other typed
// operations use for the same map. The map is item-type-erased in C (`items` is
// a `void *`) and stays so here, so the stride is not expressible in the
// signature: the item copy below reads `item_size * size` bytes out of the
// existing `items` region, and the replacement block is sized from that same
// stride.
#[inline(never)]
pub(crate) unsafe fn map_grow_size_imp(map: &MapView, item_size: usize, min_size: usize) -> bool {
    ufbx_assert!(min_size > 0);
    let load_factor = 0.7f64;

    // Find the lowest power of two size that fits `min_size` within `load_factor`
    // C: `map->mask + 1` — uint32 arithmetic, then widened to size_t. The
    // bookkeeping leaves are read through the view's own getters, each
    // discharged by the mint invariant (`map` views a live `Map`).
    let mut num_entries = map.mask().wrapping_add(1) as usize;
    let mut new_size = (num_entries as f64 * load_factor) as usize;
    let mut min_size = min_size;
    if min_size < map.capacity().wrapping_add(1) as usize {
        min_size = map.capacity().wrapping_add(1) as usize;
    }
    while new_size < min_size {
        num_entries = num_entries.wrapping_mul(2);
        new_size = (num_entries as f64 * load_factor) as usize;
    }

    // Check for overflow
    ufbxi_check_return_err!(
        map.ator_view().error_view(),
        usize::MAX / num_entries > size_of::<u64>(),
        false,
        "SIZE_MAX / num_entries > sizeof(uint64_t)"
    );
    let alloc_size = num_entries * size_of::<u64>();

    // Allocate a combined entry/item memory block
    ufbxi_check_return_err!(
        map.ator_view().error_view(),
        (usize::MAX - alloc_size) / new_size > item_size,
        false,
        "(SIZE_MAX - alloc_size) / new_size > item_size"
    );
    let data_size = alloc_size + new_size * item_size;

    let data = alloc::<u8>(map.ator_view(), data_size);
    ufbxi_check_return_err!(map.ator_view().error_view(), !data.is_null(), false, "data");

    // Copy the previous user items over
    let old_entries = map.entries();
    let new_entries = data as *mut u64;
    let new_items = data.wrapping_add(alloc_size) as *mut c_void;
    if map.size() > 0 {
        // SAFETY: the old `items` region holds `size` live elements of
        // `item_size` bytes each; the new item region was just allocated with
        // room for `new_size >= size` such elements, and the two blocks are
        // distinct allocations.
        unsafe {
            core::ptr::copy_nonoverlapping(
                map.items() as *const u8,
                new_items as *mut u8,
                item_size * map.size() as usize,
            );
        }
    }

    // Re-hash the entries
    let old_mask = map.mask();
    let new_mask = (num_entries as u32).wrapping_sub(1);
    // The two entry tables as slices, so every index below is bounds-checked.
    // SAFETY: `old_entries` holds `old_mask + 1` initialized `u64`s (none if
    // `old_mask == 0`), the map's own table until it is freed below. `new_entries`
    // is the `alloc_size`-byte entry region of the new block, zeroed first.
    let (old, new): (&[u64], &mut [u64]) = unsafe {
        core::ptr::write_bytes(new_entries, 0, num_entries);
        (
            if old_mask != 0 {
                core::slice::from_raw_parts(old_entries, old_mask as usize + 1)
            } else {
                &[]
            },
            core::slice::from_raw_parts_mut(new_entries, num_entries),
        )
    };
    for (i, &old_entry) in old.iter().enumerate() {
        let i = i as u32;
        let mut entry: u64;
        let mut new_entry: u64 = old_entry;
        if new_entry == 0 {
            continue;
        }

        // Reconstruct the hash of the old entry at `i`
        let old_scan = (new_entry as u32 & old_mask).wrapping_sub(1);
        let hash = ((new_entry as u32) & !old_mask) | (i.wrapping_sub(old_scan) & old_mask);
        let mut slot = hash & new_mask;
        new_entry &= !(new_mask as u64);

        // Scan forward until we find an empty slot, potentially swapping
        // `new_element` if it has a shorter scan distance (Robin Hood).
        let mut scan: u32 = 1;
        loop {
            // `slot` is masked with `new_mask`, so it indexes one of the
            // `new_mask + 1` (= `num_entries`) slots.
            entry = new[slot as usize];
            if entry == 0 {
                break;
            }
            let entry_scan = (entry & new_mask as u64) as u32;
            if entry_scan < scan {
                new[slot as usize] = new_entry.wrapping_add(scan as u64);
                new_entry = entry & !(new_mask as u64);
                scan = entry_scan;
            }
            scan = scan.wrapping_add(1);
            slot = slot.wrapping_add(1) & new_mask;
        }
        new[slot as usize] = new_entry.wrapping_add(scan as u64);
    }

    // And finally free the previous allocation.
    // SAFETY: `old_entries` is the map's previous combined block of `data_size`
    // bytes from the map's own allocator (0/null for a never-grown map), replaced
    // by the block built above.
    unsafe {
        free::<u8>(
            AllocatorView::from_ptr_opt(map.ator()),
            old_entries as *mut u8,
            map.data_size(),
        );
        map.set_storage(new_items, data_size, new_entries, new_mask, new_size as u32);
    }

    true
}

// ufbx.c:4584-4596 `ufbxi_map_grow_size`
//
// # Safety
// `size` is the map's element stride — the size the map's other typed
// operations use for the same map. The map is item-type-erased in C (`items` is
// a `void *`) and stays so here, so the stride is not expressible in the
// signature: it reaches `map_grow_size_imp`, which sizes the replacement block
// and copies the existing items with it.
#[inline(always)]
pub(crate) unsafe fn map_grow_size(map: &MapView, size: usize, min_size: usize) -> bool {
    #[cfg(feature = "regression")]
    {
        let ator = map.ator_view();
        ufbxi_check_return_err_msg!(
            ator.error_view(),
            ator.num_allocs() < ator.max_allocs(),
            false,
            "Allocation limit exceeded",
            "ator->num_allocs < ator->max_allocs"
        );
        ator.set_num_allocs(ator.num_allocs() + 1);
    }

    if map.size() < map.capacity() && map.capacity() as usize >= min_size {
        return true;
    }
    // SAFETY: forwards this fn's contract (`size` matching the map's element
    // stride) to the growth implementation, over the same view.
    unsafe { map_grow_size_imp(map, size, min_size) }
}

// ufbx.c:4598-4625 `ufbxi_map_find_size`
//
// # Safety
// `size` is the map's element stride — the size the map's other typed
// operations use for the same map; the map is item-type-erased in C (`items` is
// a `void *`) and stays so here, so the stride is not expressible in the
// signature. `value` is the untyped key the map's `cmp_fn` was initialized for:
// the comparator may dereference pointers inside it (see `map_init`), a
// pointee-and-liveness contract no Rust type carries.
#[inline(never)]
pub(crate) unsafe fn map_find_size(
    map: &MapView,
    size: usize,
    hash: u32,
    value: *const c_void,
) -> *mut c_void {
    let entries = map.entries();
    let mask = map.mask();
    let mut scan: u32 = 0;

    let ref_ = hash & !mask;
    if mask == 0 || scan == u32::MAX {
        return core::ptr::null_mut();
    }

    // Scan entries until we find an exact match of the hash or until we hit
    // an element that has lower scan distance than our search (Robin Hood).
    // The encoding guarantees that zero slots also terminate with the same test.
    loop {
        // SAFETY: `mask != 0` here, and the entry table (non-null once `mask`
        // is set) holds `mask + 1` `u64` slots; masking the index with `mask`
        // keeps it in bounds.
        let entry = unsafe { *entries.add((hash.wrapping_add(scan) & mask) as usize) };
        scan = scan.wrapping_add(1);
        if entry as u32 == ref_.wrapping_add(scan) {
            let index = (entry >> 32u32) as u32;
            // SAFETY: a stored entry's `index` is one of the map's items; the rest
            // is this fn's contract.
            let (cmp, data) = unsafe { map.cmp_item(value, index, size) };
            if cmp == 0 {
                return data;
            }
        } else if (entry & mask as u64) < scan as u64 {
            if map.aa_root_view().is_some() {
                // SAFETY: forwards this fn's contract (`value` key-compatible,
                // `size` the element stride) to the AA-tree fallback lookup.
                return unsafe { aa_tree_find(map, value, size) };
            } else {
                return core::ptr::null_mut();
            }
        }
    }
}

// ufbx.c:4627-4663 `ufbxi_map_insert_size`
//
// # Safety
// `size` is the map's element stride — the size the map's other typed
// operations use for the same map; the map is item-type-erased in C (`items` is
// a `void *`) and stays so here, so the stride is not expressible in the
// signature: the returned item and the AA-tree overflow value are addressed
// with it. `value` is the untyped key the map's `cmp_fn` was initialized for:
// the comparator may dereference pointers inside it (see `map_init`), a
// pointee-and-liveness contract no Rust type carries.
#[inline(never)]
pub(crate) unsafe fn map_insert_size(
    map: &MapView,
    size: usize,
    hash: u32,
    value: *const c_void,
) -> *mut c_void {
    // SAFETY: forwards this fn's contract (`size` the element stride) to the
    // growth routine, over the same view.
    if !unsafe { map_grow_size(map, size, 64) } {
        return core::ptr::null_mut();
    }

    ufbxi_regression_assert!(unsafe {
        // SAFETY: forwards this fn's contract (`size` the element stride,
        // `value` a key of the map's discipline) to the find used by the
        // duplicate-insert assertion. Under non-regression the tokens are
        // dropped unexpanded.
        map_find_size(map, size, hash, value)
    }
    .is_null());

    // C: `uint32_t index = map->size++;`
    let index = map.size();
    map.set_size(map.size().wrapping_add(1));

    let mask = map.mask();
    // The two disjoint halves of the map's own block: the entry table, so that
    // every slot access below is bounds-checked, and the item region.
    // SAFETY: `map_grow_size` above ensured a non-null table of `mask + 1`
    // initialized slots, followed by `capacity` items of stride `size`. Nothing
    // below grows the map, and `aa_tree_insert` touches only the AA-node buffer
    // and the item region, so the table stays exclusively ours.
    let (entries, items): (&mut [u64], Run<'_, u8>) = unsafe {
        (
            core::slice::from_raw_parts_mut(map.entries(), mask as usize + 1),
            Run::from_raw_parts(map.items() as *mut u8, map.capacity() as usize * size),
        )
    };

    // Scan forward until we find an empty slot, potentially swapping
    // `new_element` if it has a shorter scan distance (Robin Hood).
    let mut slot = hash & mask;
    let mut entry: u64;
    let mut new_entry = (index as u64) << 32u32 | (hash & !mask) as u64;
    let mut scan: u32 = 1;
    loop {
        // `slot` is masked with `mask`, so it indexes one of the `mask + 1`
        // slots of the table borrowed above.
        entry = entries[slot as usize];
        if entry == 0 {
            break;
        }
        let entry_scan = (entry & mask as u64) as u32;
        if entry_scan < scan {
            entries[slot as usize] = new_entry.wrapping_add(scan as u64);
            new_entry = entry & !(mask as u64);
            scan = entry_scan;
        }
        scan = scan.wrapping_add(1);
        slot = slot.wrapping_add(1) & mask;

        if scan > MAP_MAX_SCAN {
            let new_index = (new_entry >> 32u32) as u32;
            let new_value = if new_index == index {
                value
            } else {
                // `new_index` is a live element index (< `map.size`, itself
                // <= `capacity`), so the element's `size` bytes lie inside the
                // item run — a bounds-checked sub-run of it.
                items.subrun(size * new_index as usize, size).as_ptr() as *const c_void
            };
            // SAFETY: `aa_tree_insert` re-roots the overflow tree with
            // `new_value`/`size` of the map's own key/element discipline.
            map.set_aa_root(unsafe {
                aa_tree_insert(map, map.aa_root_ref(), new_value, new_index, size)
            });
            // `index` is this insertion's freshly claimed element slot
            // (< `map.size` <= `capacity`), inside the item run.
            return items.subrun(size * index as usize, size).as_mut_ptr() as *mut c_void;
        }
    }
    entries[slot as usize] = new_entry.wrapping_add(scan as u64);

    // `index` is this insertion's freshly claimed element slot
    // (< `map.size` <= `capacity`), inside the item run.
    items.subrun(size * index as usize, size).as_mut_ptr() as *mut c_void
}

// -- Typed wrappers (ufbx.c:4665-4667)

// ufbx.c:4665 `ufbxi_map_grow(map, type, min_size)`
//
// # Safety
// `T` is the map's item type — the C macro's `type` argument — so
// `size_of::<T>()` is the map's element stride. The map is item-type-erased in
// C (`items` is a `void *`) and stays so here, so the relation between `T` and
// the map is not expressible in the signature: the stride reaches
// `map_grow_size_imp`, which sizes the replacement block with it and copies
// `stride * size` bytes out of the existing items region.
#[inline(always)]
pub(crate) unsafe fn map_grow<T>(map: &MapView, min_size: usize) -> bool {
    // SAFETY: forwards this fn's contract — `size_of::<T>()` is the map's
    // element stride — to `map_grow_size`.
    unsafe { map_grow_size(map, size_of::<T>(), min_size) }
}

// ufbx.c:4666 `ufbxi_map_find(map, type, hash, value)`
// C-parity: the C macro passes `value` untyped into `const void*`; its pointee
// type is usually unrelated to `type` (key pointer, e.g. `&fbx_id` as uint64_t*
// with ufbxi_fbx_id_entry at ufbx.c:12314), so `value` is *const c_void here.
//
// # Safety
// `T` is the map's item type — the C macro's `type` argument — so
// `size_of::<T>()` is the map's element stride, which is not expressible in the
// signature over the item-type-erased map: `map_find_size` addresses candidate
// items as `items + stride * index` before handing them to `cmp_fn`. `value` is
// the untyped key the map's `cmp_fn` was initialized for: the comparator may
// dereference pointers inside it (see `map_init`), a pointee-and-liveness
// contract no Rust type carries.
#[inline(always)]
pub(crate) unsafe fn map_find<T>(map: &MapView, hash: u32, value: *const c_void) -> *mut T {
    // SAFETY: forwards this fn's contract — `size_of::<T>()` the map's
    // element stride, `value` a key of the map's discipline.
    ufbxi_maybe_null!(unsafe { map_find_size(map, size_of::<T>(), hash, value) } as *mut T)
}

// ufbx.c:4667 `ufbxi_map_insert(map, type, hash, value)`
// C-parity: `value` is untyped in the C macro (see map_find above).
//
// # Safety
// As `map_find`: `T` is the map's item type, so `size_of::<T>()` is the map's
// element stride — `map_insert_size` grows the map with it and addresses both
// the returned item and the AA-tree overflow value as `items + stride * index`
// — and `value` is the untyped key the map's `cmp_fn` was initialized for,
// whose pointees the comparator may follow.
#[inline(always)]
pub(crate) unsafe fn map_insert<T>(map: &MapView, hash: u32, value: *const c_void) -> *mut T {
    // SAFETY: forwards this fn's contract — `size_of::<T>()` the map's
    // element stride, `value` a key of the map's discipline — to the
    // size-generic insert.
    ufbxi_maybe_null!(unsafe { map_insert_size(map, size_of::<T>(), hash, value) } as *mut T)
}

// ufbx.c:4669-4676 `ufbxi_map_cmp_uint64`
pub(crate) fn map_cmp_uint64(a: u64, b: u64) -> i32 {
    if a < b {
        return -1;
    }
    if a > b {
        return 1;
    }
    0
}

// ufbx.c:4678-4685 `ufbxi_map_cmp_const_char_ptr`
pub(crate) fn map_cmp_const_char_ptr(a: *const u8, b: *const u8) -> i32 {
    if a < b {
        return -1;
    }
    if a > b {
        return 1;
    }
    0
}

// ufbx.c:4687-4694 `ufbxi_map_cmp_uintptr`
pub(crate) fn map_cmp_uintptr(a: usize, b: usize) -> i32 {
    if a < b {
        return -1;
    }
    if a > b {
        return 1;
    }
    0
}

// (`ufbxi_ptr_id`, ufbx.c:4696-4699, is defined at the top of this file next
// to `ufbxi_hash_ptr_id` — see the note there.)

// ufbx.c:4701-4708 `ufbxi_map_cmp_ptr_id`
pub(crate) fn map_cmp_ptr_id(a: PtrId, b: PtrId) -> i32 {
    if a.id != b.id {
        return if a.id < b.id { -1 } else { 1 };
    }
    if a.ptr != b.ptr {
        return if a.ptr < b.ptr { -1 } else { 1 };
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hs(b: &[u8]) -> u32 {
        hash_string(b)
    }

    fn hsca(b: &[u8]) -> (u32, bool) {
        let mut non_ascii = false;
        let h = hash_string_check_ascii(b, &mut non_ascii);
        (h, non_ascii)
    }

    // Reference values from the C algorithm (little-endian reads).
    #[test]
    fn hash_string_known_values() {
        assert_eq!(hs(b"a"), 0x88b1a51d);
        assert_eq!(hs(b"ab"), 0x198f65f0);
        assert_eq!(hs(b"abc"), 0x021f1b84);
        assert_eq!(hs(b"abcd"), 0xec8b77cd);
        assert_eq!(hs(b"abcde"), 0x2fe5a905);
        assert_eq!(hs(b"Geometry"), 0xf63e5026);
        assert_eq!(hs(b"ObjectType"), 0x11aa0eb0);
        assert_eq!(hs(b"\xffx"), 0x732948c2);
        assert_eq!(hs(b"a\x00b"), 0x257d0e0a);
    }

    // C comment: "NOTE: _Must_ match `ufbxi_hash_string()`" — verify
    // bit-for-bit equality across all length classes (1-3, exact multiple of
    // 4, and the overlapping-tail path).
    #[test]
    fn check_ascii_matches_hash_string() {
        let data: &[u8] = b"The quick brown fox jumps over the lazy dog \xff\x00\x80\x01";
        for start in 0..8 {
            for len in 1..=(data.len() - start) {
                let slice = &data[start..start + len];
                let (h, _) = hsca(slice);
                assert_eq!(h, hs(slice), "mismatch for {:?}", slice);
            }
        }
    }

    #[test]
    fn check_ascii_flag() {
        // Pure ASCII (0x01..=0x7f) must NOT set the flag.
        assert!(!hsca(b"a").1);
        assert!(!hsca(b"ab").1);
        assert!(!hsca(b"abc").1);
        assert!(!hsca(b"abcd").1);
        assert!(!hsca(b"abcdefg").1);
        assert!(!hsca(b"\x01\x7f").1);
        // High bit set → non-ASCII, in every byte position of both paths.
        assert!(hsca(b"\x80").1);
        assert!(hsca(b"a\xff").1);
        assert!(hsca(b"ab\x80").1);
        assert!(hsca(b"abc\x80").1);
        assert!(hsca(b"abcd\x80").1);
        assert!(hsca(b"abcdefg\x80").1);
        // Embedded zero → non-ASCII.
        assert!(hsca(b"a\x00").1);
        assert!(hsca(b"a\x00b").1);
        assert!(hsca(b"abc\x00").1);
        assert!(hsca(b"abcdef\x00h").1);
    }

    #[test]
    fn check_ascii_only_sets_flag() {
        // The C only ever writes `true`; a pre-set flag must survive an
        // all-ASCII string.
        let mut non_ascii = true;
        hash_string_check_ascii(b"abc", &mut non_ascii);
        assert!(non_ascii);
    }

    #[test]
    fn hash32_known_values() {
        assert_eq!(hash32(0), 0);
        assert_eq!(hash32(1), 0x688990c0);
        assert_eq!(hash32(0xdeadbeef), 0xe628c683);
    }

    #[test]
    fn hash64_known_values() {
        assert_eq!(hash64(0), 0);
        assert_eq!(hash64(1), 0xe0c0e0d0);
        assert_eq!(hash64(0x123456789abcdef0), 0x079081a9);
    }

    #[test]
    fn hash_uptr_and_ptr_id() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(hash_uptr(1), hash64(1));
        #[cfg(target_pointer_width = "32")]
        assert_eq!(hash_uptr(1), hash32(1));

        // "Only `ptr` or `id` is defined" — trivial xor reduction.
        let a = PtrId { ptr: 0x1234, id: 0 };
        assert_eq!(hash_ptr_id(a), hash_uptr(0x1234) ^ hash64(0));
        let b = PtrId { ptr: 0, id: 77 };
        assert_eq!(hash_ptr_id(b), hash_uptr(0) ^ hash64(77));

        let x = 5u32;
        let p = &x as *const u32;
        assert_eq!(hash_ptr!(p), hash_uptr(p as usize));
    }

    // -- Hash map tests

    use crate::generated::Error;
    use crate::native::allocator::{init_ator, NO_ATOR_OPTS};
    use crate::native::error::ErrorView;
    use core::mem::MaybeUninit;

    /// # Safety
    ///
    /// `ator` must remain live, unmoved, and write-capable through the returned
    /// map's final `map_free()`.
    unsafe fn make_map(ator: &AllocatorView, cmp_fn: CmpFn) -> Map {
        // C maps live inside zero-initialized contexts; `ufbxi_map_init` only
        // sets the fields it names.
        // SAFETY: an all-zero bit pattern is a valid `Map` (raw pointers null,
        // integers zero, `Option<CmpFn>` and `Option<Ref<AaNode>>` both None).
        let mut map = unsafe { MaybeUninit::<Map>::zeroed().assume_init() };
        // SAFETY: `map` is freshly zeroed; the caller keeps `ator` live and
        // unmoved through the returned map's teardown. The null `cmp_user` is
        // what these test comparators expect, as they read no user data.
        unsafe {
            map_init(
                MapView::from_mut(&mut map),
                ator,
                cmp_fn,
                core::ptr::null_mut(),
            );
        }
        map
    }

    impl MapItem for u64 {
        type Key = u64;
        fn cmp(key: &u64, item: &u64) -> i32 {
            map_cmp_uint64(*key, *item)
        }
    }

    fn make_test_ator(err: &ErrorView) -> Allocator {
        let mut ator = MaybeUninit::<Allocator>::zeroed();
        unsafe {
            init_ator(
                // `err.get()` is the live `Error` the view was minted over (its
                // mint invariant), and it outlives the allocator built here.
                err.get(),
                // SAFETY: `ator.as_mut_ptr()` is this frame's live, unmoved
                // `Allocator` slot, as `View::from_ptr` requires.
                AllocatorView::from_ptr(ator.as_mut_ptr()),
                NO_ATOR_OPTS,
                c"test",
            );
        }
        // SAFETY: `init_ator` wrote every config field; `current_size` and
        // `num_allocs` hold valid zeroes from the `zeroed()` storage, so the
        // whole `Allocator` is initialized.
        unsafe { ator.assume_init() }
    }

    #[test]
    fn map_insert_find_u64() {
        unsafe {
            let mut err = Error::default();
            // SAFETY: `err` is a live local owned exclusively by this test for
            // the whole view lifetime.
            let err = ErrorView::from_ptr(&raw mut err);
            let mut ator = make_test_ator(err);
            // SAFETY: `ator` is the live, unmoved local initialized by
            // `make_test_ator`, owned exclusively through `map_free()` below;
            // this satisfies both the view mint and `make_map` contracts.
            let ator_view = AllocatorView::from_ptr(&raw mut ator);
            let mut map = make_map(ator_view, map_cmp_item::<u64>);
            let map = MapView::from_mut(&mut map);

            for i in 0..1000u64 {
                let v = i * 7919;
                let h = hash64(v);
                assert!(map_find::<u64>(map, h, &v as *const u64 as *const c_void).is_null());
                let p = map_insert::<u64>(map, h, &v as *const u64 as *const c_void);
                assert!(!p.is_null());
                *p = v;
            }
            assert_eq!(map.size(), 1000);
            for i in 0..1000u64 {
                let v = i * 7919;
                let p = map_find::<u64>(map, hash64(v), &v as *const u64 as *const c_void);
                assert!(!p.is_null(), "missing {}", v);
                assert_eq!(*p, v);
            }
            // Missing keys stay missing.
            let v = 3u64;
            assert!(map_find::<u64>(map, hash64(v), &v as *const u64 as *const c_void).is_null());

            map_free(map);
            assert_eq!(ator.current_size, 0);
            assert!(map.entries().is_null());
            assert_eq!(map.size(), 0);
        }
    }

    // First grow with `min_size = 64` (the `ufbxi_map_insert_size` constant):
    // num_entries doubles from 1 until 0.7 * n >= 64 → n = 128, capacity 89.
    #[test]
    fn map_first_grow_geometry() {
        unsafe {
            let mut err = Error::default();
            // SAFETY: `err` is a live local owned exclusively by this test for
            // the whole view lifetime.
            let err = ErrorView::from_ptr(&raw mut err);
            let mut ator = make_test_ator(err);
            // SAFETY: `ator` is the live, unmoved local initialized by
            // `make_test_ator`, owned exclusively through `map_free()` below;
            // this satisfies both the view mint and `make_map` contracts.
            let ator_view = AllocatorView::from_ptr(&raw mut ator);
            let mut map = make_map(ator_view, map_cmp_item::<u64>);
            let map = MapView::from_mut(&mut map);

            let v = 1u64;
            let p = map_insert::<u64>(map, hash64(v), &v as *const u64 as *const c_void);
            assert!(!p.is_null());
            *p = v;
            assert_eq!(map.mask(), 127);
            assert_eq!(map.capacity(), 89);
            assert_eq!(map.size(), 1);

            map_free(map);
            assert_eq!(ator.current_size, 0);
        }
    }

    // Degenerate hashing (all keys hash to 0) drives scan > UFBXI_MAP_MAX_SCAN
    // and spills into the AA tree. Ascending and descending keys exercise the
    // tree's split and skew rotations; find must still resolve every key.
    #[test]
    fn map_collision_aa_tree() {
        unsafe {
            let n = (MAP_MAX_SCAN + 20) as u64;
            for descending in [false, true] {
                let mut err = Error::default();
                // SAFETY: `err` is a live local owned exclusively by this test
                // for the whole view lifetime.
                let err = ErrorView::from_ptr(&raw mut err);
                let mut ator = make_test_ator(err);
                // SAFETY: `ator` is the live, unmoved local initialized by
                // `make_test_ator`, owned exclusively through `map_free()`;
                // this satisfies both the view mint and `make_map` contracts.
                let ator_view = AllocatorView::from_ptr(&raw mut ator);
                let mut map = make_map(ator_view, map_cmp_item::<u64>);
                let map = MapView::from_mut(&mut map);

                for step in 0..n {
                    let value = if descending { n - step - 1 } else { step };
                    let p = map_insert::<u64>(map, 0, &value as *const u64 as *const c_void);
                    assert!(!p.is_null());
                    *p = value;
                    if step + 1 == MAP_MAX_SCAN as u64 {
                        assert!(map.aa_root_view().is_none());
                    } else if step + 1 == MAP_MAX_SCAN as u64 + 1 {
                        assert!(map.aa_root_view().is_some());
                    }
                }
                let root = map.aa_root_view().expect("collision overflow root");
                let left = root.left_view().expect("balanced root left child");
                let right = root.right_view().expect("balanced root right child");
                assert!(root.level() > 1);
                let items = map.items() as *const u64;
                assert!(*items.add(left.index() as usize) < *items.add(root.index() as usize));
                assert!(*items.add(root.index() as usize) < *items.add(right.index() as usize));
                for value in 0..n {
                    let p = map_find::<u64>(map, 0, &value as *const u64 as *const c_void);
                    assert!(!p.is_null(), "missing {}", value);
                    assert_eq!(*p, value);
                }
                let missing = n + 1;
                assert!(map_find::<u64>(map, 0, &missing as *const u64 as *const c_void).is_null());

                map_free(map);
                assert!(map.aa_root_view().is_none());
                assert_eq!(ator.current_size, 0);
            }
        }
    }

    // Find on a never-grown (zeroed) map bails on `mask == 0`.
    #[test]
    fn map_find_empty() {
        unsafe {
            let mut err = Error::default();
            // SAFETY: `err` is a live local owned exclusively by this test for
            // the whole view lifetime.
            let err = ErrorView::from_ptr(&raw mut err);
            let mut ator = make_test_ator(err);
            // SAFETY: `ator` is the live, unmoved local initialized by
            // `make_test_ator`, owned exclusively through `map_free()` below;
            // this satisfies both the view mint and `make_map` contracts.
            let ator_view = AllocatorView::from_ptr(&raw mut ator);
            let mut map = make_map(ator_view, map_cmp_item::<u64>);
            let map = MapView::from_mut(&mut map);
            let v = 42u64;
            assert!(map_find::<u64>(map, hash64(v), &v as *const u64 as *const c_void).is_null());
            map_free(map);
        }
    }

    #[test]
    fn map_grow_reserves_capacity() {
        unsafe {
            let mut err = Error::default();
            // SAFETY: `err` is a live local owned exclusively by this test for
            // the whole view lifetime.
            let err = ErrorView::from_ptr(&raw mut err);
            let mut ator = make_test_ator(err);
            // SAFETY: `ator` is the live, unmoved local initialized by
            // `make_test_ator`, owned exclusively through `map_free()` below;
            // this satisfies both the view mint and `make_map` contracts.
            let ator_view = AllocatorView::from_ptr(&raw mut ator);
            let mut map = make_map(ator_view, map_cmp_item::<u64>);
            let map = MapView::from_mut(&mut map);
            assert!(map_grow::<u64>(map, 1000));
            assert!(map.capacity() as usize >= 1000);
            let allocs_after_grow = ator.num_allocs;
            // Inserting within capacity performs no further table allocations.
            for i in 0..1000u64 {
                let p = map_insert::<u64>(map, hash64(i), &i as *const u64 as *const c_void);
                assert!(!p.is_null());
                *p = i;
            }
            #[cfg(not(feature = "regression"))]
            assert_eq!(ator.num_allocs, allocs_after_grow);
            // Regression counts every `ufbxi_map_grow_size` call as an
            // allocation (ufbx.c:4586-4592).
            #[cfg(feature = "regression")]
            assert_eq!(ator.num_allocs, allocs_after_grow + 1000);
            map_free(map);
            assert_eq!(ator.current_size, 0);
        }
    }

    #[test]
    fn map_cmp_fns() {
        assert_eq!(map_cmp_uint64(1, 2), -1);
        assert_eq!(map_cmp_uint64(2, 1), 1);
        assert_eq!(map_cmp_uint64(1, 1), 0);

        let arr = [10u8, 20u8];
        let p0: *const u8 = &raw const arr[0];
        let p1: *const u8 = &raw const arr[1];
        assert_eq!(map_cmp_const_char_ptr(p0, p1), -1);
        assert_eq!(map_cmp_const_char_ptr(p1, p0), 1);
        assert_eq!(map_cmp_const_char_ptr(p0, p0), 0);

        assert_eq!(map_cmp_uintptr(5, 9), -1);
        assert_eq!(map_cmp_uintptr(9, 5), 1);
        assert_eq!(map_cmp_uintptr(5, 5), 0);

        // id is the primary key, ptr the secondary.
        let x = PtrId { ptr: 2, id: 1 };
        let y = PtrId { ptr: 1, id: 2 };
        let z = PtrId { ptr: 9, id: 1 };
        assert_eq!(map_cmp_ptr_id(x, y), -1);
        assert_eq!(map_cmp_ptr_id(y, x), 1);
        assert_eq!(map_cmp_ptr_id(x, z), -1);
        assert_eq!(map_cmp_ptr_id(z, x), 1);
        assert_eq!(map_cmp_ptr_id(x, x), 0);
    }
}
