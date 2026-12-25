//! Port of the `// -- Threading` banner section (ufbx.c:5967-6160), complete:
//! the type definitions (ufbx.c:5969-6008) — required by `ufbxi_context`
//! (`native::parse`), which embeds `ufbxi_thread_pool` by value — plus the
//! whole task ring: `ufbxi_thread_pool_execute`, the wait/flush helpers used
//! by `ufbxi_read_objects_threaded` (`native::read`, ufbx.c:15212), `_init`,
//! `_free`, `_create_task` and `_run_task`. The public
//! `ufbx_thread_pool_run_task` entry point delegating to
//! `ufbxi_thread_pool_execute` lives in `native::api` with its `capi.rs` shim.
// A full `c-abi` + `dev` build requires every ported item to be reachable;
// reduced feature sets legitimately leave gated helpers unused.
#![cfg_attr(not(all(feature = "c-abi", feature = "dev")), allow(dead_code))]
use core::ffi::c_void;
use core::mem::MaybeUninit;

use crate::generated::{Error, RawThreadOpts, RawThreadPool, ThreadPoolInfo};
use crate::native::allocator::{alloc, free, Allocator, AllocatorView};
use crate::native::error::{strlen, ufbxi_check_err, ufbxi_fail_err, ErrorView, Fail, EMPTY_CHAR};
use crate::native::platform::{min_sz, ufbx_assert, ufbxi_ignore};
use crate::native::view::{view_raw_mut, view_read, view_write, View};
use crate::prelude::{ScalarView, ThreadPoolContext};

// ufbx.h:170 `#define UFBX_THREAD_GROUP_COUNT 4`
pub(crate) const THREAD_GROUP_COUNT: usize = 4;

// ufbx.c:5969-5970 (forward typedefs collapse into the struct definitions)

// ufbx.c:5972 `typedef bool ufbxi_task_fn(ufbxi_task *task);`
// Internal fn-pointer typedef (PORTING.md "Callbacks"): C passes function
// designators — plain `extern "C"` fn pointers, never closures.
pub(crate) type TaskFn = unsafe extern "C" fn(task: *mut Task) -> bool;

// ufbx.c:5974-5977 `ufbxi_task`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Task {
    pub data: *mut c_void,
    pub error: *const u8,
}

// ufbx.c:5979-5982 `ufbxi_task_imp`
// C-parity: `fn` is a plain function pointer in C; `Option` only so the
// zero-initialized pool (C callers memset the containing context) is
// representable.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct TaskImp {
    pub task: Task,
    pub fn_: Option<TaskFn>,
}

// ufbx.c:5984-5987 `ufbxi_task_group`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct TaskGroup {
    pub max_index: u32,
    pub wait_index: u32,
}

// ufbx.c:5989-6008 `ufbxi_thread_pool`
#[repr(C)]
pub(crate) struct ThreadPool {
    pub opts: RawThreadOpts,
    pub ator: *mut Allocator,
    pub error: *mut Error,
    pub user_ptr: *mut c_void,

    pub enabled: bool,
    pub failed: bool,
    pub error_desc: *const u8,

    pub start_index: u32,
    pub execute_index: u32,
    pub wait_index: u32,

    pub groups: [TaskGroup; THREAD_GROUP_COUNT],
    pub group: u32,

    pub num_tasks: u32,
    pub tasks: *mut TaskImp,
}

pub(crate) type ThreadPoolView = View<ThreadPool>;

