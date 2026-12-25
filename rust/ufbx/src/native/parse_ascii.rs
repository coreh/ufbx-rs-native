//! Port of the `// -- ASCII parsing` banner section of `ufbx.c`
//! (starting at ufbx.c:9401). This module covers the section in full: the
//! refill/yield/peek/next source machinery, the magic-comment
//! version scanner, the space character class, the token string buffers, the
//! `ufbxi_ascii_span` array capture, the tokenizer plus its
//! `try_ignore_string`/`accept` front end (ufbx.c:9401-9905), and the
//! value/array parsing layer — the inline int/float array readers, the
//! `ufbxi_ascii_array_task` span scanner, and the base64 decoder
//! (ufbx.c:9907-10279), and finally the node-level parser
//! `ufbxi_ascii_parse_node` (ufbx.c:10282-10692).
//!
//! The `ufbxi_ascii` / `ufbxi_ascii_token` context structs are owned by
//! `native::parse` (they are declared with the rest of `ufbxi_context` at
//! ufbx.c:6239-6278) — used from here, not redefined. Number parsing routes
//! through `native::float_parse` (`ufbxi_parse_int64`/`ufbxi_parse_double`),
//! including the `UFBXI_PARSE_DOUBLE_AS_BINARY32` flag override for
//! `ua->parse_as_f32`.
//!
//! C `char` note: this section compares source bytes against ASCII ranges
//! (`c >= 'A' && c <= 'Z'`, ...). Every such comparison is bounded on BOTH
//! ends, so a byte >= 0x80 fails the range identically whether `char` is
//! signed (the oracle targets) or the `u8` used here; the PORTING.md
//! "`char` (value, where signedness is observable)" exception therefore does
//! NOT apply and plain `u8` storage is used throughout.
//!
//! Threading: `ua->retain_buf` / `ua->src_is_retained` / `uc->tmp_ascii_spans`
//! are used by the single-threaded path as well, so they carry no fork. The
//! `ufbxi_ascii_array_task` family (ufbx.c:9963-10155) IS the threaded array
//! worker; the only place it forks off the single-threaded path is its
//! thread-pool submission site in `ufbxi_ascii_parse_node`
//! (ufbx.c:10651-10657), which dispatches `ascii_array_task_fn` through
//! `ufbxi_thread_pool_create_task` / `ufbxi_thread_pool_run_task`
//! (`native::thread`) and falls back to the inline
//! `ufbxi_ascii_array_task_imp` when no task slot is available.
// A full `c-abi` + `dev` build requires every ported item to be reachable;
// reduced feature sets legitimately leave gated helpers unused.
#![cfg_attr(not(all(feature = "c-abi", feature = "dev")), allow(dead_code))]
use crate::native::parse::ArrayElem;
use crate::native::parse::ValueNum;
use crate::native::view::view_fields;
use core::ffi::c_void;

use crate::generated::{Exporter, WarningType};
use crate::native::allocator::ZERO_SIZE_BUFFER;
use crate::native::buf::{pop_size, push, push_pop_size, push_size, push_size_zero, BufView};
use crate::native::error::{
    memchr, memcmp, ufbxi_check, ufbxi_check_msg, ufbxi_check_return, ufbxi_check_return_msg,
    ufbxi_fail, ufbxi_fail_msg, Fail, EMPTY_CHAR,
};
use crate::native::float_parse::{
    parse_double, parse_double_init_flags, parse_inf_nan, parse_int64, PARSE_DOUBLE_AS_BINARY32,
};
use crate::native::hash::hash_string_check_ascii;
use crate::native::parse::{
    array_type_size, is_array_node, is_raw_string, normalize_array_type, report_progress,
    update_parse_state, ArrayInfo, AsciiTokenView, AsciiView, Context, Node, ParseState, Value,
    ValueArray, ValueType, ARRAY_FLAG_ACCURATE_F32, ARRAY_FLAG_PAD_BEGIN, ARRAY_FLAG_RESULT,
    ARRAY_FLAG_TMP_BUF, MAX_NODE_DEPTH, MAX_NON_ARRAY_VALUES,
};
use crate::native::platform::{
    f64_to_i32, f64_to_i64, max_sz, min32, to_size, ufbx_assert, ufbxi_dev_assert,
    MIN_THREADED_ASCII_VALUES,
};
use crate::native::string_pool::{push_sanitized_string, push_string, push_string_place_str};
use crate::native::thread::{thread_pool_create_task, thread_pool_run_task, Task};
use crate::native::view::{Mut, Run, View};
use crate::native::warnings::ufbxi_warnf;
use crate::prelude::{slice_from_ptr, Real, String};

// ufbx.c:9403 `#define UFBXI_ASCII_END '\0'`
pub(crate) const ASCII_END: u8 = b'\0';
// ufbx.c:9404 `#define UFBXI_ASCII_NAME 'N'`
pub(crate) const ASCII_NAME: u8 = b'N';
// ufbx.c:9405 `#define UFBXI_ASCII_BARE_WORD 'B'`
pub(crate) const ASCII_BARE_WORD: u8 = b'B';
// ufbx.c:9406 `#define UFBXI_ASCII_INT 'I'`
pub(crate) const ASCII_INT: u8 = b'I';
// ufbx.c:9407 `#define UFBXI_ASCII_FLOAT 'F'`
pub(crate) const ASCII_FLOAT: u8 = b'F';
// ufbx.c:9408 `#define UFBXI_ASCII_STRING 'S'`
pub(crate) const ASCII_STRING: u8 = b'S';

// C: `uc->data = uc->data_begin = ua->src = "";` (ufbx.c:9447) — the empty
// string literal is one readable NUL byte, and `ua->src_end = ua->src + 1`
// depends on that byte existing.
static ASCII_EMPTY_STRING: [u8; 1] = [0];

// ufbx.c:9410-9453 `ufbxi_ascii_refill`
// `allow(unused_assignments)`: C's `char *dst_buffer = NULL; size_t dst_size = 0;`
// initializers are kept verbatim even though both branches overwrite them.
#[allow(unused_assignments)]
#[inline(never)]
pub(crate) fn ascii_refill(uc: &Context) -> u8 {
    let ua: &AsciiView = uc.ascii_view();
    uc.set_data_offset(
        uc.data_offset()
            .wrapping_add(to_size(ua.src() as isize - uc.data_begin() as isize) as u64),
    );
    if uc.read_fn().is_some() {
        let mut dst_buffer: *mut u8 = core::ptr::null_mut();
        let mut dst_size: usize = 0;

        if !ua.retain_buf().is_null() {
            dst_size = uc.opts_view().read_buffer_size();
            // SAFETY: `retain_buf` is a non-null buf owned by `uc` (the array
            // reader parks its retention target there before refilling), so it
            // satisfies the `BufView::from_ptr` mint invariant.
            dst_buffer = push::<u8>(unsafe { BufView::from_ptr(ua.retain_buf()) }, dst_size);
            ufbxi_check_return!(uc, !dst_buffer.is_null(), b'\0', "dst_buffer");
            ua.set_src_is_retained(true);
            ua.set_src_buf(ua.retain_buf());
        } else {
            // Grow the read buffer if necessary
            if uc.read_buffer_size() < uc.opts_view().read_buffer_size() {
                let new_size: usize = uc.opts_view().read_buffer_size();
                ufbxi_check_return!(
                    uc,
 uc.grow_read_buffer(new_size),
                    b'\0',
                    "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->read_buffer)), (&uc->read_buffer), (&uc->read_buffer_size), (new_size))"
                );
            }
            dst_buffer = uc.read_buffer();
            dst_size = uc.read_buffer_size();
            ua.set_src_is_retained(false);
            ua.set_src_buf(core::ptr::null_mut());
        }

        // Read user data, return '\0' on EOF
        // TODO: Very unoptimal for non-full-size reads in some cases
        // SAFETY: `read_fn` is `Some` (enclosing branch) and is called with its
        // paired `read_user`; `dst_buffer` is the freshly pushed retain-buf run
        // or `uc`'s read buffer, in both cases `dst_size` writable bytes.
        let num_read: usize = unsafe {
            (uc.read_fn().expect("stream read_fn"))(
                uc.read_user(),
                dst_buffer as *mut core::ffi::c_void,
                dst_size,
            )
        };
        ufbxi_check_return_msg!(
            uc,
            num_read != usize::MAX,
            b'\0',
            "IO error",
            "num_read != SIZE_MAX"
        );
        ufbxi_check_return!(uc, num_read <= dst_size, b'\0', "num_read <= dst_size");
        if num_read == 0 {
            return b'\0';
        }

        // SAFETY: the scan window becomes the `num_read` bytes just read into
        // `dst_buffer`: `0 < num_read <= dst_size` (checked above), so the
        // end cursor is at most one past the end of the buffer and the first
        // byte is readable. `src_yield` is rewritten by the caller before the
        // scanner resumes. The parser cursor only mirrors
        // `src` (C: "TODO: Unify these properly"): its sizes are left stale,
        // which relies on nothing reading through the parser window while the
        // ASCII scanner owns the input — the mirror feeds the `data -
        // data_begin` progress offset only.
        unsafe {
            ua.set_src(dst_buffer);
            uc.set_data_begin(dst_buffer);
            uc.set_data(dst_buffer);
            ua.set_src_end(dst_buffer.add(num_read));
            *ua.src()
        }
    } else {
        // If the user didn't specify a `read_fn()` treat anything
        // past the initial data buffer as EOF.
        // SAFETY: the scan window becomes the one-byte `ASCII_EMPTY_STRING`
        // static (`+ 1` is its one-past-the-end); `src_yield` is rewritten by
        // the caller before the scanner resumes. The parser cursor only mirrors
        // `src` (C: "TODO: Unify these properly"): its sizes are left stale,
        // which relies on nothing reading through the parser window while the
        // ASCII scanner owns the input — the mirror feeds the `data -
        // data_begin` progress offset only.
        unsafe {
            ua.set_src(ASCII_EMPTY_STRING.as_ptr());
            uc.set_data_begin(ASCII_EMPTY_STRING.as_ptr());
            uc.set_data(ASCII_EMPTY_STRING.as_ptr());
            ua.set_src_end(ua.src().add(1));
        }
        b'\0'
    }
}

