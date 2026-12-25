//! Port of the `// -- Geometry caches` (ufbx.c:24029-24873) and
//! `// -- External files` (ufbx.c:24875-25098) banner sections.
//!
//! The geometry-cache half is gated on `UFBXI_FEATURE_GEOMETRY_CACHE`; C keeps
//! `ufbxi_geometry_cache_imp`, `ufbxi_load_geometry_cache` and
//! `ufbxi_free_geometry_cache_imp` defined in BOTH arms (the `#else` at
//! ufbx.c:24851), so both arms are ported here. The external-files half sits
//! outside the `#if` entirely and is always compiled; only the body of
//! `ufbxi_load_external_cache` forks.
//!
//! The XML parser this section drives lives in `native::xml`
//! (`UFBXI_FEATURE_XML`, derived from the geometry-cache feature).
#![allow(dead_code, unused_imports)]
use crate::native::view::view_project_mut;
use core::ffi::c_void;
use core::mem::{size_of, size_of_val, MaybeUninit};

use crate::generated::{
    CacheChannel, CacheDataEncoding, CacheDataFormat, CacheDeformer, CacheFile, CacheFileFormat,
    CacheFrame, CacheInterpretation, CoordinateAxes, Error, ErrorType, GeometryCache, Matrix,
    MirrorAxis, Node, OpenFileType, RawAllocatorOpts, RawGeometryCacheOpts, RawOpenFileCb,
    RawStream, SpaceConversion, WarningType,
};
use crate::native::allocator::{
    free, free_ator, grow_array, init_ator, Allocator, AllocatorView, CACHE_IMP_MAGIC,
};
use crate::native::api::{
    coordinate_axes_valid, matrix_determinant, matrix_mul, matrix_to_transform,
    transform_to_matrix, EMPTY_STRING,
};
use crate::native::buf::{buf_free, Buf, BufView};
use crate::native::error::{
    clear_error, fix_error_type, set_err_info, strlen, ufbxi_check, ufbxi_check_err,
    ufbxi_check_err_msg, ufbxi_fail_err, ufbxi_fail_err_msg, ufbxi_fail_msg, ufbxi_fmt_err_info,
    ufbxi_report_err_msg, ufbxi_snprintf, Fail, EMPTY_CHAR,
};
use crate::native::hash::map_init;
use crate::native::parse::{
    finish_imp, is_transform_identity, r#match, Context, InnerContext, Refcount,
};
use crate::native::platform::{
    add_ptr, macro_lower_bound_eq, min32, min64, min_sz, read_f32, read_u32, stable_sort_run,
    to_size, ufbx_assert, ufbxi_dev_assert, ufbxi_regression_assert, unstable_sort_run,
    MAX_SKIP_SIZE,
};
use crate::native::read::open_file;
use crate::native::scene_process::{
    axis_matrix, mirror_matrix, mirror_matrix_dst, round_if_near, POW10_TARGETS,
};
use crate::native::string_pool::{
    map_cmp_string, push_string_place_str, str_cmp, str_equal, str_less, string_pool_temp_free,
    StringPool,
};
use crate::native::view::SliceViewIter;
use crate::native::view::{
    view_project, view_read, view_read_shared, view_write, Const, Mode, Mut, Run, View,
};
#[cfg(feature = "geometry-cache")]
use crate::native::view::{view_raw_const, view_raw_mut};
use crate::native::warnings::ufbxi_warnf;
#[cfg(feature = "geometry-cache")]
use crate::native::xml::{
    free_xml, load_xml, xml_find_attrib, xml_find_child, XmlDocument, XmlLoadOpts, XmlTagView,
};
#[cfg(feature = "geometry-cache")]
use crate::prelude::slice_from_ptr;
use crate::prelude::{List, Real, Ref, String, StringView};

// ufbx.c:24033-24040 `ufbxi_geometry_cache_imp` (UFBXI_FEATURE_GEOMETRY_CACHE)
#[cfg(feature = "geometry-cache")]
#[repr(C)]
pub(crate) struct GeometryCacheImp {
    pub refcount: Refcount,
    pub cache: crate::generated::GeometryCache,
    pub magic: u32,
    pub owned_by_scene: bool,

    pub string_buf: Buf,
}

// ufbx.c:24042 `ufbx_static_assert(geometry_cache_imp_offset, offsetof(ufbxi_geometry_cache_imp, cache) == sizeof(ufbxi_refcount));`
#[cfg(feature = "geometry-cache")]
const _: () =
    assert!(core::mem::offset_of!(GeometryCacheImp, cache) == core::mem::size_of::<Refcount>());

// SAFETY: `#[repr(C)]` with `refcount` leading, `CACHE_IMP_MAGIC` is the magic
// `ufbxi_get_imp(ufbxi_geometry_cache_imp, ...)` users check, `Payload` is the
// public struct at the pinned offset, and `header_parts` projects the two
// named fields of the passed `imp`. The extra `owned_by_scene` / `string_buf`
// fields trail the shared header and are stamped by the call site.
#[cfg(feature = "geometry-cache")]
unsafe impl crate::native::parse::ImpRecover for GeometryCacheImp {
    type Payload = crate::generated::GeometryCache;
    const MAGIC: u32 = CACHE_IMP_MAGIC;

    #[inline(always)]
    unsafe fn header_parts(imp: *mut Self) -> (*mut Refcount, *mut u32) {
        // SAFETY: the caller vouches `imp` addresses a live `GeometryCacheImp`,
        // so these field projections stay inside that allocation.
        unsafe { (&raw mut (*imp).refcount, &raw mut (*imp).magic) }
    }
}

// SAFETY: `parts` projects the three named fields of the passed `imp` (layout
// pinned by the `offset_of` assert above).
#[cfg(feature = "geometry-cache")]
unsafe impl crate::native::parse::ImpHeader for GeometryCacheImp {
    #[inline(always)]
    unsafe fn parts(imp: *mut Self) -> (*mut Refcount, *mut Self::Payload, *mut u32) {
        // SAFETY: the caller vouches `imp` addresses a live `GeometryCacheImp`,
        // so these field projections stay inside that allocation.
        unsafe {
            (
                &raw mut (*imp).refcount,
                &raw mut (*imp).cache,
                &raw mut (*imp).magic,
            )
        }
    }
}

// ufbx.c:24044-24053 `ufbxi_cache_tmp_channel`
#[cfg(feature = "geometry-cache")]
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct CacheTmpChannel {
    pub name: String,
    pub interpretation: String,
    pub sample_rate: u32,
    pub start_time: u32,
    pub end_time: u32,
    pub current_time: u32,
    pub consecutive_fails: u32,
    pub try_load: bool,
}

// Reinterpret-in-place VIEW over one `CacheTmpChannel` inside the `cc.channels`
// contiguous `push_zero` run; `SliceViewIter` walks that run in
// `cache_load_frame_files` yielding these, replacing the raw `chan.add(1)`
// pointer walk. Interior-mutable, so the loop's per-channel mutations go through
// setters.
#[cfg(feature = "geometry-cache")]
pub(crate) type CacheTmpChannelView = crate::native::view::View<CacheTmpChannel>;

#[cfg(feature = "geometry-cache")]
crate::native::view::view_fields! {
    CacheTmpChannel {
        name set_name (name_view): String,
        interpretation set_interpretation (interpretation_view): String,
        sample_rate set_sample_rate: u32,
        start_time set_start_time: u32,
        end_time set_end_time: u32,
        current_time set_current_time: u32,
        consecutive_fails set_consecutive_fails: u32,
        try_load set_try_load: bool,
    }
}

// Reinterpret-in-place VIEW over the loaded `XmlDocument`; `cache_load_xml`
// bridges the raw `load_xml` result once and threads the anchored view into
// `cache_load_xml_imp`, whose `root()` supersedes the raw `(*doc).root` deref.
#[cfg(feature = "geometry-cache")]
pub(crate) type XmlDocumentView = crate::native::view::View<XmlDocument>;

#[cfg(feature = "geometry-cache")]
impl XmlDocumentView {
    #[inline(always)]
    pub(crate) fn root_view(&self) -> &XmlTagView {
        let root = view_read!(self, root);
        // SAFETY: `load_xml` returns only documents whose `root` it has parsed, in the
        // document's own arena.
        unsafe { XmlTagView::from_ptr(root) }
    }
}

// Reinterpret-in-place VIEW over one `CacheFrame` inside a channel's contiguous
// `frames` run; `SliceViewIter` walks it in `cache_setup_channels` to stamp the
// per-frame mirror axis / scale factor, replacing the raw `f.add(1)` walk.
#[cfg(feature = "geometry-cache")]
pub(crate) type CacheFrameView = crate::native::view::View<CacheFrame>;

// Mode-generic `ufbxi_cache_frame` read accessors: the frame comparator sees
// its elements through a `*const` (`Const`) mint, the readers/writers through
// the arena-rooted `Mut` one.
#[cfg(feature = "geometry-cache")]
impl<M: crate::native::view::Mode> crate::native::view::View<CacheFrame, M> {
    #[inline(always)]
    pub(crate) fn channel_view(&self) -> &crate::native::view::View<String, M> {
        view_project!(self, channel)
    }
    #[inline(always)]
    pub(crate) fn time(&self) -> f64 {
        view_read_shared!(self, time)
    }
    #[inline(always)]
    pub(crate) fn file_format(&self) -> CacheFileFormat {
        view_read_shared!(self, file_format)
    }
}

#[cfg(feature = "geometry-cache")]
impl CacheFrameView {
    #[inline(always)]
    pub(crate) fn set_mirror_axis(&self, mirror_axis: MirrorAxis) {
        view_write!(self, mirror_axis, mirror_axis)
    }
    #[inline(always)]
    pub(crate) fn set_scale_factor(&self, scale_factor: Real) {
        view_write!(self, scale_factor, scale_factor)
    }
}

// Reinterpret-in-place VIEW over an `ufbx_cache_channel` slot: the channels
// `cache_setup_channels` assembles live in cc's tmp stack before being popped
// into the result buffer.
#[cfg(feature = "geometry-cache")]
pub(crate) type CacheChannelView = crate::native::view::View<CacheChannel>;

#[cfg(feature = "geometry-cache")]
impl CacheChannelView {
    #[inline(always)]
    pub(crate) fn set_interpretation(&self, interpretation: CacheInterpretation) {
        view_write!(self, interpretation, interpretation)
    }
    #[inline(always)]
    pub(crate) fn set_mirror_axis(&self, mirror_axis: MirrorAxis) {
        view_write!(self, mirror_axis, mirror_axis)
    }
    #[inline(always)]
    pub(crate) fn set_scale_factor(&self, scale_factor: Real) {
        view_write!(self, scale_factor, scale_factor)
    }
}

// ufbx.c:24055-24059 `ufbxi_cache_xml_type`
#[cfg(feature = "geometry-cache")]
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CacheXmlType {
    None = 0,
    FilePerFrame = 1,
    SingleFile = 2,
}

// ufbx.c:24061-24065 `ufbxi_cache_xml_format`
#[cfg(feature = "geometry-cache")]
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CacheXmlFormat {
    None = 0,
    Mcc = 1,
    Mcx = 2,
}

// ufbx.c:24067-24118 `ufbxi_cache_context`
#[cfg(feature = "geometry-cache")]
#[repr(C)]
pub(crate) struct InnerCacheContext {
    pub error: Error,
    pub filename: String,
    pub owned_by_scene: bool,
    pub ignore_if_not_found: bool,

    pub opts: RawGeometryCacheOpts,

    pub ator_tmp: *mut Allocator,
    pub ator_result: Allocator,

    pub result: Buf,
    pub tmp: Buf,
    pub tmp_stack: Buf,

    // C: `ufbxi_cache_tmp_channel *channels; size_t num_channels;`
    pub channels: List<CacheTmpChannel>,

    // Temporary array
    pub tmp_arr: *mut u8,
    pub tmp_arr_size: usize,

    pub string_pool: StringPool,

    pub open_file_cb: RawOpenFileCb,

    pub frames_per_second: f64,

    pub stream_filename: String,
    pub stream: RawStream,

    pub mc_for8: bool,

    pub xml_loaded: bool,
    pub xml_filename: String,
    pub xml_ticks_per_frame: u32,
    pub xml_type: CacheXmlType,
    pub xml_format: CacheXmlFormat,

    pub channel_name: String,

    pub name_buf: *mut u8,
    pub name_cap: usize,

    pub file_offset: u64,
    pub pos: *const u8,
    pub pos_end: *const u8,

    pub cache: GeometryCache,
    pub imp: *mut GeometryCacheImp,

    pub buffer: [u8; 128],
}

