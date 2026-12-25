//! Port of the `// -- Binary parsing` banner section (ufbx.c:8601-…).
//!
//! PORTED: ufbx.c:8601-9399 — the whole `// -- Binary parsing` section: the
//! endian-swap layer (`ufbxi_swap_endian`, `ufbxi_swap_endian_array`,
//! `ufbxi_swap_endian_value`), the post-7000 array converter
//! (`ufbxi_binary_convert_array`), the pre-7000 multivalue array reader
//! (`ufbxi_binary_parse_multivalue_array`), the array destination allocator
//! (`ufbxi_push_array_data`), the bool post-pass
//! (`ufbxi_postprocess_bool_array`), the DEFLATE work item
//! (`ufbxi_deflate_task` / `ufbxi_deflate_task_fn`), the node record parser
//! (`ufbxi_binary_parse_node`) and the binary magic constants.
//!
//! The thread-pool branch inside `ufbxi_binary_parse_node` dispatches
//! `ufbxi_deflate_task_fn` through `ufbxi_thread_pool_create_task` /
//! `ufbxi_thread_pool_run_task` (`native::thread`).
//!
//! The big-endian path is live here (PORTING.md "Byte order"): `ufbxi_swap*`
//! materialize a byte-swapped copy in `uc->swap_arr` and hand back a pointer
//! into it, so every reader downstream stays little-endian.
// A full `c-abi` + `dev` build requires every ported item to be reachable;
// reduced feature sets legitimately leave gated helpers unused.
#![cfg_attr(not(all(feature = "c-abi", feature = "dev")), allow(dead_code))]
use crate::generated::RawProgressCb;
use crate::native::platform::min_sz;
use crate::native::view::Const;
use core::ffi::c_void;
use core::mem::size_of;

use crate::generated::{InflateInput, InflateRetain};
use crate::native::allocator::{does_overflow, ZERO_SIZE_BUFFER};
use crate::native::buf::{push_size, BufView};
use crate::native::deflate::{inflate, inflate_init_retain};
use crate::native::error::{
    ufbxi_check, ufbxi_check_err, ufbxi_check_msg, ufbxi_check_return, ufbxi_fail, ufbxi_fail_err,
    Fail, EMPTY_CHAR,
};
use crate::native::hash::hash_string_check_ascii;
use crate::native::io::{
    consume_bytes, pause_progress, peek_bytes, read_bytes, read_to, resume_progress, skip_bytes,
};
use crate::native::parse::{
    array_type_size, get_read_offset, is_array_node, is_raw_string, normalize_array_type,
    update_parse_state, ArrayInfo, Context, Node, ParseState, Value, ValueArray, ValueNum,
    ValueType, ARRAY_FLAG_PAD_BEGIN, ARRAY_FLAG_RESULT, ARRAY_FLAG_TMP_BUF, MAX_NODE_DEPTH,
    MAX_NON_ARRAY_VALUES,
};
use crate::native::platform::{
    f64_to_i32, f64_to_i64, min32, read_f32, read_f64, read_i16, read_i32, read_i64, read_u32,
    read_u64, ufbx_assert, ufbxi_dev_assert, ufbxi_unreachable, MIN_THREADED_DEFLATE_BYTES,
};
use crate::native::string_pool::{
    push_sanitized_string, push_string, push_string_place_str, SanitizedStringView,
};
use crate::native::thread::{thread_pool_create_task, thread_pool_run_task, Task};
use crate::native::view::{Run, View};
use crate::prelude::{slice_from_ptr, String, StringView};

// -- Binary parsing

// The C conversion macros paste a cast token (`(uint8_t)`, `(int32_t)`, …) or a
// function name (`ufbxi_f64_to_i32`) into `m_cast(m_expr)`. Rust has no cast
// tokens, and a closure cannot be generic over the source type, so each C cast
// operand becomes one of these `macro_rules!` appliers, passed by ident.
//
// C-parity: `(uint8_t)` applied to a float operand is undefined behavior in C
// when the value is out of range; clang -O2 on x86-64 emits a 32-bit
// `cvttsd2si`/`cvttss2si` + low-byte narrow, so the oracle build yields
// trunc(val) mod 256 for |val| < 2^31 and the integer-indefinite 0x80000000
// (low byte 0x00) for NaN / |val| >= 2^31. Per the PORTING.md bare-float-cast
// row the port uses plain `as` (saturating, NaN -> 0) — a known, accepted
// divergence in this C-UB class; do not hand-roll a truncating helper. For
// integer operands `as u8` is modulo narrowing, matching C exactly.
macro_rules! ufbxi_cast_u8 {
    ($e:expr) => {
        $e as u8
    };
}
macro_rules! ufbxi_cast_i32 {
    ($e:expr) => {
        $e as i32
    };
}
macro_rules! ufbxi_cast_i64 {
    ($e:expr) => {
        $e as i64
    };
}
macro_rules! ufbxi_cast_f32 {
    ($e:expr) => {
        $e as f32
    };
}
macro_rules! ufbxi_cast_f64 {
    ($e:expr) => {
        $e as f64
    };
}
// C: `ufbxi_f64_to_i32` / `ufbxi_f64_to_i64` as `m_cast_float`. The operand is a
// `float` in the 4-byte cases and C promotes it to `double` at the call — the
// `as f64` reproduces that promotion (a no-op for the 8-byte cases).
macro_rules! ufbxi_cast_f64_to_i32 {
    ($e:expr) => {
        f64_to_i32($e as f64)
    };
}
macro_rules! ufbxi_cast_f64_to_i64 {
    ($e:expr) => {
        f64_to_i64($e as f64)
    };
}

// ufbx.c:8603-8639 `ufbxi_swap_endian`
// C: `ufbxi_nodiscard static ufbxi_noinline char *` — returns NULL on failure.
#[inline(never)]
#[must_use]
pub(crate) fn swap_endian<'a>(
    uc: &'a Context,
    src: &[u8],
    count: usize,
    elem_size: usize,
) -> Option<Run<'a, u8, Const>> {
    ufbxi_dev_assert!(elem_size > 1);
    let total_size = count.wrapping_mul(elem_size);
    ufbxi_check_return!(
        uc,
        !does_overflow(total_size, count, elem_size),
        None,
        "!ufbxi_does_overflow(total_size, count, elem_size)"
    );
    if uc.swap_arr_size() < total_size {
        ufbxi_check_return!(
            uc,
            uc.grow_swap_arr(total_size),
            None,
            "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->swap_arr)), (&uc->swap_arr), (&uc->swap_arr_size), (total_size))"
        );
    }
    let dst: *mut u8 = uc.swap_arr();
    if dst.is_null() {
        return None;
    }
    // SAFETY: `dst` is the non-null context-owned swap buffer, grown above to
    // at least `total_size` bytes; no slice of it outlives a statement.
    let dst = unsafe { Run::<u8>::from_raw_parts(dst, total_size) };
    if total_size == 0 {
        return Some(dst.as_const());
    }
    ufbx_assert!(src.len() >= total_size);
    let src = &src[..total_size];

    match elem_size {
        2 => {
            // C: `ufbxi_nounroll` — optimizer pragma, no Rust analogue.
            for i in 0..count {
                let base = i * 2;
                dst.write_at(base, src[base + 1]);
                dst.write_at(base + 1, src[base]);
            }
        }
        4 => {
            // C: `ufbxi_nounroll` — optimizer pragma, no Rust analogue.
            for i in 0..count {
                let base = i * 4;
                dst.write_at(base, src[base + 3]);
                dst.write_at(base + 1, src[base + 2]);
                dst.write_at(base + 2, src[base + 1]);
                dst.write_at(base + 3, src[base]);
            }
        }
        8 => {
            // C: `ufbxi_nounroll` — optimizer pragma, no Rust analogue.
            for i in 0..count {
                let base = i * 8;
                dst.write_at(base, src[base + 7]);
                dst.write_at(base + 1, src[base + 6]);
                dst.write_at(base + 2, src[base + 5]);
                dst.write_at(base + 3, src[base + 4]);
                dst.write_at(base + 4, src[base + 3]);
                dst.write_at(base + 5, src[base + 2]);
                dst.write_at(base + 6, src[base + 1]);
                dst.write_at(base + 7, src[base]);
            }
        }
        _ => {
            ufbxi_unreachable!("Bad endian swap size");
        }
    }

    Some(dst.as_const())
}

