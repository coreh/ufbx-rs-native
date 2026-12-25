# PORTING.md — C→Rust pattern map for the ufbx native port

Rules for the semi-mechanical 1:1 port of `ufbx.c` into `rust/ufbx/src/native/`.
The prime directive: **translate, don't improve.** Every deviation from the C
structure is a place where upstream diffs stop applying and where behavior can
silently diverge. Idiomatic cleanup happens in the unsafe-reduction phase, under
green tests — never during the port.

This document was adversarially reviewed against ufbx.c before porting began;
line references are to the current upstream state and are re-anchored on sync.

## Ground rules

0. **NEVER hand-edit `rust/ufbx/src/generated.rs` or `rust/ufbx/tests/layout.rs`**
   — both are produced by `./rust/regen.sh` and silently overwritten on every
   upstream sync (CI enforces diff-cleanliness). A wrong type/signature in
   generated code is a bug in `rust/ufbx/bindgen/generate_rust.py`: fix the
   generator, re-run regen.sh, and leave a NOTE(ufbx-rs-native) comment there
   (precedents: the uint8_t→u8 field fix; enum-return callbacks emitted as u32).

1. **One C function → one Rust function, same name minus prefix (see Naming),
   same argument order, same control flow.** Keep C comments.
2. **Do not reorder fields, computations, allocations, or error checks.**
   Allocation *sequence* is observable (allocation-limit fuzzing); float
   *operation order* is observable (scene hashes).
3. **Public types come from `generated.rs`; container primitives (`String`,
   `List<T>`, `RefList<T>`, `Blob`, `Ref<T>`) live in `prelude.rs`** (re-exported
   from both via `lib.rs`) — never redefine either. Internal `ufbxi_*` structs
   are hand-ported `#[repr(C)]` in the module that owns them.
4. When the C is UB-adjacent but works (aliasing, unaligned reads), port it with
   raw pointers and an explicit `// C-parity:` comment rather than "fixing" it.
5. **Every ported function carries a `// ufbx.c:NNNN-MMMM` anchor comment** —
   diff-only review and upstream-diff reapplication both depend on it.
6. **Deliberate fixes for genuine UB in upstream C are marked `// PORT DIVERGENCE
   (ufbx.c:NNNN): <what C does wrong> ... reconcile once upstream lands the fix.`**
   Rule 4 is the default (port UB-adjacent-but-working code as-is with `// C-parity:`);
   this is the narrow exception for a *real* memory-safety bug (not merely
   UB-adjacent) that has been reported upstream and is being fixed ahead of the
   sync. The marker keeps the divergence greppable so it can be dropped — reverting
   to plain C-parity — when the upstream fix arrives on the next sync. Do NOT
   silently "fix" C bugs without this marker; an unmarked behavioral divergence
   breaks upstream-diff reapplication.

## Naming

| C | Rust |
|---|---|
| `ufbxi_foo_bar` (internal fn) | `pub(crate) fn foo_bar` in the owning module |
| `ufbxi_foo_bar` (internal type — C uses snake_case) | `pub(crate) struct FooBar` (`#[repr(C)]`) — case conversion. NOTE: `ufbxi_buf`/`ufbxi_buf_*` and `ufbxi_thread_pool`/`ufbxi_thread_pool_*` are type+function families sharing a stem; the case split (type `Buf`, fns `buf_*`) resolves the collision. |
| `ufbx_foo` (public fn) | native impl `native::api::foo`; `#[no_mangle] pub extern "C" fn ufbx_foo` shim in `capi.rs` |
| `UFBXI_CONSTANT` | `pub(crate) const CONSTANT` in owning module |
| local `ufbx_string`/lists | `prelude.rs` types (`String`, `List<T>`, …) |

Function→module routing: each module header lists the C banner section it owns;
`git diff` hunks name the enclosing C function (see `native/mod.rs` order).

**Not present in ufbx.c** (verified; no mapping rules needed): `goto` (0 uses),
`setjmp`/`longjmp` (0), `alloca`/VLAs (0), bitfields (0 — bit packing is manual
shifts/masks, e.g. `value_type_mask` ufbx.c:6193).

## Core idiom mappings

### Error threading (`ufbxi_check` family) — FULL table

Internal fallible fns return `Result<T, Fail>` (`Fail` zero-sized; the actual
`ufbx_error` lives in the context, as in C). `?` replaces
`ufbxi_check(ufbxi_inner(...))` chains.

The complete macro family (ufbx.c:3555-3562 error-target forms, 6664-6671
context forms). ALL of these must exist as Rust macros with matching semantics:

| C macro (line) | Behavior |
|---|---|
| `ufbxi_check_err(err, cond)` 3550 | fail+return 0 on !cond |
| `ufbxi_check_return_err(err, cond, ret)` 3551 | fail+return `ret` |
| `ufbxi_fail_err(err, desc)` 3552 | unconditional fail |
| `ufbxi_check_err_msg(err, cond, msg)` 3554 | fail with `"$msg\0<stringified cond>"` |
| `ufbxi_check_return_err_msg(err, cond, ret, msg)` 3555 | ditto, return `ret` |
| `ufbxi_fail_err_msg(err, desc, msg)` 3556 | unconditional, **desc is a verbatim literal, NOT stringified** |
| `ufbxi_report_err_msg(err, desc, msg)` 3557 | **records the error and KEEPS GOING** (`(void)` result; used e.g. ufbx.c:24864). NOT a return. |
| `ufbxi_check(cond)` 6664 | uc-context form of check_err |
| `ufbxi_check_return(cond, ret)` 6665 | |
| `ufbxi_fail(desc)` 6666 | |
| `ufbxi_fail_return(desc, ret)` 6667 | |
| `ufbxi_check_msg(cond, msg)` 6669 | |
| `ufbxi_check_return_msg(cond, ret, msg)` 6670 | |
| `ufbxi_fail_msg(desc, msg)` 6671 | desc verbatim (e.g. `ufbxi_fail_msg("UFBXI_FEATURE_FORMAT_OBJ", "Feature disabled")` ufbx.c:18131) |
| `ufbxi_check_opts_ptr` / `ufbxi_check_opts_return` / `ufbxi_check_opts_return_no_error` (30313-30328) | public-entry-point options-validation guards |

Rules:
- **The condition is evaluated EXACTLY ONCE.** C wraps it in
  `ufbxi_trace(cond)` (ufbx.c:593-597), a comma expression evaluating `cond`
  once (optionally logging under `UFBX_TRACE`). In `macro_rules!`, bind the
  condition to a local before testing; `stringify!` the token tree separately.
  Double expansion double-executes every `ufbxi_check(ufbxi_push_...(...))`
  call — the highest-probability macro bug in this port.