// ufbx.c:9455-9476 `ufbxi_ascii_yield`
#[inline(never)]
pub(crate) fn ascii_yield(uc: &Context) -> u8 {
    let ua: &AsciiView = uc.ascii_view();

    let ret: u8;
    if ua.src() == ua.src_end() {
        ret = ascii_refill(uc);
    } else {
        // SAFETY: `src != src_end`, so the cursor is inside the `src..src_end`
        // source window and one byte is readable there.
        ret = unsafe { *ua.src() };
    }

    // SAFETY: `src..src_end` is the published window, and the comparison keeps
    // `src + progress_interval` inside it; the parser cursor follows `src`.
    unsafe {
        if to_size(ua.src_end() as isize - ua.src() as isize) < uc.progress_interval() {
            ua.set_src_yield(ua.src_end());
        } else {
            ua.set_src_yield(ua.src().add(uc.progress_interval()));
        }
        uc.set_data(ua.src());
    }
    ufbxi_check_return!(
        uc,
        report_progress(uc).is_ok(),
        b'\0',
        "ufbxi_report_progress(uc)"
    );
    ret
}

// ufbx.c:9478-9483 `ufbxi_ascii_peek`
#[inline(always)]
pub(crate) fn ascii_peek(uc: &Context) -> u8 {
    let ua: &AsciiView = uc.ascii_view();
    if ua.src() == ua.src_yield() {
        return ascii_yield(uc);
    }
    // SAFETY: `src != src_yield` and `src <= src_yield <= src_end` (the source
    // window invariant), so one byte is readable at the cursor.
    unsafe { *ua.src() }
}

// ufbx.c:9485-9492 `ufbxi_ascii_next`
#[inline(always)]
pub(crate) fn ascii_next(uc: &Context) -> u8 {
    let ua: &AsciiView = uc.ascii_view();
    if ua.src() == ua.src_yield() {
        return ascii_yield(uc);
    }
    // SAFETY: `src != src_yield` and `src <= src_yield <= src_end` (the source
    // window invariant), so the one-step advance stays within that window.
    unsafe { ua.set_src(ua.src().add(1)) };
    if ua.src() == ua.src_yield() {
        return ascii_yield(uc);
    }
    // SAFETY: `src != src_yield` after the advance, so the cursor is strictly
    // before the window end and one byte is readable there.
    unsafe { *ua.src() }
}

// ufbx.c:9494-9531 `ufbxi_ascii_parse_version`
#[inline(never)]
pub(crate) fn ascii_parse_version(uc: &Context) -> u32 {
    // C: `uint8_t digits[3];` — written before read (`num_digits` gates every
    // read), zero-filled here.
    let mut digits: [u8; 3] = [0; 3];
    let mut num_digits: u32 = 0;

    let mut c: u8 = ascii_next(uc);

    let fmt: [u8; 11] = *b" FBX ?.?.?\0";
    let mut ix: u32 = 0;
    while num_digits < 3 {
        let r#ref: u8 = fmt[ix as usize];
        ix += 1;
        match r#ref {
            // Digit
            b'?' => {
                if c < b'0' || c > b'9' {
                    return 0;
                }
                digits[num_digits as usize] = c - b'0';
                num_digits += 1;
                c = ascii_next(uc);
            }

            // Whitespace
            b' ' => {
                while c == b' ' || c == b'\t' {
                    c = ascii_next(uc);
                }
            }

            // Literal character
            _ => {
                if c != r#ref {
                    return 0;
                }
                c = ascii_next(uc);
            }
        }
    }

    if num_digits != 3 {
        return 0;
    }
    1000u32 * digits[0] as u32 + 100u32 * digits[1] as u32 + 10u32 * digits[2] as u32
}

// ufbx.c:9533-9537 `ufbxi_space_mask`
pub(crate) const SPACE_MASK: u32 = (1u32 << (b' ' as u32 - 1))
    | (1u32 << (b'\t' as u32 - 1))
    | (1u32 << (b'\r' as u32 - 1))
    | (1u32 << (b'\n' as u32 - 1));

// ufbx.c:9539-9541 `ufbx_static_assert(space_codepoint, ...)`
const _: () = assert!(
    b' ' as u32 <= 32u32 && b'\t' as u32 <= 32u32 && b'\r' as u32 <= 32u32 && b'\n' as u32 <= 32u32
);

// ufbx.c:9543-9547 `ufbxi_is_space`
#[inline(always)]
pub(crate) fn is_space(c: u8) -> bool {
    let v: u32 = (c as u32).wrapping_sub(1);
    v < 32 && ((SPACE_MASK >> v) & 0x1) != 0
}

// ufbx.c:9549-9607 `ufbxi_ascii_skip_whitespace`
#[inline(never)]
pub(crate) fn ascii_skip_whitespace(uc: &Context) -> u8 {
    let ua: &AsciiView = uc.ascii_view();

    // Ignore whitespace
    let mut c: u8 = ascii_peek(uc);
    loop {
        while is_space(c) {
            c = ascii_next(uc);
        }

        // Line comment
        if c == b';' {
            let mut read_magic = false;
            // FBX ASCII files begin with a magic comment of form "; FBX 7.7.0 project file"
            // Try to extract the version number from the magic comment
            if !ua.read_first_comment() {
                ua.set_read_first_comment(true);
                let version: u32 = ascii_parse_version(uc);
                if version != 0 {
                    uc.set_version(version);
                    ua.set_found_version(true);
                    read_magic = true;
                }
            }

            c = ascii_next(uc);
            while c != b'\n' && c != b'\0' {
                c = ascii_next(uc);
            }
            c = ascii_next(uc);

            // Try to determine if this is a Blender 6100 ASCII file
            if read_magic {
                if c == b';' {
                    // C: `char line[32];` — only `line[0..line_len]` is ever
                    // read back, zero-filled here.
                    let mut line: [u8; 32] = [0; 32];
                    let mut line_len: usize = 0;

                    c = ascii_next(uc);
                    while c != b'\n' && c != b'\0' {
                        if line_len < core::mem::size_of_val(&line) {
                            line[line_len] = c;
                            line_len += 1;
                        }
                        c = ascii_next(uc);
                    }

                    if line_len >= 19 && memcmp(&line[..19], b" Created by Blender") == 0 {
                        uc.set_exporter(Exporter::BlenderAscii);
                    }
                }
            }
        } else {
            break;
        }
    }
    c
}

/// C: `ufbxi_grow_array(&uc->ator_tmp, &token->str_data, &token->str_cap, len)`
#[inline(always)]
fn ascii_grow_token(uc: &Context, token: &AsciiTokenView, len: usize) -> bool {
    // SAFETY: `str_data`/`str_cap` are the paired buffer/capacity slots of the
    // token, only ever grown here through `uc`'s own temp allocator.
    unsafe {
        crate::native::allocator::grow_array::<u8>(
            uc.ator_tmp_view(),
            token.str_data_mut_ptr(),
            token.str_cap_mut_ptr(),
            len,
        )
    }
}

impl AsciiView {
    /// Number of bytes in `src..src_yield`.
    #[inline(always)]
    fn buffered(&self) -> usize {
        to_size(self.src_yield() as isize - self.src() as isize)
    }
    /// C: `memchr(ua->src, c, ua->src_yield - ua->src)`, as an offset from `src`.
    #[inline(always)]
    fn find_buffered(&self, c: u8) -> Option<usize> {
        // SAFETY: `src..src_yield` is one readable run (`set_src`), which
        // nothing refills during this call.
        let bytes = unsafe { slice_from_ptr(self.src(), self.buffered()) };
        let match_: *const u8 = memchr(bytes, c);
        (!match_.is_null()).then(|| to_size(match_ as isize - self.src() as isize))
    }
    /// C: `ua->src += n;` within the buffered bytes.
    #[inline(always)]
    fn advance(&self, n: usize) {
        assert!(n <= self.buffered());
        // SAFETY: the checked advance keeps `src` in the published window.
        unsafe { self.set_src(self.src().add(n)) }
    }
}

// ufbx.c:9609-9620 `ufbxi_ascii_push_token_char`
#[inline(always)]
pub(crate) fn ascii_push_token_char(
    uc: &Context,
    token: &AsciiTokenView,
    c: u8,
) -> Result<(), Fail> {
    // Grow the string data buffer if necessary
    if token.str_len() == token.str_cap() {
        let len: usize = max_sz(token.str_len() + 1, 256);
        ufbxi_check!(
            uc,
            ascii_grow_token(uc, token, len),
            "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&token->str_data)), (&token->str_data), (&token->str_cap), (len))"
        );
    }

    // SAFETY: the guard/grow above leaves `str_len < str_cap` (the grow runs
    // only when the two are equal, and requests at least `str_len + 1`), so
    // `str_data + str_len` is a writable slot inside `token`'s string buffer.
    unsafe {
        *token.str_data().add(token.str_len()) = c;
    }
    // The increment stays within capacity by the same argument.
    token.set_str_len(token.str_len() + 1);

    Ok(())
}

// ufbx.c:9622-9634 `ufbxi_ascii_push_token_string`
#[inline(always)]
pub(crate) fn ascii_push_token_string(
    uc: &Context,
    token: &AsciiTokenView,
    data: &[u8],
) -> Result<(), Fail> {
    let length = data.len();
    // Grow the string data buffer if necessary
    if token.str_len() + length >= token.str_cap() {
        let len: usize = max_sz(token.str_len() + length, 256);
        ufbxi_check!(
            uc,
            ascii_grow_token(uc, token, len),
            "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&token->str_data)), (&token->str_data), (&token->str_cap), (len))"
        );
    }

    // SAFETY: the guard/grow above guarantees `str_len + length <= str_cap`
    // (the grow requests exactly that many bytes, so the capacity can land on
    // it), so the `length`-byte copy lands inside `token`'s string buffer
    // starting at `str_data + str_len`.
    unsafe {
        core::ptr::copy_nonoverlapping(
            data.as_ptr(),
            token.str_data().add(token.str_len()),
            length,
        );
    }
    // The advance stays within capacity by the same argument.
    token.set_str_len(token.str_len() + length);

    Ok(())
}