// Pool threads run `thread_pool_execute` on the same `ThreadPool` the loader
// thread keeps updating. Every accessor touches one field, so neither side ever
// reads or writes a field the other one owns.
impl ThreadPoolView {
    #[inline(always)]
    pub(crate) fn ator(&self) -> *mut Allocator {
        view_read!(self, ator)
    }
    #[inline(always)]
    fn set_ator(&self, ator: *mut Allocator) {
        view_write!(self, ator, ator)
    }
    #[inline(always)]
    pub(crate) fn error(&self) -> *mut Error {
        view_read!(self, error)
    }
    #[inline(always)]
    fn set_error(&self, error: *mut Error) {
        view_write!(self, error, error)
    }
    #[inline(always)]
    pub(crate) fn enabled(&self) -> bool {
        view_read!(self, enabled)
    }
    #[inline(always)]
    fn set_enabled(&self, enabled: bool) {
        view_write!(self, enabled, enabled)
    }
    #[inline(always)]
    pub(crate) fn failed(&self) -> bool {
        view_read!(self, failed)
    }
    #[inline(always)]
    fn set_failed(&self, failed: bool) {
        view_write!(self, failed, failed)
    }
    #[inline(always)]
    pub(crate) fn error_desc(&self) -> *const u8 {
        view_read!(self, error_desc)
    }
    #[inline(always)]
    fn set_error_desc(&self, error_desc: *const u8) {
        view_write!(self, error_desc, error_desc)
    }
    #[inline(always)]
    pub(crate) fn start_index(&self) -> u32 {
        view_read!(self, start_index)
    }
    #[inline(always)]
    fn set_start_index(&self, start_index: u32) {
        view_write!(self, start_index, start_index)
    }
    #[inline(always)]
    pub(crate) fn execute_index(&self) -> u32 {
        view_read!(self, execute_index)
    }
    #[inline(always)]
    fn set_execute_index(&self, execute_index: u32) {
        view_write!(self, execute_index, execute_index)
    }
    #[inline(always)]
    pub(crate) fn wait_index(&self) -> u32 {
        view_read!(self, wait_index)
    }
    #[inline(always)]
    fn set_wait_index(&self, wait_index: u32) {
        view_write!(self, wait_index, wait_index)
    }
    #[inline(always)]
    pub(crate) fn group(&self) -> u32 {
        view_read!(self, group)
    }
    #[inline(always)]
    fn set_group(&self, group: u32) {
        view_write!(self, group, group)
    }
    #[inline(always)]
    pub(crate) fn num_tasks(&self) -> u32 {
        view_read!(self, num_tasks)
    }
    #[inline(always)]
    fn set_num_tasks(&self, num_tasks: u32) {
        view_write!(self, num_tasks, num_tasks)
    }
    #[inline(always)]
    pub(crate) fn tasks(&self) -> *mut TaskImp {
        view_read!(self, tasks)
    }
    #[inline(always)]
    fn set_tasks(&self, tasks: *mut TaskImp) {
        view_write!(self, tasks, tasks)
    }
    #[inline(always)]
    fn set_opts(&self, opts: RawThreadOpts) {
        view_write!(self, opts, opts)
    }
    /// C: `pool->opts.pool`, the callback table.
    #[inline(always)]
    fn callbacks(&self) -> RawThreadPool {
        // SAFETY: a field of the live viewed pool, copied bitwise like C; it
        // holds only fn pointers and an opaque user pointer.
        unsafe { core::ptr::read(&raw const (*self.get()).opts.pool) }
    }
    /// C: `&pool->groups[ix]`
    #[inline(always)]
    fn group_at(&self, ix: u32) -> &ScalarView<TaskGroup> {
        // SAFETY: the array index is bounds-checked, and the group is a field of
        // the live viewed pool.
        unsafe { &*(&raw mut (*self.get()).groups[ix as usize] as *mut ScalarView<TaskGroup>) }
    }
    /// C: `&pool->tasks[index % pool->num_tasks]`
    #[inline(always)]
    fn task_imp(&self, index: u32) -> &View<TaskImp> {
        let tasks = self.tasks();
        assert!(!tasks.is_null());
        // SAFETY: a non-null `tasks` is the `num_tasks`-long ring allocated by
        // `thread_pool_init`, which lives as long as the pool, and the index is
        // reduced modulo that length.
        unsafe { View::<TaskImp>::from_ptr(tasks.add((index % self.num_tasks()) as usize)) }
    }
    /// The pool handle passed to the user callbacks.
    #[inline(always)]
    fn context(&self) -> ThreadPoolContext {
        self.get() as ThreadPoolContext
    }
}