- `_check*_msg` stringifies the condition via `ufbxi_cond_str`; `_fail*_msg`
  takes the description literal verbatim. Do not mix these up — it changes
  `ufbx_error_frame.description` bytes.
- **First error wins**: `ufbxi_fail_imp_err` (ufbx.c:3458-3491) strips the `'$'`
  prefix, pushes the stack frame, and sets `description` only if unset. It does
  NOT resolve the error type.
- **`ufbxi_fix_error_type` (ufbx.c:3564-3619)** does the strcmp ladder, called
  from ~10 top-level entry points; it also substitutes per-entry-point DEFAULT
  descriptions ("Failed to load", "Failed to evaluate", …) when none was set.
  These literals are part of byte-exact error parity.
- Record Rust `line!()`/function into `ufbx_error_frame` (values differ from C;
  fuzz table is regenerated per-build, but the mechanism must exist).

### Trailing `ufbx_error *error` out-params → `Result<T, E>`

C public-shaped entries thread failure through a NULLABLE, caller-owned
`ufbx_error *error` in the FINAL argument position (written on the failure
path — `ufbxi_fix_error_type` with the entry's default description — and
cleared/ignored per each entry's own body). This is C's substitute for a sum
return; the Rust mapping makes the sum explicit and keeps the raw slot at the
boundary only:

- **The anchored body is `Result`-shaped.** A fn carrying the trailing
  `error: *mut Error` maps to `Result<T, Fail>` with the error target as a
  typed `&ErrorView` (the same machinery the `ufbxi_check_err` family uses) —
  or `Result<T, Error>` where the entry owns a LOCAL `ufbx_error` (the
  `local_error` pattern, e.g. `ufbx_generate_indices`). The nullable raw
  out-slot survives in exactly ONE unanchored projection per entry — the
  capi/C-string boundary shim — which translates `Err` into the C writes
  (null-check the slot, `fix_error_type`, default return value) byte-exactly
  as that entry's C body does. Anchor invariant applies: one `Result` body,
  shim is a projection.
- **Verify the C caller before choosing the caller-side mapping.** `?` is only
  correct where the C caller RETURNS EARLY on the error path — check the C
  body, do not assume it. Where C records the error and KEEPS GOING
  (`ufbxi_report_err_msg`, see the table above), the Rust caller must store
  the `Err` and continue (`let r = ...; if r.is_err() { ... }` or the report
  macro) — a `?` there silently changes control flow and drops C's
  post-error work.
- **Success-path writes are parity-relevant.** Entries differ in whether they
  clear the out-slot up front, on success, or not at all; the shim reproduces
  the entry's exact write pattern (the error bytes are covered by the error
  parity rules above).

### Format-byte + `void *` out-params → typed `Option<T>` fetches

`ufbxi_get_val_at` / `ufbxi_get_valN` / `ufbxi_find_valN` (ufbx.c:7726-7853)
pair a format byte (`'I'`, `'L'`, `'S'`, `'C'`, `'c'`, `'b'`, …) with an
untyped out-pointer; the pairing is prose in C, and every call site vouched for
it. The Rust mapping makes the pairing a type:

- **`ValOut` (native/parse.rs) pins `T::FMT`** to the `get_val_at_raw` arm
  that writes exactly one `T`. The typed entries `get_val_at::<T>(node, ix)`,
  `get_valN::<T0, …>(node)` and `find_valN::<T0, …>(node, name)` return
  `Option<T>` / `Option<(T0, …)>`; `None` is C's `false`. The untyped
  dispatcher stays private — every fetch goes through the typed layer.
- **Markers where one Rust type serves two format bytes:** `Checked<String>`
  (`'S'`) vs `Unchecked<String>` (`'s'`), `Checked<*const u8>` (`'C'`) vs
  `Unchecked<*const u8>` (`'c'`), `AsReal` (`'R'`, because `Real` aliases the
  `'F'`/`'D'` impls), `Ignore` (`'_'`). Destructure them at the binding
  (`let Some(Checked(name)) = … else { … }`).
- **Source-side validation is unchanged.** "Does the node hold a number /
  string at `ix`?" is still decided at runtime inside the arms (the C
  `type_ == Number` checks), and the `'I'` arm keeps C's truncating
  `(int32_t)` cast; the type only guarantees the destination slot matches the
  format byte.
- **Call-site shapes:** `ufbxi_ignore(get_val…)` → `if let Some(v) = … { dst =
  v; }`; `if (!get_val…) { <diverge> }` → `let Some(v) = … else { … };`;
  `ufbxi_check(get_val…)` → `ufbxi_check_some!(uc, …, "<C text>")`, which fails
  exactly like `ufbxi_check` and yields the value. C targets of a different
  width class (`uint32_t` written by `'I'`, `uint64_t` by `'L'`) take an
  explicit `as u32` / `as u64` at the binding — the same bits C stores.
- **Partial writes in `get_valN` are not observable:** C writes slot `i` before
  fetching slot `i+1`, so a failure leaves earlier slots written; every C
  caller diverges or ignores them on failure (verified per site), so the
  all-or-nothing tuple is equivalent. Re-verify if a new caller reads an
  earlier slot after a failed multi-slot fetch.

### Asserts (three distinct gates — do NOT collapse)

| C (line) | Gate | Rust |
|---|---|---|
| `ufbx_assert` (ufbx.h:102-109) | off under `UFBX_NO_ASSERT` **or `UFBX_NO_LIBC`** | `assert!` behind `#[cfg(not(feature = "no-assert"))]`-equivalent |
| `ufbxi_regression_assert` (ufbx.c:1023+, 25 uses) | `UFBX_REGRESSION` | `#[cfg(feature = "regression")] assert!` |
| `ufbxi_dev_assert` (38 uses) | `UFBX_REGRESSION \|\| UFBX_DEV \|\| UFBX_UBSAN` | `#[cfg(any(feature = "regression", feature = "dev"))] assert!` |
| `ufbxi_unreachable(reason)` | expands to `ufbx_assert(0 && reason)` | `assert!(false, ...)` under the same gate — **NOT** `unreachable!()`/`unreachable_unchecked` (C keeps executing past it when asserts are off) |

Verified: all 179 `ufbx_assert` / 38 dev / 25 regression sites are currently
side-effect-free. Re-verify only for NEW asserts arriving in upstream syncs.

### Allocator + `ufbxi_buf`

Ported byte-for-byte semantics. The allocator, buffer and map internals work on
raw pointers; everything outside them uses the typed forms listed under
"C-shaped operations have safe spellings".
- `ufbxi_alloc(ator, type, n)` → `alloc::<T>(ator, n) -> *mut T` (same size/limit
  accounting, same zeroing rules).
