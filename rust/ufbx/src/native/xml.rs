//! Port of the `// -- XML` banner section (ufbx.c:7240-7677).
//!
//! C gates the whole section on `UFBXI_FEATURE_XML`, which is DERIVED from
//! `UFBXI_FEATURE_GEOMETRY_CACHE` (ufbx.c:177-185) and is not independently
//! selectable — the Rust mapping is `#[cfg(feature = "geometry-cache")]` on
//! the whole module (PORTING.md "Macros & feature gates"). The parser has no
//! public entry point of its own: it exists only to feed
//! `ufbxi_cache_load_xml` in `native::cache`, so there is nothing to keep
//! callable when the feature is off.
// A full `c-abi` + `dev` build requires every ported item to be reachable;
// reduced feature sets legitimately leave gated helpers unused.
#![cfg_attr(not(all(feature = "c-abi", feature = "dev")), allow(dead_code))]
#![cfg(feature = "geometry-cache")]
use crate::native::view::view_project_mut;
use crate::native::view::{Const, Mode};
use crate::prelude::{List, ListView};
use core::ffi::{c_void, CStr};

use crate::generated::Error;
use crate::native::allocator::{Allocator, AllocatorView};
use crate::native::api::EMPTY_STRING;
use crate::native::buf::{buf_free, Buf, BufView};
use crate::native::error::{c_strcmp, ufbxi_check_err, ufbxi_check_err_msg, ufbxi_fail_err, Fail};
use crate::native::platform::{ufbx_assert, IS_REGRESSION};
use crate::native::view::{view_raw_mut, view_read, view_write};
use crate::native::view::{Run, SliceViewIter, View};
use crate::prelude::{String, StringView};

// ufbx.c:53 `#define UFBXI_MAX_XML_DEPTH 32` — owned here; the XML tag parser
// is its only user.
pub(crate) const MAX_XML_DEPTH: usize = 32;

// ufbx.c:7248-7251 `ufbxi_xml_attrib`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct XmlAttrib {
    pub name: String,
    pub value: String,
}

// ufbx.c:7253-7262 `ufbxi_xml_tag`
#[repr(C)]
pub(crate) struct XmlTag {
    pub name: String,
    pub text: String,

    pub attribs: List<XmlAttrib>,
    pub children: List<XmlTag>,
}

// Reinterpret-in-place views over arena-allocated `XmlTag`/`XmlAttrib` runs
// (Rust-port infrastructure; see `native::view`). ufbx materializes children and
// attribs as contiguous `push_pop` runs walked by `ufbxi_for`, so
// `SliceViewIter` over `(children/attribs, num_children/num_attribs)` is the safe
// iteration form. `View<T>` supplies `get()` / `from_ptr()`; the accessors below
// are the per-struct residue.
pub(crate) type XmlTagView = View<XmlTag>;

impl View<XmlTag> {
    #[inline(always)]
    pub(crate) fn name_view(&self) -> &View<String> {
        view_project_mut!(self, name)
    }
    #[inline(always)]
    pub(crate) fn text(&self) -> String {
        view_read!(self, text)
    }
    #[inline(always)]
    pub(crate) fn text_view(&self) -> &View<String> {
        view_project_mut!(self, text)
    }
    #[inline(always)]
    pub(crate) fn attribs_view(&self) -> &ListView<XmlAttrib> {
        view_project_mut!(self, attribs)
    }
    /// C `ufbxi_for(ufbxi_xml_attrib, attrib, tag->attribs, tag->num_attribs)`.
    #[inline(always)]
    pub(crate) fn attribs_iter(&self) -> SliceViewIter<'_, XmlAttrib> {
        Run::from_list(self.attribs_view()).iter()
    }
    #[inline(always)]
    pub(crate) fn children_view(&self) -> &ListView<XmlTag> {
        view_project_mut!(self, children)
    }
    /// C `ufbxi_for(ufbxi_xml_tag, child, tag->children, tag->num_children)`.
    #[inline(always)]
    pub(crate) fn children_iter(&self) -> SliceViewIter<'_, XmlTag> {
        Run::from_list(self.children_view()).iter()
    }
}

pub(crate) type XmlAttribView = View<XmlAttrib>;

impl View<XmlAttrib> {
    #[inline(always)]
    pub(crate) fn name_view(&self) -> &View<String> {
        view_project_mut!(self, name)
    }
    #[inline(always)]
    pub(crate) fn value(&self) -> String {
        view_read!(self, value)
    }
    #[inline(always)]
    pub(crate) fn value_view(&self) -> &View<String> {
        view_project_mut!(self, value)
    }
}