impl View<TaskImp> {
    /// C: `&imp->task`
    #[inline(always)]
    fn task_mut_ptr(&self) -> *mut Task {
        view_raw_mut!(self, task)
    }
    #[inline(always)]
    fn task_error(&self) -> *const u8 {
        // SAFETY: a field of the live viewed ring entry.
        unsafe { (*self.get()).task.error }
    }
    #[inline(always)]
    fn set_task_error(&self, error: *const u8) {
        // SAFETY: a field of the live viewed ring entry.
        unsafe { (*self.get()).task.error = error };
    }
    #[inline(always)]
    fn fn_(&self) -> Option<TaskFn> {
        view_read!(self, fn_)
    }
    #[inline(always)]
    fn set_fn(&self, fn_: Option<TaskFn>) {
        view_write!(self, fn_, fn_)
    }
}

// ufbx.c:6010-6018 `ufbxi_thread_pool_execute`
// Stays `unsafe fn`: `index` must name a task published with
// `thread_pool_run_task` that no other thread is executing.
pub(crate) unsafe fn thread_pool_execute(pool: &ThreadPoolView, index: u32) {
    let imp = pool.task_imp(index);
    // SAFETY: a published task has its `fn_` set and `task.data` prepared for
    // it (`thread_pool_run_task` contract).
    if unsafe { (imp.fn_().unwrap())(imp.task_mut_ptr()) } {
        imp.set_task_error(core::ptr::null());
    } else if imp.task_error().is_null() {
        // C: `imp->task.error = "";`
        imp.set_task_error(EMPTY_CHAR.as_ptr());
    }
}

// ufbx.c:6020-6030 `ufbxi_thread_pool_update_finished`
#[inline(never)]
pub(crate) fn thread_pool_update_finished(pool: &ThreadPoolView, max_index: u32) {
    // The sole caller `thread_pool_wait_imp` gets here only once `wait_fn` has
    // returned for every index below `max_index`, so the executing threads'
    // writes to `task.error` happened before these reads.
    while pool.wait_index() < max_index {
        let task = pool.task_imp(pool.wait_index());
        if !pool.failed() && !task.task_error().is_null() {
            pool.set_failed(true);
            pool.set_error_desc(task.task_error());
        }
        pool.set_wait_index(pool.wait_index().wrapping_add(1));
    }
}

// ufbx.c:6032-6051 `ufbxi_thread_pool_wait_imp`
#[inline(never)]
pub(crate) fn thread_pool_wait_imp(
    pool: &ThreadPoolView,
    group: u32,
    can_fail: bool,
) -> Result<(), Fail> {
    let p_group = pool.group_at(group);
    let max_index: u32 = p_group.get().max_index;

    if p_group.get().wait_index < max_index {
        // SAFETY: C-callback contract: the user's `wait_fn` gets its own `user`
        // pointer and this pool's handle. An enabled pool always has a `wait_fn`.
        unsafe {
            (pool.callbacks().wait_fn.unwrap())(
                pool.callbacks().user,
                pool.context(),
                group,
                max_index,
            );
        }
        p_group.set(TaskGroup {
            wait_index: max_index,
            ..p_group.get()
        });
    }
    thread_pool_update_finished(pool, max_index);

    if pool.failed() && can_fail {
        // SAFETY: `error` is the slot `thread_pool_init` stored; the load
        // context that owns it outlives the pool.
        let error = unsafe { ErrorView::from_ptr(pool.error()) };
        if !pool.error_desc().is_null() {
            // SAFETY: `error_desc` is the NUL-terminated `'static` string a
            // failing task published.
            unsafe {
                (*error.get()).description.data = pool.error_desc();
                (*error.get()).description.length = strlen(pool.error_desc());
            }
        }
        ufbxi_fail_err!(error, "Task failed");
    }
    Ok(())
}