// Swap the endianness of an array typed with a lowercase letter
// ufbx.c:8642-8649 `ufbxi_swap_endian_array`
#[inline(never)]
#[must_use]
pub(crate) fn swap_endian_array<'a>(
    uc: &'a Context,
    src: &'a [u8],
    count: usize,
    type_: u8,
) -> Option<Run<'a, u8, Const>> {
    match type_ {
        b'i' | b'f' => swap_endian(uc, src, count, 4),
        b'l' | b'd' => swap_endian(uc, src, count, 8),
        _ => Some(Run::from_slice(src)),
    }
}

// Rust-port helpers (no C counterpart): `ufbxi_peek_bytes`/`ufbxi_read_bytes` of
// a few bytes, copied out of the parser window, which the next refill reuses.
#[inline(always)]
pub(crate) fn peek_array<const N: usize>(uc: &Context) -> Option<[u8; N]> {
    let data: *const u8 = peek_bytes(uc, N);
    // SAFETY: a non-null result addresses `N` readable bytes.
    (!data.is_null()).then(|| unsafe { *(data as *const [u8; N]) })
}

// The leading `size` bytes of the result are read, the rest are zero.
#[inline(always)]
fn read_array<const N: usize>(uc: &Context, size: usize) -> Option<[u8; N]> {
    let mut dst = [0u8; N];
    let data: *const u8 = read_bytes(uc, size);
    if data.is_null() {
        return None;
    }
    // SAFETY: a non-null result addresses `size` readable bytes.
    dst[..size].copy_from_slice(unsafe { slice_from_ptr(data, size) });
    Some(dst)
}

// The 12 payload bytes after the type code of a peeked value, in native byte
// order: C's `val = ufbxi_swap_endian_value(uc, val, type)`.
fn value_words(uc: &Context, window: &[u8; 13], type_: u8) -> Option<[u8; 12]> {
    let mut words = [0u8; 12];
    let swapped = swap_endian_value(uc, &window[1..], type_)?;
    Run::from_mut_slice(&mut words[..swapped.len()]).copy_from(swapped);
    Some(words)
}

// Swap the endianness of a single value (shallow, swaps string/array header words)
// ufbx.c:8652-8662 `ufbxi_swap_endian_value`
#[inline(never)]
#[must_use]
pub(crate) fn swap_endian_value<'a>(
    uc: &'a Context,
    src: &'a [u8],
    type_: u8,
) -> Option<Run<'a, u8, Const>> {
    match type_ {
        b'Y' => swap_endian(uc, src, 1, 2),
        b'I' | b'F' => swap_endian(uc, src, 1, 4),
        b'L' | b'D' => swap_endian(uc, src, 1, 8),
        b'S' | b'R' => swap_endian(uc, src, 1, 4),
        b'i' | b'l' | b'f' | b'd' | b'b' => swap_endian(uc, src, 3, 4),
        _ => Some(Run::from_slice(src)),
    }
}

// Rust-port helper: `ufbxi_swap_endian_array()` with the result as a slice.
fn swap_array_bytes<'a>(
    uc: &'a Context,
    src: &'a [u8],
    count: usize,
    type_: u8,
) -> Option<&'a [u8]> {
    // SAFETY: the result is `src` itself or the freshly written `uc->swap_arr`,
    // which `binary_convert_array` finishes reading before anything reuses it.
    swap_endian_array(uc, src, count, type_)
        .map(|run| unsafe { slice_from_ptr(run.as_ptr(), run.len()) })
}