// Safe `&CacheContext` handle over the fields-struct `InnerCacheContext`, mirroring
// the `Context`/`InnerContext` seam in `parse.rs`. `MaybeUninit` because
// `InnerCacheContext` embeds the public `GeometryCache` (enum-bearing, so a plain
// `&InnerCacheContext` could not be formed soundly); `UnsafeCell` gives the
// interior mutability every `&CacheContext` call site relies on.
#[repr(transparent)]
#[cfg(feature = "geometry-cache")]
pub(crate) struct CacheContext(core::cell::UnsafeCell<core::mem::MaybeUninit<InnerCacheContext>>);

#[cfg(feature = "geometry-cache")]
crate::native::zeroed::zeroable_struct! {
    CacheContext { 0: inner }
}

// Typed interior-mutable view over the `opts` field, reinterpreted in place.
// Generated ABI-fixed `RawGeometryCacheOpts` is the inner storage;
// `MaybeUninit` makes forming `&GeometryCacheOptsView` assert no validity — each leaf getter
// asserts only the field it reads.
#[cfg(feature = "geometry-cache")]
pub(crate) type GeometryCacheOptsView = crate::native::view::View<RawGeometryCacheOpts>;

#[cfg(feature = "geometry-cache")]
impl GeometryCacheOptsView {
    #[inline(always)]
    pub(crate) fn frames_per_second(&self) -> f64 {
        view_read!(self, frames_per_second)
    }

    #[inline(always)]
    pub(crate) fn mirror_axis(&self) -> crate::generated::MirrorAxis {
        view_read!(self, mirror_axis)
    }

    #[inline(always)]
    pub(crate) fn scale_factor(&self) -> Real {
        view_read!(self, scale_factor)
    }

    #[inline(always)]
    pub(crate) fn use_scale_factor(&self) -> bool {
        view_read!(self, use_scale_factor)
    }

    #[inline(always)]
    pub(crate) fn set_mirror_axis(&self, mirror_axis: crate::generated::MirrorAxis) {
        view_write!(self, mirror_axis, mirror_axis)
    }

    #[inline(always)]
    pub(crate) fn set_scale_factor(&self, scale_factor: Real) {
        view_write!(self, scale_factor, scale_factor)
    }

    #[inline(always)]
    pub(crate) fn set_use_scale_factor(&self, use_scale_factor: bool) {
        view_write!(self, use_scale_factor, use_scale_factor)
    }
}

// Typed interior-mutable view over `CacheContext.cache`. List fields
// recurse into `ListView`; the whole-`String` field uses value getter + setter.
#[cfg(feature = "geometry-cache")]
pub(crate) type GeometryCacheView = crate::native::view::View<GeometryCache>;

#[cfg(feature = "geometry-cache")]
impl GeometryCacheView {
    #[inline(always)]
    pub(crate) fn frames_view(&self) -> &crate::prelude::ListView<crate::generated::CacheFrame> {
        view_project_mut!(self, frames)
    }

    #[inline(always)]
    pub(crate) fn extra_info_view(&self) -> &crate::prelude::ListView<crate::prelude::String> {
        view_project_mut!(self, extra_info)
    }

    #[inline(always)]
    pub(crate) fn channels_view(
        &self,
    ) -> &crate::prelude::ListView<crate::generated::CacheChannel> {
        view_project_mut!(self, channels)
    }

    #[inline(always)]
    pub(crate) fn root_filename(&self) -> crate::prelude::String {
        view_read!(self, root_filename)
    }

    #[inline(always)]
    pub(crate) fn set_root_filename(&self, root_filename: crate::prelude::String) {
        view_write!(self, root_filename, root_filename)
    }
}

#[cfg(feature = "geometry-cache")]
impl CacheContext {
    #[inline(always)]
    pub(crate) fn get(&self) -> *mut InnerCacheContext {
        self.0.get().cast()
    }

    #[inline(always)]
    pub(crate) fn cache_mut_ptr(&self) -> *mut crate::generated::GeometryCache {
        view_raw_mut!(self, cache)
    }

    #[inline(always)]
    /// Moves the field out by bitwise read (`ptr::read`). C does this as plain
    /// struct assignment; the source field still holds the stale bits (no
    /// `Drop`), so the caller must overwrite it or treat it as moved-from.
    pub(crate) fn take_result(&self) -> crate::native::buf::Buf {
        view_read!(self, result)
    }

    #[inline(always)]
    pub(crate) fn set_result(&self, result: crate::native::buf::Buf) {
        view_write!(self, result, result)
    }

    #[inline(always)]
    pub(crate) fn ator_result(&self) -> crate::native::allocator::Allocator {
        view_read!(self, ator_result)
    }

    // `result` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn result_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, result)
    }

    // `tmp` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn tmp_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, tmp)
    }

    // `tmp_stack` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn tmp_stack_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, tmp_stack)
    }

    // `cache` — typed VIEW handle (reinterpret-in-place); accessors on `GeometryCacheView`.
    #[inline(always)]
    pub(crate) fn cache_view(&self) -> &GeometryCacheView {
        view_project_mut!(self, cache)
    }

    // `error` — typed VIEW handle (reinterpret-in-place); accessors on `ErrorView`.
    #[inline(always)]
    pub(crate) fn error_view(&self) -> &crate::native::error::ErrorView {
        view_project_mut!(self, error)
    }

    // `channel_name`/`xml_filename`/`stream_filename` (String) — typed VIEW
    // handles (reinterpret-in-place).
    #[inline(always)]
    pub(crate) fn channel_name_view(&self) -> &crate::prelude::StringView {
        view_project_mut!(self, channel_name)
    }
    #[inline(always)]
    pub(crate) fn xml_filename_view(&self) -> &crate::prelude::StringView {
        view_project_mut!(self, xml_filename)
    }
    #[inline(always)]
    pub(crate) fn stream_filename_view(&self) -> &crate::prelude::StringView {
        view_project_mut!(self, stream_filename)
    }
    // `open_file_cb` (RawOpenFileCb) — typed VIEW handle; `.fn_` is read + written.
    #[inline(always)]
    pub(crate) fn open_file_cb_view(&self) -> &crate::prelude::RawOpenFileCbView {
        view_project_mut!(self, open_file_cb)
    }
    // `open_file_cb` — raw-ptr getter (const address for `*const RawOpenFileCb` params).
    #[inline(always)]
    pub(crate) fn open_file_cb_ptr(&self) -> *const crate::generated::RawOpenFileCb {
        view_raw_const!(self, open_file_cb)
    }
    // `stream` (RawStream) — typed VIEW handle (reinterpret-in-place); callback leaves read-only.
    #[inline(always)]
    pub(crate) fn stream_view(&self) -> &crate::prelude::RawStreamView {
        view_project_mut!(self, stream)
    }
    /// C: `cc->buffer`
    #[inline(always)]
    pub(crate) fn buffer_run(&self) -> Run<'_, u8> {
        view_project_mut!(self, buffer).elems()
    }
    // `stream_filename` (String) / `xml_type`/`xml_format` (Copy enums) — value getter/setter.
    #[inline(always)]
    pub(crate) fn stream_filename(&self) -> String {
        view_read!(self, stream_filename)
    }
    #[inline(always)]
    pub(crate) fn set_stream_filename(&self, stream_filename: String) {
        view_write!(self, stream_filename, stream_filename)
    }
    #[inline(always)]
    pub(crate) fn xml_type(&self) -> CacheXmlType {
        view_read!(self, xml_type)
    }
    #[inline(always)]
    pub(crate) fn set_xml_type(&self, xml_type: CacheXmlType) {
        view_write!(self, xml_type, xml_type)
    }
    #[inline(always)]
    pub(crate) fn xml_format(&self) -> CacheXmlFormat {
        view_read!(self, xml_format)
    }
    #[inline(always)]
    pub(crate) fn set_xml_format(&self, xml_format: CacheXmlFormat) {
        view_write!(self, xml_format, xml_format)
    }
    // Whole-field accessors for fields that also expose a `_view` (subfield access):
    // `channel_name` read, `xml_filename` write (String), `open_file_cb` write (Copy),
    // `opts` write (RawGeometryCacheOpts is non-Copy — the setter moves the value in).
    #[inline(always)]
    pub(crate) fn channel_name(&self) -> String {
        view_read!(self, channel_name)
    }
    #[inline(always)]
    pub(crate) fn set_xml_filename(&self, xml_filename: String) {
        view_write!(self, xml_filename, xml_filename)
    }
    #[inline(always)]
    pub(crate) fn set_open_file_cb(&self, open_file_cb: crate::generated::RawOpenFileCb) {
        view_write!(self, open_file_cb, open_file_cb)
    }
    #[inline(always)]
    pub(crate) fn set_opts(&self, opts: crate::generated::RawGeometryCacheOpts) {
        view_write!(self, opts, opts)
    }

    // `opts` — typed VIEW handle (reinterpret-in-place); leaf accessors on `GeometryCacheOptsView`.
    #[inline(always)]
    pub(crate) fn opts_view(&self) -> &GeometryCacheOptsView {
        view_project_mut!(self, opts)
    }

    // `tmp_arr_size` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn tmp_arr_size_mut_ptr(&self) -> *mut usize {
        view_raw_mut!(self, tmp_arr_size)
    }

    // `tmp_arr` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn tmp_arr_mut_ptr(&self) -> *mut *mut u8 {
        view_raw_mut!(self, tmp_arr)
    }

    /// `tmp_arr` with its capacity, as scratch for the sorts.
    #[inline(always)]
    pub(crate) fn tmp_arr_run(&self) -> Run<'_, u8> {
        // SAFETY: `grow_tmp_arr` keeps `tmp_arr` pointing at `tmp_arr_size`
        // writable bytes, starting from `(null, 0)`. It is only regrown between
        // uses of the scratch.
        unsafe { Run::from_raw_parts(self.tmp_arr(), self.tmp_arr_size()) }
    }

    /// C: `ufbxi_grow_array(ator, &tmp_arr, &tmp_arr_size, n)` on this context's own slots.
    #[inline(always)]
    #[must_use]
    pub(crate) fn grow_tmp_arr(&self, n: usize) -> bool {
        // SAFETY: `tmp_arr`/`tmp_arr_size` are the paired buffer/capacity slots of this
        // context, only ever grown here through the one allocator named below
        // (and freed through it), starting from `(null, 0)`.
        unsafe {
            grow_array::<u8>(
                self.ator_tmp_view(),
                self.tmp_arr_mut_ptr(),
                self.tmp_arr_size_mut_ptr(),
                n,
            )
        }
    }

    // `string_pool` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn string_pool_mut_ptr(&self) -> *mut StringPool {
        view_raw_mut!(self, string_pool)
    }
    // `string_pool` (StringPool) — typed VIEW handle (reinterpret-in-place) for nested
    // access; whole value getter/setter for the faithful C struct-copy sites.
    #[inline(always)]
    pub(crate) fn string_pool_view(&self) -> &crate::native::string_pool::StringPoolView {
        view_project_mut!(self, string_pool)
    }
    #[inline(always)]
    /// Moves the field out by bitwise read (`ptr::read`). C does this as plain
    /// struct assignment; the source field still holds the stale bits (no
    /// `Drop`), so the caller must overwrite it or treat it as moved-from.
    pub(crate) fn take_string_pool(&self) -> StringPool {
        view_read!(self, string_pool)
    }
    #[inline(always)]
    pub(crate) fn set_string_pool(&self, string_pool: StringPool) {
        view_write!(self, string_pool, string_pool)
    }

    // `stream` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn stream_mut_ptr(&self) -> *mut RawStream {
        view_raw_mut!(self, stream)
    }

    // `result` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn result_mut_ptr(&self) -> *mut Buf {
        view_raw_mut!(self, result)
    }

    // `name_cap` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn name_cap_mut_ptr(&self) -> *mut usize {
        view_raw_mut!(self, name_cap)
    }

    // `name_buf` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn name_buf_mut_ptr(&self) -> *mut *mut u8 {
        view_raw_mut!(self, name_buf)
    }

    /// C: `ufbxi_grow_array(ator, &name_buf, &name_cap, n)` on this context's own slots.
    #[inline(always)]
    #[must_use]
    pub(crate) fn grow_name_buf(&self, n: usize) -> bool {
        // SAFETY: `name_buf`/`name_cap` are the paired buffer/capacity slots of this
        // context, only ever grown here through the one allocator named below
        // (and freed through it), starting from `(null, 0)`.
        unsafe {
            grow_array::<u8>(
                self.ator_tmp_view(),
                self.name_buf_mut_ptr(),
                self.name_cap_mut_ptr(),
                n,
            )
        }
    }

    // `error` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn error_mut_ptr(&self) -> *mut Error {
        view_raw_mut!(self, error)
    }

    // `ator_result` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn ator_result_mut_ptr(&self) -> *mut Allocator {
        view_raw_mut!(self, ator_result)
    }

    // `ator_result` (Allocator) — typed VIEW handle (reinterpret-in-place); accessors on AllocatorView.
    #[inline(always)]
    pub(crate) fn ator_result_view(&self) -> &crate::native::allocator::AllocatorView {
        view_project_mut!(self, ator_result)
    }

    // `imp` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn imp(&self) -> *mut GeometryCacheImp {
        view_read!(self, imp)
    }

    #[inline(always)]
    pub(crate) fn set_imp(&self, imp: *mut GeometryCacheImp) {
        view_write!(self, imp, imp)
    }

    /// C: `cc->pos .. cc->pos_end`, the unread bytes of `buffer`.
    #[inline(always)]
    pub(crate) fn window(&self) -> Run<'_, u8, Const> {
        let (pos, pos_end) = (view_read!(self, pos), view_read!(self, pos_end));
        // SAFETY: only `set_window` and `advance_window` write the pair, and both keep
        // it an in-order subrange of `buffer`; until then it is a null empty run.
        unsafe { Run::from_const_raw_parts(pos, pos_end.addr() - pos.addr()) }
    }

    /// C: `cc->pos = cc->buffer; cc->pos_end = cc->buffer + size;`
    #[inline(always)]
    pub(crate) fn set_window(&self, size: usize) {
        let window = self.buffer_run().subrun(0, size);
        view_write!(self, pos, window.as_ptr());
        view_write!(self, pos_end, window.as_ptr().wrapping_add(size));
    }

    /// C: `cc->pos += n;`
    #[inline(always)]
    pub(crate) fn advance_window(&self, n: usize) {
        let window = self.window();
        view_write!(self, pos, window.subrun(n, window.len() - n).as_ptr());
    }

    // `file_offset` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn file_offset(&self) -> u64 {
        view_read!(self, file_offset)
    }

    #[inline(always)]
    pub(crate) fn set_file_offset(&self, file_offset: u64) {
        view_write!(self, file_offset, file_offset)
    }

    /// C: `cc->name_buf`, all `name_cap` bytes of it.
    #[inline(always)]
    pub(crate) fn name_buf_run(&self) -> Run<'_, u8> {
        // SAFETY: the paired buffer/capacity slots written by `grow_name_buf`.
        unsafe { Run::from_raw_parts(self.name_buf(), self.name_cap()) }
    }

    // `name_cap` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn name_cap(&self) -> usize {
        view_read!(self, name_cap)
    }

    // `name_buf` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn name_buf(&self) -> *mut u8 {
        view_read!(self, name_buf)
    }

    // `xml_ticks_per_frame` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn xml_ticks_per_frame(&self) -> u32 {
        view_read!(self, xml_ticks_per_frame)
    }

    #[inline(always)]
    pub(crate) fn set_xml_ticks_per_frame(&self, xml_ticks_per_frame: u32) {
        view_write!(self, xml_ticks_per_frame, xml_ticks_per_frame)
    }

    // `xml_loaded` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn xml_loaded(&self) -> bool {
        view_read!(self, xml_loaded)
    }

    #[inline(always)]
    pub(crate) fn set_xml_loaded(&self, xml_loaded: bool) {
        view_write!(self, xml_loaded, xml_loaded)
    }

    // `mc_for8` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn mc_for8(&self) -> bool {
        view_read!(self, mc_for8)
    }

    #[inline(always)]
    pub(crate) fn set_mc_for8(&self, mc_for8: bool) {
        view_write!(self, mc_for8, mc_for8)
    }

    // `frames_per_second` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn frames_per_second(&self) -> f64 {
        view_read!(self, frames_per_second)
    }

    #[inline(always)]
    pub(crate) fn set_frames_per_second(&self, frames_per_second: f64) {
        view_write!(self, frames_per_second, frames_per_second)
    }

    // `tmp_arr_size` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn tmp_arr_size(&self) -> usize {
        view_read!(self, tmp_arr_size)
    }

    // `tmp_arr` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn tmp_arr(&self) -> *mut u8 {
        view_read!(self, tmp_arr)
    }

    /// C: `cc->channels[0 .. cc->num_channels]`
    #[inline(always)]
    pub(crate) fn channels_view(&self) -> &crate::prelude::ListView<CacheTmpChannel> {
        view_project_mut!(self, channels)
    }

    /// C: `cc->ator_tmp`, set for the whole load by `set_ator_tmp`.
    #[inline(always)]
    pub(crate) fn ator_tmp_view(&self) -> &AllocatorView {
        let ator_tmp = self.ator_tmp();
        ufbx_assert!(!ator_tmp.is_null());
        // SAFETY: the `set_ator_tmp` contract, for the non-null pointer.
        unsafe { AllocatorView::from_ptr(ator_tmp) }
    }

    // `ator_tmp` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn ator_tmp(&self) -> *mut Allocator {
        view_read!(self, ator_tmp)
    }

    /// Publish the temporary allocator used by cache allocation and teardown.
    ///
    /// # Safety
    ///
    /// `ator_tmp` must be non-null, retain write-capable provenance, and
    /// address a live, initialized, unmoved `Allocator` for every later cache
    /// operation, including retries and teardown. Allocations reached through
    /// this pointer must be owned by that allocator. `owned_by_scene` controls
    /// whether the cache frees the allocator itself; it does not relax these
    /// validity or lifetime requirements.
    #[inline(always)]
    pub(crate) unsafe fn set_ator_tmp(&self, ator_tmp: *mut Allocator) {
        view_write!(self, ator_tmp, ator_tmp)
    }

    // `owned_by_scene` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn owned_by_scene(&self) -> bool {
        view_read!(self, owned_by_scene)
    }

    #[inline(always)]
    pub(crate) fn set_owned_by_scene(&self, owned_by_scene: bool) {
        view_write!(self, owned_by_scene, owned_by_scene)
    }
}