// ufbx.c:7264-7267 `ufbxi_xml_document`
// NOT `Copy`/`Clone`: embeds the owning `Buf` the whole document is allocated
// from — see PORTING.md "Copy vs non-Copy structs".
#[repr(C)]
pub(crate) struct XmlDocument {
    pub root: *mut XmlTag,
    pub buf: Buf,
}

// ufbx.c:7269-7290 `ufbxi_xml_context`
#[repr(C)]
pub(crate) struct InnerXmlContext {
    pub error: Error,

    pub ator: *mut Allocator,

    pub tmp_stack: Buf,
    pub result: Buf,

    pub doc: *mut XmlDocument,

    pub read_fn: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> usize>,
    pub read_user: *mut c_void,

    pub tok: crate::native::allocator::GrowArray<u8>,
    pub tok_len: usize,

    pub pos: *const u8,
    pub pos_end: *const u8,
    pub data: [u8; 4096],

    pub io_error: bool,
}

// Safe `&XmlContext` handle over the fields-struct `InnerXmlContext`, mirroring the
// `Context`/`InnerContext` seam in `parse.rs`. `MaybeUninit` keeps it uniform with
// the other context wrappers (the embedded `Error` carries an `ErrorType` enum);
// `UnsafeCell` provides the interior mutability every `&XmlContext` site needs.
#[repr(transparent)]
pub(crate) struct XmlContext(core::cell::UnsafeCell<core::mem::MaybeUninit<InnerXmlContext>>);

crate::native::zeroed::zeroable_struct! {
    XmlContext { 0: inner }
}

impl XmlContext {
    #[inline(always)]
    pub(crate) fn get(&self) -> *mut InnerXmlContext {
        self.0.get().cast()
    }

    #[inline(always)]
    pub(crate) fn data_size(&self) -> usize {
        core::mem::size_of::<[u8; 4096]>()
    }

    #[inline(always)]
    /// Moves the field out by bitwise read (`ptr::read`). C does this as plain
    /// struct assignment; the source field still holds the stale bits (no
    /// `Drop`), so the caller must overwrite it or treat it as moved-from.
    pub(crate) fn take_result(&self) -> crate::native::buf::Buf {
        view_read!(self, result)
    }

    /// C: `xc->data`, all `sizeof(xc->data)` bytes of it.
    #[inline(always)]
    pub(crate) fn data_run(&self) -> Run<'_, u8> {
        let data: &View<[u8; 4096]> = view_project_mut!(self, data);
        data.elems()
    }

    // `result` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn result_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, result)
    }

    // `tmp_stack` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn tmp_stack_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, tmp_stack)
    }

    // `error` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn error_mut_ptr(&self) -> *mut Error {
        view_raw_mut!(self, error)
    }

    // `error` — anchored VIEW handle; accessors on `ErrorView`. Routes the
    // error-form check macros through the SAFE `fail_err`/`fail_err_no_stack`.
    #[inline(always)]
    pub(crate) fn error_view(&self) -> &crate::native::error::ErrorView {
        view_project_mut!(self, error)
    }

    #[inline(always)]
    pub(crate) fn set_io_error(&self, io_error: bool) {
        view_write!(self, io_error, io_error)
    }

    /// Publish the scan window `pos..pos_end`: C writes the two fields separately. Like
    /// any published run, the bytes stay live and unwritten until the next window.
    #[inline(always)]
    pub(crate) fn set_window<M: Mode>(&self, window: Run<'_, u8, M>) {
        view_write!(self, pos, window.as_ptr());
        view_write!(self, pos_end, window.as_ptr().wrapping_add(window.len()));
    }

    /// The scan window `pos..pos_end`. It is never empty between calls: `xml_advance`
    /// refills when `pos` reaches `pos_end`, and `xml_refill` always leaves a byte.
    #[inline(always)]
    pub(crate) fn window(&self) -> Run<'_, u8, Const> {
        let (pos, pos_end) = (view_read!(self, pos), view_read!(self, pos_end));
        // SAFETY: the pair written by `set_window`.
        unsafe { Run::from_const_raw_parts(pos, pos_end as usize - pos as usize) }
    }

    /// C: `*xc->pos`
    #[inline(always)]
    pub(crate) fn cur(&self) -> u8 {
        self.window().copy_at(0)
    }

    /// The bytes pushed to the current token.
    #[inline(always)]
    pub(crate) fn token(&self) -> Run<'_, u8> {
        self.tok().run().subrun(0, self.tok_len())
    }

    // `tok_len` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn tok_len(&self) -> usize {
        view_read!(self, tok_len)
    }

    #[inline(always)]
    pub(crate) fn set_tok_len(&self, tok_len: usize) {
        view_write!(self, tok_len, tok_len)
    }

    // `tok` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn tok(&self) -> &View<crate::native::allocator::GrowArray<u8>> {
        view_project_mut!(self, tok)
    }

    // `read_user` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn read_user(&self) -> *mut c_void {
        view_read!(self, read_user)
    }

    #[inline(always)]
    pub(crate) fn set_read_user(&self, read_user: *mut c_void) {
        view_write!(self, read_user, read_user)
    }

    // `read_fn` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn read_fn(
        &self,
    ) -> Option<unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> usize> {
        view_read!(self, read_fn)
    }

    #[inline(always)]
    pub(crate) fn set_read_fn(
        &self,
        read_fn: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> usize>,
    ) {
        view_write!(self, read_fn, read_fn)
    }

    // `doc` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn doc(&self) -> *mut XmlDocument {
        view_read!(self, doc)
    }

    #[inline(always)]
    pub(crate) fn set_doc(&self, doc: *mut XmlDocument) {
        view_write!(self, doc, doc)
    }

    // `ator` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn ator_view(&self) -> &AllocatorView {
        let ator = view_read!(self, ator);
        // SAFETY: `set_ator` publishes a live allocator before any use.
        unsafe { AllocatorView::from_ptr(ator) }
    }

    /// Publish the allocator used by XML parsing and document storage.
    ///
    /// # Safety
    ///
    /// `ator` must be non-null, retain write-capable provenance, and address a
    /// live, initialized, unmoved `Allocator` throughout parsing. On success
    /// it must remain valid until the returned document is passed to
    /// `free_xml()`, because that document retains the result buffer allocated
    /// through this pointer.
    #[inline(always)]
    pub(crate) unsafe fn set_ator(&self, ator: *mut Allocator) {
        view_write!(self, ator, ator)
    }
}