// Read and convert a post-7000 FBX data array into a different format. `src_type` may be equal to `dst_type`
// if the platform is not binary compatible with the FBX data representation.
// ufbx.c:8666-8758 `ufbxi_binary_convert_array`
// C returns `int`: 1 on success, 0 on failure. The `default:` arms return 0
// WITHOUT recording an error (and with `maybe_uc == NULL` so can they not) —
// `Err(Fail::unrecorded())` carries no payload, so that maps directly.
#[inline(never)]
pub(crate) fn binary_convert_array<'a>(
    maybe_uc: Option<&'a Context>,
    src_type: u8,
    mut src: &'a [u8],
    dst: &ValueArray,
) -> Result<(), Fail> {
    let dst: &View<ValueArray, Const> = View::from_ref(dst);
    let (dst_type, size) = (dst.type_(), dst.size());
    ufbx_assert!(src.len() == size * array_type_size(src_type));

    // TODO: We might want to use the slow path if the machine float/double doesn't match IEEE 754!
    // Convert commented out lines under some `#if UFBX_NON_IEE754` define or something.
    if src_type == dst_type {
        // C: `ufbx_assert(maybe_uc && maybe_uc->file_big_endian != maybe_uc->local_big_endian);`
        ufbx_assert!(maybe_uc.is_some_and(|uc| uc.file_big_endian() != uc.local_big_endian()));
        // The always-on assert above established `Some`; C dereferences
        // `maybe_uc` here unconditionally.
        let uc: &Context = maybe_uc.expect("asserted above");
        let swapped = swap_array_bytes(uc, src, size, src_type);
        ufbxi_check_err!(uc.error_view(), swapped.is_some(), "src");
        src = swapped.unwrap();
        // C: `memcpy(dst, src, size * array_type_size(dst_type))`
        // SAFETY: `dst` holds `size` elements of `dst_type`, which is the element
        // type of the equally long `src`, a distinct allocation.
        unsafe {
            core::ptr::copy_nonoverlapping(src.as_ptr(), dst.data() as *mut u8, src.len());
        }
        return Ok(());
    }

    // C: `if (maybe_uc && maybe_uc->file_big_endian) {`
    if let Some(uc) = maybe_uc.filter(|uc| uc.file_big_endian()) {
        let swapped = swap_array_bytes(uc, src, size, src_type);
        ufbxi_check_err!(uc.error_view(), swapped.is_some(), "src");
        src = swapped.unwrap();
    }

    // The one source run every arm below walks: `size` elements of `src_type`,
    // C's `val` / `val_end` pair.
    let src_bytes: &[u8] = src;

    // C: the two `#define`s below live inside the `switch`; in Rust they must
    // be declared before use. Defined here (inside the fn) so that hygiene lets
    // their bodies see the local `src_bytes`, exactly as the C macros see the
    // enclosing scope. `m_expr` reads the loop cursor, so the cursor's
    // identifier is threaded through as `$val`; the destination is the
    // `$m_run` carrier minted once per `dst_type` group below, which replaces
    // C's `*d++` walk with a bounds-checked store.
    macro_rules! ufbxi_convert_loop_fast {
        ($m_run:expr, $m_cast:ident, $m_size:expr, $val:ident, $m_expr:expr) => {{
            // C: `while (val != val_end) { *d++ = m_cast(m_expr); val += m_size; }`
            // — `src_bytes` spans exactly `size * m_size` bytes, so this walks
            // the same `size` steps in the same order and the `i`-th step
            // stores to the `i`-th destination slot, as C's `d++` does.
            for (i, $val) in src_bytes.chunks_exact($m_size).enumerate() {
                $m_run.write_at(i, $m_cast!($m_expr));
            }
        }};
    }

    // C: identical to `ufbxi_convert_loop_fast` apart from `ufbxi_nounroll` on
    // the loop — an optimizer pragma with no Rust analogue. Kept as a separate
    // macro for call-site diff parity.
    macro_rules! ufbxi_convert_loop_slow {
        ($m_run:expr, $m_cast:ident, $m_size:expr, $val:ident, $m_expr:expr) => {{
            for (i, $val) in src_bytes.chunks_exact($m_size).enumerate() {
                $m_run.write_at(i, $m_cast!($m_expr));
            }
        }};
    }

    match dst_type {
        b'c' => {
            let d = dst.run_mut::<u8>();
            match src_type {
                // case 'c': ufbxi_convert_loop_fast(char, (char), 1, *val != 0); break;
                b'i' => ufbxi_convert_loop_slow!(d, ufbxi_cast_u8, 4, val, read_i32(val)),
                b'l' => ufbxi_convert_loop_slow!(d, ufbxi_cast_u8, 8, val, read_i64(val)),
                b'f' => ufbxi_convert_loop_slow!(d, ufbxi_cast_u8, 4, val, read_f32(val)),
                b'd' => ufbxi_convert_loop_slow!(d, ufbxi_cast_u8, 8, val, read_f64(val)),
                _ => {
                    if let Some(uc) = maybe_uc {
                        ufbxi_fail_err!(uc.error_view(), "Bad array source type");
                    }
                    return Err(Fail::unrecorded());
                }
            }
        }

        b'i' => {
            let d = dst.run_mut::<i32>();
            match src_type {
                // C-parity: `*val` is `char`, which is SIGNED on this port's targets
                // (x86-64 SysV and Apple AArch64) — the read sign-extends. This is the
                // documented exception to the "`char` → `u8` everywhere" storage rule
                // (PORTING.md "Integer semantics", the `char` (value) row): the first
                // source byte is interpreted as `i8`, preserving sign extension for
                // bytes >= 0x80.
                b'c' => ufbxi_convert_loop_slow!(d, ufbxi_cast_i32, 1, val, val[0] as i8),
                // case 'i': ufbxi_convert_loop_slow(int32_t, (int32_t), 4, ufbxi_read_i32(val)); break;
                b'l' => ufbxi_convert_loop_slow!(d, ufbxi_cast_i32, 8, val, read_i64(val)),
                b'f' => ufbxi_convert_loop_slow!(d, ufbxi_cast_f64_to_i32, 4, val, read_f32(val)),
                b'd' => ufbxi_convert_loop_slow!(d, ufbxi_cast_f64_to_i32, 8, val, read_f64(val)),
                _ => {
                    if let Some(uc) = maybe_uc {
                        ufbxi_fail_err!(uc.error_view(), "Bad array source type");
                    }
                    return Err(Fail::unrecorded());
                }
            }
        }

        b'l' => {
            let d = dst.run_mut::<i64>();
            match src_type {
                // C-parity: signed `char` deref, see the `dst_type == 'i'` arm above.
                b'c' => ufbxi_convert_loop_slow!(d, ufbxi_cast_i64, 1, val, val[0] as i8),
                b'i' => ufbxi_convert_loop_slow!(d, ufbxi_cast_i64, 4, val, read_i32(val)),
                // case 'l': ufbxi_convert_loop_slow(int64_t, (int64_t), 8, ufbxi_read_i64(val)); break;
                b'f' => ufbxi_convert_loop_slow!(d, ufbxi_cast_f64_to_i64, 4, val, read_f32(val)),
                b'd' => ufbxi_convert_loop_slow!(d, ufbxi_cast_f64_to_i64, 8, val, read_f64(val)),
                _ => {
                    if let Some(uc) = maybe_uc {
                        ufbxi_fail_err!(uc.error_view(), "Bad array source type");
                    }
                    return Err(Fail::unrecorded());
                }
            }
        }

        b'f' => {
            let d = dst.run_mut::<f32>();
            match src_type {
                // C-parity: signed `char` deref, see the `dst_type == 'i'` arm above.
                b'c' => ufbxi_convert_loop_slow!(d, ufbxi_cast_f32, 1, val, val[0] as i8),
                b'i' => ufbxi_convert_loop_slow!(d, ufbxi_cast_f32, 4, val, read_i32(val)),
                b'l' => ufbxi_convert_loop_slow!(d, ufbxi_cast_f32, 8, val, read_i64(val)),
                // case 'f': ufbxi_convert_loop_slow(float, (float), 4, ufbxi_read_f32(val)); break;
                b'd' => ufbxi_convert_loop_fast!(d, ufbxi_cast_f32, 8, val, read_f64(val)),
                _ => {
                    if let Some(uc) = maybe_uc {
                        ufbxi_fail_err!(uc.error_view(), "Bad array source type");
                    }
                    return Err(Fail::unrecorded());
                }
            }
        }

        b'd' => {
            let d = dst.run_mut::<f64>();
            match src_type {
                // C-parity: signed `char` deref, see the `dst_type == 'i'` arm above.
                b'c' => ufbxi_convert_loop_slow!(d, ufbxi_cast_f64, 1, val, val[0] as i8),
                b'i' => ufbxi_convert_loop_slow!(d, ufbxi_cast_f64, 4, val, read_i32(val)),
                b'l' => ufbxi_convert_loop_slow!(d, ufbxi_cast_f64, 8, val, read_i64(val)),
                b'f' => ufbxi_convert_loop_fast!(d, ufbxi_cast_f64, 4, val, read_f32(val)),
                _ => {
                    if let Some(uc) = maybe_uc {
                        ufbxi_fail_err!(uc.error_view(), "Bad array source type");
                    }
                    return Err(Fail::unrecorded());
                }
            }
        }

        _ => return Err(Fail::unrecorded()),
    }

    Ok(())
}