- Huge-allocation machinery: `UFBXI_HUGE_MAX_SCAN` (ufbx.c:57, value 16) bounds
  the largest-chunk scan (3921, 4326); `ator->huge_size` (set at ufbx.c:6937,
  default `0x100000`, from `opts->huge_threshold`) is the per-allocator
  threshold. Two different mechanisms — keep both.
- `ufbxi_buf` push/pop/`make_array` keep chunk geometry identical: same growth
  doubling, same alignment rounding. Any change shows up as allocation-count
  drift in the fuzz sweep.
- `ufbxi_buf_chunk` ends with a C flexible array member (`char data[];`,
  ufbx.c:3853): Rust struct holds the header only; data is reached by pointer
  arithmetic from the header end. `size_of::<BufChunk>()` == C header size
  (layout-pinned by const assert).
- The `ufbxi_refcount` header trick (`ufbxi_get_imp` = pointer minus
  `size_of::<Refcount>()`) is ported as-is; layout pinned by a const assert
  mirroring C's static assert.
- **`ufbxi_release_ref` free-order, port VERBATIM** (use-after-free otherwise):
  ```c
  ufbxi_allocator ator = refcount->ator;
  ufbxi_buf buf = refcount->buf;
  buf.ator = &ator;          // re-point to the STACK copy before freeing
  ufbxi_buf_free(&buf);
  ufbxi_free_ator(&ator);
  ```
  The parent-chain walk is an **iterative loop** (`refcount = parent`), not
  recursion — deliberate (deep ownership chains); keep it iterative.

- **Null-terminated chunk-chain walks use `buf::ChunkIter`**, not a hand
  `while !c.is_null()`: it reads the link before yielding (so a body may free
  the chunk it holds — `free_chunk(ator, chunk_ref)` is the one retire-and-free
  site and consumes the ref), exposes `cursor()` for the bounded huge-list
  scans, and the magic asserts stay in the bodies exactly where C has them.
  The exception is `pop_size`: its `->prev` walk is `bytes_left`-driven and
  deliberately dereferences a null `prev` on over-pop (C parity), so it stays
  raw. The map re-hash walks its old/new entry tables as slices built once
  from the two allocations.