// ufbx.c:7292-7299 `enum { UFBXI_XML_CTYPE_* }`
pub(crate) const XML_CTYPE_WHITESPACE: u32 = 0x1;
pub(crate) const XML_CTYPE_SINGLE_QUOTE: u32 = 0x2;
pub(crate) const XML_CTYPE_DOUBLE_QUOTE: u32 = 0x4;
pub(crate) const XML_CTYPE_NAME_END: u32 = 0x8;
pub(crate) const XML_CTYPE_TAG_START: u32 = 0x10;
pub(crate) const XML_CTYPE_END_OF_FILE: u32 = 0x20;

// ufbx.c:7302-7305 `static const uint8_t ufbxi_xml_ctype[256]`
// Generated by `misc/gen_xml_ctype.py`
// The C initializer lists only the first 64 entries; the remaining 192 are
// implicitly zero (C aggregate initialization).
static XML_CTYPE: [u8; 256] = {
    let init: [u8; 64] = [
        32, 0, 0, 0, 0, 0, 0, 0, 0, 9, 9, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 9, 0, 12, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        16, 8, 8, 8,
    ];
    let mut table = [0u8; 256];
    let mut i = 0usize;
    while i < 64 {
        table[i] = init[i];
        i += 1;
    }
    table
};

// ufbx.c:7307-7316 `ufbxi_xml_refill`
#[inline(never)]
pub(crate) fn xml_refill(xc: &XmlContext) {
    // SAFETY: the sole entry point (`cache_load_xml` -> `load_xml`) fills
    // `read_fn` from an opened stream, so it is Some wherever refill runs; the
    // callback reads into `data`, which addresses `data_size()` writable bytes.
    // (`load_xml`'s signature admits a null `read_fn` with a non-empty prefix;
    // no caller does that today, and the `expect` panics if one ever does.)
    let mut num: usize = unsafe {
        (xc.read_fn().expect("stream read_fn"))(
            xc.read_user(),
            xc.data_run().as_mut_ptr() as *mut c_void,
            xc.data_size(),
        )
    };
    // PORT DIVERGENCE (ufbx.c:7310): C keeps `num == SIZE_MAX` (the read_fn
    // IO-error return), skipping the sentinel append and wrapping `pos_end` to
    // `data - 1` so later scans run past the buffer. Clamp it to a zero-length
    // read so the sentinel is appended and `pos_end` stays in bounds (the
    // `io_error` flag is then set by the short-read branch); reconcile once
    // upstream lands the fix.
    if num == usize::MAX {
        num = 0;
    }
    if num < xc.data_size() {
        xc.set_io_error(true);
        // C: `xc->data[num++] = '\0';`
        xc.data_run().write_at(num, b'\0');
        num += 1;
    }
    // C: `xc->pos = xc->data; xc->pos_end = xc->data + num;`
    xc.set_window(xc.data_run().subrun(0, num));
}