// ufbx.c:6053-6057 `ufbxi_thread_pool_wait_group`
#[inline(never)]
pub(crate) fn thread_pool_wait_group(pool: &ThreadPoolView) -> Result<(), Fail> {
    thread_pool_wait_imp(pool, pool.group(), true)?;
    Ok(())
}

// ufbx.c:6059-6066 `ufbxi_thread_pool_wait_all`
#[inline(never)]
pub(crate) fn thread_pool_wait_all(pool: &ThreadPoolView) -> Result<(), Fail> {
    let mut i: u32 = 0;
    while (i as usize) < THREAD_GROUP_COUNT {
        thread_pool_wait_imp(pool, pool.group(), true)?;
        pool.set_group((pool.group() + 1) % THREAD_GROUP_COUNT as u32);
        i += 1;
    }
    Ok(())
}

// ufbx.c:6068-6092 `ufbxi_thread_pool_init`
// Stays `unsafe fn`: the pool keeps `error` and `ator` as raw pointers, so both
// must outlive it, and the callbacks in `opts` must honor `ufbx_thread_pool`.
#[inline(never)]
pub(crate) unsafe fn thread_pool_init(
    pool: &ThreadPoolView,
    error: &ErrorView,
    ator: &AllocatorView,
    opts: &View<RawThreadOpts>,
) -> Result<(), Fail> {
    // C: `pool->opts = *opts;` — struct assignment is memcpy.
    // SAFETY: `opts` views a live, initialized `RawThreadOpts`: scalars and fn
    // pointers, so the bitwise copy duplicates no ownership.
    let opts: RawThreadOpts = unsafe { core::ptr::read(opts.get()) };
    if !(opts.pool.run_fn.is_some() && opts.pool.wait_fn.is_some()) {
        return Ok(());
    }
    pool.set_enabled(true);

    let mut num_tasks: u32 = min_sz(opts.num_tasks, i32::MAX as usize) as u32;
    if num_tasks == 0 {
        num_tasks = 2048;
    }

    pool.set_opts(opts);
    if pool.callbacks().init_fn.is_some() {
        let mut info = MaybeUninit::<ThreadPoolInfo>::uninit(); // ufbxi_uninit
        let info: *mut ThreadPoolInfo = info.as_mut_ptr();
        // SAFETY: `info` addresses the live local above. C: `ufbxi_uninit`
        // leaves the rest for the callback to fill.
        unsafe { (*info).max_concurrent_tasks = num_tasks };
        ufbxi_check_err!(
            error,
            // SAFETY: C-callback contract, with the live `info` just set up.
            unsafe {
                (pool.callbacks().init_fn.unwrap())(pool.callbacks().user, pool.context(), info)
            },
            "pool->opts.pool.init_fn(pool->opts.pool.user, (ufbx_thread_pool_context)pool, &info)"
        );
    }
    pool.set_ator(ator.get());
    pool.set_error(error.get());

    pool.set_num_tasks(num_tasks);
    pool.set_tasks(alloc::<TaskImp>(ator, num_tasks as usize));
    ufbxi_check_err!(error, !pool.tasks().is_null(), "pool->tasks");

    Ok(())
}