// ufbx.c:24120-24162 `ufbxi_cache_read`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cache_read(cc: &CacheContext, dst: Run<'_, u8>, allow_eof: bool) -> Result<(), Fail> {
    let mut size: usize = dst.len();
    // C advances `char *dst`; `dst_pos` is that offset.
    let mut dst_pos: usize = 0;
    let buffered: usize = min_sz(cc.window().len(), size);
    dst.subrun(0, buffered)
        .copy_from(cc.window().subrun(0, buffered));
    cc.advance_window(buffered);
    size -= buffered;
    cc.set_file_offset(cc.file_offset().wrapping_add(buffered as u64));
    if size == 0 {
        return Ok(());
    }
    dst_pos += buffered;

    let buffer: Run<'_, u8> = cc.buffer_run();
    if size >= buffer.len() {
        let num_read: usize = cc.stream_view().read(dst.subrun(dst_pos, size));
        ufbxi_check_err_msg!(
            cc.error_view(),
            num_read <= size,
            "IO error",
            "num_read <= size"
        );
        if !allow_eof {
            ufbxi_check_err_msg!(
                cc.error_view(),
                num_read == size,
                "Truncated file",
                "num_read == size"
            );
        }
        cc.set_file_offset(cc.file_offset().wrapping_add(num_read as u64));
        size -= num_read;
        dst_pos += num_read;
    } else {
        let num_read: usize = cc.stream_view().read(buffer);
        ufbxi_check_err_msg!(
            cc.error_view(),
            num_read <= buffer.len(),
            "IO error",
            "num_read <= sizeof(cc->buffer)"
        );
        if !allow_eof {
            ufbxi_check_err_msg!(
                cc.error_view(),
                num_read >= size,
                "Truncated file",
                "num_read >= size"
            );
        }
        cc.set_window(buffer.len());
        dst.subrun(dst_pos, size)
            .copy_from(cc.window().subrun(0, size));
        cc.advance_window(size);
        cc.set_file_offset(cc.file_offset().wrapping_add(size as u64));

        let num_written: usize = min_sz(size, num_read);
        size -= num_written;
        dst_pos += num_written;
    }

    // C: `if (size > 0) { memset(dst, 0, size); }`
    for i in 0..size {
        dst.write_at(dst_pos + i, 0);
    }

    Ok(())
}

#[cfg(feature = "geometry-cache")]
#[inline(always)]
fn cache_read_array<const N: usize>(cc: &CacheContext, allow_eof: bool) -> Result<[u8; N], Fail> {
    let mut data = [0u8; N]; // ufbxi_uninit
    cache_read(cc, Run::from_mut_slice(&mut data), allow_eof)?;
    Ok(data)
}

// ufbx.c:24164-24200 `ufbxi_cache_skip`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cache_skip(cc: &CacheContext, mut size: u64) -> Result<(), Fail> {
    // C-parity: `cc->file_offset += size;` is uint64_t addition, which wraps.
    // `ufbxi_cache_load_pc2` (ufbx.c:24354) passes `total_points * 12 - 1`
    // guarded only by `total_points < UINT64_MAX / 12` (ufbx.c:24346), so a
    // crafted PC2 header reaches this with `size` near `UINT64_MAX`.
    cc.set_file_offset(cc.file_offset().wrapping_add(size));

    let buffered: u64 = min64(cc.window().len() as u64, size);
    cc.advance_window(buffered as usize);
    size -= buffered;

    if cc.stream_view().skip_fn().is_some() {
        while size >= MAX_SKIP_SIZE as u64 {
            size -= MAX_SKIP_SIZE as u64;
            ufbxi_check_err_msg!(
                cc.error_view(),
                cc.stream_view().skip(MAX_SKIP_SIZE - 1),
                "Truncated file",
                "cc->stream.skip_fn(cc->stream.user, UFBXI_MAX_SKIP_SIZE - 1)"
            );

            // Check that we can read at least one byte in case the file is broken
            // and causes us to seek indefinitely forwards as `fseek()` does not
            // report if we hit EOF...
            let mut single_byte = [0u8; 1]; // ufbxi_uninit
            let num_read: usize = cc.stream_view().read(Run::from_mut_slice(&mut single_byte));
            ufbxi_check_err_msg!(cc.error_view(), num_read <= 1, "IO error", "num_read <= 1");
            ufbxi_check_err_msg!(
                cc.error_view(),
                num_read == 1,
                "Truncated file",
                "num_read == 1"
            );
        }

        if size > 0 {
            ufbxi_check_err_msg!(
                cc.error_view(),
                cc.stream_view().skip(size as usize),
                "Truncated file",
                "cc->stream.skip_fn(cc->stream.user, (size_t)size)"
            );
        }
    } else {
        let mut skip_buf = [0u8; 2048]; // ufbxi_uninit
        while size > 0 {
            let to_skip: usize = min64(size, skip_buf.len() as u64) as usize;
            size -= to_skip as u64;
            ufbxi_check_err_msg!(
                cc.error_view(),
                cc.stream_view()
                    .read(Run::from_mut_slice(&mut skip_buf[..to_skip]))
                    != 0,
                "Truncated file",
                "cc->stream.read_fn(cc->stream.user, skip_buf, to_skip)"
            );
        }
    }

    Ok(())
}

// ufbx.c:24202 `#define ufbxi_cache_mc_tag(a,b,c,d)`
#[cfg(feature = "geometry-cache")]
#[inline(always)]
pub(crate) const fn cache_mc_tag(a: u8, b: u8, c: u8, d: u8) -> u32 {
    (a as u32) << 24u32 | (b as u32) << 16 | (c as u32) << 8u32 | (d as u32)
}

// ufbx.c:24204-24213 `ufbxi_cache_mc_read_tag`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
// Safe fn: the out-param is an unaliased caller local, spelled `&mut u32`
// (the panic-param policy applied to the cache readers).
pub(crate) fn cache_mc_read_tag(cc: &CacheContext, p_tag: &mut u32) -> Result<(), Fail> {
    let buf = cache_read_array::<4>(cc, true)?;
    *p_tag = (buf[0] as u32) << 24u32
        | (buf[1] as u32) << 16
        | (buf[2] as u32) << 8u32
        | (buf[3] as u32);
    if *p_tag == cache_mc_tag(b'F', b'O', b'R', b'8') {
        cc.set_mc_for8(true);
    }
    Ok(())
}

// ufbx.c:24215-24224 `ufbxi_cache_mc_read_u32`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cache_mc_read_u32(cc: &CacheContext, p_value: &mut u32) -> Result<(), Fail> {
    let buf = cache_read_array::<4>(cc, false)?;
    *p_value = (buf[0] as u32) << 24u32
        | (buf[1] as u32) << 16
        | (buf[2] as u32) << 8u32
        | (buf[3] as u32);
    if cc.mc_for8() {
        let _ = cache_read_array::<4>(cc, false)?;
    }
    Ok(())
}