// ufbx.c:7318-7321 `ufbxi_xml_advance`
#[inline(always)]
pub(crate) fn xml_advance(xc: &XmlContext) {
    // C: `if (++xc->pos == xc->pos_end)` — pre-increment decomposed.
    let window = xc.window();
    let window = window.subrun(1, window.len() - 1);
    if window.len() == 0 {
        xml_refill(xc);
    } else {
        xc.set_window(window);
    }
}

// ufbx.c:7323-7330 `ufbxi_xml_push_token_char`
#[inline(never)]
pub(crate) fn xml_push_token_char(xc: &XmlContext, c: u8) -> Result<(), Fail> {
    if xc.tok_len() == xc.tok().cap() || IS_REGRESSION {
        ufbxi_check_err!(
            xc.error_view(),
            xc.tok().grow(xc.ator_view(), xc.tok_len() + 1),
            "ufbxi_grow_array_size((xc->ator), sizeof(**(&xc->tok)), (&xc->tok), (&xc->tok_cap), (xc->tok_len + 1))"
        );
    }
    xc.tok().run().write_at(xc.tok_len(), c);
    xc.set_tok_len(xc.tok_len() + 1);
    Ok(())
}

// ufbx.c:7332-7340 `ufbxi_xml_accept`
// C returns `int` 1/0; every call site consumes it as a boolean.
#[inline(never)]
pub(crate) fn xml_accept(xc: &XmlContext, ch: u8) -> bool {
    if xc.cur() == ch {
        xml_advance(xc);
        true
    } else {
        false
    }
}

// ufbx.c:7342-7347 `ufbxi_xml_skip_while`
#[inline(never)]
pub(crate) fn xml_skip_while(xc: &XmlContext, ctypes: u32) {
    while XML_CTYPE[xc.cur() as usize] as u32 & ctypes != 0 {
        xml_advance(xc);
    }
}

#[derive(Clone, Copy)]
enum XmlTokenStringSlot {
    Destination,
    TagText,
}

// Publish the current NUL-terminated token as one complete `String`. The
// result-buffer allocation must succeed before the destination exposes either
// descriptor field, so safe string consumers can never observe a new length
// paired with a null or stale data pointer.
#[inline(never)]
fn xml_publish_token_string(
    xc: &XmlContext,
    dst: &StringView,
    slot: XmlTokenStringSlot,
) -> Result<(), Fail> {
    let tok_len = xc.tok_len();
    // The token-building paths append a terminator before reaching this helper.
    ufbx_assert!(tok_len > 0);
    let data = xc.result_view().push_copy_run(xc.token());
    match slot {
        XmlTokenStringSlot::Destination => {
            ufbxi_check_err!(xc.error_view(), data.is_some(), "dst->data");
        }
        XmlTokenStringSlot::TagText => {
            ufbxi_check_err!(xc.error_view(), data.is_some(), "tag->text.data");
        }
    }

    // Publish both descriptor leaves through the whole-value setter so no split
    // state is observable.
    dst.set(String::from_run(data.unwrap(), tok_len - 1));
    Ok(())
}

// ufbx.c:7349-7381 `ufbxi_xml_skip_until_string`
#[allow(unused_assignments)]
#[inline(never)]
pub(crate) fn xml_skip_until_string(
    xc: &XmlContext,
    dst: Option<&StringView>,
    suffix: &[u8],
) -> Result<(), Fail> {
    xc.set_tok_len(0);
    let mut match_len: usize = 0;
    let mut ix: usize = 0;
    // C: `strlen(suffix)` — `suffix` carries the NUL of the C string literal
    // every call site passes, so the C length is the slice minus that byte.
    let suffix_len: usize = suffix.len() - 1;
    let mut buf: [u8; 16] = [0; 16];
    let wrap_mask: usize = buf.len() - 1;
    ufbx_assert!(suffix_len < buf.len());
    loop {
        let c: u8 = xc.cur();
        ufbxi_check_err_msg!(xc.error_view(), c != 0, "Truncated file");
        xml_advance(xc);
        if ix >= suffix_len {
            xml_push_token_char(xc, buf[(ix - suffix_len) & wrap_mask])?;
        }

        // C: `buf[ix++ & wrap_mask] = c;`
        buf[ix & wrap_mask] = c;
        ix += 1;
        match_len = 0;
        while match_len < suffix_len {
            // C-parity: `ix - suffix_len + match_len` wraps while the ring
            // buffer is still filling; the mask makes the wrapped value valid.
            if buf[ix.wrapping_sub(suffix_len).wrapping_add(match_len) & wrap_mask]
                != suffix[match_len]
            {
                break;
            }
            match_len += 1;
        }
        if match_len == suffix_len {
            break;
        }
    }

    xml_push_token_char(xc, b'\0')?;
    if let Some(dst) = dst {
        xml_publish_token_string(xc, dst, XmlTokenStringSlot::Destination)?;
    }

    Ok(())
}