// ufbx.c:9636-9656 `ufbxi_ascii_skip_until`
#[inline(never)]
pub(crate) fn ascii_skip_until(uc: &Context, dst: u8) -> Result<(), Fail> {
    let ua: &AsciiView = uc.ascii_view();

    loop {
        let buffered: usize = ua.buffered();
        if let Some(match_) = ua.find_buffered(dst) {
            ua.advance(match_);
            break;
        } else {
            ua.advance(buffered);
        }
        if buffered == 0 {
            let c: u8 = ascii_yield(uc);
            ufbxi_check!(uc, c != b'\0', "c != '\\0'");
        }
    }

    Ok(())
}

// ufbx.c:9657-9661 `ufbxi_ascii_span`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct AsciiSpan {
    pub source: *const u8,
    pub length: usize,
}

// ufbx.c:9663-9705 `ufbxi_ascii_store_array`
#[inline(never)]
pub(crate) fn ascii_store_array(uc: &Context, tmp_buf: &BufView) -> Result<(), Fail> {
    let ua: &AsciiView = uc.ascii_view();

    // The `retain_buf` field is a raw back-pointer the ascii reader stores for
    // its own pushes; recover the pointer from the view.
    ua.set_retain_buf(tmp_buf.get());

    loop {
        // `src`/`src_yield` bracket the readable source window
        // (`src <= src_yield`).
        let buffered: usize = ua.buffered();
        if buffered == 0 {
            let c: u8 = ascii_yield(uc);
            ufbxi_check!(uc, c != b'\0', "c != '\\0'");
            continue;
        }

        let begin: *const u8 = ua.src();
        let match_: Option<usize> = ua.find_buffered(b'}');
        let mut length: usize = match_.unwrap_or(buffered);
        ua.advance(length);

        let span = uc.tmp_ascii_spans_view().push_one::<AsciiSpan>();
        ufbxi_check!(uc, span.is_some(), "span");
        let span = span.unwrap();
        if match_.is_some() {
            length += 1;
        }
        // C assigns `span->length` first and `span->source` in the branches.
        let mut source: *const u8 = begin;
        if !(ua.src_is_retained() || uc.read_fn().is_none()) {
            // SAFETY: `begin..begin+length` is inside the buffered window; the
            // match counted by the extra byte is one of its bytes.
            source = unsafe { tmp_buf.push_copy_raw::<u8>(length, begin) };
            ufbxi_check!(uc, !source.is_null(), "span->source");
        }
        span.write_value(AsciiSpan { source, length });

        if match_.is_some() {
            break;
        }
    }

    // Clear the `retain_buf` back-pointer.
    ua.set_retain_buf(core::ptr::null_mut());

    Ok(())
}

// ufbx.c:9707-9733 `ufbxi_ascii_try_ignore_string`
// C-parity: the C function returns `int` and conflates "not a string" (0) with
// the `ufbxi_check()` failure path (also 0) — the caller (ufbx.c:10371) cannot
// tell them apart and proceeds either way with `uc->error` set. Ported as
// `-> bool` with `ufbxi_check_return!(..., false)` so the error frame is still
// pushed; do NOT "fix" this into a `Result`.
// C `ufbxi_nodiscard` -> `#[must_use]`.
#[must_use]
#[inline(never)]
pub(crate) fn ascii_try_ignore_string(uc: &Context, token: &AsciiTokenView) -> bool {
    let ua: &AsciiView = uc.ascii_view();

    let c: u8 = ascii_skip_whitespace(uc);
    token.set_str_len(0);

    if c == b'"' {
        // Replace `prev_token` with `token` but swap the buffers so `token` uses
        // the now-unused string buffer of the old `prev_token`.
        let swap_data: *mut u8 = ua.prev_token_view().str_data();
        let swap_cap: usize = ua.prev_token_view().str_cap();
        ua.prev_token_view().write_value(ua.token());
        ua.token_view().set_str_data(swap_data);
        ua.token_view().set_str_cap(swap_cap);

        token.set_type_(ASCII_STRING);
        // Skip opening quote
        ascii_next(uc);
        ufbxi_check_return!(
            uc,
            ascii_skip_until(uc, b'"').is_ok(),
            false,
            "ufbxi_ascii_skip_until(uc, '\"')"
        );
        // Skip closing quote
        ascii_next(uc);
        return true;
    }

    false
}

// ufbx.c:9735-9893 `ufbxi_ascii_next_token`
#[inline(never)]
pub(crate) fn ascii_next_token(uc: &Context, token: &AsciiTokenView) -> Result<(), Fail> {
    let ua: &AsciiView = uc.ascii_view();

    // Replace `prev_token` with `token` but swap the buffers so `token` uses
    // the now-unused string buffer of the old `prev_token`.
    let swap_data: *mut u8 = ua.prev_token_view().str_data();
    let swap_cap: usize = ua.prev_token_view().str_cap();
    ua.prev_token_view().write_value(ua.token());
    ua.token_view().set_str_data(swap_data);
    ua.token_view().set_str_cap(swap_cap);

    let mut c: u8 = ascii_skip_whitespace(uc);
    token.set_str_len(0);

    if (c >= b'A' && c <= b'Z') || (c >= b'a' && c <= b'z') || c == b'_' {
        token.set_type_(ASCII_BARE_WORD);
        while (c >= b'A' && c <= b'Z')
            || (c >= b'a' && c <= b'z')
            || (c >= b'0' && c <= b'9')
            || c == b'_'
            || c == b'-'
            || c == b'('
            || c == b')'
        {
            ascii_push_token_char(uc, token, c)?;
            c = ascii_next(uc);
        }

        // Skip whitespace to find if there's a following ':'
        c = ascii_skip_whitespace(uc);
        if c == b':' {
            token.set_value_name_len(token.str_len());
            token.set_type_(ASCII_NAME);
            ascii_next(uc);
        }
    } else if (c >= b'0' && c <= b'9') || c == b'-' || c == b'+' || c == b'.' {
        token.set_type_(ASCII_INT);

        token.set_negative(c == b'-');
        while (c >= b'0' && c <= b'9')
            || c == b'-'
            || c == b'+'
            || c == b'.'
            || c == b'e'
            || c == b'E'
        {
            if c == b'.' || c == b'e' || c == b'E' {
                token.set_type_(ASCII_FLOAT);
            }
            ascii_push_token_char(uc, token, c)?;
            c = ascii_next(uc);
        }

        let mut nan_like = false;
        while (c >= b'A' && c <= b'Z')
            || (c >= b'a' && c <= b'z')
            || (c >= b'0' && c <= b'9')
            || c == b'#'
            || c == b'('
            || c == b')'
        {
            nan_like = true;
            ascii_push_token_char(uc, token, c)?;
            c = ascii_next(uc);
        }
        ascii_push_token_char(uc, token, b'\0')?;
        if nan_like {
            token.set_type_(ASCII_FLOAT);
        }

        let mut end: *const u8 = core::ptr::null();
        // SAFETY: the token buffer contains `str_len` bytes, including the NUL
        // appended above.
        let input = unsafe { crate::prelude::slice_from_ptr(token.str_data(), token.str_len()) };
        if token.type_() == ASCII_INT {
            token.set_value_i64(parse_int64(input, &mut end));
            ufbxi_check!(
                uc,
                end == input.as_ptr().wrapping_add(input.len() - 1),
                "end == token->str_data + token->str_len - 1"
            );
        } else if token.type_() == ASCII_FLOAT {
            let mut flags: u32 = uc.double_parse_flags();
            if ua.parse_as_f32() {
                flags = PARSE_DOUBLE_AS_BINARY32;
            }
            token.set_value_f64(parse_double(input, &mut end, flags));
            ufbxi_check!(
                uc,
                end == input.as_ptr().wrapping_add(input.len() - 1),
                "end == token->str_data + token->str_len - 1"
            );
        }
    } else if c == b'"' {
        token.set_type_(ASCII_STRING);
        c = ascii_next(uc);
        while c != b'"' {
            if ua.buffered() > 1 {
                let mut end: usize = ua.buffered();
                // SAFETY: `src..src_yield` is one readable run (`set_src`), which
                // nothing refills while `bytes` is used.
                let bytes = unsafe { slice_from_ptr(ua.src(), end) };
                let quot: *const u8 = memchr(bytes, b'"');
                if !quot.is_null() {
                    end = to_size(quot as isize - bytes.as_ptr() as isize);
                }
                let esc: *const u8 = memchr(&bytes[..end], b'&');
                if !esc.is_null() {
                    end = to_size(esc as isize - bytes.as_ptr() as isize);
                }

                if 0 < end {
                    ascii_push_token_string(uc, token, &bytes[..end])?;
                    ua.advance(end);
                    c = ascii_peek(uc);
                    continue;
                }
            }
            if c == b'&' {
                // C: `const char *entity` — the NUL-terminated literal carried
                // as its own `(pointer, count)` run, so every byte below is a
                // bounds-checked safe index instead of a raw walk.
                let entity: &[u8];
                let replacement: u8;

                c = ascii_next(uc);
                match c {
                    b'q' => {
                        entity = b"&quot;\0";
                        replacement = b'"';
                    }
                    b'c' => {
                        entity = b"&cr;\0";
                        replacement = b'\r';
                    }
                    b'l' => {
                        entity = b"&lf;\0";
                        replacement = b'\n';
                    }
                    _ => {
                        // As '&' is not escaped in any way just map '&' -> '&'
                        entity = b"&\0";
                        replacement = b'&';
                    }
                }

                let mut step: usize = 1;

                ufbxi_dev_assert!(!entity.is_empty() && entity[0] != 0);
                // `entity` is a NULL terminated string longer than a single character
                // cppcheck-suppress arrayIndexOutOfBounds
                // `step` never passes the entity's terminating NUL (the loop
                // stops at the first `0`, which every literal ends with), so it
                // stays inside the run on every iteration.
                while entity[step] != 0 {
                    if c != entity[step] {
                        break;
                    }
                    c = ascii_next(uc);
                    step += 1;
                }

                // The loop left `step` at or before the terminating NUL.
                if entity[step] == b'\0' {
                    // Full match: Push the replacement character
                    ascii_push_token_char(uc, token, replacement)?;
                } else {
                    // Partial match: Push the prefix we have skipped already
                    let mut i: usize = 0;
                    while i < step {
                        ascii_push_token_char(uc, token, entity[i])?;
                        i += 1;
                    }
                }
                continue;
            }

            ufbxi_check!(uc, c != b'\0', "c != '\\0'");
            ascii_push_token_char(uc, token, c)?;
            c = ascii_next(uc);
        }
        // Skip closing quote
        let next: u8 = ascii_next(uc);

        // Check if the next character is ':', in some legacy FBX files we have names with
        // spaces, like `"Transport Tool Settings": { ... }`
        if next == b':' {
            token.set_value_name_len(token.str_len());
            token.set_type_(ASCII_NAME);
            ascii_next(uc);
        }
    } else {
        // Single character token
        token.set_type_(c);
        ascii_next(uc);
    }

    Ok(())
}