// ufbx.c:24226-24240 `ufbxi_cache_mc_read_u64`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cache_mc_read_u64(cc: &CacheContext, p_value: &mut u64) -> Result<(), Fail> {
    if !cc.mc_for8() {
        let mut v32: u32 = 0; // C: ufbxi_uninit (fully written before the read)
        cache_mc_read_u32(cc, &mut v32)?;
        *p_value = v32 as u64;
    } else {
        let buf = cache_read_array::<8>(cc, false)?;
        let hi: u32 = (buf[0] as u32) << 24u32
            | (buf[1] as u32) << 16
            | (buf[2] as u32) << 8u32
            | (buf[3] as u32);
        let lo: u32 = (buf[4] as u32) << 24u32
            | (buf[5] as u32) << 16
            | (buf[6] as u32) << 8u32
            | (buf[7] as u32);
        *p_value = (hi as u64) << 32u32 | (lo as u64);
    }
    Ok(())
}

// ufbx.c:24242-24244 `ufbxi_cache_data_format_size`
#[cfg(feature = "geometry-cache")]
static CACHE_DATA_FORMAT_SIZE: [u8; 5] = [0, 4, 12, 8, 24];

// ufbx.c:24246-24327 `ufbxi_cache_load_mc`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cache_load_mc(cc: &CacheContext) -> Result<(), Fail> {
    const TAG_CACH: u32 = cache_mc_tag(b'C', b'A', b'C', b'H');
    const TAG_MYCH: u32 = cache_mc_tag(b'M', b'Y', b'C', b'H');
    const TAG_FOR4: u32 = cache_mc_tag(b'F', b'O', b'R', b'4');
    const TAG_FOR8: u32 = cache_mc_tag(b'F', b'O', b'R', b'8');
    const TAG_VRSN: u32 = cache_mc_tag(b'V', b'R', b'S', b'N');
    const TAG_STIM: u32 = cache_mc_tag(b'S', b'T', b'I', b'M');
    const TAG_ETIM: u32 = cache_mc_tag(b'E', b'T', b'I', b'M');
    const TAG_TIME: u32 = cache_mc_tag(b'T', b'I', b'M', b'E');
    const TAG_CHNM: u32 = cache_mc_tag(b'C', b'H', b'N', b'M');
    const TAG_SIZE: u32 = cache_mc_tag(b'S', b'I', b'Z', b'E');
    const TAG_FVCA: u32 = cache_mc_tag(b'F', b'V', b'C', b'A');
    const TAG_DVCA: u32 = cache_mc_tag(b'D', b'V', b'C', b'A');
    const TAG_FBCA: u32 = cache_mc_tag(b'F', b'B', b'C', b'A');
    const TAG_DBCA: u32 = cache_mc_tag(b'D', b'B', b'C', b'A');
    const TAG_DBLA: u32 = cache_mc_tag(b'D', b'B', b'L', b'A');

    let mut version: u32 = 0;
    let mut time_start: u32 = 0;
    let mut time_end: u32 = 0;
    let mut count: u32 = 0;
    let mut time: u32 = 0;
    loop {
        let mut tag: u32 = 0; // C: ufbxi_uninit (written before every read)
        let mut size: u64 = 0; // C: ufbxi_uninit (written before every read)
        cache_mc_read_tag(cc, &mut tag)?;
        if tag == 0 {
            break;
        }

        if tag == TAG_CACH || tag == TAG_MYCH {
            continue;
        }
        if cc.mc_for8() {
            let _ = cache_read_array::<4>(cc, false)?;
        }

        cache_mc_read_u64(cc, &mut size)?;
        let begin: u64 = cc.file_offset();

        let alignment: usize = if cc.mc_for8() { 8 } else { 4 };

        let mut format: CacheDataFormat = CacheDataFormat::Unknown;
        match tag {
            TAG_FOR4 => cc.set_mc_for8(false),
            TAG_FOR8 => cc.set_mc_for8(true),
            TAG_VRSN => cache_mc_read_u32(cc, &mut version)?,
            TAG_STIM => {
                cache_mc_read_u32(cc, &mut time_start)?;
                time = time_start;
            }
            TAG_ETIM => cache_mc_read_u32(cc, &mut time_end)?,
            TAG_TIME => cache_mc_read_u32(cc, &mut time)?,
            TAG_CHNM => {
                ufbxi_check_err!(
                    cc.error_view(),
                    size > 0 && size < usize::MAX as u64,
                    "size > 0 && size < SIZE_MAX"
                );
                let length: usize = size as usize - 1;
                // C computes `padded_length` with wrapping arithmetic
                // (ufbx.c:24284): a `size` within `alignment` of `SIZE_MAX`
                // wraps it to a tiny value while `length` stays huge, and the
                // channel-name descriptor then overruns `name_buf`. The port
                // rejects such a size instead.
                ufbxi_check_err!(
                    cc.error_view(),
                    size as usize <= usize::MAX - alignment,
                    "size + alignment - 1 does not wrap"
                );
                let padded_length: usize =
                    (size as usize).wrapping_add(alignment).wrapping_sub(1) & !(alignment - 1);
                ufbxi_check_err!(
                    cc.error_view(),
                    cc.grow_name_buf(padded_length),
                    "ufbxi_grow_array_size((cc->ator_tmp), sizeof(**(&cc->name_buf)), (&cc->name_buf), (&cc->name_cap), (padded_length))"
                );
                cache_read(cc, cc.name_buf_run().subrun(0, padded_length), false)?;
                // C strips the trailing NUL: `cc->channel_name.length = length;`
                cc.channel_name_view()
                    .set(String::from_run(cc.name_buf_run(), length));
                push_string_place_str(cc.string_pool_view(), cc.channel_name_view(), false)?;
            }
            TAG_SIZE => cache_mc_read_u32(cc, &mut count)?,
            TAG_FVCA => format = CacheDataFormat::Vec3Float,
            TAG_DVCA => format = CacheDataFormat::Vec3Double,
            TAG_FBCA => format = CacheDataFormat::RealFloat,
            TAG_DBCA => format = CacheDataFormat::RealDouble,
            TAG_DBLA => format = CacheDataFormat::RealDouble,
            _ => ufbxi_fail_err!(cc.error_view(), "Unknown tag"),
        }

        if format != CacheDataFormat::Unknown {
            let frame = cc.tmp_stack_view().push_zero_one::<CacheFrame>();
            ufbxi_check_err!(cc.error_view(), frame.is_some(), "frame");
            let frame = frame.unwrap();

            let elem_size: u32 = CACHE_DATA_FORMAT_SIZE[format as u32 as usize] as u32;
            let total_size: u64 = elem_size as u64 * count as u64;
            // C: `size >= elem_size * count` — `uint32_t * uint32_t` wraps mod
            // 2^32 BEFORE the comparison widens it to `uint64_t`.
            ufbxi_check_err!(
                cc.error_view(),
                size >= elem_size.wrapping_mul(count) as u64,
                "size >= elem_size * count"
            );

            frame.write_value(CacheFrame {
                channel: cc.channel_name(),
                time: time as f64 * (1.0 / 6000.0),
                filename: cc.stream_filename(),
                data_format: format,
                data_encoding: CacheDataEncoding::BigEndian,
                data_offset: cc.file_offset(),
                data_count: count,
                data_element_bytes: elem_size,
                data_total_bytes: total_size,
                file_format: CacheFileFormat::Mc,
                // From the zeroed push.
                mirror_axis: MirrorAxis::None,
                scale_factor: 0.0,
            });

            let end: u64 = begin.wrapping_add(
                size.wrapping_add(alignment as u64).wrapping_sub(1) & !((alignment - 1) as u64),
            );
            ufbxi_check_err!(
                cc.error_view(),
                end >= cc.file_offset(),
                "end >= cc->file_offset"
            );
            let left: u64 = end - cc.file_offset();
            cache_skip(cc, left)?;
        }
    }

    Ok(())
}

// ufbx.c:24329-24376 `ufbxi_cache_load_pc2`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cache_load_pc2(cc: &CacheContext) -> Result<(), Fail> {
    let header = cache_read_array::<32>(cc, false)?;
    let version = read_u32(&header[12..]);
    let num_points = read_u32(&header[16..]);
    let start_frame = read_f32(&header[20..]) as f64;
    let frames_per_sample = read_f32(&header[24..]) as f64;
    let num_samples = read_u32(&header[28..]);

    let _ = version;

    let frames = cc
        .tmp_stack_view()
        .push_zero_run::<CacheFrame>(num_samples as usize);
    ufbxi_check_err!(cc.error_view(), frames.is_some(), "frames");
    let frames = frames.unwrap();

    let total_points: u64 = num_points as u64 * num_samples as u64;
    ufbxi_check_err!(
        cc.error_view(),
        total_points < u64::MAX / 12,
        "total_points < UINT64_MAX / 12"
    );

    let mut offset: u64 = cc.file_offset();

    // Skip almost to the end of the data and try to read one byte as there's
    // nothing after the data so we can't detect EOF..
    if total_points > 0 {
        cache_skip(cc, total_points * 12 - 1)?;
        let _ = cache_read_array::<1>(cc, false)?;
    }

    let mut i: u32 = 0;
    while i < num_samples {
        let frame = frames.at(i as usize);

        let sample_frame: f64 = start_frame + i as f64 * frames_per_sample;
        frame.write_value(CacheFrame {
            channel: cc.channel_name(),
            time: sample_frame / cc.frames_per_second(),
            filename: cc.stream_filename(),
            data_format: CacheDataFormat::Vec3Float,
            data_encoding: CacheDataEncoding::LittleEndian,
            data_offset: offset,
            data_count: num_points,
            data_element_bytes: 12,
            // C: `num_points * 12` is `uint32_t` arithmetic (wraps mod 2^32)
            // that is only then widened to `uint64_t`.
            data_total_bytes: num_points.wrapping_mul(12) as u64,
            file_format: CacheFileFormat::Pc2,
            // From the zeroed push.
            mirror_axis: MirrorAxis::None,
            scale_factor: 0.0,
        });
        offset = offset.wrapping_add(num_points.wrapping_mul(12) as u64);
        i += 1;
    }

    Ok(())
}

// ufbx.c:24378-24383 `ufbxi_tmp_channel_less`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn tmp_channel_less(
    a: &View<CacheTmpChannel, Const>,
    b: &View<CacheTmpChannel, Const>,
) -> bool {
    str_less(a.name_view().bytes(), b.name_view().bytes())
}

// ufbx.c:24385-24390 `ufbxi_cache_sort_tmp_channels`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cache_sort_tmp_channels(
    cc: &CacheContext,
    channels: Run<'_, CacheTmpChannel>,
) -> Result<(), Fail> {
    ufbxi_check_err!(
        cc.error_view(),
        cc.grow_tmp_arr(channels.len().wrapping_mul(size_of::<CacheTmpChannel>())),
        "ufbxi_grow_array_size((cc->ator_tmp), sizeof(**(&cc->tmp_arr)), (&cc->tmp_arr), (&cc->tmp_arr_size), (count * sizeof(ufbxi_cache_tmp_channel)))"
    );
    stable_sort_run(16, channels, cc.tmp_arr_run(), tmp_channel_less);
    Ok(())
}