// ufbx.c:7383-7458 `ufbxi_xml_read_until`
#[allow(unused_assignments)]
#[inline(never)]
pub(crate) fn xml_read_until(
    xc: &XmlContext,
    dst: Option<&StringView>,
    ctypes: u32,
) -> Result<(), Fail> {
    xc.set_tok_len(0);
    loop {
        let mut c: u8 = xc.cur();

        if c == b'&' {
            let entity_begin: usize = xc.tok_len();
            loop {
                xml_advance(xc);
                c = xc.cur();
                ufbxi_check_err!(xc.error_view(), c != b'\0', "c != '\\0'");
                if c == b';' {
                    break;
                }
                xml_push_token_char(xc, c)?;
            }
            xml_advance(xc);
            xml_push_token_char(xc, b'\0')?;

            let token = xc.token().bytes();
            let entity = &token[entity_begin..];
            xc.set_tok_len(entity_begin);

            if entity[0] == b'#' {
                // C: `unsigned long code` — 64-bit on the oracle targets; the
                // value always comes from `ufbxi_parse_uint32_radix`.
                let mut code: u64 = 0;
                if entity[1] == b'x' {
                    code = crate::native::float_parse::parse_uint32_radix(&entity[2..], 16) as u64;
                } else {
                    code = crate::native::float_parse::parse_uint32_radix(&entity[1..], 10) as u64;
                }

                let mut bytes: [u8; 5] = [0; 5];
                if code < 0x80 {
                    bytes[0] = code as u8;
                } else if code < 0x800 {
                    bytes[0] = (0xc0 | (code >> 6)) as u8;
                    bytes[1] = (0x80 | (code & 0x3f)) as u8;
                } else if code < 0x10000 {
                    bytes[0] = (0xe0 | (code >> 12)) as u8;
                    bytes[1] = (0x80 | ((code >> 6) & 0x3f)) as u8;
                    bytes[2] = (0x80 | (code & 0x3f)) as u8;
                } else {
                    bytes[0] = (0xf0 | (code >> 18)) as u8;
                    bytes[1] = (0x80 | ((code >> 12) & 0x3f)) as u8;
                    bytes[2] = (0x80 | ((code >> 6) & 0x3f)) as u8;
                    bytes[3] = (0x80 | (code & 0x3f)) as u8;
                }
                // C: `for (char *b = bytes; *b; b++)` — the pointer walk is one
                // run over the 5-byte local, so it is iterated directly. The
                // encoder above fills at most four bytes, so the trailing zero
                // stops the walk inside the array exactly as the C NUL does.
                for b in bytes {
                    if b == 0 {
                        break;
                    }
                    xml_push_token_char(xc, b)?;
                }
            } else {
                let mut ch: u8 = b'\0';
                if c_strcmp(entity, b"lt\0") == 0 {
                    ch = b'<';
                } else if c_strcmp(entity, b"quot\0") == 0 {
                    ch = b'"';
                } else if c_strcmp(entity, b"amp\0") == 0 {
                    ch = b'&';
                } else if c_strcmp(entity, b"apos\0") == 0 {
                    ch = b'\'';
                } else if c_strcmp(entity, b"gt\0") == 0 {
                    ch = b'>';
                }
                if ch != 0 {
                    xml_push_token_char(xc, ch)?;
                }
            }
        } else {
            if (XML_CTYPE[c as usize] as u32 & ctypes) != 0 {
                break;
            }
            ufbxi_check_err_msg!(xc.error_view(), c != 0, "Truncated file");
            xml_push_token_char(xc, c)?;
            xml_advance(xc);
        }
    }

    xml_push_token_char(xc, b'\0')?;
    if let Some(dst) = dst {
        xml_publish_token_string(xc, dst, XmlTokenStringSlot::Destination)?;
    }

    Ok(())
}

// Recursion limited by check at the start
// ufbx.c:7461-7579 `ufbxi_xml_parse_tag`
// `ufbxi_recursive_function(int, ufbxi_xml_parse_tag, (xc, depth, p_closing,
// opening), UFBXI_MAX_XML_DEPTH + 1, ...)` (ufbx.c:7462-7463): under
// regression a thread-local depth guard wraps the recursive body; otherwise
// the macro is empty and the wrapper is a plain call.
#[inline(never)]
pub(crate) fn xml_parse_tag(
    xc: &XmlContext,
    depth: usize,
    p_closing: &mut bool,
    opening: Option<&[u8]>,
) -> Result<(), Fail> {
    #[cfg(feature = "regression")]
    {
        std::thread_local! {
            static UFBXI_RECURSION_DEPTH: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
        }
        UFBXI_RECURSION_DEPTH.with(|d| {
            ufbx_assert!((d.get() as usize) < MAX_XML_DEPTH + 1);
            d.set(d.get() + 1);
        });
        let ret = xml_parse_tag_rec(xc, depth, p_closing, opening);
        UFBXI_RECURSION_DEPTH.with(|d| d.set(d.get() - 1));
        ret
    }
    #[cfg(not(feature = "regression"))]
    xml_parse_tag_rec(xc, depth, p_closing, opening)
}