- **A view over a flexible-array-member struct covers the header only.**
  `View<BufChunk>::from_ptr` retags `size_of::<BufChunk>()` bytes; the
  trailing `data[]` and the allocation as a whole are outside that tag, so a
  pointer derived from the view can neither address the payload nor free the
  block (Miri: "attempting deallocation using <tag> … does not exist in the
  borrow stack"). `ChunkIter` therefore yields `ChunkRef` = header view +
  the original pointer; `ptr()` / `data()` are the only routes past the
  header. The same holds for every C `char data[]` tail.

### Atomics / refcount

`ufbxi_atomic_counter_{inc,dec}` (ufbx.c:645-646) return the **previous** value
and are sequentially consistent (`__sync_fetch_and_add/sub`; the MSVC branch
compensates ±1 because `_InterlockedIncrement64` returns the new value). Port as
`AtomicUsize::fetch_add/fetch_sub(1, Ordering::SeqCst)` — do not "optimize" to
`Relaxed`. `ufbxi_atomic_counter_load` is `fetch_add(0)` (ufbx.c:647), port as
`fetch_add(0, SeqCst)`. Use sites depend on the previous-value convention:
the counter starts at 0 (`ufbxi_init_ref`, ufbx.c:30364, no self-retain), and
`ufbxi_release_ref` (ufbx.c:30382) does `if dec(...) > 0 { return }` — the
object is freed when the previous value was 0.

### Integer semantics (TRAP-DENSE — see checklist)

| C | Rust |
|---|---|
| unsigned arithmetic (wraps) | `wrapping_*` — bare ops panic in debug builds; a debug panic is a bug in the port. Canonical wrap sites: `value + (((size_t)0 - value) & mask)` (3626) → `0usize.wrapping_sub`; `(int64_t)(0 - abs_val)` (1827) → `(0u64.wrapping_sub(abs_val)) as i64`; string hashes `hash * seed` / `hash *= 0x7feb352d` (4717-4726) → `wrapping_mul` (and the duplicate `ufbxi_hash_string_check_ascii` must match bit-for-bit); ring-buffer index `(ix - suffix_len) & wrap_mask` (7366-7371). |
| `x >> n` where `n` may be ≥ 64 | C: `ufbxi_wrap_shr64` (ufbx.c:907-912; 10 uses, all in the DEFLATE fast path). The portable C branch masks `& 63`; the fast branch relies on x86/ARM implicit masking. **Rust: always `x >> (n & 63)`.** There is NO wrapping-left-shift helper; every `<<` in ufbx.c has statically bounded amounts — port as plain `<<`. |
| `(int)size_t` / narrowing casts | `as` casts (truncating, C-equivalent) — do NOT use `try_into`. Exception: `ufbxi_to_size` (1129-1136) becomes an asserting function under `UFBX_REGRESSION`. |
| **f64→i64 boundary** (`ufbxi_f64_to_i64`, 1121-1128) | At `value == +2^63` the C guard admits the value (`(double)INT64_MAX` rounds to 2^63) and the `(int64_t)` cast is UB with target-split results: x86-64 `cvttsd2si` → INT64_MIN, AArch64 `fcvtzs` → INT64_MAX. No portable port matches both C builds. **Decision: Rust `as` (saturating, = AArch64 behavior) on all targets.** Known, accepted divergence vs an x86-64-built C oracle for exactly this one input. `ufbxi_f64_to_i32` has no such boundary (`(double)INT32_MAX` is exact; 2^31 fails the guard). |
| **bare `(uint8_t)`/`(int32_t)`/`(int64_t)` on a FLOAT operand** (i.e. NOT via `ufbxi_f64_to_i32`/`_i64`) | Out-of-range float→integer conversion is UB in C; for destinations of `int` width or narrower, clang -O2 on x86-64 emits a **32-bit** `cvttsd2si`/`cvttss2si` + narrow (probe-verified), so the oracle yields the low N bits of the 32-bit truncation: **modulo 2^N only for \|val\| < 2^31**; NaN and \|val\| >= 2^31 produce the integer-indefinite `0x80000000` (low byte `0x00`). Rust `as` **saturates** (NaN → 0). **Decision: plain `as` (saturating) everywhere** — same accepted-divergence class as the f64→i64 row, and the port is pinned to the oracle targets. Do NOT hand-roll a truncating helper. Known sites: `ufbxi_binary_convert_array` (ufbx.c:8703-8704, via the `ufbxi_cast_*` appliers in `parse_binary.rs`) and the `UFBXI_ASCII_FLOAT` `case 'c'` in `ufbxi_ascii_parse_node` (ufbx.c:10499, reachable via `Thumbnail`/`ImageData` whose `info->type` is `'c'`, ufbx.c:8098). Neighbouring `case 'i'`/`case 'l'` arms route through `ufbxi_f64_to_i32`/`_i64` and must keep doing so. Integer→integer narrowing casts stay exact and are unaffected. |
| `if (ptr)` / `if (n)` truthiness | explicit `!ptr.is_null()` / `n != 0` |
| `char` (storage) | `u8` everywhere; the C `(uint8_t)` casts at use sites become no-ops, but the **arithmetic still needs widening** (see promotion trap). |
| **`char` (value, where signedness is observable)** | C `char` has implementation-defined signedness, and a bare `*val` on a `const char *` therefore feeds *signed* bytes into arithmetic on the oracle targets (x86-64 SysV, Apple AArch64: `char` = `signed char`). Where the converted value is observable, port the *dereference* as `*(p as *const i8)` — **the `u8` storage rule above does NOT apply to these reads**, and "fixing" them back to `u8` changes every byte ≥ 0x80. Known sites: `ufbxi_binary_convert_array`'s `case 'c'` source arms (ufbx.c:8708, 8726, 8738, 8749) and `ufbxi_convert_parse_switch`'s `case 'C'/'B'` (ufbx.c:8847) — a 0xFF byte converts to −1, not 255. Signedness is **hardcoded signed, not `cfg`-guarded**: on targets whose ABI makes C `char` unsigned (e.g. `aarch64-unknown-linux-gnu`, most ARM/PowerPC Linux ABIs) the port diverges from a C build on that same target. Same accepted-divergence class as the f64→i64 boundary row: the port is pinned to the oracle targets. Adding new `*(… as *const i8)` sites requires a C `char` dereference to justify it. |
| `--x` / `x++` in expressions, `a = b = c` | decompose into statements preserving evaluation order |

### Byte order and unaligned access

`ufbxi_read_u16/u32/u64/f32/f64` (ufbx.c:791-830) → `ptr::read_unaligned` +
`from_le_bytes`. The `ufbxi_unaligned_*` / `ufbxi_aliasing_u32` typedef
apparatus (763-790) has no Rust analogue and collapses away — do NOT reproduce
the three-way cfg fork, and NEVER use `ptr::read` (aligned) on parse-buffer
pointers. The big-endian path (`ufbxi_swap_endian*`, ufbx.c:8603-8664) is
reachable on BE targets and test-exercised — port it. `ufbxi_swap`'s scratch
union (1305-1311) is an alignment device → `#[repr(C, align(8))] struct { data: [u8; 256] }`.

### Floats (hash-oracle-critical)

- Same operation, same order, same width. No `mul_add` (FMA), no re-association,
  no strength reduction. C oracle is built `-ffp-contract=off`.
- NaN: `!(a < b)` ≠ `a >= b`. Port the exact C expression.
- **The math shim list is exactly ufbx.c:257-276**: sqrt, sin, cos, tan, asin,
  acos, atan, atan2, pow, fmin, fmax, fabs, copysign, nextafter, **rint**,
  floor, ceil, isnan. Route ALL of them through the port of `extra/ufbx_math.c`
  (bit-exact across platforms) — never platform libm. **`ufbx_rint` ≠
  `f64::round`** (rint = half-to-even; round = half-away-from-zero); rint is on
  the keyframe-time quantization path (ufbx.c:26091-26092) — straight into the
  hash oracle.
- **The strtod runtime probe (ufbx.c:1800-1811) is `volatile`-load-bearing**:
  `ufbxi_parse_double_init_flags` reads a `static volatile double` to detect
  x87 excess precision and selects between two strtod paths, gated on
  `UFBX_FLT_EVAL_METHOD` (derived ufbx.c:358-368). Port the read as
  `ptr::read_volatile` (a plain static read const-folds and silently pins one
  path). Rust targets have no x87 excess precision, but the probe must return
  the same flag value the C build would on the same target.
- `(float)double` casts and `Real` width follow the C source text exactly.
- C ternaries on floats keep operand evaluation order.

### Printf and variadics

ufbx.c ships its own printf (banner `// -- Printf`, ufbx.c:3285-3387) with a
restricted format subset; `ufbxi_vprint` calls `ufbxi_unreachable("Bad printf
format")` on anything else. **Port `ufbxi_vprint`/`ufbxi_vsnprintf` byte-for-
byte**; variadic entry points (`ufbxi_snprintf` 3375, `ufbxi_panicf_imp` 3384,
`ufbxi_fmt_err_info` 3510, `ufbxi_warnf_imp` 4874 via the `ufbxi_warnf*`
macros) become `&[PrintArg]` slices built by `macro_rules!` wrappers at call
sites. A `%s` argument is `PrintArg::Str(&[u8])`: the scan stops at the first
NUL, the `%.*s` precision, or the end of the slice (which reads as the
terminator); a raw C string enters through the unsafe `PrintArg::c_str`. **Never substitute `format!`/`write!`** — truncation semantics and the
returned length feed `ufbx_error.info_length` (3516, 4854) and geometry-cache
frame filenames (`"Frame%uTick%u.%s"`, ufbx.c:24608-24610 — divergence changes
which external files are opened).

### Callbacks (public function pointers)

Internal function-pointer typedefs are just `ufbxi_less_fn` (ufbx.c:1231) and
`ufbxi_mat_transform_fn` (19374) → `extern "C" fn` pointers (C passes function
designators like `&ufbxi_uv_set_less` — fn pointers, never closures).
The public callback structs (`ufbx_open_file_cb`, `ufbx_close_memory_cb`,
`ufbx_progress_cb`, allocator callbacks, the 4-function thread pool) are
`{ fn, user }` pairs invoked from deep inside the port:
- They are `extern "C"`; unwinding from user code aborts (Rust ≥1.81 semantics)
  — matches the C contract (no unwinding expected).
- `ufbx_progress_cb` is invoked mid-parse; its return drives
  `ufbxi_check_msg(result != UFBX_PROGRESS_CANCEL, "Cancelled")` (ufbx.c:6687)
  — cancellation ordering is fuzz-table-observable.

### Sorting & searching (two implementations, NOT interchangeable)

- **The sorts do not allocate.** Scratch is caller-supplied: every call site
  pre-grows `uc->tmp_arr` via `ufbxi_grow_array` immediately before sorting
  (e.g. 11880/11881, 12978/12979, 18586/18587). The allocation-parity invariant
  is that PAIRED grow call — omit or merge it and the fuzz sweep drifts.
- **`ufbxi_stable_sort` (fn, ufbx.c:1233) and `ufbxi_macro_stable_sort`
  (macro, 1142) are different algorithms**: the fn's insertion pass has an
  early-out (`if (!less_fn(...)) continue;`, 1245-1248) the macro lacks; merge
  tails differ (bulk memcpy 1281-1285 vs element loops 1180-1181). Different
  comparator call counts. Port BOTH, separately; do not unify. Never substitute
  `slice::sort_by` for either.
- `ufbxi_clamp_linear_threshold` (995-997) is **2 under `UFBX_REGRESSION`**,
  identity otherwise — the 32/16/8 literals at call sites are overridden in
  regression builds.
- `ufbxi_macro_lower_bound_eq` (1188) **does not write the result on miss**
  (callers pre-initialize, e.g. `index = SIZE_MAX;` 13362); `upper_bound_eq`
  (1206) always writes. Keep the out-param shape; do NOT return `Option`.
- **Sorts, comparators and probes are typed and safe.** `macro_stable_sort`,
  `stable_sort` and `unstable_sort` (native/platform.rs) take a `Run<T>` and hand
  the comparator `&View<T, Const>` slots. The scratch argument is C's untyped
  `uc->tmp_arr` (`uc.tmp_arr_run()`); its size and alignment are checked before
  it is used as `T`s. `View<List<T>, M>::lower_bound_eq` / `upper_bound_eq`
  (prelude) do the same for search probes. A comparator takes `&View<T, M>`
  (`cmp_node_less`, `cmp_anim_prop_less`, `prop_less`, …), and what C passes
  through `void *user` is captured by a closure. A C-string key is one `&[u8]`,
  compared with `c_strcmp`.

### Unions and flexible array members

Internal unions are **untagged overlays discriminated by a sibling field —
never convert to a Rust `enum`** (changes layout and the legality of
cross-member reads). An overlay whose arms are all pointers, or all plain
64-bit values, is a newtype over the pointer or the bits, with one accessor per
arm:

| ufbx.c | Construct | Rust mapping |
|---|---|---|
| 975-976 | `ufbxi_bit_cast` | `f64::to_bits`/`from_bits` (C++ branch already memcpy-based — that's the semantic) |
| 1305-1311 | `ufbxi_swap` scratch union | `#[repr(C, align(8))]` byte array (alignment device) |
| 2012-2020 | deflate `ufbxi_trees`: named struct overlaid with `trees[2]` — both members read | real overlay: `[HuffTree; 2]` + accessors for index 0/1 |
| 3838-3841 | `ufbxi_buf_chunk` `{ magic; align_0 }` | aligned `usize` field |
| 6186-6189 | `ufbxi_value` `{ {f; i}; s }` — untagged, tag = `value_type_mask` in parent; **f and i are BOTH read** (see "False positive" comments 10467/10495/10542) | `#[repr(C)] union` |
| 6209-6212 | `ufbxi_node` `{ array; vals }` | `NodeContent(*mut c_void)` |
| 6254-6258 | `ufbxi_ascii_token` `{ f64; i64; name_len }` | `AsciiTokenValue(u64)` bits |
| 16531-16534 | `ufbxi_strblob` `{ str; blob }` — written as one, read as the other | `#[repr(C)] union`, layout-pinned |

Flexible array member: `char data[];` (`ufbxi_buf_chunk`, 3848) → header-only
struct + pointer arithmetic; `size_of` must equal C's header size.

### Raw pointers from places (`&raw`, not `&mut`)

C's `&x` on a field or local is a plain address-of with no aliasing claim. The
Rust transcription **must be `&raw mut place` / `&raw const place`**, never
`&mut place as *mut _` (or the implicit coercion at a call site):

| C | Wrong | Right |
|---|---|---|
| `f(&uc->ator_tmp)` | `f(&mut (*uc).ator_tmp)` | `f(&raw mut (*uc).ator_tmp)` |
| `p = &a->src` then `p[i]` | `(&(*a).src as *const _).add(i)` | derive from `a`, keep the whole-object provenance |

Two reasons, both real rather than pedantic:

- A `&mut` retag invalidates every other pointer to the same place — including
  one C stored earlier and still uses. `ufbxi_obj_init` (ufbx.c: the ~10
  `&uc->ator_tmp` stores) is exactly this shape.
- `&mut` lowers to LLVM `noalias`, so the miscompile risk is optimizer-only:
  it will not show up in a debug oracle run.

Narrowing provenance is the same class: a raw pointer derived from a *field*
may only address that field, so C's `(&a->src)[index]` idiom must be derived
from `a`. Reviewers: Miri under Stacked/Tree Borrows is the detector; the
`tests/miri.rs` harness is the gate.

**Across threads the whole-struct reference is the bug even without a
narrowing.** `let p = &*pool;` inside `ufbxi_thread_pool_execute` (a pool
thread) retags every byte of `ufbxi_thread_pool` while the loader thread writes
`pool->groups[g].max_index` — a data race under Rust's model although the two
sides never touch the same field, and although C is fine. A struct that
another thread accesses concurrently is read and written **field by field
through the raw pointer** (`(*pool).tasks`, `(*pool).num_tasks`), exactly the
fields C touches, on both threads. Miri's data-race detector over the
`threaded_load_*` tests is the gate for this.

### Branch hints

`ufbxi_likely`/`ufbxi_unlikely` (C: `__builtin_expect`, degrading to identity
without compiler support) → `pub(crate) fn likely/unlikely(b: bool) -> bool`
in `native::platform`: `core::hint::likely/unlikely` under
`#[cfg(feature = "nightly")]` (crate root gains
`#![cfg_attr(feature = "nightly", feature(likely_unlikely))]`), identity
otherwise — the same degradation the C performs. Keep hints at exactly the
call sites C has them (diff parity); they are optimizer-only and cannot affect
oracle output.

### Macros & feature gates

- Expression macros → `#[inline(always)] fn` when typed; else `macro_rules!`.
- Token-pasting generics (`UFBX_LIST_TYPE`, sort macros) → generics or
  `macro_rules!` mirroring actual instantiations.
- **Feature polarity: C is opt-OUT (`UFBX_NO_X`, all on by default; `UFBX_MINIMAL`
  + `UFBX_ENABLE_X` opt-in escape, ufbx.c:75-172). Cargo features are additive →
  the parity lives in `default = [...]` listing all 9 features ON**, gated with
  `#[cfg(feature = "x")]`. `error-stack` is OFF by default (C: only under
  `UFBX_DEV`, ufbx.c:104-108). `xml` and `kd` are DERIVED (177-185:
  xml ⇐ geometry-cache, kd ⇐ triangulation), not independently selectable.
  Disabled features still export their entry points returning
  `UFBX_ERROR_FEATURE_DISABLED` (as C does).
- **`regression` is a PARAMETER change, not just extra asserts**:
  `ufbxi_clamp_linear_threshold` → 2 (995-997); `UFBXI_FACE_GROUP_HASH_BITS` → 2
  (1009-1011); `UFBXI_MIN_THREADED_DEFLATE_BYTES`/`_ASCII_VALUES` → 2
  (1014-1020, also under `UFBX_EXTENSIVE_THREADING`); `ufbxi_zero_size_buffer`
  4096 vs 64 (3620-3624); `ufbxi_to_size` asserting (1129-1136);
  `UFBXI_IS_REGRESSION` runtime-visible (1027). Hardcoding release constants
  silently defeats the regression test group.

### Copy vs non-Copy internal structs

C copies any struct with `=`; Rust makes `Copy` an opt-in, and we use that as
a design signal. The criterion is OWNERSHIP, not size:

- **Derive `Clone, Copy`** when the struct is pure data — every field is a
  scalar, a raw pointer used as a borrow (points at state owned elsewhere), or
  a nested Copy struct. Examples: `BufChunk` (header describing storage, freed
  via its allocator, never by-value), `BufState`, `Prop`, `Connection`.
- **Derive NEITHER** when the struct (transitively) OWNS heap state that some
  teardown path frees — an implicit by-value copy would alias ownership and
  set up a double-free. Examples: `Buf` (owns its chunk lists, freed by
  `buf_free`/`free_all_chunks`), `Map` (owns `items`/`entries`, freed by
  `map_free`), and everything embedding them (`Warnings`, `StringPool`,
  `XmlDocument`). Mark the struct with a `// NOT Copy/Clone:` comment naming
  the owned state.

Where C genuinely copies an owning struct by value, the port makes the move
explicit instead of replicating `=`:

- **Ownership transfer** (result buf → `Refcount`, uc ↔ cc shuttling): a
  `take_*()` view method backed by `ptr::read`, documented as moving out; the
  source field keeps stale bits (no `Drop` impls on these types) and must be
  overwritten or left untouched.
- **Stack copy before freeing self-referential storage** (`free_xml`,
  `release_ref`): inline `ptr::read` with a comment.

`.clone()` never appears for these types: C has no deep-copy of owning
structs, so a `Clone` impl would have nothing legitimate to implement — every
duplication is either a borrow (take a view/pointer) or a move (`ptr::read`).

This is invisible to the public API, so it is NOT a COMPAT.md entry; public
`Copy` ADDITIONS relative to ufbx-rust (e.g. `Prop`, `Connection`) are COMPAT
§1 rows.

## Unsafe reduction / isolation strategy

The port lands C-shaped (raw pointers, `unsafe fn` everywhere) and then
converges toward safe Rust WITHOUT changing behavior (ground rules 1-2 still
bind). The goal is not a zero unsafe count — it is that every residual
`unsafe` sits in a REGULAR, ISOLATED, EASY-TO-AUDIT spot:

- **Consolidate same-shaped unsafe ops into one named home** — a view
  accessor, a typed helper (`MapView::insert`, `BufView` methods), a macro
  (`ufbxi_warnf!`). The safety argument is written ONCE, on the helper,
  against a documented contract; call sites become safe expressions instead
  of each re-arguing the same obligation. Scattered ad-hoc `unsafe` blocks
  that repeat one pattern are consolidation candidates.
- **Views replace raw-pointer navigation with borrows.** `View<T, M>`
  (`native/view.rs`, mechanics in its rustdoc) is a `#[repr(transparent)]`
  reinterpret-in-place handle minted from an arena/context pointer.
  Navigation (`uc.string_pool_view().map_view()`) and field access run
  through `&View<T>` chains carrying real borrow provenance; the raw-pointer
  work lives inside the accessor impls, each op under a `SAFETY:` comment.
  Accessor conventions: `field_view()` for nested views, plain
  getters/`set_*` for leaf fields, `take_*` for ownership moves (see Copy vs
  non-Copy), `*_mut_ptr` for addr-of parity sites.
- **`UnsafeCell` is the aliasing model.** C threads one context pointer
  everywhere and mutates through it; the Rust translation is interior
  mutability — many shared `&View<T>` handles coexist and write through
  `UnsafeCell`, instead of inventing `&mut` exclusivity claims the C aliasing
  structure would falsify under Stacked/Tree Borrows.
- **The `M: Mode` generic divides write from read provenance.** `Mut` stores
  `UnsafeCell<MaybeUninit<T>>`: mintable only from write-capable
  (context/arena-owned) pointers; setters and `get()` live here. `Const`
  stores plain `MaybeUninit<T>`: mintable from ANY readable pointer —
  including one derived from a public caller's `&T` — but is a frozen tag
  that must not be held across a write through a parent pointer. Read
  accessors are written once over `M: Mode` and serve both; a chain rooted
  `Const` stays `Const`. Provenance roots are the contexts; public-boundary
  roots marked do-not-anchor stay raw.
- **`Run<'a, T, M>` carries contiguous `(data, count)` pairs.** One unsafe
  `Run::from_raw_parts()` at the allocation/list boundary vouches for the
  entire stable run; `len()`, bounds-checked `at()`, `subrun()`, and `iter()`
  then carry its lifetime and mode without repeating pointer-arithmetic
  obligations. `Run::from_list()` safely derives the carrier from a viewed
  `List<T>` whose field invariant already establishes the run; raw allocation
  results retain the explicit constructor vouch. `Mut` runs expose the base
  for in-place C sort helpers. A null base is valid only for the safe
  zero-length `Run::empty()` form. Do not use a run for skip-flagged buffers,
  linked allocations, or flexible-array payloads whose provenance exceeds the
  header allocation; those retain their allocator-specific carriers
  (`ChunkRef`, walkers, or raw contractual APIs).
- **Fn boundaries take borrows, not raw pointers**: `Option<&WarningsView>`
  over nullable `*mut`, `&K` keys, `FailStr` over `*const u8` fmt. A fn stays
  an honest `unsafe fn` when a raw-pointer PARAM is genuinely dereferenced
  under a contract the type can't carry (map key pointees, a C
  `void *` list header) —
  safety theater (safe signature, unchecked deref inside) is worse than a
  declared obligation.
- **C-shaped operations have safe spellings; reach for these first**:
  - `T x = { 0 };` / `memset(&x, 0, sizeof(x))` → `zeroed()`
    (`native/zeroed.rs`). A new struct opts in with `zeroable_struct!`, which
    checks every field at compile time.
  - `memset(ptr, 0, sizeof(*ptr))` → `view.set_zero()`, and a C struct
    assignment through a pointer → `view.copied()`.
  - `(ufbx_some_enum)value` → `enum_from_raw::<SomeEnum>(value)`. List a new
    enum's variants with `raw_enum!`, which checks them at compile time.
  - `ufbxi_push_element(uc, info, T, E)` → `push_element::<T>(uc, info)`, and
    `(T*)element` after a type test → `Ref::downcast::<T>()`. `ElementKind`
    (`native/element.rs`) ties each struct to its enum value.
  - `list.count = n; list.data = ufbxi_push_zero/push_copy(...); check(list.data)`
    → `check(list_view.push_zero(buf, n))` / `push_copy` / `push_dup`.
  - `ufbxi_grow_array(ator, &ctx->arr, &ctx->cap, n)` → `ctx.arr().grow(ator, n)`.
    The pointer/capacity pair is one `GrowArray<T>` field, and `free(ator)`
    releases it. Its `run()` covers the CAPACITY: take a `subrun` of the used
    length before reading, since the rest is uninitialized.
  - `T *p = ufbxi_push(buf, T, n); check(p)` → `buf.push_run::<T>(n)`
    (`push_zero_run`, `push_pop_run`; `push_one`/`push_zero_one` for `n == 1`),
    which returns `None` on failure and otherwise a bounded `Run` or a `&View`.
  - `ufbxi_stable_sort(sizeof(T), m, data, uc->tmp_arr, n, &less, NULL)` →
    `stable_sort(m, run, uc.tmp_arr_run(), less)`; likewise `unstable_sort` and
    `macro_stable_sort` (see "Sorting & searching").
  - A nested-struct accessor on a context view → `view_project_mut!`.
  - `ufbxi_for_ptr_list(T, p, list)` → `for x in list_view.iter()`, and
    `ufbxi_for_list(T, x, list)` → `for x in Run::from_list(list_view).iter()`.
    `list.data[i]` of a pointer list is `ref_at(i)` / `set_ref_at(i, r)`;
    `list.count = n` for a smaller `n` is `truncate(n)`.
  - `&prop->value_vec3`, `prop->value_real`, `m->cols[i]`, `v.v[i]` →
    `value_vec4_view().xyz_view()`, `.x()`/`.set_x()`, `m.col(i)`, `v.reals()`
    (`native/components.rs`).
  - `ufbxi_map_grow/find/insert(&uc->some_map, T, hash, &key)` → the context's
    typed map, e.g. `uc.fbx_id_map().find(hash, &key)`. It returns a `MapSlot`
    holding an index, since growing the map moves its items. A map field is a
    `TypedMap<T>`; `MapItem` ties `T` to its key type and comparator, and
    `init` installs that comparator.
  - `ufbxi_pop(buf, T, n, dst)` → `buf.pop_run(run)` or `pop_one::<T>()`, and
    `pop_discard::<T>(n)` for a null `dst`; the buffer asserts its depth.
  - `ufbxi_push_pop(dst, src, T, n)` → `dst.push_pop_run::<T>(src, n)`, or
    `list_view.push_pop(..)` when the result goes straight into a list.
    `ufbxi_push_peek` → `push_peek_run`, `ufbxi_push_copy` → `push_copy_run`,
    `ufbxi_push_fast` → `push_fast_one` / `push_fast_run`.
  - `list.data = p; list.count = n;` → `list_view.set_run(run)`, or
    `set_sub_list(list, begin, n)` for a slice of another list (C's
    `list.data + begin`). `RefListView` has the same two for pointer lists.
  - `ufbxi_push_string_place_str(pool, &str)` for a fresh string →
    `push_string_run(pool, run, raw)`; `ufbxi_push_string(..)` →
    `push_string(pool, bytes, raw)`.
  - `T *arr = array->data` for a parsed value array → `arr.run::<T>()`, which
    asserts the array's element type; `run_mut` while it is being parsed.
  - `ufbxi_push_element_extra(uc, id, T)` / `ufbxi_get_element_extra` →
    `push_element_extra` / `element_extra`, typed by `ElementExtra`.
  - `&mesh->element` → `view.header()`, and `(ufbx_element*)mesh` for a stored
    pointer → `mesh_ref.upcast()`.
  - `memcpy(dst, src, n * sizeof(T))` between bounded runs →
    `run.copy_from(src)`, or `copy_from_slice(src)` from a slice.
  - A record pushed and then filled field by field →
    `buf.push_one::<T>()` followed by `write_value(T { .. })`.
  - A `ufbxi_*_imp` struct → `imp_header!`, which checks the header layout and
    provides what `ufbxi_get_imp` and `finish_imp` need.
- **Never assign through a getter.** `view.list().count = n` compiles and
  writes to a temporary copy. Use the setter or the `_view()` projection.
- **Public entry points take checked arguments; `capi.rs` mints them.** The
  function named after the C one takes `Option<&View<T, Const>>` for a nullable
  pointer, `Run` for pointer + count, `&CStr` or `&[u8]` for strings and
  `Option<&View<RawFooOpts, Const>>` for options. The C shim turns raw arguments
  into those with `opt_view` / `opt_run` inside the `unsafe` block it needs
  anyway. The safe wrappers in `generated.rs` convert from references; which
  conversion each argument needs is listed in `native_arg_kinds` in
  `bindgen/generate_rust.py`. An entry stays `unsafe fn` where the pointer has a
  contract a view does not carry: `free`/`retain`, a mesh or scene that must be
  this library's own allocation, stdio handles, open-file contexts.
- **What the safe helpers trust.** These invariants are not checked, so new code
  must keep them. They are the C code's own rules:
  - *Written before read.* `push_run` returns uninitialized slots, as
    `ufbxi_push` does. Every slot is written before anything reads it, and before
    the run is published as a list, a window or a string. Valgrind and Miri are
    how a violation is found. Pass scratch that a callee only partly fills
    zeroed (`compute_topology` zero-fills its output for this reason).
  - *Arena lifetime.* A list, window or string points into a buffer that outlives
    its reader. `buf_free` and popping invalidate what pointed there; nothing in
    the types says so.
  - *Options and callbacks.* A viewed `Raw*Opts` or `RawStream` carries the
    caller's word that its strings and lists are readable for the call and that
    each callback matches its `user`. The public `*_raw` functions are
    `unsafe fn` for exactly this.
  - *Chunk links.* `ChunkRef` trusts the `prev`/`next` links its buffer wrote.
  - *Only `'static` strings* are interned without a copy.
- **Safe forms differ from C only where C is undefined.** A bad index, a missing
  value buffer or a null pointer C would dereference panics instead (baking a
  scene without `anim`, `add_blend_shape_vertex_offsets` on a null shape). Some
  teardown is also idempotent here: `free_ator` takes the callbacks out, so a
  second call does nothing.
- **Unsafe scope shrinks progressively**: function-wide `unsafe` gives way to
  per-cluster blocks, then per-operation blocks — and an `unsafe fn` whose
  obligations have all been discharged (params became borrows, body ops became
  helper calls) is flipped to a safe fn, propagating outward to its callers.
  `unused_unsafe` after such a flip marks wraps to delete, not to keep.
- **What remains unsafe is narrow and annotated**: minimal-scope blocks, one
  invariant per `SAFETY:` comment, stating WHICH contract discharges it (view
  write-provenance, arena-run vouch, C-callback contract), not "this is fine".

## Semantic-traps checklist (reviewers: check EVERY item against the diff)

1. **Assert side effects / gating**: three assert families with distinct cfg
   gates (see Asserts). New upstream asserts: verify side-effect-free.
2. **Wrapping**: any bare `+ - * <<` on values that can overflow → `wrapping_*`.
   Worked examples in the integer table (3626, 1827, 4717-4726, 7366-7371).
3. **Silent truncation vs panic**: C casts truncate (`as` matches); slice
   indexing panics where C pointer arithmetic reads — port pointer-style where
   C's bounds logic tolerates over-read-then-check.
4. **Bounds checks changing behavior**: an added panic path where C continued
   with garbage (then failed gracefully) changes fuzz-observable error ordering.
5. **Evaluation order**: decompose `x++`-in-expression carefully; ternary/
   short-circuit order is specified in C and must be preserved. Conditions in
   check macros evaluate exactly once.
6. **NaN comparisons**: port `!(a < b)` verbatim.
7. **Float contraction/reassociation**: none. No `mul_add`. `ufbx_rint` ≠
   `round`. All libm via the ufbx_math port.
8. **Integer promotion**: C computes `u8`/`u16` arithmetic in `int`. Real
   example: `(uint32_t)(c + (10 - 'a'))` (ufbx.c:1839) is `c - 87` computed in
   `int` — port as `(c as i32 + (10 - b'a' as i32)) as u32`, NOT `u8` math.
   Counter-example: byte-assembly reads (798-822) write promotions explicitly
   and port mechanically.
9. **`%` sign**: C and Rust agree (truncated); still verify negative operands.
10. **Uninitialized memory**: C partial-init sites are marked `// ufbxi_uninit`
    upstream (86 sites) — preserve the marker verbatim in the Rust port
    (grep-parity across trees); use `MaybeUninit`/zero-fill only where C
    provably never reads uninit.
11. **Non-UTF8**: internal strings are byte slices; `str::from_utf8` only at
    the safe-API boundary.
12. **Allocation-count parity**: no extra/removed/merged allocations. `Vec` is
    banned in ported paths; all memory via `ufbxi_allocator`. Includes the
    paired `ufbxi_grow_array`-before-sort calls.
13. **Error-string parity**: `$`-descriptions, stringified conditions, AND the
    `ufbxi_fix_error_type` default descriptions — byte-identical. Where Rust
    `stringify!` of the ported condition differs from C's `#cond` bytes
    (`ator->x` vs `(*ator).x`, `SIZE_MAX` vs `usize::MAX`, `ptr` vs
    `!ptr.is_null()`), pass the verbatim C condition text as the check macro's
    optional trailing string literal (arms on `ufbxi_cond_str!` /
    `ufbxi_error_msg_cond!` and the check macros in `native/error.rs`).
14. **Statics**: const tables → `static`; the mutable panic handler → atomic
    with C's synchronization assumptions; **`volatile` reads (strtod probe) →
    `ptr::read_volatile`**.
15. **Struct copy semantics**: C assignment is memcpy; derive `Clone, Copy` on
    internal `#[repr(C)]` structs so `=` stays memcpy-like — EXCEPT structs
    that own heap state (see "Copy vs non-Copy internal structs").
16. **Non-returning error macro**: `ufbxi_report_err_msg` records and CONTINUES
    — never translate to an early return.
17. **Union discipline**: overlays stay unions (see table); both-member reads
    are intentional (`// False positive` comments).
18. **Address-of parity**: every C `&expr` that becomes a raw pointer uses
    `&raw mut`/`&raw const`, and pointers that walk past a field are derived
    from the enclosing object (see Raw pointers from places).

## Review pipeline

Per unit: implementer (Fable 5) → 2 independent diff-only reviewers with this
file + the C source (Opus 5 default; Fable 5 for allocator/buf, strtod/bigint +
the volatile probe, DEFLATE + `ufbxi_wrap_shr64`, the sort pair, threaded ASCII,
refcount/ownership, and the check-macro definitions themselves) → fixer applies
feedback → commit.

- **Review units ≤ ~400 C lines**, split at banner boundaries.
- Diffs must carry `// ufbx.c:NNNN-MMMM` anchors (ground rule 5) so reviewers
  can locate the C side without searching.
- Reviewer disagreement → third reviewer reads both findings and the C source;
  the fixer never merges conflicting guidance on its own.
- Reviewers answer per checklist item: "does the diff violate this?"

## Validation ladder (per milestone)

1. `cargo test` unit tests (ported from `test/unit_tests.c` where white-box).
1.5. **Differential leaf fuzzing**: for context-free leaf functions (parse_uint,
   string hashes, align helpers, both stable sorts, huffman builders), link the
   C original alongside the Rust port and fuzz for bit-identical outputs
   (model: `misc/fuzz_deflate_roundtrip.c`, `misc/fuzz_strtod_parse_persist.c`).
2. Linker work-queue shrink: `clang test/runner.c rust/.../libufbx.a` —
   undefined-symbol count must only decrease (a stub also shrinks it; rung 1.5
   is what makes shrinkage meaningful).
3. Once linking: `python3 misc/run_tests.py tests --rust-lib <lib>` group-by-group.
4. `hash_scene --check build/hashes.txt` (byte-exact C oracle).
5. Repeat 3-4 under `--features regression` and `--features dev` — matching
   run_tests.py's `-DUFBX_REGRESSION=1` / `-DUFBX_DEV` build groups (regression
   changes algorithm constants; a green default run proves nothing about it).