// Read pre-7000 separate properties as an array.
// ufbx.c:8761-8867 `ufbxi_binary_parse_multivalue_array`
#[inline(never)]
pub(crate) fn binary_parse_multivalue_array(
    uc: &Context,
    dst: &ValueArray,
    tmp_buf: &BufView,
) -> Result<(), Fail> {
    let dst: &View<ValueArray, Const> = View::from_ref(dst);
    let (dst_type, size) = (dst.type_(), dst.size());
    if size == 0 {
        return Ok(());
    }
    let mut val_size: usize;

    let file_big_endian: bool = uc.file_big_endian();

    // String array special case
    if dst_type == b's' || dst_type == b'S' || dst_type == b'C' {
        let raw: bool = dst_type == b's';
        // The one destination run this branch fills: `size` `ufbx_string`
        // slots, C's `d` / `d++` walk.
        let dst_run = dst.run_mut::<String>();
        for i in 0..size {
            let val_bytes = peek_array::<13>(uc);
            ufbxi_check!(uc, val_bytes.is_some(), "val");
            let val_bytes = val_bytes.unwrap();
            let type_: u8 = val_bytes[0];
            ufbxi_check!(
                uc,
                type_ == b'S' || type_ == b'R',
                "type == 'S' || type == 'R'"
            );
            let mut value_bytes: &[u8] = &val_bytes[1..];
            let swapped;
            if file_big_endian {
                swapped = value_words(uc, &val_bytes, type_);
                ufbxi_check!(uc, swapped.is_some(), "val");
                value_bytes = swapped.as_ref().unwrap();
            }
            let len: usize = read_u32(value_bytes) as usize;
            consume_bytes(uc, 5);
            // C: `d->data = ufbxi_read_bytes(uc, len); d->length = len;` — the
            // coupled pair is published in one write into the bounds-checked
            // slot `i` of the destination run.
            let d: &StringView = dst_run.at(i);
            // SAFETY: `read_bytes` returns null (checked next, with the
            // descriptor never read) or `len` readable bytes of the input
            // window, which the caller copies or interns before the window
            // moves.
            d.set(unsafe { String::new_c(read_bytes(uc, len), len) });
            ufbxi_check!(uc, !d.data().is_null(), "d->data");
            if dst_type == b'C' {
                let buf: &BufView = if size == 1 || uc.opts_view().retain_dom() {
                    uc.result_view()
                } else {
                    tmp_buf
                };
                // The bytes live in the read buffer or the memory-mapped source.
                let copy = buf.push_copy_slice::<u8>(d.bytes());
                // C: `d->data = ufbxi_push_copy(...)` — `length` is unchanged,
                // so the descriptor is republished with the same `len`.
                // SAFETY: `copy` is null (checked next) or the fresh
                // `len`-byte copy in `buf`, which outlives the parsed node.
                d.set(unsafe { String::new_c(copy, len) });
                ufbxi_check!(uc, !d.data().is_null(), "d->data");
            } else {
                push_string_place_str(uc.string_pool_view(), d, raw)?;
            }
        }
        return Ok(());
    }

    // Optimize a couple of common cases
    let mut base: usize = 0;

    // C: `#define ufbxi_convert_parse_fast` sits above the string special case;
    // in Rust the macro body has to see the local `base`, so the
    // definition moves down to just before its first use. Same expansion.
    macro_rules! ufbxi_convert_parse_fast {
        ($m_dst:ty, $m_type:expr, $m_read:ident) => {{
            let d: Run<$m_dst> = dst.run_mut();
            while base < size {
                let val_bytes = peek_array::<13>(uc);
                ufbxi_check!(uc, val_bytes.is_some(), "val");
                let val_bytes = val_bytes.unwrap();
                if val_bytes[0] != $m_type {
                    break;
                }
                d.write_at(base, $m_read(&val_bytes[1..]));
                consume_bytes(uc, 1 + size_of::<$m_dst>());
                base += 1;
            }
        }};
    }

    if !file_big_endian {
        match dst_type {
            b'i' => ufbxi_convert_parse_fast!(i32, b'I', read_i32),
            b'l' => ufbxi_convert_parse_fast!(i64, b'L', read_i64),
            b'f' => ufbxi_convert_parse_fast!(f32, b'F', read_f32),
            b'd' => ufbxi_convert_parse_fast!(f64, b'D', read_f64),
            _ => {} // Fallthrough to rest
        }

        // Early return if we handled everything
        if base == size {
            return Ok(());
        }
    }

    // C: `#define ufbxi_convert_parse(m_cast, m_size, m_expr)` is expanded
    // inline in each arm below (`*d++ = m_cast(m_expr); val_size = m_size + 1;`)
    // — a nested `macro_rules!` cannot be defined from within another one.
    macro_rules! ufbxi_convert_parse_switch {
        ($m_dst:ty, $m_cast_int:ident, $m_cast_float:ident) => {{
            let d: Run<$m_dst> = dst.run_mut();
            let mut i: usize = base;
            while i < size {
                let val_bytes = peek_array::<13>(uc);
                ufbxi_check!(uc, val_bytes.is_some(), "val");
                let val_bytes = val_bytes.unwrap();
                let type_: u8 = val_bytes[0];
                let mut value_bytes: &[u8] = &val_bytes[1..];
                let swapped;
                if file_big_endian {
                    swapped = value_words(uc, &val_bytes, type_);
                    ufbxi_check!(uc, swapped.is_some(), "val");
                    value_bytes = swapped.as_ref().unwrap();
                }
                match type_ {
                    // C-parity: `*val` is `char` — SIGNED on this port's targets.
                    // Documented exception to the `u8` storage rule, see
                    // PORTING.md "Integer semantics" (the `char` (value) row).
                    b'C' | b'B' => {
                        d.write_at(i, $m_cast_int!(value_bytes[0] as i8));
                        val_size = 1 + 1;
                    }
                    b'Y' => {
                        d.write_at(i, $m_cast_int!(read_i16(value_bytes)));
                        val_size = 2 + 1;
                    }
                    b'I' => {
                        d.write_at(i, $m_cast_int!(read_i32(value_bytes)));
                        val_size = 4 + 1;
                    }
                    b'L' => {
                        d.write_at(i, $m_cast_int!(read_i64(value_bytes)));
                        val_size = 8 + 1;
                    }
                    b'F' => {
                        d.write_at(i, $m_cast_float!(read_f32(value_bytes)));
                        val_size = 4 + 1;
                    }
                    b'D' => {
                        d.write_at(i, $m_cast_float!(read_f64(value_bytes)));
                        val_size = 8 + 1;
                    }
                    _ => ufbxi_fail!(uc, "Bad multivalue array type"),
                }
                consume_bytes(uc, val_size);
                i += 1;
            }
        }};
    }

    match dst_type {
        b'c' => ufbxi_convert_parse_switch!(u8, ufbxi_cast_u8, ufbxi_cast_u8),
        b'i' => ufbxi_convert_parse_switch!(i32, ufbxi_cast_i32, ufbxi_cast_f64_to_i32),
        b'l' => ufbxi_convert_parse_switch!(i64, ufbxi_cast_i64, ufbxi_cast_f64_to_i64),
        b'f' => ufbxi_convert_parse_switch!(f32, ufbxi_cast_f32, ufbxi_cast_f32),
        b'd' => ufbxi_convert_parse_switch!(f64, ufbxi_cast_f64, ufbxi_cast_f64),

        _ => return Err(Fail::unrecorded()),
    }

    Ok(())
}

// ufbx.c:8869-8892 `ufbxi_push_array_data`
// C: `ufbxi_nodiscard ufbxi_noinline static void *` — returns NULL on failure.
#[inline(never)]
#[must_use]
pub(crate) fn push_array_data(
    uc: &Context,
    info: &ArrayInfo,
    size: usize,
    tmp_buf: &BufView,
) -> Option<ValueArray> {
    let mut push_count: usize = size;
    let elem_size: usize = array_type_size(info.type_);
    // C: `uint32_t flags = info->flags;` (widened from the `uint8_t` field).
    let flags: u32 = info.flags as u32;
    if flags & ARRAY_FLAG_PAD_BEGIN as u32 != 0 {
        ufbxi_check_return!(uc, size <= usize::MAX - 4, None, "size <= SIZE_MAX - 4");
        push_count += 4;
    }

    // The array may be pushed either to the result or temporary buffer depending
    // if it's already in the right format
    let mut arr_buf: &BufView = tmp_buf;
    if flags & ARRAY_FLAG_RESULT as u32 != 0 {
        arr_buf = uc.result_view();
    } else if flags & ARRAY_FLAG_TMP_BUF as u32 != 0 {
        arr_buf = uc.tmp_view();
    }
    let mut data: *mut u8 = push_size(arr_buf, elem_size, push_count) as *mut u8;
    ufbxi_check_return!(uc, !data.is_null(), None, "data");

    if flags & ARRAY_FLAG_PAD_BEGIN as u32 != 0 {
        // SAFETY: `data` is the freshly allocated buffer and
        // the pad flag added 4 to `push_count` above, so the leading `elem_size * 4`
        // pad bytes are in bounds to zero and to step past.
        unsafe {
            core::ptr::write_bytes(data, 0, elem_size * 4);
            data = data.add(elem_size * 4);
        }
    }

    // SAFETY: `size` elements of `info->type` were pushed after the padding, in a
    // buffer that keeps them alive with the parse tree; the callers fill them.
    // `'b'` elements are parsed as `'c'` and postprocessed.
    Some(unsafe {
        ValueArray::new(
            data as *mut c_void,
            size,
            normalize_array_type(info.type_, b'c'),
        )
    })
}