// ufbx.c:7464-7579 `ufbxi_xml_parse_tag` body (the `_rec` half of the
// `ufbxi_recursive_function` body; see the wrapper above)
#[allow(unused_assignments)]
#[inline(never)]
fn xml_parse_tag_rec(
    xc: &XmlContext,
    depth: usize,
    p_closing: &mut bool,
    opening: Option<&[u8]>,
) -> Result<(), Fail> {
    ufbxi_check_err!(
        xc.error_view(),
        depth < MAX_XML_DEPTH,
        "depth < UFBXI_MAX_XML_DEPTH"
    );

    if !xml_accept(xc, b'<') {
        if xc.cur() == b'\0' {
            *p_closing = true;
        } else {
            // C: a null `dst` — the "discard the token" sentinel.
            xml_read_until(xc, None, XML_CTYPE_TAG_START | XML_CTYPE_END_OF_FILE)?;
            let mut has_text: bool = false;
            let mut i: usize = 0;
            while i < xc.tok_len() {
                if (XML_CTYPE[xc.token().copy_at(i) as usize] as u32 & XML_CTYPE_WHITESPACE) == 0 {
                    has_text = true;
                    break;
                }
                i += 1;
            }

            if has_text {
                let tag = xc.tmp_stack_view().push_zero_one::<XmlTag>();
                ufbxi_check_err!(xc.error_view(), tag.is_some(), "tag");
                let tag = tag.unwrap();
                tag.name_view().set(EMPTY_STRING.0);

                xml_publish_token_string(xc, tag.text_view(), XmlTokenStringSlot::TagText)?;
            }
        }
        return Ok(());
    }

    if xml_accept(xc, b'/') {
        // C: a null `dst` — the "discard the token" sentinel.
        xml_read_until(xc, None, XML_CTYPE_NAME_END)?;
        ufbxi_check_err!(
            xc.error_view(),
            opening.is_some_and(|opening| c_strcmp(xc.token().bytes(), opening) == 0),
            "opening && !strcmp(xc->tok, opening)"
        );
        xml_skip_while(xc, XML_CTYPE_WHITESPACE);
        if !xml_accept(xc, b'>') {
            return Err(Fail::unrecorded());
        }
        *p_closing = true;
        return Ok(());
    } else if xml_accept(xc, b'!') {
        if xml_accept(xc, b'[') {
            // C: `for (const char *ch = "CDATA["; *ch; ch++)` — the pointer
            // walk is one run over a NUL-terminated `'static` literal, so it is
            // iterated directly and stops at the same terminator.
            for ch in *b"CDATA[\0" {
                if ch == 0 {
                    break;
                }
                if !xml_accept(xc, ch) {
                    return Err(Fail::unrecorded());
                }
            }

            let tag = xc.tmp_stack_view().push_zero_one::<XmlTag>();
            ufbxi_check_err!(xc.error_view(), tag.is_some(), "tag");
            let tag = tag.unwrap();
            xml_skip_until_string(xc, Some(tag.text_view()), b"]]>\0")?;
            tag.name_view().set(EMPTY_STRING.0);
        } else if xml_accept(xc, b'-') {
            if !xml_accept(xc, b'-') {
                return Err(Fail::unrecorded());
            }
            // C: a null `dst` — the "discard the token" sentinel.
            xml_skip_until_string(xc, None, b"-->\0")?;
        } else {
            // TODO: !DOCTYPE
            // C: a null `dst` — the "discard the token" sentinel.
            xml_skip_until_string(xc, None, b">\0")?;
        }
        return Ok(());
    } else if xml_accept(xc, b'?') {
        // C: a null `dst` — the "discard the token" sentinel.
        xml_skip_until_string(xc, None, b"?>\0")?;
        return Ok(());
    }

    let tag = xc.tmp_stack_view().push_zero_one::<XmlTag>();
    ufbxi_check_err!(xc.error_view(), tag.is_some(), "tag");
    let tag = tag.unwrap();
    xml_read_until(xc, Some(tag.name_view()), XML_CTYPE_NAME_END)?;
    tag.text_view().set(EMPTY_STRING.0);

    let mut has_children: bool = false;

    let mut num_attribs: usize = 0;
    loop {
        xml_skip_while(xc, XML_CTYPE_WHITESPACE);
        if xml_accept(xc, b'/') {
            if !xml_accept(xc, b'>') {
                return Err(Fail::unrecorded());
            }
            break;
        } else if xml_accept(xc, b'>') {
            has_children = true;
            break;
        } else {
            let attrib = xc.tmp_stack_view().push_zero_one::<XmlAttrib>();
            ufbxi_check_err!(xc.error_view(), attrib.is_some(), "attrib");
            let attrib = attrib.unwrap();
            xml_read_until(xc, Some(attrib.name_view()), XML_CTYPE_NAME_END)?;
            xml_skip_while(xc, XML_CTYPE_WHITESPACE);
            if !xml_accept(xc, b'=') {
                return Err(Fail::unrecorded());
            }
            xml_skip_while(xc, XML_CTYPE_WHITESPACE);
            let mut quote_ctype: u32 = 0;
            if xml_accept(xc, b'"') {
                quote_ctype = XML_CTYPE_DOUBLE_QUOTE;
            } else if xml_accept(xc, b'\'') {
                quote_ctype = XML_CTYPE_SINGLE_QUOTE;
            } else {
                ufbxi_fail_err!(xc.error_view(), "Bad attrib value");
            }
            xml_read_until(xc, Some(attrib.value_view()), quote_ctype)?;
            xml_advance(xc);
            num_attribs += 1;
        }
    }

    // C publishes the count, then the pointer, then null-checks it; the port
    // checks first and publishes the pair together (a failed load never
    // exposes the tag).
    let attribs = xc
        .result_view()
        .push_pop_run::<XmlAttrib>(xc.tmp_stack_view(), num_attribs);
    ufbxi_check_err!(xc.error_view(), attribs.is_some(), "tag->attribs");
    tag.attribs_view().set_run(attribs.unwrap());

    if has_children {
        let children_begin: usize = xc.tmp_stack_view().num_items();
        loop {
            let mut closing: bool = false;
            xml_parse_tag(xc, depth + 1, &mut closing, Some(tag.name_view().bytes()))?;
            if closing {
                break;
            }
        }

        // `push_pop` moves exactly the `num_children` tags the loop stacked on
        // xc's tmp stack into xc's result buf.
        let num_children: usize = xc.tmp_stack_view().num_items() - children_begin;
        let children = xc
            .result_view()
            .push_pop_run::<XmlTag>(xc.tmp_stack_view(), num_children);
        ufbxi_check_err!(xc.error_view(), children.is_some(), "tag->children");
        tag.children_view().set_run(children.unwrap());
    }

    Ok(())
}