// ufbx.c:9895-9905 `ufbxi_ascii_accept`
// C-parity: same `int`-conflation as `ufbxi_ascii_try_ignore_string` — the
// `ufbxi_check()` failure path and "token type did not match" both return 0,
// and callers use the result both as a boolean (ufbx.c:10399) and via
// `ufbxi_check()` (ufbx.c:10305). Ported as `-> bool`.
// C `ufbxi_nodiscard` -> `#[must_use]`.
#[must_use]
pub(crate) fn ascii_accept(uc: &Context, type_: u8) -> bool {
    let ua: &AsciiView = uc.ascii_view();

    if ua.token_view().type_() == type_ {
        ufbxi_check_return!(
            uc,
            ascii_next_token(uc, ua.token_view()).is_ok(),
            false,
            "ufbxi_ascii_next_token(uc, &ua->token)"
        );
        true
    } else {
        false
    }
}

// ufbx.c:9907-9961 `ufbxi_ascii_read_int_array`
#[inline(never)]
pub(crate) fn ascii_read_int_array(
    uc: &Context,
    type_: u8,
    p_num_read: &mut usize,
) -> Result<(), Fail> {
    let ua: &AsciiView = uc.ascii_view();
    if ua.parse_as_f32() {
        return Ok(());
    }
    let initial_items: usize = uc.tmp_stack_view().num_items();

    let mut val: i64;
    // The current token's `value.i64_` union member holds the parsed int
    // whenever its type is `ASCII_INT`.
    if ua.token_view().type_() == ASCII_INT {
        val = ua.token_view().value_i64();
    } else {
        return Ok(());
    }

    let base: *const u8 = ua.src();
    let end: *const u8 = ua.src_yield();
    // C's `src`/`src_scan` cursors, carried as offsets from `base` so the scan
    // below is bounds-checked against the window run.
    let window_len: usize = to_size(end as isize - base as isize);
    // SAFETY: `[src, src_yield)` is the ascii reader's readable source window
    // (`src <= src_yield <= src_end`), so `base` addresses `window_len`
    // initialized bytes. The window stays live, unmoved and unwritten for the
    // scan: the loop only pushes values onto `uc`'s temp stack and never
    // refills or retokenizes the source.
    let window: &[u8] = unsafe { slice_from_ptr(base, window_len) };
    let mut src: usize = 0;
    let mut src_scan: usize = 0;

    loop {
        // Skip '\s*,\s*' between array elements. If we don't find a comma after an element
        // don't push it as we can't be 100% certain whether it's a part of the array.
        // The `src_scan != window_len` guard short-circuits before the read, so
        // the index stays inside the window run; the advance then lands at or
        // before its end.
        while src_scan != window_len && is_space(window[src_scan]) {
            src_scan += 1;
        }
        // As above — `src_scan != window_len` guards the read.
        if src_scan == window_len || window[src_scan] != b',' {
            break;
        }
        // Reached only when `src_scan != window_len`, so `+1` lands at or before
        // the end of the source window.
        src_scan += 1;
        // As the first scan — guarded read, advance stays within window.
        while src_scan != window_len && is_space(window[src_scan]) {
            src_scan += 1;
        }

        // Found comma, commit to the position and push the previous value to the array
        src = src_scan;
        if type_ == b'i' {
            let v = uc.tmp_stack_view().push_fast_one::<i32>();
            ufbxi_check!(uc, v.is_some(), "v");
            v.unwrap().write_value(val as i32);
        } else if type_ == b'l' {
            let v = uc.tmp_stack_view().push_fast_one::<i64>();
            ufbxi_check!(uc, v.is_some(), "v");
            v.unwrap().write_value(val);
        }

        // Try to parse the next value, we don't commit this until we find a comma after it above.
        let left: usize = window_len - src_scan;
        if left < 32 {
            break;
        }

        let input = &window[src_scan..];
        let mut num_end: *const u8 = core::ptr::null();
        val = parse_int64(input, &mut num_end);
        if num_end.is_null() {
            break;
        }
        // `parse_int64` leaves `num_end` inside the run it was handed, so the
        // difference is an offset within the window.
        src_scan = to_size(num_end as isize - base as isize);
    }

    // Resume conventional parsing if we moved `src`.
    // C: `if (src != ua->src)` — `src` starts at `ua->src` and only ever moves
    // forward within the window, so a nonzero offset is exactly that test.
    if src != 0 {
        ua.advance(src);
        // `uc`'s own `ascii.token` is retokenized in place.
        ascii_next_token(uc, uc.ascii_view().token_view())?;
    }

    *p_num_read = uc.tmp_stack_view().num_items() - initial_items;
    Ok(())
}

// ufbx.c:9963-9970 `ufbxi_ascii_array_task`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct AsciiArrayTask {
    pub arr_data: *mut core::ffi::c_void,
    pub arr_type: u8,
    pub arr_size: usize,
    pub spans: *const AsciiSpan,
    pub num_spans: usize,
    pub offset: usize,
}

view_fields! {
    AsciiArrayTask {
        arr_data set_arr_data: *mut c_void,
        arr_type set_arr_type: u8,
        arr_size set_arr_size: usize,
        spans set_spans: *const AsciiSpan,
        num_spans set_num_spans: usize,
        offset set_offset: usize,
    }
}

impl AsciiArrayTask {
    /// # Safety
    /// `arr_data` must address `arr_size` writable elements of `arr_type` (as
    /// [`ArrayElem`] lays them out), and every span must describe a readable
    /// byte run, for as long as the task or a copy of it is used.
    unsafe fn new(
        arr_data: *mut c_void,
        arr_type: u8,
        arr_size: usize,
        spans: Run<'_, AsciiSpan>,
    ) -> Self {
        AsciiArrayTask {
            arr_data,
            arr_type,
            arr_size,
            num_spans: spans.len(),
            spans: spans.as_ptr(),
            offset: 0,
        }
    }
}

impl View<AsciiArrayTask> {
    /// C: `(T*)t->arr_data`, as the run of its `arr_size` slots.
    #[inline(always)]
    fn dst_run<T: ArrayElem>(&self) -> Run<'_, T> {
        const { assert!(T::N == 1) };
        assert!(T::accepts(self.arr_type()));
        // SAFETY: the task was built over `arr_size` elements of `arr_type`
        // (`AsciiArrayTask::new`).
        unsafe { Run::from_raw_parts(self.arr_data() as *mut T, self.arr_size()) }
    }
    /// The task's spans, each as the byte run it describes.
    #[inline(always)]
    fn span_bytes(&self, ix: usize) -> &[u8] {
        assert!(ix < self.num_spans());
        // SAFETY: `spans` holds `num_spans` readable runs (`AsciiArrayTask::new`).
        unsafe {
            let span: AsciiSpan = *self.spans().add(ix);
            slice_from_ptr(span.source, span.length)
        }
    }
}

// ufbx.c:9972-10005 `ufbxi_ascii_array_task_parse_floats`
///
/// Parses comma-separated floats out of `src` into the task's destination
/// array, returning the offset within `src` of the byte after the last
/// committed comma, or `None` for C's `NULL` (destination array full).
#[inline(never)]
pub(crate) fn ascii_array_task_parse_floats(
    t: &View<AsciiArrayTask, Mut>,
    src: &[u8],
    parse_flags: u32,
) -> Option<usize> {
    let mut src_ix: usize = 0;
    let mut offset: usize = t.offset();
    let (dst_float, dst_double): (Run<f32>, Run<f64>) = (
        if t.arr_type() == b'f' {
            t.dst_run()
        } else {
            Run::empty()
        },
        if t.arr_type() == b'd' {
            t.dst_run()
        } else {
            Run::empty()
        },
    );
    ufbx_assert!(dst_float.len() != 0 || dst_double.len() != 0);
    let mut src_begin: usize = src_ix;

    while src_ix != src.len() {
        // Both callers guarantee the run's final byte `src[src.len() - 1]` is a
        // `','` (imp's buffer appends one when it leaves the value state; its
        // span path cuts `parse_end` just past one), a non-space that halts this
        // scan strictly before the run end.
        while is_space(src[src_ix]) {
            src_ix += 1;
        }

        // Try to parse the next value, we don't commit this until we find a comma after it above.
        let mut num_end: *const u8 = core::ptr::null();
        let val: f64 = parse_double(&src[src_ix..], &mut num_end, parse_flags);
        if num_end.is_null() {
            return Some(src_begin);
        }
        src_ix = to_size(num_end as isize - src.as_ptr() as isize);

        // As the first scan — the run's trailing `','` halts it strictly before
        // the run end.
        while is_space(src[src_ix]) {
            src_ix += 1;
        }
        if src[src_ix] != b',' {
            break;
        }
        src_ix += 1;
        src_begin = src_ix;

        if offset >= t.arr_size() {
            return None;
        }
        if dst_double.len() != 0 {
            dst_double.write_at(offset, val);
        } else {
            dst_float.write_at(offset, val as f32);
        }
        offset += 1;
    }

    t.set_offset(offset);
    Some(src_begin)
}