// ufbx.c:24392-24481 `ufbxi_cache_load_xml_imp`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cache_load_xml_imp(cc: &CacheContext, doc: &XmlDocumentView) -> Result<(), Fail> {
    ufbxi_check_err!(cc.error_view(), !cc.xml_loaded(), "!cc->xml_loaded");

    cc.set_xml_loaded(true);
    cc.set_xml_ticks_per_frame(250);
    cc.set_xml_filename(cc.stream_filename());

    let root: &XmlTagView = doc.root_view();
    if let Some(tag_root) = xml_find_child(root, c"Autodesk_Cache_File") {
        let tag_type = xml_find_child(tag_root, c"cacheType");
        let tag_fps = xml_find_child(tag_root, c"cacheTimePerFrame");
        let tag_channels = xml_find_child(tag_root, c"Channels");

        let mut num_extra: usize = 0;
        // C: `ufbxi_for(ufbxi_xml_tag, tag, tag_root->children, tag_root->num_children)`
        for tag in tag_root.children_iter() {
            if tag.num_children() != 1 {
                continue;
            }
            if crate::native::error::c_strcmp(tag.name_view().bytes(), b"extra\0") != 0 {
                continue;
            }
            let extra = cc.tmp_stack_view().push_run::<String>(1);
            ufbxi_check_err!(cc.error_view(), extra.is_some(), "extra");
            let extra: &StringView = extra.unwrap().at(0);
            // C: `*extra = tag->children[0].text;`
            extra.set(tag.children_iter().next().unwrap().text());
            push_string_place_str(cc.string_pool_view(), extra, false)?;
            num_extra += 1;
        }
        // Pops the `num_extra` strings pushed above from cc's tmp stack into
        // cc's result buffer.
        ufbxi_check_err!(
            cc.error_view(),
            cc.cache_view().extra_info_view().push_pop(
                cc.result_view(),
                cc.tmp_stack_view(),
                num_extra
            ),
            "cc->cache.extra_info.data"
        );

        if let Some(tag_type) = tag_type {
            let type_ = xml_find_attrib(tag_type, c"Type");
            let format = xml_find_attrib(tag_type, c"Format");
            if let Some(type_) = type_ {
                if crate::native::error::c_strcmp(type_.value_view().bytes(), b"OneFilePerFrame\0")
                    == 0
                {
                    cc.set_xml_type(CacheXmlType::FilePerFrame);
                } else if crate::native::error::c_strcmp(type_.value_view().bytes(), b"OneFile\0")
                    == 0
                {
                    cc.set_xml_type(CacheXmlType::SingleFile);
                }
            }
            if let Some(format) = format {
                if crate::native::error::c_strcmp(format.value_view().bytes(), b"mcc\0") == 0 {
                    cc.set_xml_format(CacheXmlFormat::Mcc);
                } else if crate::native::error::c_strcmp(format.value_view().bytes(), b"mcx\0") == 0
                {
                    cc.set_xml_format(CacheXmlFormat::Mcx);
                }
            }
        }

        if let Some(tag_fps) = tag_fps {
            if let Some(fps) = xml_find_attrib(tag_fps, c"TimePerFrame") {
                let value: u32 =
                    crate::native::float_parse::parse_uint32_radix(fps.value_view().bytes(), 10);
                if value > 0 {
                    cc.set_xml_ticks_per_frame(value);
                }
            }
        }

        if let Some(tag_channels) = tag_channels {
            let channels = cc
                .tmp_view()
                .push_zero_run::<CacheTmpChannel>(tag_channels.num_children());
            ufbxi_check_err!(cc.error_view(), channels.is_some(), "cc->channels");
            let channels = channels.unwrap();

            // C: `ufbxi_for(ufbxi_xml_tag, tag, tag_channels->children, tag_channels->num_children)`
            for tag in tag_channels.children_iter() {
                let name = xml_find_attrib(tag, c"ChannelName");
                let type_ = xml_find_attrib(tag, c"ChannelType");
                let interpretation = xml_find_attrib(tag, c"ChannelInterpretation");
                let (Some(name), Some(_channel_type), Some(interpretation)) =
                    (name, type_, interpretation)
                else {
                    continue;
                };

                // C: `&cc->channels[cc->num_channels++]`
                let num_channels: usize = cc.channels_view().count();
                let channel: &CacheTmpChannelView = channels.at(num_channels);
                cc.channels_view()
                    .set_run(channels.subrun(0, num_channels + 1));
                channel.name_view().set(name.value());
                channel.interpretation_view().set(interpretation.value());
                push_string_place_str(cc.string_pool_view(), channel.name_view(), false)?;
                push_string_place_str(cc.string_pool_view(), channel.interpretation_view(), false)?;

                let sampling_rate = xml_find_attrib(tag, c"SamplingRate");
                let start_time = xml_find_attrib(tag, c"StartTime");
                let end_time = xml_find_attrib(tag, c"EndTime");
                if let (Some(sampling_rate), Some(start_time), Some(end_time)) =
                    (sampling_rate, start_time, end_time)
                {
                    let sample_rate = crate::native::float_parse::parse_uint32_radix(
                        sampling_rate.value_view().bytes(),
                        10,
                    );
                    let start_time = crate::native::float_parse::parse_uint32_radix(
                        start_time.value_view().bytes(),
                        10,
                    );
                    let end_time = crate::native::float_parse::parse_uint32_radix(
                        end_time.value_view().bytes(),
                        10,
                    );
                    channel.set_sample_rate(sample_rate);
                    channel.set_start_time(start_time);
                    channel.set_end_time(end_time);
                    channel.set_current_time(channel.start_time());
                    channel.set_try_load(true);
                }
            }
        }
    }

    cache_sort_tmp_channels(cc, Run::from_list(cc.channels_view()))?;
    Ok(())
}

// ufbx.c:24483-24499 `ufbxi_cache_load_xml`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cache_load_xml(cc: &CacheContext) -> Result<(), Fail> {
    // C: `ufbxi_xml_load_opts opts = { 0 };`
    let mut opts: XmlLoadOpts = crate::native::zeroed::zeroed();
    opts.ator = cc.ator_tmp();
    opts.read_fn = cc.stream_view().read_fn();
    opts.read_user = cc.stream_view().user();
    opts.prefix = cc.window().as_ptr();
    opts.prefix_length = cc.window().len();
    // SAFETY: `opts` is a valid local; the error out-pointer is cc's own
    // error storage via its raw-ptr getter.
    let doc: *mut XmlDocument = unsafe { load_xml(&raw mut opts, cc.error_mut_ptr()) };
    ufbxi_check_err!(cc.error_view(), !doc.is_null(), "doc");

    // Bridge the raw `load_xml` result once; the view anchors the document for
    // the `cache_load_xml_imp` call, then `free_xml` reclaims the raw pointer.
    // SAFETY: `doc` is non-null and points to a valid `XmlDocument` stable until
    // `free_xml`.
    let xml_ok = cache_load_xml_imp(cc, unsafe { XmlDocumentView::from_ptr(doc) });
    // SAFETY: `doc` is the non-null `load_xml` result, not used after this.
    unsafe { free_xml(doc) };
    ufbxi_check_err!(cc.error_view(), xml_ok.is_ok(), "xml_ok");

    Ok(())
}

// ufbx.c:24501-24524 `ufbxi_cache_load_file`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
fn cache_load_file(cc: &CacheContext, filename: String) -> Result<(), Fail> {
    cc.set_stream_filename(filename);
    push_string_place_str(cc.string_pool_view(), cc.stream_filename_view(), false)?;

    // Assume all files have at least 16 bytes of header
    if cc.stream_view().read_fn().is_none() {
        ufbxi_fail_err_msg!(cc.error_view(), "cc->stream.read_fn", "IO error");
    }
    let magic_len: usize = cc.stream_view().read(cc.buffer_run().subrun(0, 16));
    ufbxi_check_err_msg!(
        cc.error_view(),
        magic_len <= 16,
        "IO error",
        "magic_len <= 16"
    );
    ufbxi_check_err_msg!(
        cc.error_view(),
        magic_len == 16,
        "Truncated file",
        "magic_len == 16"
    );
    cc.set_window(16);

    cc.set_file_offset(0);

    let magic: [u8; 16] = core::array::from_fn(|i| cc.buffer_run().copy_at(i));
    if crate::native::error::memcmp(&magic[..11], b"POINTCACHE2") == 0 {
        cache_load_pc2(cc)?;
    } else if crate::native::error::memcmp(&magic[..4], b"FOR4") == 0
        || crate::native::error::memcmp(&magic[..4], b"FOR8") == 0
    {
        cache_load_mc(cc)?;
    } else {
        cache_load_xml(cc)?;
    }

    Ok(())
}

// ufbx.c:24526-24542 `ufbxi_cache_try_open_file`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cache_try_open_file(
    cc: &CacheContext,
    filename: String,
    original_filename: Option<&View<crate::prelude::Blob, Const>>,
    p_found: &mut bool,
) -> Result<(), Fail> {
    cc.stream_view().write_value(RawStream::default());
    // SAFETY: `filename.data` is a NUL-terminated buffer at every caller —
    // either the `ufbxi_snprintf!`-formatted `name_buf` of
    // `cache_load_frame_files` or the explicitly NUL-terminated arena copy from
    // `cache_load_imp` — so `strlen` stops within `length` bytes.
    ufbxi_regression_assert!(unsafe { strlen(filename.data) } == filename.length);
    if !open_file(
        cc.open_file_cb_view(),
        cc.stream_view(),
        filename,
        original_filename,
        Some(cc.ator_tmp_view()),
        OpenFileType::GeometryCache,
    ) {
        return Ok(());
    }

    let ok = cache_load_file(cc, filename);
    *p_found = true;

    cc.stream_view().close();

    ok
}

// ufbx.c:24544-24627 `ufbxi_cache_load_frame_files`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cache_load_frame_files(cc: &CacheContext) -> Result<(), Fail> {
    if cc.xml_filename_view().length() == 0 {
        return Ok(());
    }

    let extension: &[u8];
    match cc.xml_format() {
        CacheXmlFormat::Mcc => extension = b"mc\0",
        CacheXmlFormat::Mcx => extension = b"mcx\0",
        _ => return Ok(()),
    }

    // Ensure worst case space for `path/filenameFrame123Tick456.mcx`
    let name_buf_len: usize = cc.xml_filename_view().length().wrapping_add(64);
    let name_buf = cc.tmp_view().push_run::<u8>(name_buf_len);
    ufbxi_check_err!(cc.error_view(), name_buf.is_some(), "name_buf");
    let name_buf: Run<'_, u8> = name_buf.unwrap();

    // Find the prefix before `.xml`
    let mut prefix_len: usize = cc.xml_filename_view().length();
    let mut i: usize = prefix_len;
    while i > 0 {
        if cc.xml_filename_view().bytes()[i - 1] == b'.' {
            prefix_len = i - 1;
            break;
        }
        i -= 1;
    }
    name_buf
        .subrun(0, prefix_len)
        .copy_from_slice(&cc.xml_filename_view().bytes()[..prefix_len]);
    // C: `snprintf(name_buf + prefix_len, name_buf_len - prefix_len, ...)`
    let suffix = || {
        let suffix: Run<'_, u8> = name_buf.subrun(prefix_len, name_buf_len - prefix_len);
        for i in 0..suffix.len() {
            suffix.write_at(i, 0);
        }
        unsafe { core::slice::from_raw_parts_mut(suffix.as_mut_ptr(), suffix.len()) }
    };

    if cc.xml_type() == CacheXmlType::SingleFile {
        let filename_len: usize =
            prefix_len.wrapping_add(ufbxi_snprintf!(suffix(), ".%s", extension) as usize);
        let mut found: bool = false;
        cache_try_open_file(
            cc,
            String::from_run(name_buf, filename_len),
            None,
            &mut found,
        )?
    } else if cc.xml_type() == CacheXmlType::FilePerFrame {
        let mut lowest_time: u32 = 0;
        loop {
            // Find the first `time >= lowest_time` value that has data in some channel
            let mut time: u32 = u32::MAX;
            // C: `ufbxi_for(ufbxi_cache_tmp_channel, chan, cc->channels, cc->num_channels)`
            let chans = Run::from_list(cc.channels_view()).iter();
            for chan in chans {
                if !chan.try_load() || chan.consecutive_fails() > 10 {
                    continue;
                }
                let sample_rate: u32 = if chan.sample_rate() != 0 {
                    chan.sample_rate()
                } else {
                    cc.xml_ticks_per_frame()
                };
                if chan.current_time() < lowest_time {
                    let delta: u32 = (lowest_time - chan.current_time() - 1) / sample_rate;
                    chan.set_current_time(
                        chan.current_time()
                            .wrapping_add(delta.wrapping_mul(sample_rate)),
                    );
                    if u32::MAX - chan.current_time() >= sample_rate {
                        chan.set_current_time(chan.current_time().wrapping_add(sample_rate));
                    } else {
                        chan.set_try_load(false);
                        continue;
                    }
                }
                if chan.current_time() <= chan.end_time() {
                    time = min32(time, chan.current_time());
                }
            }
            if time == u32::MAX {
                break;
            }

            // Try to load a file at the specified frame/tick
            let frame: u32 = time / cc.xml_ticks_per_frame();
            let tick: u32 = time % cc.xml_ticks_per_frame();
            let mut found: bool = false;

            let filename_len: usize = if tick == 0 {
                prefix_len.wrapping_add(ufbxi_snprintf!(
                        suffix(),
                        "Frame%u.%s",
                        frame,
                        extension
                    ) as usize)
            } else {
                prefix_len.wrapping_add(ufbxi_snprintf!(
                    suffix(),
                    "Frame%uTick%u.%s",
                    frame,
                    tick,
                    extension
                ) as usize)
            };
            cache_try_open_file(
                cc,
                String::from_run(name_buf, filename_len),
                None,
                &mut found,
            )?;

            // Update channel status
            // C: `ufbxi_for(ufbxi_cache_tmp_channel, chan, cc->channels, cc->num_channels)`
            let chans = Run::from_list(cc.channels_view()).iter();
            for chan in chans {
                if chan.current_time() == time {
                    chan.set_consecutive_fails(if found {
                        0
                    } else {
                        chan.consecutive_fails().wrapping_add(1)
                    });
                }
            }

            lowest_time = time.wrapping_add(1);
        }
    }

    Ok(())
}