// ufbx.c:7581-7605 `ufbxi_xml_parse_root`
#[inline(never)]
pub(crate) fn xml_parse_root(xc: &XmlContext) -> Result<(), Fail> {
    let tag = xc.result_view().push_zero_one::<XmlTag>();
    ufbxi_check_err!(xc.error_view(), tag.is_some(), "tag");
    let tag = tag.unwrap();
    tag.name_view().set(EMPTY_STRING.0);
    tag.text_view().set(EMPTY_STRING.0);

    loop {
        let mut closing: bool = false;
        // C: a null `opening`: the root has no expected closing tag.
        xml_parse_tag(xc, 0, &mut closing, None)?;
        if closing {
            break;
        }
    }

    // `push_pop` moves exactly the `num_items` tags this parse stacked on xc's
    // tmp stack into xc's result buf.
    let num_children: usize = xc.tmp_stack_view().num_items();
    let children = xc
        .result_view()
        .push_pop_run::<XmlTag>(xc.tmp_stack_view(), num_children);
    ufbxi_check_err!(xc.error_view(), children.is_some(), "tag->children");
    tag.children_view().set_run(children.unwrap());

    let doc = xc.result_view().push_one::<XmlDocument>();
    ufbxi_check_err!(xc.error_view(), doc.is_some(), "xc->doc");
    let doc = doc.unwrap();
    xc.set_doc(doc.get());

    doc.write_value(XmlDocument {
        root: tag.get(),
        buf: xc.take_result(),
    });

    Ok(())
}

// ufbx.c:7607-7613 `ufbxi_xml_load_opts`
#[repr(C)]
pub(crate) struct XmlLoadOpts {
    pub ator: *mut Allocator,
    pub read_fn: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> usize>,
    pub read_user: *mut c_void,
    pub prefix: *const u8,
    pub prefix_length: usize,
}

crate::native::zeroed::zeroable_struct! {
    XmlLoadOpts { ator, read_fn, read_user, prefix, prefix_length }
}