// ufbx.c:8894-8899 `ufbxi_postprocess_bool_array`
#[inline(never)]
pub(crate) fn postprocess_bool_array(data: Run<'_, u8>) {
    // C: `ufbxi_for(char, b, (char*)data, size)`
    for b in data.iter() {
        b.write_value((b.copied() != 0) as u8);
    }
}

// ufbx.c:8901-8912 `ufbxi_deflate_task`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct DeflateTask {
    pub encoded_size: usize,
    pub src_elem_size: usize,
    pub src_type: u8,
    pub arr_type: u8,
    pub encoded_data: *const c_void,
    pub decoded_data: *mut c_void,
    pub dst_data: ValueArray, // < C: `dst_data`, `array_size` and `dst_type`
    pub inflate_retain: *mut InflateRetain,
}

// ufbx.c:8914-8958 `ufbxi_deflate_task_fn`
// `ufbxi_task_fn` run from the thread pool; dispatched by the threading branch
// in `ufbxi_binary_parse_node` below.
pub(crate) unsafe extern "C" fn deflate_task_fn(task: *mut Task) -> bool {
    // SAFETY: the thread pool invokes this callback with a live `Task` whose
    // `data` was set to a live `DeflateTask` by the dispatcher below.
    let (task, t) = unsafe {
        let task = View::<Task>::from_ptr(task);
        (task, *(task.data() as *const DeflateTask))
    };

    let input = InflateInput {
        total_size: t.encoded_size,
        data: t.encoded_data,
        data_size: t.encoded_size,
        no_header: false,
        no_checksum: false,
        internal_fast_bits: 0,
        progress_cb: RawProgressCb {
            fn_: None,
            user: core::ptr::null_mut(),
        },
        progress_size_before: 0,
        progress_size_after: 0,
        progress_interval_hint: 0,
        buffer: core::ptr::null_mut(),
        buffer_size: 0,
        read_fn: None,
        read_user: core::ptr::null_mut(),
    };

    let decoded_data_size: usize = t.src_elem_size * t.dst_data.size;
    // SAFETY: `decoded_data` holds `decoded_data_size` writable bytes, `input`
    // describes the task's encoded bytes, and `inflate_retain` is the live
    // retain handle stored on the task.
    let res: isize =
        unsafe { inflate(t.decoded_data, decoded_data_size, &input, t.inflate_retain) };
    if res == -28 {
        task.set_error("Cancelled\0".as_ptr());
        return false;
    } else if res != decoded_data_size as isize {
        task.set_error("Bad DEFLATE data\0".as_ptr());
        return false;
    }

    if t.decoded_data != t.dst_data.data {
        // SAFETY: `inflate` just filled all `decoded_data_size` bytes.
        let decoded = unsafe { slice_from_ptr(t.decoded_data as *const u8, decoded_data_size) };
        // This path is never big-endian, so it needs no `maybe_uc`.
        if binary_convert_array(None, t.src_type, decoded, &t.dst_data).is_err() {
            task.set_error("Failed to convert array\0".as_ptr());
            return false;
        }
    }

    if t.arr_type == b'b' {
        postprocess_bool_array(View::from_ref(&t.dst_data).run_mut());
    }

    true
}

// Recursion limited by check at the start
// ufbx.c:8961-9395 `ufbxi_binary_parse_node`
// `ufbxi_recursive_function(int, ufbxi_binary_parse_node, ..., UFBXI_MAX_NODE_DEPTH + 1, ...)`
// (ufbx.c:8962-8963): under regression, a thread-local depth guard wraps the
// recursive body (which C splits into `ufbxi_binary_parse_node_rec`);
// otherwise the macro is empty and the wrapper is a plain call.
#[inline(never)]
pub(crate) fn binary_parse_node(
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
        let ret = binary_parse_node_rec(uc, depth, parent_state, p_end, tmp_buf, recursive);
        UFBXI_RECURSION_DEPTH.with(|d| d.set(d.get() - 1));
        ret
    }
    #[cfg(not(feature = "regression"))]
    {
        binary_parse_node_rec(uc, depth, parent_state, p_end, tmp_buf, recursive)
    }
}