// ufbx.c:24629-24639 `ufbxi_cmp_cache_frame_less`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cmp_cache_frame_less(
    a: &View<CacheFrame, Const>,
    b: &View<CacheFrame, Const>,
) -> bool {
    if a.channel_view().data() != b.channel_view().data() {
        // Channel names should be interned
        ufbxi_regression_assert!(!str_equal(
            a.channel_view().bytes(),
            b.channel_view().bytes()
        ));
        return str_less(a.channel_view().bytes(), b.channel_view().bytes());
    }
    a.time() < b.time()
}

// ufbx.c:24641-24646 `ufbxi_cache_sort_frames`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cache_sort_frames(
    cc: &CacheContext,
    frames: Run<'_, CacheFrame>,
) -> Result<(), Fail> {
    ufbxi_check_err!(
        cc.error_view(),
        cc.grow_tmp_arr(frames.len().wrapping_mul(size_of::<CacheFrame>())),
        "ufbxi_grow_array_size((cc->ator_tmp), sizeof(**(&cc->tmp_arr)), (&cc->tmp_arr), (&cc->tmp_arr_size), (count * sizeof(ufbx_cache_frame)))"
    );
    stable_sort_run(16, frames, cc.tmp_arr_run(), cmp_cache_frame_less);
    Ok(())
}

// ufbx.c:24648-24651 `ufbxi_cache_interpretation_name`
#[cfg(feature = "geometry-cache")]
#[repr(C)]
pub(crate) struct CacheInterpretationName {
    pub interpretation: CacheInterpretation,
    pub pattern: &'static [u8],
}
// The table below is immutable and its `const char *` member references an
// immutable string literal, so sharing is sound (same rationale as
// `LegacyProp` in `native::read`).
#[cfg(feature = "geometry-cache")]
unsafe impl Sync for CacheInterpretationName {}

// ufbx.c:24653-24657 `ufbxi_cache_interpretation_names`
#[cfg(feature = "geometry-cache")]
static CACHE_INTERPRETATION_NAMES: [CacheInterpretationName; 3] = [
    CacheInterpretationName {
        interpretation: CacheInterpretation::Points,
        pattern: b"\\cpoints?\0",
    },
    CacheInterpretationName {
        interpretation: CacheInterpretation::VertexPosition,
        pattern: b"\\cpositions?\0",
    },
    CacheInterpretationName {
        interpretation: CacheInterpretation::VertexNormal,
        pattern: b"\\cnormals?\0",
    },
];

// ufbx.c:24659-24721 `ufbxi_cache_setup_channels`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn cache_setup_channels(cc: &CacheContext) -> Result<(), Fail> {
    // C walks `tmp_chan` up to `tmp_end`.
    let tmp_channels: Run<'_, CacheTmpChannel> = Run::from_list(cc.channels_view());
    let mut tmp_chan: usize = 0;
    let frames: Run<'_, CacheFrame> = Run::from_list(cc.cache_view().frames_view());

    let mut begin: usize = 0;
    let mut num_channels: usize = 0;
    while begin < frames.len() {
        let frame: &CacheFrameView = frames.at(begin);
        let mut end: usize = begin + 1;
        while end < frames.len()
            && frames.at(end).channel_view().data() == frame.channel_view().data()
        {
            end += 1;
        }

        let chan = cc.tmp_stack_view().push_zero_one::<CacheChannel>();
        ufbxi_check_err!(cc.error_view(), chan.is_some(), "chan");
        let chan = chan.unwrap();

        chan.name_view().set(frame.channel_view().value());
        chan.interpretation_name_view().set(EMPTY_STRING.0);
        // C: `chan->frames.data = frame; chan->frames.count = end - begin;`
        chan.frames_view()
            .set_run(frames.subrun(begin, end - begin));

        while tmp_chan < tmp_channels.len()
            && str_less(
                tmp_channels.at(tmp_chan).name_view().bytes(),
                chan.name_view().bytes(),
            )
        {
            tmp_chan += 1;
        }
        if tmp_chan < tmp_channels.len()
            && str_equal(
                tmp_channels.at(tmp_chan).name_view().bytes(),
                chan.name_view().bytes(),
            )
        {
            chan.interpretation_name_view()
                .set(tmp_channels.at(tmp_chan).interpretation());
        }

        if frame.file_format() == CacheFileFormat::Pc2 {
            chan.set_interpretation(CacheInterpretation::VertexPosition);
        } else {
            // C: `ufbxi_for(const ufbxi_cache_interpretation_name, name, ufbxi_cache_interpretation_names, ufbxi_arraycount(...))`
            for name in &CACHE_INTERPRETATION_NAMES {
                if r#match(chan.interpretation_name_view().bytes(), name.pattern) {
                    chan.set_interpretation(name.interpretation);
                    break;
                }
            }
        }

        let mut mirror_axis: MirrorAxis = MirrorAxis::None;
        let mut scale_factor: Real = 1.0f32 as Real;
        if chan.interpretation() != CacheInterpretation::Unknown {
            mirror_axis = cc.opts_view().mirror_axis();
            if cc.opts_view().use_scale_factor() {
                scale_factor = cc.opts_view().scale_factor();
            }
        }
        chan.set_mirror_axis(mirror_axis);
        chan.set_scale_factor(scale_factor);
        for f in Run::from_list(chan.frames_view()).iter() {
            f.set_mirror_axis(mirror_axis);
            f.set_scale_factor(scale_factor);
        }

        num_channels += 1;
        begin = end;
    }

    // Pops the `num_channels` channels pushed above from cc's tmp stack into
    // cc's result buffer.
    ufbxi_check_err!(
        cc.error_view(),
        cc.cache_view().channels_view().push_pop(
            cc.result_view(),
            cc.tmp_stack_view(),
            num_channels
        ),
        "cc->cache.channels.data"
    );

    Ok(())
}

// ufbx.c:24724-24778 `ufbxi_cache_load_imp`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
///
/// # Safety
/// `cc` must be in an active cache-load phase. A successful call moves its
/// cache, result buffer, and string-pool buffer into the returned imp, so that
/// state must not be consumed again. `filename` must not alias scratch storage
/// that the load may grow, reuse, or free.
unsafe fn cache_load_imp(
    cc: &CacheContext,
    filename: &[u8],
) -> Result<crate::native::parse::FinishedImp<GeometryCacheImp>, Fail> {
    // SAFETY: an active cache-load phase provides a non-null temp allocator
    // that remains live and write-capable through both scratch buffers' use
    // and teardown. Both buffers are empty when this phase publishes it, and
    // every chunk they acquire belongs to that allocator.
    unsafe {
        cc.tmp_view().set_ator(cc.ator_tmp());
        cc.tmp_stack_view().set_ator(cc.ator_tmp());
    }

    cc.channel_name_view().set(String::empty());

    if cc.open_file_cb_view().fn_().is_none() {
        cc.open_file_cb_view()
            .set_fn_(Some(crate::native::api::default_open_file));
    }

    // Make sure the filename we pass to `open_file_fn()` is NULL-terminated.
    // The filename run is caller-owned or interned storage, distinct from the
    // temporary buffer grown below.
    let filename_data = cc.tmp_view().push_run::<u8>(filename.len().wrapping_add(1));
    ufbxi_check_err!(cc.error_view(), filename_data.is_some(), "filename_data");
    let filename_copy: Run<'_, u8> = filename_data.unwrap();
    filename_copy
        .subrun(0, filename.len())
        .copy_from_slice(filename);
    filename_copy.write_at(filename.len(), b'\0');
    let filename_copy: String = String::from_run(filename_copy, filename.len());

    let mut found: bool = false;
    cache_try_open_file(cc, filename_copy, None, &mut found)?;
    if !found {
        set_err_info(Some(cc.error_view()), filename);
        ufbxi_fail_err_msg!(cc.error_view(), "open_file_fn()", "File not found");
    }

    cc.cache_view().set_root_filename(cc.stream_filename());

    cache_load_frame_files(cc)?;

    let num_frames: usize = cc.tmp_stack_view().num_items();
    ufbxi_check_err!(
        cc.error_view(),
        cc.cache_view()
            .frames_view()
            .push_pop(cc.result_view(), cc.tmp_stack_view(), num_frames),
        "cc->cache.frames.data"
    );

    cache_sort_frames(cc, Run::from_list(cc.cache_view().frames_view()))?;
    cache_setup_channels(cc)?;

    // Must be last allocation!
    cc.set_imp(cc.result_view().push(1));
    ufbxi_check_err!(cc.error_view(), !cc.imp().is_null(), "cc->imp");

    // C: `ufbxi_init_ref(...)` / `cc->imp->cache = cc->cache` /
    // `cc->imp->magic = ...` / `cc->imp->refcount.ator = cc->ator_result` /
    // `cc->imp->refcount.buf = cc->result` — the shared imp-finalization group.
    //
    // SAFETY (the `finish_imp` call and the store run below): `cc.imp()` is the
    // non-null single-element result-buf allocation pushed and checked just
    // above; it is the last allocation, so nothing else aliases it while these
    // header fields are stamped. `cache_mut_ptr` addresses `cc`'s own
    // `GeometryCache` field — a distinct allocation — and the helper moves it
    // into the fresh `imp` slot; `cc.cache` is not read again (PORTING.md
    // "Copy vs non-Copy internal structs": an explicit move).
    let finished_imp = unsafe {
        finish_imp(
            cc.imp(),
            core::ptr::null_mut(),
            cc.cache_mut_ptr(),
            cc.ator_result(),
            cc.take_result(),
        )
    };

    unsafe {
        (*cc.imp()).owned_by_scene = cc.owned_by_scene();
        (*cc.imp()).refcount.buf.ator = &raw mut (*cc.imp()).refcount.ator;
        (*cc.imp()).string_buf = cc.string_pool_view().take_buf();
        (*cc.imp()).string_buf.ator = &raw mut (*cc.imp()).refcount.ator;
    }

    Ok(finished_imp)
}

// ufbx.c:24780-24804 `ufbxi_cache_load`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
///
/// # Safety
/// `cc` must be in an active cache-load phase with live allocators and buffers.
/// Success consumes its result ownership; standalone teardown consumes its
/// allocators. A scene-owned failed attempt may be retried as below. `filename`
/// must not alias scratch storage that the load may grow, reuse, or free.
unsafe fn cache_load(cc: &CacheContext, filename: &[u8]) -> *mut GeometryCache {
    // On success the `FinishedImp` carries the finished imp through the shared
    // teardown to the return below.
    // SAFETY: the caller provides the active, unconsumed load phase forwarded
    // to `cache_load_imp`; this function performs its matching teardown.
    let result = unsafe { cache_load_imp(cc, filename) };

    buf_free(cc.tmp_view());
    buf_free(cc.tmp_stack_view());
    // SAFETY: `cc.ator_tmp()` is the live temp allocator `cc` loads through,
    // minted here as the handle `free` takes; the `name_buf`/`tmp_arr` runs are
    // `cc`'s own, each paired with that allocator and freed once; the context is
    // not used for allocation afterwards.
    unsafe {
        let ator_tmp = Some(cc.ator_tmp_view());
        free::<u8>(ator_tmp, cc.name_buf(), cc.name_cap());
        free::<u8>(ator_tmp, cc.tmp_arr(), cc.tmp_arr_size());
    }
    if !cc.owned_by_scene() {
        // SAFETY: single teardown — this free path runs once at the end of
        // `cache_load`, and when the cache is not owned by a scene the string
        // pool belongs to `cc` alone, so no other path frees its `temp_str`.
        unsafe {
            string_pool_temp_free(cc.string_pool_view());
        }
        // SAFETY: `cc.ator_tmp()` is that same live temp allocator, owned by
        // `cc` alone here and unmoved for the duration of the call; this is its
        // single, final teardown.
        unsafe { free_ator(cc.ator_tmp_view()) };
    }

    if let Ok(finished_imp) = result {
        // C: `return &cc->imp->cache;` — commit the finished imp across the ABI.
        finished_imp.into_payload()
    } else {
        fix_error_type(cc.error_view(), b"Failed to load geometry cache\0", None);
        if !cc.owned_by_scene() {
            // On the failure path the result buf never reached an `imp`, so
            // `cc` still owns the result buf, the string-pool buf and the
            // result allocator.
            buf_free(cc.result_view());
            buf_free(cc.string_pool_view().buf_view());
            // SAFETY: `cc.ator_result_view()` is `cc`'s own result allocator,
            // freed exactly once here.
            unsafe { free_ator(cc.ator_result_view()) };
        }
        core::ptr::null_mut()
    }
}