// ufbx.c:7615-7649 `ufbxi_load_xml`
///
/// # Safety
///
/// `opts` must point to a live, initialized `XmlLoadOpts` and `error` must be
/// null or writable for one initialized `Error`. `(*opts).ator` must be
/// non-null, retain write-capable provenance, and address the allocator that
/// owns this parse for the whole operation. On success that allocator must
/// remain live and unmoved until the returned document is passed to
/// `free_xml()`, because the document owns the transferred result buffer.
#[inline(never)]
pub(crate) unsafe fn load_xml(opts: *mut XmlLoadOpts, error: *mut Error) -> *mut XmlDocument {
    // C: `ufbxi_xml_context xc = { UFBX_ERROR_NONE };` — the aggregate
    // initializer zeroes the whole (4 KiB) context.
    let xc: XmlContext = crate::native::zeroed::zeroed();
    // SAFETY: `opts` points at a live `XmlLoadOpts` the caller owns for the
    // duration of the call.
    let opts: &XmlLoadOpts = unsafe { &*opts };
    // SAFETY: the allocator meets this function's non-null, write-provenance, and
    // lifetime contract, including remaining live until `free_xml()` on success.
    // Both buffers are empty here; tmp is freed before return, while result and
    // the same allocator lifetime are transferred to the returned document.
    unsafe {
        xc.set_ator(opts.ator);
        xc.tmp_stack_view().set_ator(opts.ator);
        xc.result_view().set_ator(opts.ator);
    }
    xc.set_read_fn(opts.read_fn);
    xc.set_read_user(opts.read_user);

    xc.result_view().set_unordered(true);

    if opts.prefix_length > 0 {
        // SAFETY: `prefix`/`prefix_length` describe one caller-owned run,
        // non-empty per the check above and live for the parse.
        xc.set_window(unsafe { Run::from_const_raw_parts(opts.prefix, opts.prefix_length) });
    } else {
        xml_refill(&xc);
    }

    let ok = xml_parse_root(&xc).is_ok();

    buf_free(xc.tmp_stack_view());
    xc.tok().free(xc.ator_view());

    if ok {
        xc.doc()
    } else {
        buf_free(xc.result_view());
        if !error.is_null() {
            // SAFETY: `error` is the caller's live, writable `Error` slot
            // (checked non-null); the source is xc's own error field, copied
            // bitwise as C does with struct assignment.
            unsafe { core::ptr::write(error, core::ptr::read(xc.error_mut_ptr())) };
        }

        core::ptr::null_mut()
    }
}

// ufbx.c:7651-7655 `ufbxi_free_xml`
#[inline(never)]
pub(crate) unsafe fn free_xml(doc: *mut XmlDocument) {
    // Move the buf to the stack before freeing: `doc` itself is allocated from
    // this very buffer (C copies by struct assignment; `Buf` is not `Copy`).
    // SAFETY: `doc` is a live document `load_xml` returned (fn raw-param
    // contract); the bitwise read moves the owning `Buf` to the stack, and the
    // stale field dies with the storage this call frees.
    let mut buf: Buf = unsafe { core::ptr::read(&raw const (*doc).buf) };
    // `buf` is that live stack copy, the sole owner of the chunk list.
    buf_free(BufView::from_mut(&mut buf));
}

// ufbx.c:7657-7665 `ufbxi_xml_find_child`
// Explicit loop (not `Iterator::find`) mirrors the C `ufbxi_for` control-flow for
// upstream line-correspondence and hosts the per-element SAFETY note.
#[allow(clippy::manual_find)]
#[inline(never)]
pub(crate) fn xml_find_child<'a>(tag: &'a XmlTagView, name: &CStr) -> Option<&'a XmlTagView> {
    // C: `ufbxi_for(ufbxi_xml_tag, child, tag->children, tag->num_children)`
    for child in tag.children_iter() {
        if c_strcmp(child.name_view().bytes(), name.to_bytes_with_nul()) == 0 {
            return Some(child);
        }
    }
    None
}

// ufbx.c:7667-7675 `ufbxi_xml_find_attrib`
// Explicit loop (not `Iterator::find`) mirrors the C `ufbxi_for` control-flow for
// upstream line-correspondence and hosts the per-element SAFETY note.
#[allow(clippy::manual_find)]
#[inline(never)]
pub(crate) fn xml_find_attrib<'a>(tag: &'a XmlTagView, name: &CStr) -> Option<&'a XmlAttribView> {
    // C: `ufbxi_for(ufbxi_xml_attrib, attrib, tag->attribs, tag->num_attribs)`
    for attrib in tag.attribs_iter() {
        if c_strcmp(attrib.name_view().bytes(), name.to_bytes_with_nul()) == 0 {
            return Some(attrib);
        }
    }
    None
}