// ufbx.c:6094-6109 `ufbxi_thread_pool_free`
// Stays `unsafe fn`: the pool must not be used again after this.
#[inline(never)]
pub(crate) unsafe fn thread_pool_free(pool: &ThreadPoolView) {
    // `free_temp` also reaches this for a pool whose init bailed at the
    // `run_fn`/`wait_fn` check.
    if !pool.enabled() {
        return;
    }

    // Wait for all pending tasks
    let mut i: u32 = 0;
    while (i as usize) < THREAD_GROUP_COUNT {
        pool.set_group((pool.group() + 1) % THREAD_GROUP_COUNT as u32);
        ufbxi_ignore!(thread_pool_wait_imp(pool, pool.group(), false));
        i += 1;
    }

    if pool.callbacks().free_fn.is_some() {
        // SAFETY: C-callback contract.
        unsafe { (pool.callbacks().free_fn.unwrap())(pool.callbacks().user, pool.context()) };
    }

    // SAFETY: `ator` is null or the live allocator stored by
    // `thread_pool_init`, and on a completed init `tasks` is the
    // `num_tasks`-entry run it allocated from `ator`. If
    // init failed earlier `tasks` is null: with `num_tasks == 0` (`init_fn`
    // failure) `free_size` early-returns, and with
    // `num_tasks != 0` (task-run allocation failure) it stops at its non-null
    // assert — C-parity with ufbx.c:6108; no memory is accessed either way.
    unsafe {
        free::<TaskImp>(
            AllocatorView::from_ptr_opt(pool.ator()),
            pool.tasks(),
            pool.num_tasks() as usize,
        )
    };
}

// ufbx.c:6111-6114 `ufbxi_thread_pool_available_tasks`
#[inline(never)]
#[must_use]
pub(crate) fn thread_pool_available_tasks(pool: &ThreadPoolView) -> u32 {
    pool.num_tasks()
        .wrapping_sub(pool.start_index().wrapping_sub(pool.wait_index()))
}

// ufbx.c:6116-6129 `ufbxi_thread_pool_flush_group`
#[inline(never)]
pub(crate) fn thread_pool_flush_group(pool: &ThreadPoolView) {
    let group: u32 = pool.group();
    let start_index: u32 = pool.execute_index();
    let count: u32 = pool.start_index().wrapping_sub(start_index);
    if count > 0 {
        if pool.callbacks().run_fn.is_some() {
            // SAFETY: C-callback contract. Every task in the range was published
            // through `thread_pool_run_task`.
            unsafe {
                (pool.callbacks().run_fn.unwrap())(
                    pool.callbacks().user,
                    pool.context(),
                    group,
                    start_index,
                    count,
                );
            }
        }
        let p_group = pool.group_at(group);
        p_group.set(TaskGroup {
            max_index: start_index.wrapping_add(count),
            ..p_group.get()
        });
        pool.set_execute_index(start_index.wrapping_add(count));
    }
    pool.set_group((group + 1) % THREAD_GROUP_COUNT as u32);
}

// ufbx.c:6131-6152 `ufbxi_thread_pool_create_task`
#[inline(never)]
#[must_use]
pub(crate) fn thread_pool_create_task(pool: &ThreadPoolView, fn_: TaskFn) -> *mut Task {
    let index: u32 = pool.start_index();
    if index.wrapping_sub(pool.wait_index()) >= pool.num_tasks() {
        // C-parity: the C nests the same condition twice (ufbx.c:6134-6139) —
        // kept verbatim.
        if index.wrapping_sub(pool.wait_index()) >= pool.num_tasks() {
            // No space left
            return core::ptr::null_mut();
        }
    } else if index == i32::MAX as u32 {
        // TODO: Expand to 64 bits if possible?
        return core::ptr::null_mut();
    }

    let imp = pool.task_imp(index);
    if index < pool.num_tasks() {
        // SAFETY: the view covers one whole writable `TaskImp`, for which
        // all-zero is a valid value.
        unsafe { core::ptr::write_bytes(imp.get(), 0, 1) };
    }

    imp.set_fn(Some(fn_));

    imp.task_mut_ptr()
}

// ufbx.c:6154-6160 `ufbxi_thread_pool_run_task`
// Stays `unsafe fn`: publishing hands `task` to a pool thread, so `task->data`
// must be what the task's `fn_` expects and stay valid until the group is
// waited on.
pub(crate) unsafe fn thread_pool_run_task(pool: &ThreadPoolView, task: *mut Task) {
    // C: `(void)task;` — `task` is only read by the assert below.
    let _ = task;
    let index: u32 = pool.start_index();
    ufbx_assert!(task == pool.task_imp(index).task_mut_ptr());
    pool.set_start_index(index.wrapping_add(1));
}