// ufbx.c:24806-24843 `ufbxi_load_geometry_cache` (UFBXI_FEATURE_GEOMETRY_CACHE)
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) unsafe fn load_geometry_cache(
    filename: String,
    user_opts: *const RawGeometryCacheOpts,
) -> Result<*mut GeometryCache, Error> {
    // C: `ufbx_geometry_cache_opts opts; // ufbxi_uninit`
    let opts: RawGeometryCacheOpts = if !user_opts.is_null() {
        // SAFETY: `user_opts` is non-null and the caller's contract is that it
        // points at a readable, initialized options struct; the read copies it
        // and leaves the caller's copy intact (the struct is plain data).
        unsafe { core::ptr::read(user_opts) }
    } else {
        crate::native::zeroed::zeroed()
    };

    // C: `ufbxi_cache_context cc = { UFBX_ERROR_NONE };` / `ufbxi_allocator ator_tmp = { 0 };`
    let cc: CacheContext = crate::native::zeroed::zeroed();
    let mut ator_tmp: Allocator = crate::native::zeroed::zeroed();
    // SAFETY: both allocators report into `cc`'s own error slot; `cc` is this
    // frame's context and stays in place for the whole load, which also bounds
    // the local `ator_tmp`.
    unsafe {
        init_ator(
            cc.error_mut_ptr(),
            AllocatorView::from_mut(&mut ator_tmp),
            Some(View::<RawAllocatorOpts, Const>::from_ref(
                &opts.temp_allocator,
            )),
            c"temp",
        );
        init_ator(
            cc.error_mut_ptr(),
            cc.ator_result_view(),
            Some(View::<RawAllocatorOpts, Const>::from_ref(
                &opts.result_allocator,
            )),
            c"result",
        );
    }
    // SAFETY: `ator_tmp` was initialized above and remains live, unmoved, and
    // write-capable through cache loading and teardown. This context owns it,
    // so allocations reached through the published pointer are freed through
    // the same allocator before the local goes out of scope.
    unsafe { cc.set_ator_tmp(&raw mut ator_tmp) };

    let open_file_cb = opts.open_file_cb;
    cc.set_opts(opts);

    cc.set_open_file_cb(open_file_cb);

    // SAFETY: the pool and error sink are fields of the same live, unmoved
    // cache context; the error field remains write-capable for the pool's use.
    unsafe { cc.string_pool_view().set_error(cc.error_mut_ptr()) };
    // SAFETY: the string map is still fresh and empty. `cc.ator_tmp()` is
    // `cc`'s initialized temp allocator, live, unmoved, and write-capable until
    // cache teardown releases this map through it; `map_cmp_string` reads no
    // user data, so the null `cmp_user` meets its contract.
    unsafe {
        map_init(
            cc.string_pool_view().map_view(),
            cc.ator_tmp_view(),
            map_cmp_string,
            core::ptr::null_mut(),
        );
    }
    // SAFETY: the empty string buffer is owned by `cc` and uses its initialized
    // result allocator. The allocator remains live until the buffer is moved
    // into the cache imp or freed on failure.
    unsafe {
        cc.string_pool_view()
            .buf_view()
            .set_ator(cc.ator_result_mut_ptr())
    };
    cc.string_pool_view().buf_view().set_unordered(true);
    cc.string_pool_view().set_initial_size(64);
    // SAFETY: the empty result buffer uses the same live result allocator;
    // successful finalization transfers its chunks and allocator state
    // together, while failure frees the buffer before the allocator.
    unsafe { cc.result_view().set_ator(cc.ator_result_mut_ptr()) };

    let frames_per_second = cc.opts_view().frames_per_second();
    cc.set_frames_per_second(if frames_per_second > 0.0 {
        frames_per_second
    } else {
        30.0
    });

    // SAFETY: `filename` came from the raw API boundary and addresses its
    // declared readable run for the duration of this call; `cc` is fully
    // initialized above and has not yet been consumed.
    let cache: *mut GeometryCache = unsafe {
        let filename = slice_from_ptr(filename.data, filename.length);
        cache_load(&cc, filename)
    };
    if !cache.is_null() {
        // (The success-path `clear_error` of the caller's slot lives in the
        // boundary shim.)
        Ok(cache)
    } else {
        // C copies `cc`'s error — already `fix_error_type`d by `cache_load` —
        // into the caller's slot; the `Result` shape carries it by value.
        Err(cc.error_view().copied())
    }
}

// ufbx.c:24845-24849 `ufbxi_free_geometry_cache_imp` (UFBXI_FEATURE_GEOMETRY_CACHE)
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) unsafe fn free_geometry_cache_imp(imp: *mut GeometryCacheImp) {
    // SAFETY: the caller's contract is that `imp` points at a live
    // `GeometryCacheImp` — the magic read then confirms it is one of ours, and
    // `string_buf` is that header's own field, over which the `BufView` is
    // minted in place.
    ufbx_assert!(unsafe { (*imp).magic } == CACHE_IMP_MAGIC);
    buf_free(unsafe { BufView::from_ptr(&raw mut (*imp).string_buf) });
}

// ufbx.c:24853-24857 `ufbxi_geometry_cache_imp` (`#else` branch — feature disabled)
#[cfg(not(feature = "geometry-cache"))]
#[repr(C)]
pub(crate) struct GeometryCacheImp {
    pub refcount: Refcount,
    pub magic: u32,
    pub owned_by_scene: bool,
}

// SAFETY: `#[repr(C)]` with `refcount` leading, `CACHE_IMP_MAGIC` is the magic
// `ufbxi_get_imp(ufbxi_geometry_cache_imp, ...)` users check, and
// `header_parts` projects the two named fields of the passed `imp`. This arm
// has NO payload field (this build never creates a cache), but
// `ufbx_free_geometry_cache`/`ufbx_retain_geometry_cache` still compile their
// recovery against it, exactly like the C `#else` struct — recovery-only, no
// `ImpHeader`.
#[cfg(not(feature = "geometry-cache"))]
unsafe impl crate::native::parse::ImpRecover for GeometryCacheImp {
    type Payload = crate::generated::GeometryCache;
    const MAGIC: u32 = crate::native::allocator::CACHE_IMP_MAGIC;

    #[inline(always)]
    unsafe fn header_parts(imp: *mut Self) -> (*mut Refcount, *mut u32) {
        // SAFETY: the caller vouches `imp` addresses a live `GeometryCacheImp`,
        // so these field projections stay inside that allocation.
        unsafe { (&raw mut (*imp).refcount, &raw mut (*imp).magic) }
    }
}

// ufbx.c:24859-24867 `ufbxi_load_geometry_cache` (`#else` branch — feature
// disabled). C parity, NOT a stub: a build without `feature =
// "geometry-cache"` must report `UFBX_ERROR_FEATURE_DISABLED` exactly like a C
// build with `UFBX_MINIMAL`.
#[cfg(not(feature = "geometry-cache"))]
#[inline(never)]
pub(crate) unsafe fn load_geometry_cache(
    filename: String,
    user_opts: *const RawGeometryCacheOpts,
) -> Result<*mut GeometryCache, Error> {
    // C: `filename`/`user_opts` are unreferenced in the `#else` arm.
    let _ = (filename, user_opts);
    // C zero-fills the caller slot then formats into it; the `Result` shape
    // builds the same bytes in a local carried by `Err` (the shim owns the
    // slot writes).
    let mut error: Error = Error::default();
    ufbxi_fmt_err_info!(
        Some(crate::native::error::ErrorView::from_mut(&mut error)),
        "UFBX_ENABLE_GEOMETRY_CACHE"
    );
    ufbxi_report_err_msg!(
        crate::native::error::ErrorView::from_mut(&mut error),
        "UFBXI_FEATURE_GEOMETRY_CACHE",
        "Feature disabled"
    );
    Err(error)
}

// ufbx.c:24869-24871 `ufbxi_free_geometry_cache_imp` (`#else` branch — feature disabled)
#[cfg(not(feature = "geometry-cache"))]
#[inline(always)]
pub(crate) fn free_geometry_cache_imp(imp: *mut GeometryCacheImp) {
    let _ = imp;
}

// -- External files (ufbx.c:24875-25098)
//
// Outside C's geometry-cache `#if` — always compiled; only the body of
// `ufbxi_load_external_cache` forks on the feature.

// ufbx.c:24877-24879 `ufbxi_external_file_type`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ExternalFileType {
    GeometryCache = 0,
}

// ufbx.c:24881-24888 `ufbxi_external_file`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ExternalFile {
    type_: ExternalFileType,
    filename: String,
    absolute_filename: String,
    index: usize,
    data: *mut c_void,
    data_size: usize,
}

// Reinterpret-in-place VIEW over one `ufbxi_external_file` record inside the
// deduplicated run `load_external_files` materializes in uc's tmp buffer;
// `load_external_cache` takes it in place of C's `ufbxi_external_file *`.
//
// MINT INVARIANT (on top of `View::<_, Mut>::from_ptr`'s liveness and
// write-capable provenance): the viewed record's `filename` is NUL-terminated
// at index `length` — interned string-pool strings are. `load_external_cache`
// prints `filename.data` through a printf `%s`, and `String`'s
// `{ data, length }` pair cannot express that obligation, so it rides on this
// type's mint instead of on a raw-pointer parameter.
pub(crate) type ExternalFileView = View<ExternalFile>;

impl<M: Mode> View<CacheChannel, M> {
    #[inline(always)]
    pub(crate) fn name(&self) -> String {
        view_read_shared!(self, name)
    }

    #[inline(always)]
    pub(crate) fn name_view(&self) -> &View<String, M> {
        view_project!(self, name)
    }

    #[inline(always)]
    pub(crate) fn interpretation_name_view(&self) -> &View<String, M> {
        view_project!(self, interpretation_name)
    }

    #[inline(always)]
    pub(crate) fn frames_view(&self) -> &View<List<CacheFrame>, M> {
        view_project!(self, frames)
    }

    #[inline(always)]
    pub(crate) fn interpretation(&self) -> CacheInterpretation {
        view_read_shared!(self, interpretation)
    }
}

impl<M: Mode> View<GeometryCache, M> {
    #[inline(always)]
    pub(crate) fn channels_list_view(&self) -> &View<List<CacheChannel>, M> {
        view_project!(self, channels)
    }
}

impl<M: Mode> View<ExternalFile, M> {
    #[inline(always)]
    pub(crate) fn type_(&self) -> ExternalFileType {
        view_read_shared!(self, type_)
    }
    #[inline(always)]
    pub(crate) fn filename(&self) -> String {
        view_read_shared!(self, filename)
    }
    #[inline(always)]
    pub(crate) fn filename_view(&self) -> &View<String, M> {
        view_project!(self, filename)
    }
    #[inline(always)]
    pub(crate) fn absolute_filename_view(&self) -> &View<String, M> {
        view_project!(self, absolute_filename)
    }
    #[inline(always)]
    pub(crate) fn index(&self) -> usize {
        view_read_shared!(self, index)
    }
    #[inline(always)]
    pub(crate) fn data(&self) -> *mut c_void {
        view_read_shared!(self, data)
    }
}

impl ExternalFileView {
    #[inline(always)]
    pub(crate) fn set_type(&self, type_: ExternalFileType) {
        view_write!(self, type_, type_)
    }
    #[inline(always)]
    pub(crate) fn set_filename(&self, filename: String) {
        view_write!(self, filename, filename)
    }
    #[inline(always)]
    pub(crate) fn set_absolute_filename(&self, absolute_filename: String) {
        view_write!(self, absolute_filename, absolute_filename)
    }
    #[inline(always)]
    pub(crate) fn set_index(&self, index: usize) {
        view_write!(self, index, index)
    }
    #[inline(always)]
    pub(crate) fn set_data(&self, data: *mut c_void) {
        view_write!(self, data, data)
    }
}

// ufbx.c:24890-24899 `ufbxi_less_external_file`
pub(crate) fn less_external_file(
    a: &View<ExternalFile, Const>,
    b: &View<ExternalFile, Const>,
) -> bool {
    if a.type_() != b.type_() {
        return a.type_() < b.type_();
    }
    let cmp: i32 = str_cmp(a.filename_view().bytes(), b.filename_view().bytes());
    if cmp != 0 {
        return cmp < 0;
    }
    if a.index() != b.index() {
        return a.index() < b.index();
    }
    false
}