#[inline(never)]
fn binary_parse_node_rec(
    uc: &Context,
    depth: u32,
    parent_state: ParseState,
    p_end: &mut bool,
    tmp_buf: &BufView,
    recursive: bool,
) -> Result<(), Fail> {
    // https://code.blender.org/2013/08/fbx-binary-file-format-specification
    // Parse an FBX document node in the binary format
    ufbxi_check!(uc, depth < MAX_NODE_DEPTH, "depth < UFBXI_MAX_NODE_DEPTH");

    // Parse the node header, post-7500 versions use 64-bit values for most
    // header fields.
    let end_offset: u64;
    let num_values64: u64;
    let values_len: u64;
    let name_len: u8;
    let header_size: usize = if uc.version() >= 7500 { 25 } else { 13 };
    let header = read_array::<25>(uc, header_size);
    ufbxi_check!(uc, header.is_some(), "header");
    let header = header.unwrap();
    let mut header_words = [0u8; 24];
    if uc.version() >= 7500 {
        let words = &mut header_words[..24];
        if uc.file_big_endian() {
            let swapped = swap_endian(uc, &header[..24], 3, 8);
            ufbxi_check!(uc, swapped.is_some(), "header_words");
            Run::from_mut_slice(words).copy_from(swapped.unwrap());
        } else {
            words.copy_from_slice(&header[..24]);
        }
        end_offset = read_u64(&words[0..]);
        num_values64 = read_u64(&words[8..]);
        values_len = read_u64(&words[16..]);
        name_len = header[24];
    } else {
        let words = &mut header_words[..12];
        if uc.file_big_endian() {
            let swapped = swap_endian(uc, &header[..12], 3, 4);
            ufbxi_check!(uc, swapped.is_some(), "header_words");
            Run::from_mut_slice(words).copy_from(swapped.unwrap());
        } else {
            words.copy_from_slice(&header[..12]);
        }
        end_offset = read_u32(&words[0..]) as u64;
        num_values64 = read_u32(&words[4..]) as u64;
        values_len = read_u32(&words[8..]) as u64;
        name_len = header[12];
    }

    ufbxi_check!(
        uc,
        num_values64 <= u32::MAX as u64,
        "num_values64 <= UINT32_MAX"
    );
    let mut num_values: u32 = num_values64 as u32;

    // If `end_offset` and `name_len` is zero we treat as the node as a NULL-sentinel
    // that terminates a node list.
    if end_offset == 0 && name_len == 0 {
        *p_end = true;
        return Ok(());
    }

    // Update estimated end offset if possible
    if end_offset > uc.progress_bytes_total() {
        uc.set_progress_bytes_total(end_offset);
    }

    // Push the parsed node into the `tmp_stack` buffer, the nodes will be popped by
    // calling code after its done parsing all of it's children.
    let node = uc.tmp_stack_view().push_zero_one::<Node>();
    ufbxi_check!(uc, node.is_some(), "node");
    let node = node.unwrap();

    let name: *const u8 = read_bytes(uc, name_len as usize);
    ufbxi_check!(uc, !name.is_null(), "name");
    // SAFETY: `name` is the non-null `name_len`-byte run just read.
    let name = unsafe { slice_from_ptr(name, name_len as usize) };
    let name = push_string(uc.string_pool_view(), name, true);
    ufbxi_check!(uc, name.is_some(), "name");
    node.set_name(name.unwrap());

    let values_end_offset: u64 = get_read_offset(uc).wrapping_add(values_len);

    let mut arr_info = ArrayInfo { type_: 0, flags: 0 };
    let name_run: &[u8] = node.name_bytes();
    if is_array_node(uc, parent_state, name_run, &mut arr_info) {
        // Normalize the array type (eg. 'r' to 'f'/'d' depending on the build)
        // and get the per-element size of the array.
        // Boolean arrays 'b' are normalized to 'c' as they are postprocessed
        // below based on `arr_info.type`.
        let dst_type: u8 = normalize_array_type(arr_info.type_, b'c');

        let arr = tmp_buf.push_one::<ValueArray>();
        ufbxi_check!(uc, arr.is_some(), "arr");
        let arr = arr.unwrap();

        node.set_value_type_mask(ValueType::Array as u16);
        node.set_content_array(arr.get());
        arr.set_empty(
            normalize_array_type(arr_info.type_, b'b'),
            core::ptr::null_mut(),
        );

        // Peek the first bytes of the array. We can always look at least 13 bytes
        // ahead safely as valid FBX files must end in a 13/25 byte NULL record.
        let data = peek_array::<13>(uc);
        ufbxi_check!(uc, data.is_some(), "data");
        let data = data.unwrap();

        // Check if the data type is one of the explicit array types (post-7000).
        // Otherwise we form the array by concatenating all the normal values of the
        // node (pre-7000)
        let mut c: u8 = data[0];

        // HACK: Override the "type" if either the array is empty or we want to
        // specifically ignore the contents.
        if num_values == 0 {
            c = b'0';
        }
        if dst_type == b'-' {
            c = b'-';
        }

        let mut deferred: bool = false;

        if c == b'c' || c == b'b' || c == b'i' || c == b'l' || c == b'f' || c == b'd' {
            let mut arr_words = [0u8; 12];
            arr_words.copy_from_slice(&data[1..]);
            if uc.file_big_endian() {
                let swapped = swap_endian(uc, &data[1..], 3, 4);
                ufbxi_check!(uc, swapped.is_some(), "arr_words");
                Run::from_mut_slice(&mut arr_words).copy_from(swapped.unwrap());
            }

            // Parse the array header from the prefix we already peeked above.
            let mut src_type: u8 = data[0];
            let size: u32 = read_u32(&arr_words[0..]);
            let encoding: u32 = read_u32(&arr_words[4..]);
            let encoded_size: u32 = read_u32(&arr_words[8..]);
            consume_bytes(uc, 13);

            // Normalize the source type as well, but don't convert UFBX-specific
            // 'r' to 'f'/'d', but fail later instead.
            if src_type != b'r' {
                src_type = normalize_array_type(src_type, b'c');
            }
            let src_elem_size: usize = array_type_size(src_type);
            let decoded_data_size: usize = src_elem_size.wrapping_mul(size as usize);
            ufbxi_check!(
                uc,
                !does_overflow(decoded_data_size, src_elem_size, size as usize),
                "!ufbxi_does_overflow(decoded_data_size, src_elem_size, size)"
            );

            // Allocate `size` elements for the array.
            let arr_data = push_array_data(uc, &arr_info, size as usize, tmp_buf);
            ufbxi_check!(uc, arr_data.is_some(), "arr_data");
            let arr_data: ValueArray = arr_data.unwrap();

            let arr_begin: u64 = get_read_offset(uc);
            ufbxi_check!(
                uc,
                u64::MAX - encoded_size as u64 > arr_begin,
                "UINT64_MAX - encoded_size > arr_begin"
            );
            let arr_end: u64 = arr_begin.wrapping_add(encoded_size as u64);
            if arr_end > uc.progress_bytes_total() {
                uc.set_progress_bytes_total(arr_end);
            }

            // Threading
            if uc.parse_threaded()
                && encoding == 1
                && encoded_size as usize >= MIN_THREADED_DEFLATE_BYTES
                && !uc.file_big_endian()
                && !uc.local_big_endian()
            {
                let task = thread_pool_create_task(uc.thread_pool_view(), deflate_task_fn);
                if let Some(task) = task {
                    let t = tmp_buf.push_zero_one::<DeflateTask>();
                    ufbxi_check!(uc, t.is_some(), "t");
                    let t = t.unwrap();

                    // SAFETY: `uc.inflate_retain()` addresses `uc`'s live retain
                    // scratch, reset here for reuse by the deferred task.
                    unsafe { inflate_init_retain(uc.inflate_retain()) };

                    let encoded_data: *const c_void;
                    if uc.read_fn().is_none() {
                        // From memory, no need to copy
                        encoded_data = uc.data() as *const c_void;
                        skip_bytes(uc, encoded_size as u64)?;
                    } else {
                        let data: *mut c_void =
                            tmp_buf.push::<u8>(encoded_size as usize) as *mut c_void;
                        ufbxi_check!(uc, !data.is_null(), "encoded_data");
                        // SAFETY: the `encoded_size`-byte scratch just pushed.
                        let encoded_run =
                            unsafe { Run::from_raw_parts(data as *mut u8, encoded_size as usize) };
                        read_to(uc, encoded_run)?;
                        encoded_data = data;
                    }

                    let decoded_data: *mut c_void;
                    if src_type != dst_type {
                        decoded_data = push_size(tmp_buf, src_elem_size, size as usize);
                        ufbxi_check!(uc, !decoded_data.is_null(), "t->decoded_data");
                    } else {
                        decoded_data = arr_data.data;
                    }

                    // C assigns the fields one by one as they become known.
                    t.write_value(DeflateTask {
                        encoded_size: encoded_size as usize,
                        src_elem_size,
                        src_type,
                        arr_type: arr.type_(),
                        encoded_data,
                        decoded_data,
                        dst_data: arr_data,
                        inflate_retain: uc.inflate_retain(),
                    });

                    task.set_data(t.get() as *mut c_void);
                    // SAFETY: `task->data` is the arena-stable `DeflateTask` that
                    // `deflate_task_fn` expects.
                    unsafe { thread_pool_run_task(uc.thread_pool_view(), task) };
                    deferred = true;
                }
            }

            // If the source and destination types are equal and our build is binary-compatible
            // with the FBX format we can read the decoded data directly into the array buffer.
            // Otherwise we need a temporary buffer to decode the array into before conversion.
            let mut decoded_data: *mut c_void = arr_data.data;
            if !deferred && (src_type != dst_type || uc.local_big_endian() != uc.file_big_endian())
            {
                ufbxi_check!(
                    uc,
                    uc.grow_tmp_arr(decoded_data_size),
                    "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (decoded_data_size))"
                );
                decoded_data = uc.tmp_arr() as *mut c_void;
            }

            if deferred {
                // Nop
            } else if encoding == 0 {
                // Encoding 0: Plain binary data.
                ufbxi_check!(
                    uc,
                    encoded_size as usize == decoded_data_size,
                    "encoded_size == decoded_data_size"
                );

                // If the array is contained in the current read buffer and we need to convert
                // the data anyway we can use the read buffer as the decoded array source, otherwise
                // do a plain byte copy to the array/conversion buffer.
                if uc.yield_size().wrapping_add(uc.data_size()) >= encoded_size as usize
                    && decoded_data != arr_data.data
                {
                    // Yield right after this if we crossed the yield threshold
                    if encoded_size as usize > uc.yield_size() {
                        // SAFETY: re-splits the window so the yield covers
                        // `encoded_size` bytes: `yield_size + data_size >=
                        // encoded_size` (enclosing check), and the three
                        // writes keep their sum unchanged.
                        unsafe {
                            uc.set_data_size(uc.data_size().wrapping_add(uc.yield_size()));
                            uc.set_yield_size(encoded_size as usize);
                            uc.set_data_size(uc.data_size().wrapping_sub(uc.yield_size()));
                        }
                    }

                    decoded_data = uc.data() as *mut c_void;
                    consume_bytes(uc, encoded_size as usize);
                } else {
                    // SAFETY: the array or conversion buffer, sized for
                    // `decoded_data_size == encoded_size`.
                    let decoded_run = unsafe {
                        Run::from_raw_parts(decoded_data as *mut u8, encoded_size as usize)
                    };
                    read_to(uc, decoded_run)?;
                }
            } else if encoding == 1 {
                // Encoding 1: DEFLATE

                pause_progress(uc);

                // Inflate the data from the user-provided IO buffer / read callbacks
                let mut input = InflateInput {
                    total_size: encoded_size as usize,
                    data: uc.data() as *const c_void,
                    data_size: uc.data_size(),
                    no_header: false,
                    no_checksum: false,
                    internal_fast_bits: 0,
                    progress_cb: RawProgressCb {
                        fn_: None,
                        user: core::ptr::null_mut(),
                    },
                    progress_size_before: 0,
                    progress_size_after: 0,
                    progress_interval_hint: 0,
                    buffer: core::ptr::null_mut(),
                    buffer_size: 0,
                    read_fn: None,
                    read_user: core::ptr::null_mut(),
                };

                if uc.opts_view().progress_cb().fn_.is_some() {
                    input.progress_cb = uc.opts_view().progress_cb();
                    input.progress_size_before = arr_begin;
                    input.progress_size_after = uc.progress_bytes_total().wrapping_sub(arr_end);
                    input.progress_interval_hint = uc.progress_interval() as u64;
                }

                // If the encoded array is larger than the data we have currently buffered
                // we need to allow `ufbx_inflate()` to read from the IO callback. We can
                // let `ufbx_inflate()` freely clobber our `read_buffer` as all the data
                // in the buffer will be consumed. `ufbx_inflate()` always reads exactly
                // the amount of bytes needed so we can continue reading from `read_fn` as
                // usual (given that we clear the `uc->data/_size` buffer below).
                // NOTE: We _cannot_ share `read_buffer` if we plan to read later from it
                // as `ufbx_inflate()` overwrites parts of it with zeroes.
                let consumed: usize = min_sz(encoded_size as usize, input.data_size);
                // SAFETY: the window drops the `consumed <= data_size` buffered
                // bytes that `inflate` reads from memory (`pause_progress` zeroed
                // the yield).
                unsafe {
                    uc.set_data(uc.data().add(consumed));
                    uc.set_data_size(uc.data_size().wrapping_sub(consumed));
                }
                if encoded_size as usize > input.data_size {
                    input.buffer = uc.read_buffer() as *mut c_void;
                    input.buffer_size = uc.read_buffer_size();
                    input.read_fn = uc.read_fn();
                    input.read_user = uc.read_user();
                    uc.set_data_offset(
                        uc.data_offset().wrapping_add(
                            (encoded_size as usize).wrapping_sub(input.data_size) as u64,
                        ),
                    );
                } else {
                    resume_progress(uc)?;
                }

                // SAFETY: `decoded_data` is the destination buffer of
                // `decoded_data_size` bytes, `input` describes the encoded ones, and
                // `uc.inflate_retain()` is `uc`'s live retain scratch.
                let res: isize = unsafe {
                    inflate(decoded_data, decoded_data_size, &input, uc.inflate_retain())
                };
                ufbxi_check_msg!(uc, res != -28, "Cancelled");
                ufbxi_check_msg!(
                    uc,
                    res == decoded_data_size as isize,
                    "Bad DEFLATE data",
                    "res == (ptrdiff_t)decoded_data_size"
                );
            } else {
                ufbxi_fail!(uc, "Bad array encoding");
            }

            // Convert the decoded array if necessary.
            if !deferred && decoded_data != arr_data.data {
                // SAFETY: `decoded_data` holds the `size` decoded `src_type`
                // elements, in the conversion buffer or the consumed read window,
                // neither of which is written before the conversion ends.
                let decoded =
                    unsafe { slice_from_ptr(decoded_data as *const u8, decoded_data_size) };
                binary_convert_array(Some(uc), src_type, decoded, &arr_data)?;
            }

            arr.set_elements(&arr_data);
        } else if c == b'0' || c == b'-' {
            // The address is 32 bytes into the shared zero-size sentinel, a static
            // of at least 64 bytes.
            arr.set_empty(
                if c == b'-' { b'-' } else { dst_type },
                ZERO_SIZE_BUFFER.as_ptr().wrapping_add(32) as *mut c_void,
            );
        } else {
            // Allocate `num_values` elements for the array and parse single values into it.
            let arr_data = push_array_data(uc, &arr_info, num_values as usize, tmp_buf);
            ufbxi_check!(uc, arr_data.is_some(), "arr_data");
            let arr_data: ValueArray = arr_data.unwrap();
            binary_parse_multivalue_array(uc, &arr_data, tmp_buf)?;
            arr.set_elements(&arr_data);
        }

        // Post-process boolean arrays
        if !deferred && arr_info.type_ == b'b' {
            postprocess_bool_array(arr.run_mut());
        }
    } else {
        // Parse up to UFBXI_MAX_NON_ARRAY_VALUES as plain values
        num_values = min32(num_values, MAX_NON_ARRAY_VALUES as u32);
        let vals_run = tmp_buf.push_run::<Value>(num_values as usize);
        ufbxi_check!(uc, vals_run.is_some(), "vals");
        let vals_run = vals_run.unwrap();

        // The one destination run this branch fills: C's `vals[i]`, indexed by
        // the same `i` the loop below walks.
        node.set_content_vals(vals_run.as_mut_ptr());

        let mut type_mask: u32 = 0;
        let mut i: usize = 0;
        while i < num_values as usize {
            // The file must end in a 13/25 byte NULL record, so we can peek
            // up to 13 bytes safely here.
            let data = peek_array::<13>(uc);
            ufbxi_check!(uc, data.is_some(), "data");
            let data = data.unwrap();
            let type_: u8 = data[0];
            let mut value_bytes: &[u8] = &data[1..];
            let swapped;
            if uc.file_big_endian() {
                swapped = value_words(uc, &data, type_);
                ufbxi_check!(uc, swapped.is_some(), "value");
                value_bytes = swapped.as_ref().unwrap();
            }

            match type_ {
                b'C' | b'B' | b'Z' => {
                    type_mask |= (ValueType::Number as u32) << (i * 2);
                    // C: `vals[i].f = (double)(vals[i].i = (int64_t)(uint8_t)value[0]);`
                    // — the inner assignment happens first, then its value is
                    // converted; decomposed per PORTING.md "Evaluation order".
                    let n: i64 = value_bytes[0] as i64;
                    vals_run.at(i).write_value(Value {
                        num: ValueNum { f: n as f64, i: n },
                    });
                    consume_bytes(uc, 2);
                }

                b'Y' => {
                    type_mask |= (ValueType::Number as u32) << (i * 2);
                    // C: `vals[i].f = (double)(vals[i].i = ...);` — the `.i`
                    // assignment happens first and its value feeds `.f`.
                    let n: i64 = read_i16(value_bytes) as i64;
                    vals_run.at(i).write_value(Value {
                        num: ValueNum { f: n as f64, i: n },
                    });
                    consume_bytes(uc, 3);
                }

                b'I' => {
                    type_mask |= (ValueType::Number as u32) << (i * 2);
                    // C: `vals[i].f = (double)(vals[i].i = ...);` — the `.i`
                    // assignment happens first and its value feeds `.f`.
                    let n: i64 = read_i32(value_bytes) as i64;
                    vals_run.at(i).write_value(Value {
                        num: ValueNum { f: n as f64, i: n },
                    });
                    consume_bytes(uc, 5);
                }

                b'L' => {
                    type_mask |= (ValueType::Number as u32) << (i * 2);
                    // C: `vals[i].f = (double)(vals[i].i = ...);` — the `.i`
                    // assignment happens first and its value feeds `.f`.
                    let n: i64 = read_i64(value_bytes);
                    vals_run.at(i).write_value(Value {
                        num: ValueNum { f: n as f64, i: n },
                    });
                    consume_bytes(uc, 9);
                }

                b'F' => {
                    type_mask |= (ValueType::Number as u32) << (i * 2);
                    // C: `vals[i].i = ufbxi_f64_to_i64(vals[i].f = ufbxi_read_f32(value));`
                    // — the `float` is promoted to `double` by the assignment to
                    // the `double` member, and that value feeds `ufbxi_f64_to_i64`.
                    let n: f64 = read_f32(value_bytes) as f64;
                    vals_run.at(i).write_value(Value {
                        num: ValueNum {
                            f: n,
                            i: f64_to_i64(n),
                        },
                    });
                    consume_bytes(uc, 5);
                }

                b'D' => {
                    type_mask |= (ValueType::Number as u32) << (i * 2);
                    // C: `vals[i].i = ufbxi_f64_to_i64(vals[i].f = ufbxi_read_f64(value));`
                    // — the `.f` assignment happens first and its value feeds
                    // `ufbxi_f64_to_i64`.
                    let n: f64 = read_f64(value_bytes);
                    vals_run.at(i).write_value(Value {
                        num: ValueNum {
                            f: n,
                            i: f64_to_i64(n),
                        },
                    });
                    consume_bytes(uc, 9);
                }

                b'S' | b'R' => {
                    let length: u32 = read_u32(value_bytes);
                    consume_bytes(uc, 5);
                    let str_: *const u8 = read_bytes(uc, length as usize);
                    ufbxi_check!(uc, !str_.is_null(), "str");

                    // C: `&vals[i].s` — the string variant of the value union,
                    // written by every path below.
                    let s: &SanitizedStringView = vals_run.at(i).s_view();
                    if length == 0 {
                        s.set_raw_data(EMPTY_CHAR.as_ptr());
                        s.set_utf8_data(EMPTY_CHAR.as_ptr());
                        s.set_raw_length(0);
                        s.set_utf8_length(0);
                    } else {
                        let mut non_ascii: bool = false;
                        // SAFETY: `str_` is the non-null `length`-byte run read
                        // above, unwritten for the borrow — in particular it is
                        // not the pool's own temp buffer, which the callee writes.
                        let str_bytes = unsafe { slice_from_ptr(str_, length as usize) };
                        let hash: u32 = hash_string_check_ascii(str_bytes, &mut non_ascii);
                        let raw: bool = is_raw_string(uc, parent_state, name_run, i);
                        push_sanitized_string(
                            uc.string_pool_view(),
                            s,
                            str_bytes,
                            hash,
                            non_ascii,
                            raw,
                        )?;
                    }

                    type_mask |= (ValueType::String as u32) << (i * 2);
                }

                // Treat arrays as non-values and skip them
                b'c' | b'b' | b'i' | b'l' | b'f' | b'd' => {
                    let encoded_size: u32 = read_u32(&value_bytes[8..]);
                    consume_bytes(uc, 13);
                    skip_bytes(uc, encoded_size as u64)?;
                }

                _ => ufbxi_fail!(uc, "Bad value type"),
            }
            i += 1;
        }

        node.set_value_type_mask(type_mask as u16);
    }

    // Skip over remaining values if necessary if we for example truncated
    // the list of values or if there are values after an array
    let offset: u64 = get_read_offset(uc);
    ufbxi_check!(
        uc,
        offset <= values_end_offset,
        "offset <= values_end_offset"
    );
    if offset < values_end_offset {
        skip_bytes(uc, values_end_offset.wrapping_sub(offset))?;
    }

    if recursive {
        // Recursively parse the children of this node. Update the parse state
        // to provide context for child node parsing.
        let parse_state: ParseState = update_parse_state(parent_state, node.name_bytes());
        let mut num_children: u32 = 0;
        loop {
            // Stop at end offset
            let current_offset: u64 = get_read_offset(uc);
            if current_offset >= end_offset {
                ufbxi_check!(
                    uc,
                    current_offset == end_offset || end_offset == 0,
                    "current_offset == end_offset || end_offset == 0"
                );
                break;
            }

            let mut end: bool = false;
            binary_parse_node(uc, depth + 1, parse_state, &mut end, tmp_buf, true)?;
            if end {
                break;
            }
            num_children += 1;
        }

        if num_children > 0 {
            // Pop children from `tmp_stack` to a contiguous array
            let children = tmp_buf.push_pop_run::<Node>(uc.tmp_stack_view(), num_children as usize);
            ufbxi_check!(uc, children.is_some(), "node->children");
            node.set_children(children.unwrap());
        }
    } else {
        let current_offset: u64 = get_read_offset(uc);
        uc.set_has_next_child(current_offset < end_offset);
    }

    Ok(())
}