// ufbx.c:10007-10037 `ufbxi_ascii_array_task_parse_ints`
///
/// Parses comma-separated integers out of `src` into the task's destination
/// array, returning the offset within `src` of the byte after the last
/// committed comma, or `None` for C's `NULL` (destination array full).
#[inline(never)]
pub(crate) fn ascii_array_task_parse_ints(
    t: &View<AsciiArrayTask, Mut>,
    src: &[u8],
) -> Option<usize> {
    let mut src_ix: usize = 0;
    let mut offset: usize = t.offset();
    let (dst32, dst64): (Run<i32>, Run<i64>) = (
        if t.arr_type() == b'i' {
            t.dst_run()
        } else {
            Run::empty()
        },
        if t.arr_type() == b'l' {
            t.dst_run()
        } else {
            Run::empty()
        },
    );
    ufbx_assert!(dst32.len() != 0 || dst64.len() != 0);
    let mut src_begin: usize = src_ix;

    while src_ix != src.len() {
        // Both callers guarantee the run's final byte `src[src.len() - 1]` is a
        // `','` (imp's buffer appends one when it leaves the value state; its
        // span path cuts `parse_end` just past one), a non-space non-digit that
        // halts this scan and `parse_int64` strictly before the run end.
        while is_space(src[src_ix]) {
            src_ix += 1;
        }

        let mut num_end: *const u8 = core::ptr::null();
        let val: i64 = parse_int64(&src[src_ix..], &mut num_end);
        if num_end.is_null() {
            return None;
        }
        src_ix = to_size(num_end as isize - src.as_ptr() as isize);

        // As the first scan — the run's trailing `','` halts it strictly before
        // the run end.
        while is_space(src[src_ix]) {
            src_ix += 1;
        }
        if src[src_ix] != b',' {
            break;
        }
        src_ix += 1;
        src_begin = src_ix;

        if offset >= t.arr_size() {
            return None;
        }
        if dst32.len() != 0 {
            dst32.write_at(offset, val as i32);
        } else {
            dst64.write_at(offset, val);
        }
        offset += 1;
    }

    t.set_offset(offset);
    Some(src_begin)
}

// ufbx.c:10039-10047 `ufbxi_ascii_array_task_parse`
///
/// Dispatches to the float or int worker by the task's `arr_type`, returning
/// the offset within `src` of the byte after the last committed comma, or
/// `None` for C's `NULL`.
#[inline(never)]
pub(crate) fn ascii_array_task_parse(t: &View<AsciiArrayTask, Mut>, src: &[u8]) -> Option<usize> {
    if t.arr_type() == b'f' || t.arr_type() == b'd' {
        let flags: u32 = parse_double_init_flags();
        ascii_array_task_parse_floats(t, src, flags)
    } else {
        ascii_array_task_parse_ints(t, src)
    }
}

// ufbx.c:10049-10054 `ufbxi_ascii_scan_state`
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AsciiScanState {
    Value = 0,
    Whitespace = 1,
    Comment = 2,
    Comma = 3,
}

// ufbx.c:10056-10145 `ufbxi_ascii_array_task_imp`
///
/// Scans the task's spans, parsing their comma-separated values into the task's
/// destination array; returns C's `false` on a parse error or a destination the
/// spans do not fill exactly.
#[inline(never)]
// C shape kept: the trailing early return reads as upstream writes it.
#[allow(clippy::needless_bool)]
pub(crate) fn ascii_array_task_imp(t: &View<AsciiArrayTask, Mut>) -> bool {
    // Temporary buffer for parsing between spans
    // C: uninitialized; only `buffer[0..buffer_len]` is ever read back (and the
    // parse helpers stop at the trailing ',' the state machine writes), so the
    // zero-fill here is inert.
    let mut buffer: [u8; 128] = [0; 128]; // ufbxi_uninit
    let mut buffer_len: usize = 0;
    let mut buffer_value: bool = false;

    let mut state: AsciiScanState = AsciiScanState::Whitespace;
    let mut span_ix: usize = 0;
    while span_ix != t.num_spans() {
        // `span_ix < num_spans` (loop guard), so this reads a live span.
        let src_run: &[u8] = t.span_bytes(span_ix);
        span_ix += 1;
        let end: usize = src_run.len();
        let mut src: usize = 0;

        while src != end {
            // State machine for skipping whitespace and comments, potentially
            // between multiple spans.
            while src != end {
                // The enclosing `src != end` guard keeps this read inside the
                // span's `[source, source+length)` run.
                let c: u8 = src_run[src];
                if state == AsciiScanState::Value {
                    if buffer_len >= core::mem::size_of_val(&buffer) - 1 {
                        return false;
                    }
                    if c == b'"' {
                        return false;
                    } else if c == b';' || is_space(c) {
                        state = AsciiScanState::Whitespace;
                        buffer[buffer_len] = b' ';
                        buffer_len += 1;
                    } else if c == b',' || c == b'}' {
                        state = AsciiScanState::Comma;
                        buffer[buffer_len] = b',';
                        buffer_len += 1;
                        // Reached with `src != end`, so `+1` lands at or before
                        // the span run end.
                        src += 1;
                        break;
                    } else {
                        buffer_value = true;
                        buffer[buffer_len] = c;
                        buffer_len += 1;
                        // Reached with `src != end`, so `+1` stays in run.
                        src += 1;
                    }
                } else if state == AsciiScanState::Whitespace {
                    if c == b';' {
                        state = AsciiScanState::Comment;
                    } else if is_space(c) {
                        // Reached with `src != end`, so `+1` stays in run.
                        src += 1;
                    } else {
                        state = AsciiScanState::Value;
                    }
                } else if state == AsciiScanState::Comment {
                    if c == b'\n' {
                        state = AsciiScanState::Whitespace;
                    } else {
                        // Reached with `src != end`, so `+1` stays in run.
                        src += 1;
                    }
                } else if state == AsciiScanState::Comma {
                    state = AsciiScanState::Whitespace;
                }
            }

            if state == AsciiScanState::Comma {
                // Parse a value from the buffer
                if buffer_value {
                    let buffer_end: Option<usize> =
                        ascii_array_task_parse(t, &buffer[..buffer_len]);
                    if buffer_end.is_none() || buffer_end == Some(0) {
                        return false;
                    }
                }

                // If not at end, we are past the last comma, so try to find a
                // safe range to parse.
                if src != end {
                    let mut parse_end: usize = end;
                    while parse_end > src {
                        // `parse_end > src >= 0`, so `parse_end - 1` indexes a
                        // byte inside the span run.
                        if src_run[parse_end - 1] == b',' {
                            break;
                        }
                        // As above — `parse_end - 1` stays at or after `src`
                        // within the run.
                        parse_end -= 1;
                    }
                    if src < parse_end {
                        let src_begin: Option<usize> =
                            ascii_array_task_parse(t, &src_run[src..parse_end]);
                        match src_begin {
                            // `src_begin` is an offset at or before
                            // `parse_end - src`, so it lands inside the run.
                            Some(offset) => src += offset,
                            None => return false,
                        }
                    }
                }

                buffer_len = 0;
                buffer_value = false;
            }
        }
    }

    if t.offset() != t.arr_size() {
        return false;
    }

    true
}

// ufbx.c:10147-10155 `ufbxi_ascii_array_task_fn`
// `ufbxi_task_fn` entry point handed to the thread pool by
// `ufbxi_ascii_parse_node` (ufbx.c:10651-10657).
#[inline(never)]
pub(crate) unsafe extern "C" fn ascii_array_task_fn(task: *mut Task) -> bool {
    // SAFETY: `task` points to a valid, live `Task` (thread-pool contract); its
    // `data` field is the `AsciiArrayTask` this entry point was created with.
    let (task, t) = unsafe {
        let task = View::<Task>::from_ptr(task);
        (task, View::<AsciiArrayTask>::from_ptr(task.data().cast()))
    };
    if !ascii_array_task_imp(t) {
        task.set_error(b"Threaded ASCII parse error\0".as_ptr());
        return false;
    }
    true
}