// ufbx.c:24901-24955 `ufbxi_load_external_cache`
#[cfg(feature = "geometry-cache")]
#[inline(never)]
pub(crate) fn load_external_cache(uc: &Context, file: &ExternalFileView) -> Result<(), Fail> {
    // C: `ufbxi_cache_context cc = { UFBX_ERROR_NONE };`
    let cc: CacheContext = crate::native::zeroed::zeroed();
    cc.set_owned_by_scene(true);

    cc.set_open_file_cb(uc.opts_view().open_file_cb());
    cc.set_frames_per_second(uc.scene_view().settings_view().frames_per_second());

    // Temporarily "borrow" allocators for the geometry cache
    // SAFETY: the pointer addresses `uc`'s live, unmoved temporary allocator,
    // which remains write-capable through both cache-load attempts and their
    // teardown. `owned_by_scene` keeps `cc` from freeing the borrowed
    // allocator, and the borrowed buffer state is returned to `uc` below.
    unsafe { cc.set_ator_tmp(uc.ator_tmp_mut_ptr()) };
    cc.set_string_pool(uc.take_string_pool());
    cc.set_result(uc.take_result());

    cc.opts_view().set_mirror_axis(uc.mirror_axis());
    cc.opts_view().set_use_scale_factor(true);
    cc.opts_view()
        .set_scale_factor(uc.scene_view().metadata_view().geometry_scale());

    // SAFETY: `cc` is in its first scene-owned cache-load phase. Its borrowed
    // allocators and buffers remain live in `uc` for the duration of the call.
    let mut cache: *mut GeometryCache = unsafe { cache_load(&cc, file.filename_view().bytes()) };
    if cache.is_null() {
        if cc.error_view().type_() == ErrorType::FileNotFound {
            cc.error_view().set_zero();
            // SAFETY: a scene-owned failed attempt leaves the borrowed
            // allocators active for this retry; the error was cleared above.
            cache = unsafe { cache_load(&cc, file.absolute_filename_view().bytes()) };
        }
    }

    // Return the "borrowed" allocators
    uc.set_string_pool(cc.take_string_pool());
    uc.set_result(cc.take_result());

    if cache.is_null() {
        if cc.error_view().type_() == ErrorType::FileNotFound {
            if uc.opts_view().ignore_missing_external_files() {
                // The `%s` conversion reads `file`'s `filename`, which the
                // `ExternalFileView` mint invariant vouches is NUL-terminated
                // at `length`. The verbatim C condition
                // text is supplied, so wrapping the condition does not perturb
                // the recorded error string.
                ufbxi_check!(
                    uc,
                    ufbxi_warnf!(
                        uc,
                        WarningType::MissingExternalFile,
                        "Failed to open geometry cache: %s",
                        file.filename_view().bytes()
                    )
                    .is_ok(),
                    "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_MISSING_EXTERNAL_FILE, ~0u, \"Failed to open geometry cache: %s\", file->filename.data)"
                );
                return Ok(());
            } else {
                cc.error_view().set_type_(ErrorType::ExternalFileNotFound);
                cc.error_view().description_view().set(String::from_static(
                    b"External file not found\0",
                    b"External file not found".len(),
                ));
            }
        }

        uc.error_view().write_value(cc.error_view().copied());
        return Err(Fail::unrecorded());
    }

    file.set_data(cache as *mut c_void);
    Ok(())
}

// ufbx.c:24950-24953 (`#else` branch of `UFBXI_FEATURE_GEOMETRY_CACHE`)
#[cfg(not(feature = "geometry-cache"))]
#[inline(never)]
pub(crate) fn load_external_cache(uc: &Context, file: &ExternalFileView) -> Result<(), Fail> {
    // C: `file` is unreferenced in the `#else` arm.
    let _ = file;
    if uc.opts_view().ignore_missing_external_files() {
        return Ok(());
    }

    ufbxi_fmt_err_info!(Some(uc.error_view()), "UFBX_ENABLE_GEOMETRY_CACHE");
    ufbxi_fail_msg!(uc, "UFBXI_FEATURE_GEOMETRY_CACHE", "Feature disabled");
}

// ufbx.c:24957-24964 `ufbxi_find_external_file`
#[inline(never)]
pub(crate) fn find_external_file<'a>(
    files: Run<'a, ExternalFile>,
    type_: ExternalFileType,
    name: &[u8],
) -> Option<&'a ExternalFileView> {
    let mut ix: usize = usize::MAX;
    let less = |file_ix: usize| {
        let a = files.at(file_ix);
        if type_ != a.type_() {
            type_ < a.type_()
        } else {
            // C: `strcmp(a->filename.data, name) < 0` — the lookup stops at the
            // first NUL, unlike the sort's length-aware `ufbxi_str_cmp`.
            crate::native::error::c_strcmp(a.filename_view().bytes(), name) < 0
        }
    };
    let equal = |file_ix: usize| {
        let a = files.at(file_ix);
        a.type_() == type_ && a.filename().data == name.as_ptr()
    };
    macro_lower_bound_eq(32, &mut ix, 0, files.len(), less, equal);
    if ix != usize::MAX {
        Some(files.at(ix))
    } else {
        None
    }
}

// ufbx.c:24966-25032 `ufbxi_load_external_files`
#[inline(never)]
pub(crate) fn load_external_files(uc: &Context) -> Result<(), Fail> {
    let mut num_files: usize = 0;

    // Gather external files to deduplicate them
    // C: `ufbxi_for_ptr_list(ufbx_cache_file, p_cache, uc->scene.cache_files)`
    for cache in uc.scene_view().cache_files_view().iter() {
        if cache.filename().length > 0 {
            let file = uc.tmp_stack_view().push_zero_one::<ExternalFile>();
            ufbxi_check!(uc, file.is_some(), "file");
            let file = file.unwrap();
            // C: `file->index = num_files++;`
            file.set_index(num_files);
            num_files += 1;
            file.set_type(ExternalFileType::GeometryCache);
            file.set_filename(cache.filename());
            file.set_absolute_filename(cache.absolute_filename());
        }
    }

    // Sort and load the external files
    // Pops the `num_files` entries pushed above from uc's tmp stack into
    // uc's own tmp buffer.
    let files = uc
        .tmp_view()
        .push_pop_run::<ExternalFile>(uc.tmp_stack_view(), num_files);
    ufbxi_check!(uc, files.is_some(), "files");
    let files = files.unwrap();
    unstable_sort_run(files, less_external_file);

    let mut prev_type: ExternalFileType = ExternalFileType::GeometryCache;
    let mut prev_name: *const u8 = core::ptr::null();
    // C: `ufbxi_for(ufbxi_external_file, file, files, num_files)`
    for file in files.iter() {
        if file.filename().data == prev_name && file.type_() == prev_type {
            continue;
        }
        if file.type_() == ExternalFileType::GeometryCache {
            load_external_cache(uc, file)?;
        }
        prev_name = file.filename().data;
        prev_type = file.type_();
    }

    // Patch the loaded files
    // C: `ufbxi_for_ptr_list(ufbx_cache_file, p_cache, uc->scene.cache_files)`
    for cache in uc.scene_view().cache_files_view().iter() {
        let file = find_external_file(
            files,
            ExternalFileType::GeometryCache,
            cache.filename_view().bytes(),
        );
        if let Some(file) = file.filter(|file| !file.data().is_null()) {
            cache.set_external_cache(
                // SAFETY: `load_external_cache` stored a retained cache here.
                Some(unsafe { Ref::from_ptr(file.data() as *mut GeometryCache) }),
            );
        }
    }

    // Patch the geometry deformers
    // C: `ufbxi_for_ptr_list(ufbx_cache_deformer, p_deformer, uc->scene.cache_deformers)`
    for deformer in uc.scene_view().cache_deformers_view().iter() {
        let cache_view: Option<&View<GeometryCache>> = deformer
            .file_view()
            .and_then(|file_view| file_view.external_cache_view());
        let Some(cache_view) = cache_view else {
            continue;
        };
        // `cache_view` views the file's retained external cache, which the
        // scene keeps alive for the deformer that stores the ref (`to_ref`
        // contract).
        deformer.set_external_cache(Some(unsafe { cache_view.to_ref() }));
        let channels = Run::from_list(cache_view.channels_list_view());

        // HACK: It seems like channels may be connected even if the name is wrong
        // and they work when exporting from Marvelous to Maya...
        if channels.len() == 1 {
            deformer.set_external_channel(Some(unsafe { channels.at(0).to_ref() }));
        } else {
            let channel: &StringView = deformer.channel_view();
            // C: `size_t ix = SIZE_MAX;` — pre-initialized because
            // `ufbxi_macro_lower_bound_eq` does NOT write the out-param on a miss.
            let mut ix: usize = usize::MAX;
            macro_lower_bound_eq(
                16,
                &mut ix,
                0,
                channels.len(),
                |channel_ix| str_less(channels.at(channel_ix).name_view().bytes(), channel.bytes()),
                |channel_ix| channels.at(channel_ix).name().data == channel.data(),
            );
            if ix != usize::MAX {
                deformer.set_external_channel(Some(unsafe { channels.at(ix).to_ref() }));
            }
        }
    }

    Ok(())
}

// ufbx.c:25034-25069 `ufbxi_transform_to_axes`
#[inline(never)]
pub(crate) fn transform_to_axes(uc: &Context, dst_axes: CoordinateAxes) {
    if !coordinate_axes_valid(uc.scene_view().settings_view().axes()) {
        return;
    }
    let axis_matrix_view = uc.axis_matrix_view();
    if !axis_matrix(
        axis_matrix_view,
        uc.scene_view().settings_view().axes(),
        dst_axes,
    ) {
        return;
    }

    if matrix_determinant(axis_matrix_view) < 0.0f32 as Real {
        if uc.opts_view().handedness_conversion_axis() != MirrorAxis::None {
            let mirror_axis: MirrorAxis = uc.opts_view().handedness_conversion_axis();
            uc.set_mirror_axis(mirror_axis);
            uc.scene_view()
                .metadata_view()
                .set_mirror_axis(uc.mirror_axis());

            let axis_matrix_view: &View<Matrix> = uc.axis_matrix_view();
            mirror_matrix_dst(axis_matrix_view, uc.mirror_axis());
            ufbxi_dev_assert!(matrix_determinant(axis_matrix_view) >= 0.0f32 as Real);

            // C: `ufbxi_for_ptr_list(ufbx_node, p_node, uc->scene.nodes)`
            for node in uc.scene_view().nodes_view().iter() {
                if !node.is_root() {
                    node.set_adjust_mirror_axis(mirror_axis);
                }
            }
        }
    }

    if uc.opts_view().space_conversion() == SpaceConversion::TransformRoot {
        let mut axis_mat: Matrix = uc.axis_matrix();
        let root_node_view: &View<Node> = uc.scene_view().root_node().view::<Mut>();
        if !is_transform_identity(root_node_view.local_transform_view()) {
            let root_mat: Matrix = transform_to_matrix(root_node_view.local_transform_view());
            axis_mat = matrix_mul(
                View::<Matrix, Const>::from_ref(&root_mat),
                View::<Matrix, Const>::from_ref(&axis_mat),
            );
        }

        mirror_matrix(View::<Matrix>::from_mut(&mut axis_mat), uc.mirror_axis());
        root_node_view.set_local_transform(matrix_to_transform(View::<Matrix, Const>::from_ref(
            &axis_mat,
        )));
        root_node_view.set_node_to_parent(axis_mat);
    }
}

// ufbx.c:25071-25098 `ufbxi_scale_units`
#[inline(never)]
pub(crate) fn scale_units(uc: &Context, mut target_meters: Real) -> Result<(), Fail> {
    if uc.scene_view().settings_view().unit_meters() <= 0.0f32 as Real {
        return Ok(());
    }
    target_meters = round_if_near(&POW10_TARGETS, target_meters);

    let mut ratio: Real = uc.scene_view().settings_view().unit_meters() / target_meters;
    ratio = round_if_near(&POW10_TARGETS, ratio);
    if ratio == 1.0f32 as Real {
        return Ok(());
    }

    uc.set_unit_scale(ratio);

    if uc.opts_view().space_conversion() == SpaceConversion::TransformRoot {
        let root_node = uc.scene_view().root_node().view::<Mut>();
        let mut local_transform = root_node.local_transform();
        local_transform.scale.x *= ratio;
        local_transform.scale.y *= ratio;
        local_transform.scale.z *= ratio;
        root_node.set_local_transform(local_transform);
        for col in 0..3 {
            root_node.node_to_parent_view().col(col).scale_by(ratio);
        }
    }

    Ok(())
}