// ufbx.c:9397 `#define UFBXI_BINARY_MAGIC_SIZE 22`
pub(crate) const BINARY_MAGIC_SIZE: usize = 22;
// ufbx.c:9398 `#define UFBXI_BINARY_HEADER_SIZE 27`
pub(crate) const BINARY_HEADER_SIZE: usize = 27;
// ufbx.c:9399 `static const char ufbxi_binary_magic[] = "Kaydara FBX Binary  \x00\x1a";`
// C-parity: the C array is 23 bytes (22 magic bytes + the implicit NUL); only
// the first `UFBXI_BINARY_MAGIC_SIZE` bytes are ever compared.
pub(crate) static BINARY_MAGIC: [u8; 23] = *b"Kaydara FBX Binary  \x00\x1a\x00";

#[cfg(test)]
mod tests {
    use super::{swap_endian, swap_endian_array, swap_endian_value};
    use crate::native::allocator::{free, init_ator, AllocatorView, NO_ATOR_OPTS};
    use crate::native::parse::{Context, InnerContext};

    #[test]
    fn endian_helpers_reverse_element_bytes() {
        let mut uc: std::boxed::Box<InnerContext> =
            unsafe { std::boxed::Box::new_zeroed().assume_init() };

        unsafe {
            init_ator(
                &raw mut uc.error,
                AllocatorView::from_ptr(&raw mut uc.ator_tmp),
                NO_ATOR_OPTS,
                c"test",
            );
            let context = Context::from_ptr(&raw mut *uc);
            let src: [u8; 24] = core::array::from_fn(|i| i as u8);

            let swapped = swap_endian(context, &src[..6], 3, 2);
            assert_eq!(
                crate::prelude::slice_from_ptr(swapped.unwrap().as_ptr(), 6),
                [1, 0, 3, 2, 5, 4]
            );

            let swapped = swap_endian_array(context, &src[..12], 3, b'i');
            assert_eq!(
                crate::prelude::slice_from_ptr(swapped.unwrap().as_ptr(), 12),
                [3, 2, 1, 0, 7, 6, 5, 4, 11, 10, 9, 8]
            );

            let swapped = swap_endian_value(context, &src, b'D');
            assert_eq!(
                crate::prelude::slice_from_ptr(swapped.unwrap().as_ptr(), 8),
                [7, 6, 5, 4, 3, 2, 1, 0]
            );

            assert_eq!(
                swap_endian_array(context, &src, src.len(), b'c')
                    .unwrap()
                    .as_ptr(),
                src.as_ptr()
            );
            assert_eq!(
                swap_endian_value(context, &src, b'C').unwrap().as_ptr(),
                src.as_ptr()
            );

            free(Some(context.ator_tmp_view()), uc.swap_arr, uc.swap_arr_size);
        }
    }
}