// ufbx.c:10157-10219 `ufbxi_ascii_read_float_array`
#[inline(never)]
pub(crate) fn ascii_read_float_array(
    uc: &Context,
    type_: u8,
    p_num_read: &mut usize,
) -> Result<(), Fail> {
    let ua: &AsciiView = uc.ascii_view();
    if ua.parse_as_f32() {
        return Ok(());
    }

    let mut val: f64;
    // For an `ASCII_FLOAT` token the `value.f64_` union member is live; for
    // `ASCII_INT` the `value.i64_` member and `negative` flag are.
    if ua.token_view().type_() == ASCII_FLOAT {
        val = ua.token_view().value_f64();
    } else if ua.token_view().type_() == ASCII_INT {
        let fsign: f64 = if ua.token_view().value_i64() == 0 && ua.token_view().negative() {
            -1.0
        } else {
            1.0
        };
        val = ua.token_view().value_i64() as f64 * fsign;
    } else {
        return Ok(());
    }

    let base: *const u8 = ua.src();
    let end: *const u8 = ua.src_yield();
    // C's `src`/`src_scan` cursors, carried as offsets from `base` so the scan
    // below is bounds-checked against the window run.
    let window_len: usize = to_size(end as isize - base as isize);
    // SAFETY: `[src, src_yield)` is the ascii reader's readable source window
    // (`src <= src_yield <= src_end`), so `base` addresses `window_len`
    // initialized bytes. The window stays live, unmoved and unwritten for the
    // scan: the loop only pushes values onto `uc`'s temp stack and never
    // refills or retokenizes the source.
    let window: &[u8] = unsafe { slice_from_ptr(base, window_len) };

    let parse_flags: u32 = uc.double_parse_flags();

    let initial_items: usize = uc.tmp_stack_view().num_items();
    let mut src: usize = 0;
    let mut src_scan: usize = 0;
    loop {
        // Skip '\s*,\s*' between array elements. If we don't find a comma after an element
        // don't push it as we can't be 100% certain whether it's a part of the array.
        // The `src_scan != window_len` guard short-circuits before the read, so
        // the index stays inside the window run; the advance then lands at or
        // before its end.
        while src_scan != window_len && is_space(window[src_scan]) {
            src_scan += 1;
        }
        // As above — `src_scan != window_len` guards the read.
        if src_scan == window_len || window[src_scan] != b',' {
            break;
        }
        // Reached only when `src_scan != window_len`, so `+1` lands at or before
        // the end of the source window.
        src_scan += 1;
        // As the first scan — guarded read, advance stays within window.
        while src_scan != window_len && is_space(window[src_scan]) {
            src_scan += 1;
        }

        // Found comma, commit to the position and push the previous value to the array
        src = src_scan;
        if type_ == b'd' {
            let v = uc.tmp_stack_view().push_fast_one::<f64>();
            ufbxi_check!(uc, v.is_some(), "v");
            v.unwrap().write_value(val);
        } else if type_ == b'f' {
            let v = uc.tmp_stack_view().push_fast_one::<f32>();
            ufbxi_check!(uc, v.is_some(), "v");
            v.unwrap().write_value(val as f32);
        }

        // Try to parse the next value, we don't commit this until we find a comma after it above.
        let mut num_end: *const u8 = core::ptr::null();
        let input = &window[src_scan..];
        val = parse_double(input, &mut num_end, parse_flags);
        if num_end.is_null() || num_end == input.as_ptr() || num_end >= end {
            break;
        }

        // `num_end` is past `base + src_scan` and strictly before `end` (both
        // checked above), so the difference is an offset within the window.
        src_scan = to_size(num_end as isize - base as isize);
    }

    // Resume conventional parsing if we moved `src`.
    // C: `if (src != ua->src)` — `src` starts at `ua->src` and only ever moves
    // forward within the window, so a nonzero offset is exactly that test.
    if src != 0 {
        ua.advance(src);
        // `uc`'s own `ascii.token` is retokenized in place.
        ascii_next_token(uc, uc.ascii_view().token_view())?;
    }

    *p_num_read = uc.tmp_stack_view().num_items() - initial_items;
    Ok(())
}

// ufbx.c:10221-10236 `ufbxi_setup_base64`
// C `ufbxi_nounroll` is an optimizer pragma with no Rust analogue; the loops
// port as plain `while`s.
#[inline(never)]
pub(crate) fn setup_base64(uc: &Context) -> Result<(), Fail> {
    let table_ptr: *mut u8 = uc.tmp_view().push::<u8>(256);
    ufbxi_check!(uc, !table_ptr.is_null(), "table");
    uc.set_base64_table(table_ptr);

    // SAFETY: `table_ptr` is the freshly pushed 256-byte run checked non-null.
    let table = unsafe { core::slice::from_raw_parts_mut(table_ptr, 256) };
    table.fill(0x80);
    let mut c: u8 = b'A';
    while c <= b'Z' {
        table[c as usize] = (c as i32 - b'A' as i32) as u8;
        c += 1;
    }
    let mut c: u8 = b'a';
    while c <= b'z' {
        table[c as usize] = (26 + (c as i32 - b'a' as i32)) as u8;
        c += 1;
    }
    let mut c: u8 = b'0';
    while c <= b'9' {
        table[c as usize] = (52 + (c as i32 - b'0' as i32)) as u8;
        c += 1;
    }
    table[b'+' as usize] = 62;
    table[b'/' as usize] = 63;
    table[b'=' as usize] = 0x40;

    Ok(())
}

// ufbx.c:10238-10279 `ufbxi_decode_base64`
// Rust port: the C `p_result->length` out-field is returned; `src` and `dst`
// carry the paired pointer/count runs in their types.
#[inline(never)]
pub(crate) fn decode_base64(
    uc: &Context,
    dst: Run<'_, u8>,
    src: &[u8],
    p_failed: &mut bool,
) -> Result<usize, Fail> {
    if uc.base64_table().is_null() {
        setup_base64(uc)?;
    }

    // SAFETY: `setup_base64` initializes the context's persistent 256-byte
    // lookup table before this point.
    let table = unsafe { slice_from_ptr(uc.base64_table(), 256) };
    let mut error_mask: u32 = 0;
    let mut pad_error: u32 = 0;

    let mut dst_len: usize = 0;
    let mut i: usize = 0;
    while i + 4 <= src.len() {
        let a = table[src[i + 0] as usize] as u32;
        let b = table[src[i + 1] as usize] as u32;
        let c = table[src[i + 2] as usize] as u32;
        let d = table[src[i + 3] as usize] as u32;
        pad_error = error_mask;
        error_mask |= a | b | c | d;

        dst.write_at(dst_len + 0, (a << 2 | b >> 4) as u8);
        dst.write_at(dst_len + 1, (b << 4 | c >> 2) as u8);
        dst.write_at(dst_len + 2, (c << 6 | d) as u8);
        dst_len += 3;

        i += 4;
    }

    if src.len() >= 4 {
        let end = &src[src.len() - 4..];
        let mut padding: u32 = 0;
        padding |= if end[0] == b'=' { 0x8 } else { 0x0 };
        padding |= if end[1] == b'=' { 0x4 } else { 0x0 };
        padding |= if end[2] == b'=' { 0x2 } else { 0x0 };
        padding |= if end[3] == b'=' { 0x1 } else { 0x0 };
        if padding <= 0x1 {
            dst_len -= padding as usize; // "xxx=" or "xxxx"
        } else if padding == 0x3 {
            dst_len -= 2; // "xx=="
        } else {
            pad_error |= 0x40; // anything else
        }
    }

    if ((error_mask & 0x80) != 0 || (pad_error & 0x40) != 0 || src.len() % 4 != 0) && !*p_failed {
        ufbxi_check!(
            uc,
            ufbxi_warnf!(
                uc,
                WarningType::BadBase64Content,
                "Ignored bad base64 embedded content"
            )
            .is_ok(),
            "ufbxi_warnf(UFBX_WARNING_BAD_BASE64_CONTENT, \"Ignored bad base64 embedded content\")"
        );
        *p_failed = true;
    }

    Ok(dst_len)
}

// Recursion limited by check at the start
// ufbx.c:10282-10692 `ufbxi_ascii_parse_node`
// `ufbxi_recursive_function(int, ufbxi_ascii_parse_node, ..., UFBXI_MAX_NODE_DEPTH + 1, ...)`
// (ufbx.c:10283-10284): under regression, a thread-local depth guard wraps the
// recursive body (which C splits into `ufbxi_ascii_parse_node_rec`); otherwise
// the macro is empty and the wrapper is a plain call.
#[inline(never)]
pub(crate) fn ascii_parse_node(
    uc: &Context,
    depth: u32,
    parent_state: ParseState,
    p_end: &mut bool,
    tmp_buf: &BufView,
    recursive: bool,
) -> Result<(), Fail> {
    #[cfg(feature = "regression")]
    {
        std::thread_local! {
            static UFBXI_RECURSION_DEPTH: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
        }
        UFBXI_RECURSION_DEPTH.with(|d| {
            ufbx_assert!(d.get() < MAX_NODE_DEPTH + 1);
            d.set(d.get() + 1);
        });
        let ret = ascii_parse_node_rec(uc, depth, parent_state, p_end, tmp_buf, recursive);
        UFBXI_RECURSION_DEPTH.with(|d| d.set(d.get() - 1));
        ret
    }
    #[cfg(not(feature = "regression"))]
    {
        ascii_parse_node_rec(uc, depth, parent_state, p_end, tmp_buf, recursive)
    }
}

// `allow(unused_assignments)`: C's `void *arr_data = NULL;` initializer is kept
// verbatim even though every branch overwrites it.
#[allow(unused_assignments)]
#[inline(never)]
fn ascii_parse_node_rec(
    uc: &Context,
    depth: u32,
    parent_state: ParseState,
    p_end: &mut bool,
    tmp_buf: &BufView,
    recursive: bool,
) -> Result<(), Fail> {
    let ua: &AsciiView = uc.ascii_view();

    if ua.token_view().type_() == b'}' {
        // `uc`'s own `ascii.token` is retokenized in place.
        ascii_next_token(uc, uc.ascii_view().token_view())?;
        *p_end = true;
        return Ok(());
    }

    if ua.token_view().type_() == ASCII_END {
        ufbxi_check_msg!(uc, depth == 0, "Truncated file");
        *p_end = true;
        return Ok(());
    }

    // Parse the name eg. "Node:" token and intern the name
    ufbxi_check!(uc, depth < MAX_NODE_DEPTH, "depth < UFBXI_MAX_NODE_DEPTH");
    if !uc.sure_fbx() && depth == 0 && ua.token_view().type_() != ASCII_NAME {
        ufbxi_fail_msg!(uc, "Expected a 'Name:' token", "Not an FBX file");
    }
    ufbxi_check!(
        uc,
        ascii_accept(uc, ASCII_NAME),
        "ufbxi_ascii_accept(uc, UFBXI_ASCII_NAME)"
    );
    // The accepted name token moved to `prev_token`, whose `value.name_len`
    // union member is live.
    let name_len: usize = ua.prev_token_view().value_name_len();
    ufbxi_check!(uc, name_len <= 0xff, "name_len <= 0xff");
    // SAFETY: the token's text is `str_len` bytes of its own string buffer,
    // which no token is written to during this call.
    let name = push_string(
        uc.string_pool_view(),
        unsafe {
            slice_from_ptr(
                ua.prev_token_view().str_data(),
                ua.prev_token_view().str_len(),
            )
        },
        true,
    );
    ufbxi_check!(uc, name.is_some(), "name");
    let node = uc.tmp_stack_view().push_zero_one::<Node>();
    ufbxi_check!(uc, node.is_some(), "node");
    let node = node.unwrap();
    // A name token has `value.name_len == str_len`.
    node.set_name(name.unwrap());

    let mut in_ascii_array: bool = false;

    let mut num_values: u32 = 0;
    let mut type_mask: u32 = 0;

    let mut arr_type: u8 = 0;
    let mut arr: Option<&View<ValueArray>> = None;
    let mut arr_buf: &BufView = tmp_buf;
    let mut arr_elem_size: usize = 0;
    let mut arr_error: bool = false;

    let mut arr_info = ArrayInfo { type_: 0, flags: 0 };
    let name_run: &[u8] = node.name_bytes();
    if is_array_node(uc, parent_state, name_run, &mut arr_info) {
        let flags: u8 = arr_info.flags;
        arr_type = normalize_array_type(arr_info.type_, b'b');
        arr_buf = tmp_buf;
        if (flags & ARRAY_FLAG_RESULT) != 0 {
            arr_buf = uc.result_view();
        } else if (flags & ARRAY_FLAG_TMP_BUF) != 0 {
            arr_buf = uc.tmp_view();
        }

        let new_arr = tmp_buf.push_one::<ValueArray>();
        ufbxi_check!(uc, new_arr.is_some(), "arr");
        let new_arr = new_arr.unwrap();
        node.set_value_type_mask(ValueType::Array as u16);
        node.set_content_array(new_arr.get());
        new_arr.set_empty(arr_type, core::ptr::null_mut());
        arr = Some(new_arr);
        if (arr_info.flags & ARRAY_FLAG_ACCURATE_F32) != 0 {
            ua.set_parse_as_f32(true);
        }

        arr_elem_size = array_type_size(arr_type);

        if arr_type != b'-' {
            // Force alignment for array contents: This allows us to use `ufbxi_push_fast()`
            // in fast parsing functions.
            ufbxi_check!(
                uc,
                !push_size_zero(uc.tmp_stack_view(), 8, 1).is_null(),
                "ufbxi_push_size_zero(&uc->tmp_stack, 8, 1)"
            );

            // Pad with 4 zero elements to make indexing with `-1` safe.
            if (flags & ARRAY_FLAG_PAD_BEGIN) != 0 {
                ufbxi_check!(
                    uc,
                    !push_size_zero(uc.tmp_stack_view(), arr_elem_size, 4).is_null(),
                    "ufbxi_push_size_zero(&uc->tmp_stack, arr_elem_size, 4)"
                );
                num_values += 4;
            }
        }
    }

    // Some fields in ASCII may have leading commas eg. `Content: , "base64-string"`
    if ua.token_view().type_() == b',' {
        // HACK: If we are parsing an "array" that should be ignored, ie. `Content` when
        // `opts.ignore_embedded == true` try to skip the next token string if possible.
        if arr_type == b'-' {
            if !ascii_try_ignore_string(uc, uc.ascii_view().token_view()) {
                ascii_next_token(uc, uc.ascii_view().token_view())?;
            }
        } else {
            ascii_next_token(uc, uc.ascii_view().token_view())?;
        }
    }

    let parse_state: ParseState = update_parse_state(parent_state, node.name_bytes());
    // C: `ufbxi_value vals[UFBXI_MAX_NON_ARRAY_VALUES];` — left uninitialized;
    // only the `[0, num_values)` prefix written in the loop below is ever read
    // (by the `ufbxi_push_copy` at the end).
    let mut vals = core::mem::MaybeUninit::<[Value; MAX_NON_ARRAY_VALUES]>::uninit();
    let vals: Run<Value> = Run::from_uninit(&mut vals);

    let mut deferred_size: u32 = 0;

    // NOTE: Infinite loop to allow skipping the comma parsing via `continue`.
    loop {
        let tok: &AsciiTokenView = ua.prev_token_view();

        if arr_type != 0 {
            let mut num_read: usize = 0;
            if arr_type == b'f' || arr_type == b'd' {
                ascii_read_float_array(uc, arr_type, &mut num_read)?;
            } else if arr_type == b'i' || arr_type == b'l' {
                ascii_read_int_array(uc, arr_type, &mut num_read)?;
            }
            ufbxi_check!(
                uc,
                (u32::MAX - num_values) as usize > num_read,
                "UINT32_MAX - num_values > num_read"
            );
            num_values = num_values.wrapping_add(num_read as u32);
        }

        if ascii_accept(uc, ASCII_STRING) {
            // SAFETY: the token's text is `str_len` bytes of its own string
            // buffer, which is not written until the next token is read.
            let str_: String = unsafe { String::new_c(tok.str_data(), tok.str_len()) };
            let str_view = View::from_ref(&str_);
            if arr_type != 0 {
                if arr_type == b's' || arr_type == b'S' || arr_type == b'C' {
                    let raw: bool = arr_type == b's';
                    let v = uc.tmp_stack_view().push_one::<String>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    let v = v.unwrap();
                    if arr_type == b'C' {
                        let buf: &BufView = if uc.opts_view().retain_dom() {
                            uc.result_view()
                        } else {
                            tmp_buf
                        };
                        let src = str_view.bytes();
                        let capacity: usize = src.len() / 4 * 3 + 3;
                        let data = buf.push_run::<u8>(capacity);
                        ufbxi_check!(uc, data.is_some(), "v->data");
                        let data = data.unwrap();
                        let length = decode_base64(uc, data, src, &mut arr_error)?;
                        // SAFETY: `decode_base64` wrote the leading `length`
                        // bytes of the arena run.
                        v.set(unsafe { String::new_c(data.as_ptr(), length) });
                        ufbx_assert!(length <= capacity);
                    } else {
                        v.set(str_);
                        push_string_place_str(uc.string_pool_view(), v, raw)?;
                    }
                } else {
                    // Ignore strings in non-string arrays, decrement `num_values` as it will be
                    // incremented after the loop iteration is done to ignore it.
                    num_values = num_values.wrapping_sub(1);
                }
            } else if (num_values as usize) < MAX_NON_ARRAY_VALUES {
                type_mask |= (ValueType::String as u32) << (num_values * 2);
                let v: &View<Value> = vals.at(num_values as usize);

                let length: usize = str_.length;
                ufbxi_check!(uc, !str_.data.is_null(), "str");

                if length == 0 {
                    v.write_value(Value {
                        s: crate::native::string_pool::SanitizedString {
                            raw_data: EMPTY_CHAR.as_ptr(),
                            utf8_data: EMPTY_CHAR.as_ptr(),
                            raw_length: 0,
                            utf8_length: 0,
                        },
                    });
                } else {
                    let mut non_ascii: bool = false;
                    let str_bytes = str_view.bytes();
                    let hash: u32 = hash_string_check_ascii(str_bytes, &mut non_ascii);
                    let raw: bool = is_raw_string(uc, parent_state, name_run, num_values as usize);
                    push_sanitized_string(
                        uc.string_pool_view(),
                        v.s_view(),
                        str_bytes,
                        hash,
                        non_ascii,
                        raw,
                    )?;
                }
            }
        } else if ascii_accept(uc, ASCII_INT) {
            // The accepted int token's `value.i64_` union member and `negative`
            // flag are live.
            let val: i64 = tok.value_i64();
            let fsign: Real = if val == 0 && tok.negative() {
                -1.0f32 as Real
            } else {
                1.0f32 as Real
            };

            match arr_type {
                0 => {
                    // Parse version from comment if there was no magic comment
                    if !ua.found_version()
                        && parse_state == ParseState::FbxVersion
                        && num_values == 0
                    {
                        if val >= 6000 && val <= 10000 {
                            ua.set_found_version(true);
                            uc.set_version(val as u32);
                        }
                    }

                    if (num_values as usize) < MAX_NON_ARRAY_VALUES {
                        type_mask |= (ValueType::Number as u32) << (num_values * 2);
                        let v: &View<Value> = vals.at(num_values as usize);
                        let f = val as f64 * fsign as f64;
                        v.write_value(Value {
                            num: ValueNum { f, i: val },
                        });
                    }
                }

                b'b' => {
                    let v = uc.tmp_stack_view().push_one::<bool>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val != 0);
                }
                b'c' => {
                    let v = uc.tmp_stack_view().push_one::<u8>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val as u8);
                }
                b'i' => {
                    let v = uc.tmp_stack_view().push_one::<i32>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val as i32);
                }
                b'l' => {
                    let v = uc.tmp_stack_view().push_one::<i64>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val);
                }
                b'f' => {
                    let v = uc.tmp_stack_view().push_one::<f32>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val as f32 * fsign as f32);
                }
                b'd' => {
                    let v = uc.tmp_stack_view().push_one::<f64>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val as f64 * fsign as f64);
                }
                b'-' => {
                    num_values = num_values.wrapping_sub(1);
                }

                _ => ufbxi_fail!(uc, "Bad array dst type"),
            }
        } else if ascii_accept(uc, ASCII_FLOAT) {
            // The accepted float token's `value.f64_` union member is live.
            let val: f64 = tok.value_f64();

            match arr_type {
                0 => {
                    if (num_values as usize) < MAX_NON_ARRAY_VALUES {
                        type_mask |= (ValueType::Number as u32) << (num_values * 2);
                        let v: &View<Value> = vals.at(num_values as usize);
                        let i = f64_to_i64(val);
                        v.write_value(Value {
                            num: ValueNum { f: val, i },
                        });
                    }
                }

                b'b' => {
                    let v = uc.tmp_stack_view().push_one::<bool>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val != 0.0);
                }
                b'c' => {
                    let v = uc.tmp_stack_view().push_one::<u8>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val as u8);
                }
                b'i' => {
                    let v = uc.tmp_stack_view().push_one::<i32>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(f64_to_i32(val));
                }
                b'l' => {
                    let v = uc.tmp_stack_view().push_one::<i64>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(f64_to_i64(val));
                }
                b'f' => {
                    let v = uc.tmp_stack_view().push_one::<f32>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val as f32);
                }
                b'd' => {
                    let v = uc.tmp_stack_view().push_one::<f64>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val);
                }
                b'-' => {
                    num_values = num_values.wrapping_sub(1);
                }

                _ => ufbxi_fail!(uc, "Bad array dst type"),
            }
        } else if ascii_accept(uc, ASCII_BARE_WORD) {
            let mut val: i64 = 0;
            let mut val_f: f64 = 0.0;
            if tok.str_len() >= 1 {
                // SAFETY: the token's text is `str_len` bytes of its own string
                // buffer, which is not written until the next token is read.
                let str_: &[u8] = unsafe { slice_from_ptr(tok.str_data(), tok.str_len()) };
                val = str_[0] as i8 as i64;
                val_f = val as f64;
                if tok.str_len() > 1 && tok.str_len() < 64 {
                    // C copies the text into a NUL-terminated `str_data[64]`; the
                    // slice carries the end instead.
                    let mut inf_nan: f64 = 0.0;
                    let mut end: *const u8 = core::ptr::null();
                    let input = str_;
                    if parse_inf_nan(&mut inf_nan, input, &mut end)
                        && end == input.as_ptr().wrapping_add(input.len())
                    {
                        val = 0;
                        val_f = inf_nan;
                    }
                }
            }

            match arr_type {
                0 => {
                    if (num_values as usize) < MAX_NON_ARRAY_VALUES {
                        type_mask |= (ValueType::Number as u32) << (num_values * 2);
                        let v: &View<Value> = vals.at(num_values as usize);
                        v.write_value(Value {
                            num: ValueNum { f: val_f, i: val },
                        });
                    }
                }

                b'b' => {
                    let v = uc.tmp_stack_view().push_one::<bool>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val != 0);
                }
                b'c' => {
                    let v = uc.tmp_stack_view().push_one::<u8>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val as u8);
                }
                b'i' => {
                    let v = uc.tmp_stack_view().push_one::<i32>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val as i32);
                }
                b'l' => {
                    let v = uc.tmp_stack_view().push_one::<i64>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val);
                }
                b'f' => {
                    let v = uc.tmp_stack_view().push_one::<f32>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val_f as f32);
                }
                b'd' => {
                    let v = uc.tmp_stack_view().push_one::<f64>();
                    ufbxi_check!(uc, v.is_some(), "v");
                    v.unwrap().write_value(val_f);
                }
                b'-' => {
                    num_values = num_values.wrapping_sub(1);
                }

                _ => ufbxi_fail!(uc, "Bad array dst type"),
            }
        } else if ascii_accept(uc, b'*') {
            // Parse a post-7000 ASCII array eg. "*3 { 1,2,3 }"
            ufbxi_check!(uc, !in_ascii_array, "!in_ascii_array");
            ufbxi_check!(
                uc,
                ascii_accept(uc, ASCII_INT),
                "ufbxi_ascii_accept(uc, UFBXI_ASCII_INT)"
            );
            // The accepted int count moved to `prev_token`, whose `value.i64_`
            // union member is live.
            let count: i64 = ua.prev_token_view().value_i64();

            if ascii_accept(uc, b'{') {
                ufbxi_check!(
                    uc,
                    ascii_accept(uc, ASCII_NAME),
                    "ufbxi_ascii_accept(uc, UFBXI_ASCII_NAME)"
                );
                in_ascii_array = true;

                // Optimized array skipping and threaded parsing
                if arr_type == b'-' {
                    ascii_skip_until(uc, b'}')?;
                } else if uc.parse_threaded()
                    && !uc.opts_view().force_single_thread_ascii_parsing()
                    && !ua.parse_as_f32()
                    && (arr_type == b'i'
                        || arr_type == b'l'
                        || arr_type == b'f'
                        || arr_type == b'd')
                {
                    // Don't bother with small arrays due to fixed overhead
                    if count >= MIN_THREADED_ASCII_VALUES as i64 && count <= u32::MAX as i64 {
                        deferred_size = (count as u32).wrapping_sub(1);
                        ascii_store_array(uc, tmp_buf)?;
                    }
                }
            }

            // NOTE: This `continue` skips incrementing `num_values` and parsing
            // a comma, continuing to parse the values in the array.
            continue;
        } else {
            break;
        }

        // Add value and keep parsing if there's a comma. This part may be
        // skipped if we enter an array block.
        num_values = num_values.wrapping_add(1);
        ufbxi_check!(uc, num_values < u32::MAX, "num_values < UINT32_MAX");
        if !ascii_accept(uc, b',') {
            break;
        }
    }

    // Close the ASCII array if we are in one
    if in_ascii_array {
        ufbxi_check!(uc, ascii_accept(uc, b'}'), "ufbxi_ascii_accept(uc, '}')");
    }

    ua.set_parse_as_f32(false);

    if arr_type != 0 {
        // C: `node->array`, pushed above for every array node.
        let arr = arr.unwrap();
        if arr_type == b'-' {
            arr.set_empty(arr_type, core::ptr::null_mut());
        } else {
            let mut arr_data: *mut c_void = core::ptr::null_mut();

            if deferred_size > 0 {
                ufbxi_check!(
                    uc,
                    deferred_size < u32::MAX - num_values,
                    "deferred_size < UINT32_MAX - num_values"
                );
                arr_data = push_size(
                    arr_buf,
                    arr_elem_size,
                    num_values.wrapping_add(deferred_size) as usize,
                );
                // Pop any previously pushed values
                if num_values > 0 {
                    // SAFETY: `uc`'s temp stack holds `num_values` pushed
                    // elements, popped into the front of the just-reserved
                    // `arr_data` run — `pop_size`'s destination contract.
                    unsafe {
                        pop_size(
                            uc.tmp_stack_view(),
                            arr_elem_size,
                            num_values as usize,
                            arr_data,
                            false,
                        );
                    }
                }
            } else if arr_error {
                uc.tmp_stack_view()
                    .pop_size_discard(arr_elem_size, num_values as usize);
                num_values = 0;
                arr_data = ZERO_SIZE_BUFFER.as_ptr() as *mut c_void;
            } else {
                arr_data = push_pop_size(
                    arr_buf,
                    uc.tmp_stack_view(),
                    arr_elem_size,
                    num_values as usize,
                );
            }
            ufbxi_check!(uc, !arr_data.is_null(), "arr_data");
            let arr_size = num_values.wrapping_add(deferred_size);
            // SAFETY: `arr_data` holds `arr_size` elements of `arr_type` (the
            // deferred ones are filled by the task before the array is read), the
            // first four of which are padding if `PAD_BEGIN` pushed them.
            unsafe {
                if (arr_info.flags & ARRAY_FLAG_PAD_BEGIN) != 0 {
                    arr.set_payload(
                        (arr_data as *mut u8).add(4usize.wrapping_mul(arr_elem_size))
                            as *mut c_void,
                        arr_size.wrapping_sub(4) as usize,
                    );
                } else {
                    arr.set_payload(arr_data, arr_size as usize);
                }
            }
            uc.tmp_stack_view().pop_size_discard(8, 1);

            // Deferred parsing
            if deferred_size > 0 {
                let num_spans: usize = uc.tmp_ascii_spans_view().num_items();
                let spans = tmp_buf.push_pop_run::<AsciiSpan>(uc.tmp_ascii_spans_view(), num_spans);
                ufbxi_check!(uc, spans.is_some(), "spans");
                // SAFETY: `arr_data` was pushed with room for `deferred_size`
                // elements of `arr_type` after the `num_values` popped into it,
                // and `ascii_store_array` spans describe retained or copied
                // source bytes. Both live in buffers that outlast the task.
                let mut t = unsafe {
                    AsciiArrayTask::new(
                        (arr_data as *mut u8).add((num_values as usize).wrapping_mul(arr_elem_size))
                            as *mut c_void,
                        arr_type,
                        deferred_size as usize,
                        spans.unwrap(),
                    )
                };
                let task = thread_pool_create_task(uc.thread_pool_view(), ascii_array_task_fn);
                if let Some(task) = task {
                    task.set_data(tmp_buf.push_copy_ref::<AsciiArrayTask>(&t) as *mut c_void);
                    ufbxi_check!(uc, !task.data().is_null(), "task->data");
                    // SAFETY: `task->data` is the arena-stable `AsciiArrayTask`
                    // that `ascii_array_task_fn` expects.
                    unsafe { thread_pool_run_task(uc.thread_pool_view(), task) };
                } else {
                    ufbxi_check_msg!(
                        uc,
                        ascii_array_task_imp(View::from_mut(&mut t)),
                        "Threaded ASCII parse error",
                        "ufbxi_ascii_array_task_imp(&t)"
                    );
                }
            }
        }
    } else {
        num_values = min32(num_values, MAX_NON_ARRAY_VALUES as u32);
        node.set_value_type_mask(type_mask as u16);
        let node_vals = tmp_buf.push_copy_run(vals.subrun(0, num_values as usize));
        ufbxi_check!(uc, node_vals.is_some(), "node->vals");
        node.set_content_vals(node_vals.unwrap().as_mut_ptr());
    }

    // Recursively parse the children of this node. Update the parse state
    // to provide context for child node parsing.
    if ascii_accept(uc, b'{') {
        if recursive {
            let mut num_children: usize = 0;
            loop {
                let mut end: bool = false;
                ascii_parse_node(uc, depth + 1, parse_state, &mut end, tmp_buf, recursive)?;
                if end {
                    break;
                }
                num_children += 1;
            }

            // Pop children from `tmp_stack` to a contiguous array
            let children = tmp_buf.push_pop_run::<Node>(uc.tmp_stack_view(), num_children);
            ufbxi_check!(uc, children.is_some(), "node->children");
            node.set_children(children.unwrap());
        }

        uc.set_has_next_child(true);
    } else {
        uc.set_has_next_child(false);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // `ufbxi_is_space` (ufbx.c:9543-9547) is context-free: exactly
    // ' ', '\t', '\r', '\n' and nothing else, including the c == 0 wraparound.
    #[test]
    fn test_is_space() {
        for i in 0..=255u32 {
            let c = i as u8;
            let expect = c == b' ' || c == b'\t' || c == b'\r' || c == b'\n';
            assert_eq!(is_space(c), expect, "byte {c:#04x}");
        }
        assert!(!is_space(0));
    }
}
