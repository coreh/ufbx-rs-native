//! Port of the `// -- Subdivision` banner section (ufbx.c:28919-30191).
//!
//! The whole section is gated on `UFBXI_FEATURE_SUBDIVISION`
//! (`#[cfg(feature = "subdivision")]`); the `#else` arm at ufbx.c:30178-30190
//! keeps `ufbxi_subdivide_mesh` present and reporting
//! `UFBX_ERROR_FEATURE_DISABLED`, ported here as well so the module's contract
//! is complete in both feature configurations.
// A full `c-abi` + `dev` build requires every ported item to be reachable;
// reduced feature sets legitimately leave gated helpers unused.
#![cfg_attr(not(all(feature = "c-abi", feature = "dev")), allow(dead_code))]
#[cfg(feature = "subdivision")]
use crate::generated::{
    Edge, Error, Face, Mesh, MeshPart, RawSubdivideOpts, SkinDeformer, SubdivisionBoundary,
    SubdivisionResult, SubdivisionWeight, SubdivisionWeightRange, TopoEdge, TopoFlags,
    VertexAttrib, VertexReal,
};
#[cfg(not(feature = "subdivision"))]
use crate::generated::{Error, Mesh, RawSubdivideOpts};
#[cfg(feature = "subdivision")]
use crate::generated::{Vec2, Vec3, Vec4};
#[cfg(feature = "subdivision")]
use crate::native::allocator::{does_overflow, free, free_ator, grow_array, init_ator, Allocator};
#[cfg(feature = "subdivision")]
use crate::native::api::{
    catch_topo_next_vertex_edge_run, catch_topo_prev_vertex_edge_run, compute_normals_run,
    generate_normal_mapping_run, get_vertex_real, ZERO_VEC3,
};
#[cfg(feature = "subdivision")]
use crate::native::buf::{buf_free, push_size, Buf, BufView};
#[cfg(feature = "subdivision")]
use crate::native::error::{fix_error_type, memcmp_run, ufbxi_check_err, ufbxi_check_return_err};
#[cfg(not(feature = "subdivision"))]
use crate::native::error::{ufbxi_fmt_err_info, ufbxi_report_err_msg};
#[cfg(feature = "subdivision")]
use crate::native::parse::{finish_imp, FinishedImp, ImpHandle, MeshImp, Refcount, SceneImp};
#[cfg(feature = "subdivision")]
use crate::native::platform::{
    max_sz, min_sz, ufbx_assert, ufbxi_dev_assert, ufbxi_unreachable, unstable_sort_run, NO_INDEX,
};
#[cfg(feature = "subdivision")]
use crate::native::read::{finalize_mesh, patch_mesh_reals, ref_ptr, update_face_groups};
#[cfg(feature = "subdivision")]
use crate::native::scene_process::finalize_mesh_material;
#[cfg(feature = "subdivision")]
use crate::native::string_pool::slow_normalize3;
#[cfg(feature = "subdivision")]
use crate::native::topology::compute_topology;
use crate::native::view::view_project_mut;
#[cfg(feature = "subdivision")]
use crate::native::view::view_raw_mut;
#[cfg(feature = "subdivision")]
use crate::native::view::view_read_shared;
use crate::native::view::{view_project, view_read, view_write};
#[cfg(feature = "subdivision")]
use crate::native::view::{Const, Mode, Run, View};
#[cfg(feature = "subdivision")]
use crate::prelude::{List, ListView, Real};
#[cfg(feature = "subdivision")]
use core::ffi::c_void;
#[cfg(feature = "subdivision")]
use core::mem::size_of;

// -- Subdivision

// ufbx.c:28923-28926 `ufbxi_subdivide_input`
#[cfg(feature = "subdivision")]
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct SubdivideInput {
    pub data: *const c_void,
    pub weight: Real,
}

#[cfg(feature = "subdivision")]
impl<M: Mode> View<SubdivideInput, M> {
    #[inline(always)]
    pub(crate) fn data(&self) -> *const c_void {
        view_read_shared!(self, data)
    }

    #[inline(always)]
    pub(crate) fn weight(&self) -> Real {
        view_read_shared!(self, weight)
    }
}

#[cfg(feature = "subdivision")]
impl View<SubdivideInput> {
    #[inline(always)]
    pub(crate) fn set_data(&self, data: *const c_void) {
        view_write!(self, data, data)
    }

    #[inline(always)]
    pub(crate) fn set_weight(&self, weight: Real) {
        view_write!(self, weight, weight)
    }
}

// ufbx.c:28928 `typedef int ufbxi_subdivide_sum_fn(void *user, void *output,
// const ufbxi_subdivide_input *inputs, size_t num_inputs);`
// C passes function designators (`&ufbxi_subdivide_sum_vec3`) — fn pointers,
// never closures (PORTING.md "Callbacks"). The `int` return is the C check
// convention (0 = failure), kept verbatim so `ufbxi_check_err(sum_fn(...))`
// ports 1:1.
#[cfg(feature = "subdivision")]
pub(crate) type SubdivideSumFn = unsafe extern "C" fn(
    user: *mut c_void,
    output: *mut c_void,
    inputs: *const SubdivideInput,
    num_inputs: usize,
) -> i32;

// ufbx.c:28930-28944 `ufbxi_subdivide_layer_input`
// C: `sum_fn` is a possibly-NULL function pointer (`ufbxi_real_sum_fns[0]`),
// hence `Option<...>`. The value buffer (C `const void *values`) and the corner
// indices are runs, so every index into them is bounds-checked.
//
// Invariant: `values` holds elements of the type `sum_fn` reads and writes,
// `stride` bytes each, and `sum_user` is what `sum_fn` expects as its `user`.
#[cfg(feature = "subdivision")]
pub(crate) struct SubdivideLayerInput<'a> {
    pub sum_fn: Option<SubdivideSumFn>,
    pub sum_user: *mut c_void,

    pub values: Run<'a, u8, Const>,
    pub stride: usize,

    pub indices: Run<'a, u32, Const>,

    pub check_split_data: bool,
    pub ignore_indices: bool,

    pub boundary: SubdivisionBoundary,
}

#[cfg(feature = "subdivision")]
impl<'a> SubdivideLayerInput<'a> {
    /// C: `(const char*)input->values + index * stride`, with its `stride` bytes.
    #[inline(always)]
    pub(crate) fn value(&self, index: u32) -> Run<'a, u8, Const> {
        value_at(self.values, index, self.stride)
    }
}

/// C: `(char*)values + index * stride`, with its `stride` bytes.
#[cfg(feature = "subdivision")]
#[inline(always)]
fn value_at<M: Mode>(values: Run<'_, u8, M>, index: u32, stride: usize) -> Run<'_, u8, M> {
    values.subrun((index as usize).wrapping_mul(stride), stride)
}

// ufbx.c:28946-28952 `ufbxi_subdivide_layer_output`
#[cfg(feature = "subdivision")]
pub(crate) struct SubdivideLayerOutput<'a> {
    pub values: Run<'a, u8>,
    pub num_values: usize,
    pub indices: Run<'a, u32>,
    // Written for C parity; `indices` carries its own count here.
    #[allow(dead_code)]
    pub num_indices: usize,
    #[allow(dead_code)] // never read upstream either
    pub unique_per_vertex: bool,
}

// ufbx.c:28954-28957 `ufbxi_subdivision_vertex_weights`
#[cfg(feature = "subdivision")]
#[repr(C)]
pub(crate) struct SubdivisionVertexWeights {
    // C: `ufbx_subdivision_weight *weights; size_t num_weights;`
    pub weights: List<SubdivisionWeight>,
}

// Checked read/write surfaces for the subdivision-only weight carriers.
#[cfg(feature = "subdivision")]
impl<M: Mode> View<SubdivisionWeightRange, M> {
    #[inline(always)]
    pub(crate) fn weight_begin(&self) -> u32 {
        view_read_shared!(self, weight_begin)
    }

    #[inline(always)]
    pub(crate) fn num_weights(&self) -> u32 {
        view_read_shared!(self, num_weights)
    }
}

#[cfg(feature = "subdivision")]
impl<M: Mode> View<SubdivisionWeight, M> {
    #[inline(always)]
    pub(crate) fn weight(&self) -> Real {
        view_read_shared!(self, weight)
    }

    #[inline(always)]
    pub(crate) fn index(&self) -> u32 {
        view_read_shared!(self, index)
    }
}

#[cfg(feature = "subdivision")]
impl View<SubdivisionWeight> {
    #[inline(always)]
    pub(crate) fn set_weight(&self, weight: Real) {
        view_write!(self, weight, weight)
    }

    #[inline(always)]
    pub(crate) fn set_index(&self, index: u32) {
        view_write!(self, index, index)
    }
}

#[cfg(feature = "subdivision")]
impl<M: Mode> View<SubdivisionVertexWeights, M> {
    #[inline(always)]
    pub(crate) fn weights_view(&self) -> &View<List<SubdivisionWeight>, M> {
        view_project!(self, weights)
    }
}

// ufbx.c:28959-28987 `ufbxi_subdivide_context`
#[cfg(feature = "subdivision")]
#[repr(C)]
pub(crate) struct InnerSubdivideContext {
    pub imp: *mut MeshImp,

    pub error: Error,

    pub src_mesh_ptr: *mut Mesh,
    pub src_mesh: Mesh,
    pub dst_mesh: Mesh,
    // C: `ufbx_topo_edge *topo; size_t num_topo;`
    pub topo: List<TopoEdge>,

    pub opts: RawSubdivideOpts,

    pub ator_result: Allocator,
    pub ator_tmp: Allocator,

    pub result: Buf,
    pub tmp: Buf,
    pub source: Buf,

    pub inputs: *mut SubdivideInput,
    pub inputs_cap: usize,

    pub tmp_vertex_weights: List<Real>,
    pub tmp_weights: List<SubdivisionWeight>,
    pub total_weights: usize,
    pub max_vertex_weights: usize,
}

// Safe `&SubdivideContext` handle over the fields-struct `InnerSubdivideContext`,
// mirroring the `Context`/`InnerContext` seam in `parse.rs`. `MaybeUninit` because
// it embeds the public `Mesh` (enum-bearing) in `src_mesh`/`dst_mesh`, so a plain
// `&InnerSubdivideContext` could not be formed soundly; `UnsafeCell` gives the
// interior mutability every `&SubdivideContext` site relies on. The type-erased
// `sum_user` task-callback pointer round-trips through the wrapper address.
#[repr(transparent)]
#[cfg(feature = "subdivision")]
pub(crate) struct SubdivideContext(
    core::cell::UnsafeCell<core::mem::MaybeUninit<InnerSubdivideContext>>,
);

// Typed interior-mutable view over the `opts` field, reinterpreted in place.
// Generated ABI-fixed `RawSubdivideOpts` plays the inner-storage role;
// `MaybeUninit` makes forming `&SubdivideOptsView` assert no validity — each leaf getter
// asserts only the field it reads.
pub(crate) type SubdivideOptsView = crate::native::view::View<RawSubdivideOpts>;

impl SubdivideOptsView {
    #[inline(always)]
    pub(crate) fn boundary(&self) -> crate::generated::SubdivisionBoundary {
        view_read!(self, boundary)
    }

    #[inline(always)]
    pub(crate) fn evaluate_skin_weights(&self) -> bool {
        view_read!(self, evaluate_skin_weights)
    }

    #[inline(always)]
    pub(crate) fn evaluate_source_vertices(&self) -> bool {
        view_read!(self, evaluate_source_vertices)
    }

    #[inline(always)]
    pub(crate) fn ignore_normals(&self) -> bool {
        view_read!(self, ignore_normals)
    }

    #[inline(always)]
    pub(crate) fn normal_weighting(&self) -> crate::generated::NormalWeighting {
        view_read!(self, normal_weighting)
    }

    #[inline(always)]
    pub(crate) fn interpolate_normals(&self) -> bool {
        view_read!(self, interpolate_normals)
    }

    #[inline(always)]
    pub(crate) fn interpolate_tangents(&self) -> bool {
        view_read!(self, interpolate_tangents)
    }

    #[inline(always)]
    pub(crate) fn max_skin_weights(&self) -> usize {
        view_read!(self, max_skin_weights)
    }

    #[inline(always)]
    pub(crate) fn max_source_vertices(&self) -> usize {
        view_read!(self, max_source_vertices)
    }

    #[inline(always)]
    pub(crate) fn skin_deformer_index(&self) -> usize {
        view_read!(self, skin_deformer_index)
    }

    #[inline(always)]
    pub(crate) fn uv_boundary(&self) -> crate::generated::SubdivisionBoundary {
        view_read!(self, uv_boundary)
    }

    #[inline(always)]
    pub(crate) fn set_boundary(&self, boundary: crate::generated::SubdivisionBoundary) {
        view_write!(self, boundary, boundary)
    }

    #[inline(always)]
    pub(crate) fn set_uv_boundary(&self, uv_boundary: crate::generated::SubdivisionBoundary) {
        view_write!(self, uv_boundary, uv_boundary)
    }
}

// Mode-generic nested views over the two allocator descriptors: `init_ator`
// only reads them, so the accessor serves a `Mut` context field and a `Const`
// boundary mint alike.
impl<M: crate::native::view::Mode> crate::native::view::View<RawSubdivideOpts, M> {
    #[inline(always)]
    pub(crate) fn temp_allocator_view(
        &self,
    ) -> &crate::native::view::View<crate::generated::RawAllocatorOpts, M> {
        view_project!(self, temp_allocator)
    }
    #[inline(always)]
    pub(crate) fn result_allocator_view(
        &self,
    ) -> &crate::native::view::View<crate::generated::RawAllocatorOpts, M> {
        view_project!(self, result_allocator)
    }
}

// Typed interior-mutable VIEW over `VertexVec3` (non-Copy: has List fields);
// field accessors are generated (src/generated_views.rs).
pub(crate) type VertexVec3View = crate::native::view::View<crate::generated::VertexVec3>;

// Typed interior-mutable VIEW over a `Mesh` field (public struct); field
// accessors are generated (src/generated_views.rs).
pub(crate) type MeshView = crate::native::view::View<crate::generated::Mesh>;

impl MeshView {
    // `vertex_position` — typed VIEW handle over the aggregate field (the
    // generated projection `vertex_position()` is the same lens; this alias
    // keeps the concrete `&VertexVec3View` type at existing call sites).
    #[inline(always)]
    pub(crate) fn vertex_position_view(&self) -> &VertexVec3View {
        view_project_mut!(self, vertex_position)
    }
}

#[cfg(feature = "subdivision")]
impl SubdivideContext {
    #[inline(always)]
    pub(crate) fn get(&self) -> *mut InnerSubdivideContext {
        self.0.get().cast()
    }

    #[inline(always)]
    /// Moves the field out by bitwise read (`ptr::read`). C does this as plain
    /// struct assignment; the source field still holds the stale bits (no
    /// `Drop`), so the caller must overwrite it or treat it as moved-from.
    pub(crate) fn take_result(&self) -> crate::native::buf::Buf {
        view_read!(self, result)
    }

    #[inline(always)]
    pub(crate) fn ator_result(&self) -> crate::native::allocator::Allocator {
        view_read!(self, ator_result)
    }

    #[inline(always)]
    pub(crate) fn set_source(&self, source: crate::native::buf::Buf) {
        view_write!(self, source, source)
    }

    #[inline(always)]
    pub(crate) fn src_mesh_view(&self) -> &MeshView {
        view_project_mut!(self, src_mesh)
    }

    #[inline(always)]
    pub(crate) fn dst_mesh_view(&self) -> &MeshView {
        view_project_mut!(self, dst_mesh)
    }

    // `result` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn result_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, result)
    }

    // `source` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn source_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, source)
    }

    // `tmp` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn tmp_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, tmp)
    }

    // `opts` — typed VIEW handle (reinterpret-in-place); leaf accessors on `SubdivideOptsView`.
    #[inline(always)]
    pub(crate) fn opts_view(&self) -> &SubdivideOptsView {
        view_project_mut!(self, opts)
    }

    // `src_mesh` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn src_mesh_mut_ptr(&self) -> *mut Mesh {
        view_raw_mut!(self, src_mesh)
    }

    // `opts` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn opts_mut_ptr(&self) -> *mut RawSubdivideOpts {
        view_raw_mut!(self, opts)
    }

    // `inputs_cap` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn inputs_cap_mut_ptr(&self) -> *mut usize {
        view_raw_mut!(self, inputs_cap)
    }

    // `inputs` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn inputs_mut_ptr(&self) -> *mut *mut SubdivideInput {
        view_raw_mut!(self, inputs)
    }

    /// C: `ufbxi_grow_array(ator, &inputs, &inputs_cap, n)` on this context's own slots.
    #[inline(always)]
    #[must_use]
    pub(crate) fn grow_inputs(&self, n: usize) -> bool {
        // SAFETY: `inputs`/`inputs_cap` are the paired buffer/capacity slots of this
        // context, only ever grown here through the one allocator named below
        // (and freed through it), starting from `(null, 0)`.
        unsafe {
            grow_array::<SubdivideInput>(
                self.ator_tmp_view(),
                self.inputs_mut_ptr(),
                self.inputs_cap_mut_ptr(),
                n,
            )
        }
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

    // `ator_tmp` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn ator_tmp_mut_ptr(&self) -> *mut Allocator {
        view_raw_mut!(self, ator_tmp)
    }

    // `ator_tmp` (Allocator) — typed VIEW handle (reinterpret-in-place); accessors on AllocatorView.
    #[inline(always)]
    pub(crate) fn ator_tmp_view(&self) -> &crate::native::allocator::AllocatorView {
        view_project_mut!(self, ator_tmp)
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

    // `max_vertex_weights` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn max_vertex_weights(&self) -> usize {
        view_read!(self, max_vertex_weights)
    }

    #[inline(always)]
    pub(crate) fn set_max_vertex_weights(&self, max_vertex_weights: usize) {
        view_write!(self, max_vertex_weights, max_vertex_weights)
    }

    // `total_weights` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn total_weights(&self) -> usize {
        view_read!(self, total_weights)
    }

    #[inline(always)]
    pub(crate) fn set_total_weights(&self, total_weights: usize) {
        view_write!(self, total_weights, total_weights)
    }

    // `tmp_weights` — typed VIEW handle over the list slot.
    #[inline(always)]
    pub(crate) fn tmp_weights_view(&self) -> &ListView<SubdivisionWeight> {
        view_project_mut!(self, tmp_weights)
    }

    // `tmp_vertex_weights` — typed VIEW handle over the list slot.
    #[inline(always)]
    pub(crate) fn tmp_vertex_weights_view(&self) -> &ListView<Real> {
        view_project_mut!(self, tmp_vertex_weights)
    }

    // `inputs_cap` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn inputs_cap(&self) -> usize {
        view_read!(self, inputs_cap)
    }

    // `inputs` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn inputs(&self) -> *mut SubdivideInput {
        view_read!(self, inputs)
    }

    // `topo` — typed VIEW handle over the list slot.
    #[inline(always)]
    pub(crate) fn topo_view(&self) -> &ListView<TopoEdge> {
        view_project_mut!(self, topo)
    }

    // `src_mesh_ptr` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn src_mesh_ptr(&self) -> *mut Mesh {
        view_read!(self, src_mesh_ptr)
    }

    #[inline(always)]
    pub(crate) fn set_src_mesh_ptr(&self, src_mesh_ptr: *mut Mesh) {
        view_write!(self, src_mesh_ptr, src_mesh_ptr)
    }

    // `imp` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn imp(&self) -> *mut MeshImp {
        view_read!(self, imp)
    }

    #[inline(always)]
    pub(crate) fn set_imp(&self, imp: *mut MeshImp) {
        view_write!(self, imp, imp)
    }
}

// ufbx.c:28989-29002 `ufbxi_subdivide_sum_vec2`
#[cfg(feature = "subdivision")]
pub(crate) unsafe extern "C" fn subdivide_sum_vec2(
    user: *mut c_void,
    output: *mut c_void,
    inputs: *const SubdivideInput,
    num_inputs: usize,
) -> i32 {
    let _ = user;
    let mut dst: Vec2 = Vec2 { x: 0.0, y: 0.0 };
    // SAFETY: the callback contract supplies `num_inputs` initialized, aligned
    // input records that stay stable and frozen through the walk, plus one
    // stable, aligned and write-capable `Vec2` output slot. The record span and
    // output slot are distinct.
    let (inputs, output) = unsafe {
        (
            Run::<SubdivideInput, Const>::from_const_raw_parts(inputs, num_inputs),
            Run::<Vec2>::from_raw_parts(output.cast::<Vec2>(), 1),
        )
    };
    // C: `ufbxi_nounroll for (size_t i = 0; i != num_inputs; i++)`
    let mut i: usize = 0;
    while i != num_inputs {
        let input = inputs.at(i);
        let weight = input.weight();
        // SAFETY: each type-erased data pointer addresses one initialized,
        // aligned `Vec2` that stays stable and frozen through this scoped copy
        // because this is the registered Vec2 sum callback.
        let src: Vec2 = unsafe { *input.data().cast::<Vec2>() };
        dst.x += src.x * weight;
        dst.y += src.y * weight;
        i += 1;
    }
    output.write_at(0, dst);

    1
}

// ufbx.c:29004-29018 `ufbxi_subdivide_sum_vec3`
#[cfg(feature = "subdivision")]
pub(crate) unsafe extern "C" fn subdivide_sum_vec3(
    user: *mut c_void,
    output: *mut c_void,
    inputs: *const SubdivideInput,
    num_inputs: usize,
) -> i32 {
    let _ = user;
    let mut dst: Vec3 = Vec3 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    // SAFETY: the callback contract supplies `num_inputs` initialized, aligned
    // input records that stay stable and frozen through the walk, plus one
    // stable, aligned and write-capable `Vec3` output slot. The record span and
    // output slot are distinct.
    let (inputs, output) = unsafe {
        (
            Run::<SubdivideInput, Const>::from_const_raw_parts(inputs, num_inputs),
            Run::<Vec3>::from_raw_parts(output.cast::<Vec3>(), 1),
        )
    };
    // C: `ufbxi_nounroll for (size_t i = 0; i != num_inputs; i++)`
    let mut i: usize = 0;
    while i != num_inputs {
        let input = inputs.at(i);
        let weight = input.weight();
        // SAFETY: each type-erased data pointer addresses one initialized,
        // aligned `Vec3` that stays stable and frozen through this scoped copy
        // because this is the registered Vec3 sum callback.
        let src: Vec3 = unsafe { *input.data().cast::<Vec3>() };
        dst.x += src.x * weight;
        dst.y += src.y * weight;
        dst.z += src.z * weight;
        i += 1;
    }
    output.write_at(0, dst);

    1
}

// ufbx.c:29020-29035 `ufbxi_subdivide_sum_vec4`
#[cfg(feature = "subdivision")]
pub(crate) unsafe extern "C" fn subdivide_sum_vec4(
    user: *mut c_void,
    output: *mut c_void,
    inputs: *const SubdivideInput,
    num_inputs: usize,
) -> i32 {
    let _ = user;
    let mut dst: Vec4 = Vec4 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 0.0,
    };
    // SAFETY: the callback contract supplies `num_inputs` initialized, aligned
    // input records that stay stable and frozen through the walk, plus one
    // stable, aligned and write-capable `Vec4` output slot. The record span and
    // output slot are distinct.
    let (inputs, output) = unsafe {
        (
            Run::<SubdivideInput, Const>::from_const_raw_parts(inputs, num_inputs),
            Run::<Vec4>::from_raw_parts(output.cast::<Vec4>(), 1),
        )
    };
    // C: `ufbxi_nounroll for (size_t i = 0; i != num_inputs; i++)`
    let mut i: usize = 0;
    while i != num_inputs {
        let input = inputs.at(i);
        let weight = input.weight();
        // SAFETY: each type-erased data pointer addresses one initialized,
        // aligned `Vec4` that stays stable and frozen through this scoped copy
        // because this is the registered Vec4 sum callback.
        let src: Vec4 = unsafe { *input.data().cast::<Vec4>() };
        dst.x += src.x * weight;
        dst.y += src.y * weight;
        dst.z += src.z * weight;
        dst.w += src.w * weight;
        i += 1;
    }
    output.write_at(0, dst);

    1
}

// ufbx.c:29037-29044 `ufbxi_subdivision_weight_less`
#[cfg(feature = "subdivision")]
#[inline(never)]
pub(crate) fn subdivision_weight_less(
    a: &View<SubdivisionWeight, Const>,
    b: &View<SubdivisionWeight, Const>,
) -> bool {
    ufbxi_dev_assert!(a.index() != b.index());
    if a.weight() != b.weight() {
        return a.weight() > b.weight();
    }
    a.index() < b.index()
}

// ufbx.c:29046-29103 `ufbxi_subdivide_sum_vertex_weights`
#[cfg(feature = "subdivision")]
pub(crate) unsafe extern "C" fn subdivide_sum_vertex_weights(
    user: *mut c_void,
    output: *mut c_void,
    inputs: *const SubdivideInput,
    num_inputs: usize,
) -> i32 {
    // SAFETY: the callback contract supplies a live `SubdivideContext` as `user`,
    // `num_inputs` initialized input records that stay frozen through the walk, and
    // one writable output slot distinct from them.
    let (sc, inputs, output) = unsafe {
        (
            &*(user as *const SubdivideContext),
            Run::<SubdivideInput, Const>::from_const_raw_parts(inputs, num_inputs),
            View::<SubdivisionVertexWeights>::from_ptr(output.cast::<SubdivisionVertexWeights>()),
        )
    };
    let vertex_weights = Run::from_list(sc.tmp_vertex_weights_view());

    let tmp_weights = Run::from_list(sc.tmp_weights_view());
    let mut num_weights: usize = 0;

    // C: `ufbxi_nounroll for (size_t input_ix = 0; input_ix != num_inputs; input_ix++)`
    let mut input_ix: usize = 0;
    while input_ix != num_inputs {
        let input = inputs.at(input_ix);
        // SAFETY: this callback's untyped input data addresses one initialized,
        // aligned `SubdivisionVertexWeights` that stays frozen for the call.
        let src = unsafe {
            View::<SubdivisionVertexWeights, Const>::from_ptr(
                input.data().cast::<SubdivisionVertexWeights>(),
            )
        };
        let input_weight = input.weight();
        let src_weights = src.weights_view();

        let mut weight_ix: usize = 0;
        while weight_ix < src_weights.count() {
            let src_weight = src_weights.at(weight_ix);
            let weight: Real = input_weight * src_weight.weight();
            // C: `if (weight < 1.175494351e-38f) continue;` — a `float` literal
            // widened to `ufbx_real`.
            if weight < 1.175494351e-38f32 as Real {
                weight_ix += 1;
                continue;
            }

            let vx: u32 = src_weight.index();
            ufbxi_dev_assert!((vx as usize) < sc.src_mesh_view().num_vertices());

            let prev: Real = vertex_weights.at(vx as usize).copied();
            vertex_weights.write_at(vx as usize, prev + weight);
            if prev == 0.0 {
                tmp_weights.at(num_weights).set_index(vx);
                num_weights += 1;
            }
            weight_ix += 1;
        }
        input_ix += 1;
    }

    // C: `ufbxi_nounroll for (size_t i = 0; i != num_weights; i++)`
    let mut i: usize = 0;
    while i != num_weights {
        let tmp_weight = tmp_weights.at(i);
        let vx = tmp_weight.index();
        let weight = vertex_weights.at(vx as usize).copied();
        tmp_weight.set_weight(weight);
        vertex_weights.write_at(vx as usize, 0.0);
        i += 1;
    }

    unstable_sort_run(tmp_weights.subrun(0, num_weights), subdivision_weight_less);

    if sc.max_vertex_weights() != usize::MAX {
        num_weights = min_sz(sc.max_vertex_weights(), num_weights);
        let retained_weights = tmp_weights.subrun(0, num_weights);

        // Normalize weights
        let mut prefix_weight: Real = 0.0;
        // C: `ufbxi_nounroll for (size_t i = 0; i != num_weights; i++)`
        let mut i: usize = 0;
        while i != num_weights {
            prefix_weight += retained_weights.at(i).weight();
            i += 1;
        }
        let mut i: usize = 0;
        while i != num_weights {
            let weight = retained_weights.at(i);
            weight.set_weight(weight.weight() / prefix_weight);
            i += 1;
        }
    }

    let retained_weights = tmp_weights.subrun(0, num_weights);
    sc.set_total_weights(sc.total_weights().wrapping_add(num_weights));
    let weights = sc.tmp_view().push_copy_run(retained_weights);
    // C: `ufbxi_check_err(&sc->error, weights);` — this function returns `int`,
    // so the C macro's `return 0` is a plain 0 here.
    ufbxi_check_return_err!(sc.error_view(), weights.is_some(), 0, "weights");

    output.weights_view().set_run(weights.unwrap());

    1
}

// ufbx.c:29105-29110 `ufbxi_real_sum_fns`
#[cfg(feature = "subdivision")]
pub(crate) static REAL_SUM_FNS: [Option<SubdivideSumFn>; 4] = [
    None,
    Some(subdivide_sum_vec2),
    Some(subdivide_sum_vec3),
    Some(subdivide_sum_vec4),
];

// ufbx.c:29112-29132 `ufbxi_is_edge_split`
#[cfg(feature = "subdivision")]
#[inline(never)]
pub(crate) fn is_edge_split(
    input: &SubdivideLayerInput<'_>,
    topo: Run<'_, TopoEdge, Const>,
    index: u32,
) -> bool {
    let topo_edge = topo.at(index as usize);
    let twin = topo_edge.twin();
    if twin != NO_INDEX {
        let a0 = input.indices.copy_at(index as usize);
        let a1 = input.indices.copy_at(topo_edge.next() as usize);
        let twin_topo = topo.at(twin as usize);
        let b0 = input.indices.copy_at(twin_topo.next() as usize);
        let b1 = input.indices.copy_at(twin as usize);
        if a0 == b0 && a1 == b1 {
            return false;
        }
        if !input.check_split_data {
            return true;
        }
        let (da0, da1) = (input.value(a0), input.value(a1));
        let (db0, db1) = (input.value(b0), input.value(b1));
        if memcmp_run(da0, db0) == 0 && memcmp_run(da1, db1) == 0 {
            return false;
        }
        return true;
    }

    false
}

// ufbx.c:29134-29140 `ufbxi_edge_crease`
#[cfg(feature = "subdivision")]
pub(crate) fn edge_crease(
    mesh: &MeshView,
    split: bool,
    topo: Run<'_, TopoEdge, Const>,
    index: u32,
) -> Real {
    let topo_edge = topo.at(index as usize);
    if topo_edge.twin() == NO_INDEX {
        return 1.0;
    }
    if split {
        return 1.0;
    }
    if !mesh.edge_crease_view().data().is_null() {
        let edge = topo_edge.edge();
        if edge != NO_INDEX {
            return mesh.edge_crease_view().copy_at(edge as usize) * (10.0 as Real);
        }
    }
    0.0
}

/// C: `ufbxi_push_size(buf, stride, n)` as a byte run; `None` if the allocation failed.
#[cfg(feature = "subdivision")]
fn push_value_bytes(buf: &BufView, stride: usize, n: usize) -> Option<Run<'_, u8>> {
    let data = push_size(buf, stride, n) as *mut u8;
    // SAFETY: a non-null result is `stride * n` contiguous, writable, arena-stable
    // bytes (the product was checked for overflow by the push).
    (!data.is_null()).then(|| unsafe { Run::from_raw_parts(data, stride * n) })
}

// ufbx.c:29142-29560 `ufbxi_subdivide_layer`
// The layer's values are untyped bytes: checked runs carry every access, `slots`
// is the scratch input array and `sum` the callback.
#[cfg(feature = "subdivision")]
#[inline(never)]
pub(crate) fn subdivide_layer<'a>(
    sc: &'a SubdivideContext,
    output: &mut SubdivideLayerOutput<'a>,
    input: &SubdivideLayerInput<'_>,
) -> Result<(), crate::native::error::Fail> {
    let boundary: SubdivisionBoundary = input.boundary;

    let mesh: &MeshView = sc.src_mesh_view();
    let topo_view: Run<'_, TopoEdge, Const> = Run::from_list(sc.topo_view()).as_const();

    let edge_indices = sc.result_view().push_run::<u32>(mesh.num_indices());
    ufbxi_check_err!(sc.error_view(), edge_indices.is_some(), "edge_indices");
    let edge_indices = edge_indices.unwrap();

    let mut num_edge_values: usize = 0;
    {
        // C: `for (uint32_t ix = 0; ix < (uint32_t)mesh->num_indices; ix++)` — the
        // bound is truncated to `uint32_t` here (unlike the edge-point loop below).
        let mut ix: u32 = 0;
        while ix < mesh.num_indices() as u32 {
            let twin = topo_view.at(ix as usize).twin();
            if twin < ix && !is_edge_split(input, topo_view, ix) {
                let twin_index = edge_indices.at(twin as usize).copied();
                edge_indices.write_at(ix as usize, twin_index);
            } else {
                edge_indices.write_at(ix as usize, num_edge_values as u32);
                num_edge_values += 1;
            }
            ix += 1;
        }
    }

    let stride: usize = input.stride;
    let num_initial_values: usize = num_edge_values
        .wrapping_add(mesh.num_faces())
        .wrapping_add(mesh.num_indices());
    let values = push_value_bytes(sc.tmp_view(), stride, num_initial_values);
    ufbxi_check_err!(sc.error_view(), values.is_some(), "values");
    let value_bytes = values.unwrap();

    let num_face_value_bytes = mesh.num_faces().wrapping_mul(stride);
    let num_edge_value_bytes = num_edge_values.wrapping_mul(stride);
    let num_vertex_value_bytes = mesh.num_indices().wrapping_mul(stride);
    assert!(!does_overflow(
        num_face_value_bytes,
        mesh.num_faces(),
        stride,
    ));
    assert!(!does_overflow(
        num_edge_value_bytes,
        num_edge_values,
        stride,
    ));
    assert!(!does_overflow(
        num_vertex_value_bytes,
        mesh.num_indices(),
        stride,
    ));
    let face_values_write = value_bytes.subrun(0, num_face_value_bytes);
    let remaining_value_bytes = value_bytes.subrun(
        num_face_value_bytes,
        value_bytes.len() - num_face_value_bytes,
    );
    let edge_values_write = remaining_value_bytes.subrun(0, num_edge_value_bytes);
    let remaining_value_bytes = remaining_value_bytes.subrun(
        num_edge_value_bytes,
        remaining_value_bytes.len() - num_edge_value_bytes,
    );
    assert!(remaining_value_bytes.len() == num_vertex_value_bytes);
    let vertex_values_write = remaining_value_bytes.subrun(0, num_vertex_value_bytes);

    let mut num_vertex_values: usize = 0;

    let vertex_indices_write = sc.result_view().push_run::<u32>(mesh.num_indices());
    ufbxi_check_err!(
        sc.error_view(),
        vertex_indices_write.is_some(),
        "vertex_indices"
    );
    let vertex_indices_write = vertex_indices_write.unwrap();

    let min_inputs: usize = max_sz(32, mesh.max_face_triangles().wrapping_add(2));
    ufbxi_check_err!(
        sc.error_view(),
        sc.grow_inputs(min_inputs),
        "ufbxi_grow_array_size((&sc->ator_tmp), sizeof(**(&sc->inputs)), (&sc->inputs), (&sc->inputs_cap), (min_inputs))"
    );
    let mut inputs: *mut SubdivideInput = sc.inputs();
    // C indexes `inputs[]`, the local copy of `sc->inputs`, in place.
    // SAFETY (every use below): `ptr` is the local `inputs`, last read from
    // `sc.inputs()` after a grow to at least `num` slots, and nothing else touches the
    // scratch array while the run is used. The one exception is the C-parity write
    // after the unrefreshed grow, described there.
    let slots = |ptr: *mut SubdivideInput, num: usize| unsafe {
        Run::<SubdivideInput>::from_raw_parts(ptr, num)
    };
    let inputs_write = slots(inputs, min_inputs);

    // Assume initially unique per vertex, remove if not the case
    let mut unique_per_vertex = true;

    let mut sharp_corners: bool = false;
    let mut sharp_splits: bool = false;
    let mut sharp_all: bool = false;

    match boundary {
        SubdivisionBoundary::Default
        | SubdivisionBoundary::SharpNone
        | SubdivisionBoundary::Legacy => {
            // All smooth
        }
        SubdivisionBoundary::SharpCorners => {
            sharp_corners = true;
        }
        SubdivisionBoundary::SharpBoundary => {
            sharp_corners = true;
            sharp_splits = true;
        }
        SubdivisionBoundary::SharpInterior => {
            sharp_all = true;
        }
        // C `default:` (ufbx.c:29204-29205) — unreachable in Rust because the
        // match above is exhaustive over the enum, but kept for diff parity.
        #[allow(unreachable_patterns)]
        _ => {
            ufbxi_unreachable!("Bad boundary mode");
        }
    }

    // C: `ufbxi_real_sum_fns[]` has a NULL slot at index 0; the callers assert
    // `value_reals >= 2` before indexing, so the taken pointer is never NULL —
    // calling through a NULL slot is UB in C too. The port checks the slot: a
    // `None` here is a caller bug and is reported as a defined panic.
    let sum_fn: SubdivideSumFn = input.sum_fn.expect("subdivide layer sum_fn");
    let sum_user: *mut c_void = input.sum_user;
    // C: `sum_fn(sum_user, dst, inputs, num_inputs)`
    let sum = |dst: Run<'_, u8>, inputs: Run<'_, SubdivideInput>| -> bool {
        // SAFETY: `dst` is one `stride`-byte value slot of this function's own value
        // runs, and every `inputs[].data` set below is the address of one live
        // `stride`-byte value of the input layer or of the already written face
        // values; `sum_fn` accepts both by the `SubdivideLayerInput` invariant.
        unsafe {
            sum_fn(
                sum_user,
                dst.as_mut_ptr() as *mut c_void,
                inputs.as_ptr(),
                inputs.len(),
            ) != 0
        }
    };

    // Mark unused indices as `UFBX_NO_INDEX` so we can patch non-manifold
    // C: `ufbxi_nounroll for (size_t i = 0; i < mesh->num_indices; i++)`
    let mut i: usize = 0;
    while i < mesh.num_indices() {
        vertex_indices_write.write_at(i, NO_INDEX);
        i += 1;
    }

    // Face points
    let mut fi: usize = 0;
    while fi < mesh.num_faces() {
        let face = mesh.faces_view().copy_at(fi);
        let dst = face_values_write.subrun(fi.wrapping_mul(stride), stride);

        let weight: Real = 1.0 / (face.num_indices as Real);
        let mut ci: u32 = 0;
        while ci < face.num_indices {
            let ix: u32 = face.index_begin.wrapping_add(ci);
            let data = input.value(input.indices.copy_at(ix as usize)).as_ptr() as *const c_void;
            let input_slot = inputs_write.at(ci as usize);
            input_slot.write_value(SubdivideInput { data, weight });
            ci += 1;
        }

        ufbxi_check_err!(
            sc.error_view(),
            sum(dst, inputs_write.subrun(0, face.num_indices as usize)),
            "sum_fn(sum_user, dst, inputs, face.num_indices)"
        );
        fi += 1;
    }
    // Every face value was written above.
    let face_value_bytes: Run<'_, u8, Const> = face_values_write.as_const();

    // Edge points
    // C: `for (uint32_t ix = 0; ix < mesh->num_indices; ix++)` — `ix` is
    // promoted to `size_t` for the comparison here (no truncation).
    let mut ix: u32 = 0;
    while (ix as usize) < mesh.num_indices() {
        let edge_index = edge_indices.copy_at(ix as usize);
        let dst = value_at(edge_values_write, edge_index, stride);

        let topo_edge = topo_view.at(ix as usize);
        let twin = topo_edge.twin();
        let split: bool = is_edge_split(input, topo_view, ix);

        if split || topo_edge.flags().has_any(TopoFlags::NON_MANIFOLD) {
            unique_per_vertex = false;
        }

        let mut crease: Real = 0.0;
        if split || twin == NO_INDEX {
            crease = 1.0;
        } else if topo_edge.edge() != NO_INDEX && !mesh.edge_crease().data.is_null() {
            crease = mesh.edge_crease_view().copy_at(topo_edge.edge() as usize) * (10.0 as Real);
        }
        if sharp_all {
            crease = 1.0;
        }

        let (v0, v1) = (
            input.value(input.indices.copy_at(ix as usize)).as_ptr(),
            input
                .value(input.indices.copy_at(topo_edge.next() as usize))
                .as_ptr(),
        );

        // TODO: Unify
        if twin < ix && !split {
            // Already calculated
        } else if crease <= 0.0 {
            let f0 = value_at(face_value_bytes, topo_edge.face(), stride).as_ptr();
            let f1 =
                value_at(face_value_bytes, topo_view.at(twin as usize).face(), stride).as_ptr();
            inputs_write.at(0).write_value(SubdivideInput {
                data: v0 as *const c_void,
                weight: 0.25,
            });
            inputs_write.at(1).write_value(SubdivideInput {
                data: v1 as *const c_void,
                weight: 0.25,
            });
            inputs_write.at(2).write_value(SubdivideInput {
                data: f0 as *const c_void,
                weight: 0.25,
            });
            inputs_write.at(3).write_value(SubdivideInput {
                data: f1 as *const c_void,
                weight: 0.25,
            });
            ufbxi_check_err!(
                sc.error_view(),
                sum(dst, inputs_write.subrun(0, 4)),
                "sum_fn(sum_user, dst, inputs, 4)"
            );
        } else if crease >= 1.0 {
            inputs_write.at(0).write_value(SubdivideInput {
                data: v0 as *const c_void,
                weight: 0.5,
            });
            inputs_write.at(1).write_value(SubdivideInput {
                data: v1 as *const c_void,
                weight: 0.5,
            });
            ufbxi_check_err!(
                sc.error_view(),
                sum(dst, inputs_write.subrun(0, 2)),
                "sum_fn(sum_user, dst, inputs, 2)"
            );
        } else if crease < 1.0 {
            let f0 = value_at(face_value_bytes, topo_edge.face(), stride).as_ptr();
            let f1 =
                value_at(face_value_bytes, topo_view.at(twin as usize).face(), stride).as_ptr();
            let w0: Real = 0.25 + 0.25 * crease;
            let w1: Real = 0.25 - 0.25 * crease;

            inputs_write.at(0).write_value(SubdivideInput {
                data: v0 as *const c_void,
                weight: w0,
            });
            inputs_write.at(1).write_value(SubdivideInput {
                data: v1 as *const c_void,
                weight: w0,
            });
            inputs_write.at(2).write_value(SubdivideInput {
                data: f0 as *const c_void,
                weight: w1,
            });
            inputs_write.at(3).write_value(SubdivideInput {
                data: f1 as *const c_void,
                weight: w1,
            });
            ufbxi_check_err!(
                sc.error_view(),
                sum(dst, inputs_write.subrun(0, 4)),
                "sum_fn(sum_user, dst, inputs, 4)"
            );
        }
        ix = ix.wrapping_add(1);
    }

    // The bounded face/edge input epoch ends before vertex processing. Vertex
    // grows may replace the allocation, and one upstream path deliberately
    // retains the pre-grow local pointer, so the raw `inputs` carrier below is
    // kept separate from `inputs_write`.

    // Vertex points
    let mut vi: usize = 0;
    while vi < mesh.num_vertices() {
        let mut original_start = mesh.vertex_first_index_view().copy_at(vi);
        if original_start == NO_INDEX {
            vi += 1;
            continue;
        }

        // Find a topological boundary, or if not found a split edge
        let mut start: u32 = original_start;
        // C: `for (uint32_t cur = start;;)`
        let mut cur: u32 = start;
        loop {
            let prev = catch_topo_prev_vertex_edge_run(None, topo_view, cur);
            if prev == NO_INDEX {
                start = cur;
                break;
            } // Topological boundary: Stop and use as start
            if is_edge_split(input, topo_view, prev) {
                start = cur;
            } // Split edge: Consider as start
            if prev == original_start {
                break;
            } // Loop: Stop, use original start or split if found
            cur = prev;
        }

        original_start = start;
        while start != NO_INDEX {
            if start != original_start {
                unique_per_vertex = false;
            }

            let value_index: u32 = num_vertex_values as u32;
            num_vertex_values += 1;

            // We need to compute the average crease value and keep track of
            // two creased edges, if there's more we use the corner rule that
            // does not need the information.
            let mut total_crease: Real = 0.0;
            let mut num_crease: usize = 0;
            let mut num_split: usize = 0;
            let mut on_boundary: bool = false;
            let mut non_manifold: bool = false;
            // C: `size_t crease_input_indices[2]; // ufbxi_uninit` — both slots
            // are written before either is read (only `num_crease == 2` reads
            // them), so the zero fill is observationally identical.
            let mut crease_input_indices: [usize; 2] = [0, 0]; // ufbxi_uninit

            // At start we always have two edges and a single face
            let start_topo = topo_view.at(start as usize);
            let start_prev = start_topo.prev();
            let start_prev_topo = topo_view.at(start_prev as usize);
            let end_edge = start_prev_topo.twin();
            let mut valence: usize = 2;

            non_manifold |= start_topo.flags().has_any(TopoFlags::NON_MANIFOLD);
            non_manifold |= start_prev_topo.flags().has_any(TopoFlags::NON_MANIFOLD);

            let v0: *const u8 = input.value(input.indices.copy_at(start as usize)).as_ptr();

            let mut num_inputs: usize = 4;

            {
                let (e0, e1) = (
                    input
                        .value(input.indices.copy_at(start_topo.next() as usize))
                        .as_ptr(),
                    input
                        .value(input.indices.copy_at(start_prev as usize))
                        .as_ptr(),
                );
                let f0 = value_at(face_value_bytes, start_topo.face(), stride).as_ptr();

                let inputs = slots(inputs, 4);
                inputs.at(0).set_data(v0 as *const c_void);
                inputs.at(1).set_data(e0 as *const c_void);
                inputs.at(2).set_data(e1 as *const c_void);
                inputs.at(3).set_data(f0 as *const c_void);
            }

            let (start_split, prev_split) = (
                is_edge_split(input, topo_view, start),
                end_edge != NO_INDEX && is_edge_split(input, topo_view, end_edge),
            );

            // Either of the first two edges may be creased
            let start_crease = edge_crease(mesh, start_split, topo_view, start);
            if start_crease > 0.0 {
                total_crease += start_crease;
                crease_input_indices[num_crease] = 1;
                num_crease += 1;
            }
            let prev_crease = edge_crease(mesh, prev_split, topo_view, start_prev);
            if prev_crease > 0.0 {
                total_crease += prev_crease;
                crease_input_indices[num_crease] = 2;
                num_crease += 1;
            }

            if end_edge != NO_INDEX {
                if prev_split {
                    num_split += 1;
                }
            } else {
                on_boundary = true;
            }

            ufbxi_check_err!(
                sc.error_view(),
                vertex_indices_write.at(start as usize).copied() == NO_INDEX,
                "vertex_indices[start] == UFBX_NO_INDEX"
            );
            vertex_indices_write.write_at(start as usize, value_index);

            if start_split {
                // We need to special case if the first edge is split as we have
                // handled it already in the code above..
                start = catch_topo_next_vertex_edge_run(None, topo_view, start);
                num_split += 1;
            } else {
                // Follow vertex edges until we either hit a topological/split boundary
                // or loop back to the left edge we accounted for in `start_prev`
                let mut cur: u32 = start;
                loop {
                    cur = catch_topo_next_vertex_edge_run(None, topo_view, cur);

                    // Topological boundary: Finished
                    if cur == NO_INDEX {
                        on_boundary = true;
                        start = NO_INDEX;
                        break;
                    }
                    let cur_topo = topo_view.at(cur as usize);

                    non_manifold |= cur_topo.flags().has_any(TopoFlags::NON_MANIFOLD);
                    ufbxi_check_err!(
                        sc.error_view(),
                        vertex_indices_write.at(cur as usize).copied() == NO_INDEX,
                        "vertex_indices[cur] == UFBX_NO_INDEX"
                    );
                    vertex_indices_write.write_at(cur as usize, value_index);

                    let split: bool = is_edge_split(input, topo_view, cur);

                    // Looped: Add the face from the other side still if not split
                    if cur == end_edge && !split {
                        ufbxi_check_err!(
                            sc.error_view(),
                            sc.grow_inputs(num_inputs.wrapping_add(1)),
                            "ufbxi_grow_array_size((&sc->ator_tmp), sizeof(**(&sc->inputs)), (&sc->inputs), (&sc->inputs_cap), (num_inputs + 1))"
                        );
                        let f0 = value_at(face_value_bytes, cur_topo.face(), stride).as_ptr();
                        // C-parity: C does NOT refresh the local `inputs` from
                        // `sc->inputs` after this grow (unlike the paired grow
                        // below) — the stale pointer is written through
                        // verbatim.
                        // C-parity safety: the grow above sized `sc`'s array to at least
                        // `num_inputs + 1` slots, but this write goes through
                        // the pre-grow `inputs` local, so slot `num_inputs` is
                        // live only when the grow did not reallocate
                        // (`inputs_cap == num_inputs` on entry is reachable,
                        // making the pointer stale) — the upstream
                        // stale-pointer write is mirrored verbatim.
                        slots(inputs, num_inputs + 1)
                            .at(num_inputs)
                            .set_data(f0 as *const c_void);
                        start = NO_INDEX;
                        num_inputs += 1;
                        break;
                    }

                    // Add the edge crease, this also handles boundaries as they
                    // have an implicit crease of 1.0 using `ufbxi_edge_crease()`
                    let cur_crease = edge_crease(mesh, split, topo_view, cur);
                    if cur_crease > 0.0 {
                        total_crease += cur_crease;
                        if num_crease < 2 {
                            crease_input_indices[num_crease] = num_inputs;
                        }
                        num_crease += 1;
                    }

                    // Add the new edge and face to the sum
                    {
                        ufbxi_check_err!(
                            sc.error_view(),
                            sc.grow_inputs(num_inputs.wrapping_add(2)),
                            "ufbxi_grow_array_size((&sc->ator_tmp), sizeof(**(&sc->inputs)), (&sc->inputs), (&sc->inputs_cap), (num_inputs + 2))"
                        );
                        inputs = sc.inputs();

                        let e0: *const u8 = input
                            .value(input.indices.copy_at(cur_topo.next() as usize))
                            .as_ptr();
                        let f0 = value_at(face_value_bytes, cur_topo.face(), stride).as_ptr();

                        let inputs = slots(inputs, num_inputs + 2);
                        inputs.at(num_inputs + 0).set_data(e0 as *const c_void);
                        inputs.at(num_inputs + 1).set_data(f0 as *const c_void);
                        num_inputs += 2;
                    }
                    valence += 1;

                    // If we landed at a split edge advance to the next one
                    // and continue from there in the outer loop
                    if split {
                        start = catch_topo_next_vertex_edge_run(None, topo_view, cur);
                        num_split += 1;
                        break;
                    }
                }
            }

            if start == original_start {
                start = NO_INDEX;
            }

            let inputs_run = slots(inputs, num_inputs);

            // Weights for various subdivision masks
            let fe_weight: Real = 1.0 / (valence.wrapping_mul(valence) as Real);
            let v_weight: Real = (valence.wrapping_sub(2) as Real) / (valence as Real);

            // Select the right subdivision mask depending on valence and crease
            if num_crease > 2
                || (sharp_corners && valence == 2 && (num_split > 0 || on_boundary))
                || (sharp_splits && (num_split > 0 || on_boundary))
                || sharp_all
                || non_manifold
            {
                // Corner: Copy as-is
                inputs_run.write_at(
                    0,
                    SubdivideInput {
                        data: v0 as *const c_void,
                        weight: 1.0,
                    },
                );
                num_inputs = 1;
            } else if num_crease == 2 {
                // Boundary: Interpolate edge
                total_crease *= 0.5;
                // Explicit min/max mirror the C source; `f64::clamp` differs on NaN
                // (and panics if min > max), so it is not a faithful substitute.
                #[allow(clippy::manual_clamp)]
                if total_crease < 0.0 {
                    total_crease = 0.0;
                }
                if total_crease > 1.0 {
                    total_crease = 1.0;
                }

                inputs_run
                    .at(0)
                    .set_weight(v_weight * (1.0 - total_crease) + 0.75 * total_crease);
                let few: Real = fe_weight * (1.0 - total_crease);
                let mut i: usize = 1;
                while i < num_inputs {
                    inputs_run.at(i).set_weight(few);
                    i += 1;
                }

                // Add weight to the creased edges
                // `crease_input_indices[0]`/`[1]` were recorded as input slot
                // indices below `num_inputs`, so both are inside the run.
                let crease_input_0 = inputs_run.at(crease_input_indices[0]);
                crease_input_0.set_weight(crease_input_0.weight() + 0.125 * total_crease);
                let crease_input_1 = inputs_run.at(crease_input_indices[1]);
                crease_input_1.set_weight(crease_input_1.weight() + 0.125 * total_crease);
            } else {
                // Regular: Weighted sum with the accumulated edge/face points
                inputs_run.at(0).set_weight(v_weight);
                let mut i: usize = 1;
                while i < num_inputs {
                    inputs_run.at(i).set_weight(fe_weight);
                    i += 1;
                }
            }

            if mesh.vertex_crease().exists() {
                let mut v: Real = get_vertex_real(mesh.vertex_crease(), original_start as usize);
                v *= 10.0 as Real;
                if v > 0.0 {
                    if v > 1.0 {
                        v = 1.0;
                    }

                    let iv: Real = 1.0 - v;
                    let input_0 = inputs_run.at(0);
                    input_0.set_weight(1.0 * v + (input_0.weight()) * iv);
                    let mut i: usize = 1;
                    while i < num_inputs {
                        let input_i = inputs_run.at(i);
                        input_i.set_weight(input_i.weight() * iv);
                        i += 1;
                    }
                }
            }

            // C: `#if defined(UFBX_REGRESSION)`
            #[cfg(feature = "regression")]
            {
                let mut total_weight: Real = 0.0;
                let mut i: usize = 0;
                while i < num_inputs {
                    total_weight += inputs_run.at(i).weight();
                    i += 1;
                }
                // C subtracts in `ufbx_real`, then `ufbx_fabs` (double-only)
                // promotes; `0.001f` promotes to double for the compare.
                ufbx_assert!(
                    crate::native::platform::math::fabs((total_weight - 1.0) as f64)
                        < 0.001f32 as f64
                );
            }

            ufbxi_check_err!(
                sc.error_view(),
                sum(
                    value_at(vertex_values_write, value_index, stride),
                    slots(inputs, num_inputs)
                ),
                "sum_fn(sum_user, dst, inputs, num_inputs)"
            );
        }
        vi += 1;
    }

    // Copy non-manifold vertex values as-is
    let mut old_ix: usize = 0;
    while old_ix < mesh.num_indices() {
        let mut ix: u32 = vertex_indices_write.copy_at(old_ix);
        if ix == NO_INDEX {
            ix = num_vertex_values as u32;
            num_vertex_values += 1;
            vertex_indices_write.write_at(old_ix, ix);
            let src: *const u8 = input.value(input.indices.copy_at(old_ix)).as_ptr();
            let dst = value_at(vertex_values_write, ix, stride);

            slots(inputs, 1).write_at(
                0,
                SubdivideInput {
                    data: src as *const c_void,
                    weight: 1.0,
                },
            );
            ufbxi_check_err!(
                sc.error_view(),
                sum(dst, slots(inputs, 1)),
                "sum_fn(sum_user, dst, inputs, 1)"
            );
        }
        old_ix += 1;
    }

    ufbx_assert!(num_vertex_values <= mesh.num_indices());
    let num_values: usize = num_edge_values
        .wrapping_add(mesh.num_faces())
        .wrapping_add(num_vertex_values);
    let new_values = push_value_bytes(sc.result_view(), stride, num_values.wrapping_add(1));
    ufbxi_check_err!(sc.error_view(), new_values.is_some(), "new_values");
    let new_values = new_values.unwrap();

    // C: `memset(new_values, 0, stride);` / `new_values = (char*)new_values + stride;`
    for i in 0..stride {
        new_values.write_at(i, 0);
    }
    let num_copied_value_bytes = num_values.wrapping_mul(stride);
    let new_values = new_values.subrun(stride, num_copied_value_bytes);
    new_values.copy_from(value_bytes.subrun(0, num_copied_value_bytes));

    let (new_indices, num_new_indices) = if !input.ignore_indices {
        let num_new_indices = mesh.num_indices().wrapping_mul(4);
        let new_indices = sc.result_view().push_run::<u32>(num_new_indices);
        ufbxi_check_err!(sc.error_view(), new_indices.is_some(), "new_indices");
        let new_indices = new_indices.unwrap();

        let face_start: u32 = 0;
        let edge_start: u32 = face_start.wrapping_add(mesh.num_faces() as u32);
        let vert_start: u32 = edge_start.wrapping_add(num_edge_values as u32);
        let mut ix: usize = 0;
        while ix < mesh.num_indices() {
            let topo_edge = topo_view.at(ix);
            let quad = ix.wrapping_mul(4);
            new_indices.write_at(
                quad,
                vert_start.wrapping_add(vertex_indices_write.copy_at(ix)),
            );
            new_indices.write_at(
                quad.wrapping_add(1),
                edge_start.wrapping_add(edge_indices.copy_at(ix)),
            );
            new_indices.write_at(
                quad.wrapping_add(2),
                face_start.wrapping_add(topo_edge.face()),
            );
            // C reads `topo[ix].prev` for the fourth assignment, after the
            // first three destination stores.
            let prev = topo_edge.prev() as usize;
            assert!(prev < mesh.num_indices());
            new_indices.write_at(
                quad.wrapping_add(3),
                edge_start.wrapping_add(edge_indices.copy_at(prev)),
            );
            ix += 1;
        }
        (new_indices, num_new_indices)
    } else {
        (Run::empty(), 0)
    };

    *output = SubdivideLayerOutput {
        values: new_values,
        num_values,
        indices: new_indices,
        num_indices: num_new_indices,
        unique_per_vertex,
    };

    Ok(())
}

// ufbx.c:29562-29587 `ufbxi_subdivide_attrib`
// Safe `fn`: the attribute arrives as a view; the residual raw ops initialize
// and mint views over the two `MaybeUninit` locals this fn owns. Completed
// output fields and attribute list headers use checked view accessors.
#[cfg(feature = "subdivision")]
#[inline(never)]
pub(crate) fn subdivide_attrib(
    sc: &SubdivideContext,
    attrib: &View<VertexAttrib>,
    boundary: SubdivisionBoundary,
    check_split_data: bool,
) -> Result<(), crate::native::error::Fail> {
    if !attrib.exists() {
        return Ok(());
    }

    ufbx_assert!(attrib.value_reals() >= 2 && attrib.value_reals() <= 4);

    let stride = attrib.value_reals().wrapping_mul(size_of::<Real>());
    // SAFETY: an existing attribute's value list holds `values.count` elements of
    // `value_reals` reals each, the type the matching `REAL_SUM_FNS` entry sums.
    let values = unsafe {
        Run::<u8, Const>::from_const_raw_parts(
            attrib.values().data as *const u8,
            attrib.values().count.wrapping_mul(stride),
        )
    };
    let input = SubdivideLayerInput {
        sum_fn: REAL_SUM_FNS[attrib.value_reals() - 1],
        sum_user: core::ptr::null_mut(),
        values,
        indices: Run::from_list(attrib.indices_view()).as_const(),
        stride,
        boundary,
        check_split_data,
        ignore_indices: false,
    };

    let mut output = SubdivideLayerOutput {
        values: Run::empty(),
        num_values: 0,
        indices: Run::empty(),
        num_indices: 0,
        unique_per_vertex: false,
    }; // ufbxi_uninit
    subdivide_layer(sc, &mut output, &input)?;

    attrib
        .values_view()
        .set_data(output.values.as_mut_ptr().cast());
    attrib.values_view().set_count(output.num_values);
    attrib.indices_view().set_run(output.indices);

    Ok(())
}

// ufbx.c:29589-29601 `ufbxi_subdivision_copy_weights`
// Safe `fn`: source ranges and weights arrive as viewed lists, every stored
// span is bounds-checked, and the sole raw mint covers the fresh destination
// run initialized below.
#[cfg(feature = "subdivision")]
#[inline(never)]
pub(crate) fn subdivision_copy_weights<'a, RM: Mode, WM: Mode>(
    sc: &'a SubdivideContext,
    ranges: &View<List<SubdivisionWeightRange>, RM>,
    weights: &View<List<SubdivisionWeight>, WM>,
) -> Option<Run<'a, SubdivisionVertexWeights>> {
    let dst = sc
        .tmp_view()
        .push_run::<SubdivisionVertexWeights>(ranges.count());
    ufbxi_check_return_err!(sc.error_view(), dst.is_some(), None, "dst");
    let dst = dst.unwrap();
    let weights_run = Run::from_list(weights);

    // C: `ufbxi_nounroll for (size_t i = 0; i != ranges.count; i++)`
    let mut i: usize = 0;
    while i != ranges.count() {
        let range = ranges.at(i);
        let weight_span =
            weights_run.subrun(range.weight_begin() as usize, range.num_weights() as usize);
        let out = dst.at(i);
        // The C-shaped carrier stores a mutable-typed pointer, but this borrowed
        // source span remains frozen and every downstream consumer reads it.
        // SAFETY: the bounded span of the source list, which outlives this level's
        // temporary records; they are only ever read through.
        let weights =
            unsafe { List::from_raw_parts(weight_span.as_ptr().cast_mut(), weight_span.len()) };
        out.weights_view().set(weights);
        i += 1;
    }

    Some(dst)
}

// ufbx.c:29603-29617 `ufbxi_init_source_vertex_weights`
#[cfg(feature = "subdivision")]
#[inline(never)]
pub(crate) fn init_source_vertex_weights(
    sc: &SubdivideContext,
    num_vertices: usize,
) -> Option<Run<'_, SubdivisionVertexWeights>> {
    let (dst, weights) = (
        sc.tmp_view()
            .push_run::<SubdivisionVertexWeights>(num_vertices),
        sc.tmp_view().push_run::<SubdivisionWeight>(num_vertices),
    );
    ufbxi_check_return_err!(
        sc.error_view(),
        dst.is_some() && weights.is_some(),
        None,
        "dst && weights"
    );
    let (dst, weights) = (dst.unwrap(), weights.unwrap());

    // C: `ufbxi_nounroll for (size_t i = 0; i != num_vertices; i++)`
    let mut i: usize = 0;
    while i != num_vertices {
        let out = dst.at(i);
        out.weights_view().set_run(weights.subrun(i, 1));
        let weight = weights.at(i);
        weight.set_index(i as u32);
        weight.set_weight(1.0);
        i += 1;
    }

    Some(dst)
}

// ufbx.c:29619-29644 `ufbxi_init_skin_weights`
#[cfg(feature = "subdivision")]
#[inline(never)]
pub(crate) fn init_skin_weights<'a, M: Mode>(
    sc: &'a SubdivideContext,
    num_vertices: usize,
    skin: &View<SkinDeformer, M>,
) -> Option<Run<'a, SubdivisionVertexWeights>> {
    let dst = sc
        .tmp_view()
        .push_run::<SubdivisionVertexWeights>(num_vertices);
    ufbxi_check_return_err!(sc.error_view(), dst.is_some(), None, "dst");
    let dst = dst.unwrap();

    let vertices = skin.vertices_view();
    let source_weights = Run::from_list(skin.weights_view());
    assert!(num_vertices <= vertices.count());

    let mut i: usize = 0;
    while i < num_vertices {
        ufbxi_dev_assert!(i < skin.vertices().count);
        let vertex = vertices.copy_at(i);
        let num_weights: usize = min_sz(sc.max_vertex_weights(), vertex.num_weights as usize);

        let weights = sc.tmp_view().push_run::<SubdivisionWeight>(num_weights);
        // C: `ufbxi_check_err(&sc->error, weights);` — pointer-returning
        // function, so the C macro's `return 0` is NULL here.
        ufbxi_check_return_err!(sc.error_view(), weights.is_some(), None, "weights");
        let weights = weights.unwrap();

        let weight_begin = vertex.weight_begin as usize;
        let source_span = source_weights.subrun(weight_begin, num_weights);

        let out = dst.at(i);
        out.weights_view().set_run(weights);
        // C: `ufbxi_nounroll for (size_t wi = 0; wi != num_weights; wi++)`
        let mut wi: usize = 0;
        while wi != num_weights {
            let skin_weight = source_span.at(wi);
            let cluster_index = skin_weight.cluster_index();
            ufbxi_check_return_err!(
                sc.error_view(),
                cluster_index <= i32::MAX as u32,
                None,
                "skin_weights[wi].cluster_index <= INT32_MAX"
            );
            let weight = weights.at(wi);
            weight.set_index(skin_weight.cluster_index());
            weight.set_weight(skin_weight.weight());
            wi += 1;
        }
        i += 1;
    }

    Some(dst)
}

// ufbx.c:29646-29692 `ufbxi_subdivide_weights`
#[cfg(feature = "subdivision")]
#[inline(never)]
/// # Safety
/// `src` must address at least `sc.src_mesh.num_vertices` contiguous initialized
/// `SubdivisionVertexWeights` records that stay alive, unmoved and frozen
/// throughout layer subdivision. `sc.src_mesh.vertex_indices` indexes that run
/// at `size_of::<SubdivisionVertexWeights>()` stride. Each record's `weights`
/// must likewise address `num_weights` contiguous initialized entries that stay
/// alive, unmoved and frozen while the weight callback reads them. These nested
/// relational promises are not carried by the parameter types.
pub(crate) fn subdivide_weights(
    sc: &SubdivideContext,
    ranges: &ListView<SubdivisionWeightRange>,
    weights: &ListView<SubdivisionWeight>,
    src: Option<Run<'_, SubdivisionVertexWeights>>,
) -> Result<(), crate::native::error::Fail> {
    ufbxi_check_err!(sc.error_view(), src.is_some(), "src");
    let src = src.unwrap();
    // SAFETY: the run's own initialized records, viewed as untyped bytes; the values
    // `subdivide_sum_vertex_weights` reads.
    let values = unsafe {
        Run::<u8, Const>::from_const_raw_parts(
            src.as_ptr() as *const u8,
            src.len() * size_of::<SubdivisionVertexWeights>(),
        )
    };

    let input = SubdivideLayerInput {
        sum_fn: Some(subdivide_sum_vertex_weights),
        sum_user: (sc as *const SubdivideContext) as *mut c_void,
        values,
        indices: Run::from_list(sc.src_mesh_view().vertex_indices_view()).as_const(),
        stride: size_of::<SubdivisionVertexWeights>(),
        boundary: sc.opts_view().boundary(),
        check_split_data: false,
        ignore_indices: true,
    };

    sc.set_total_weights(0);

    let mut output = SubdivideLayerOutput {
        values: Run::empty(),
        num_values: 0,
        indices: Run::empty(),
        num_indices: 0,
        unique_per_vertex: false,
    }; // ufbxi_uninit
    subdivide_layer(sc, &mut output, &input)?;

    let num_vertices: usize = output.num_values;
    ufbx_assert!(
        num_vertices
            == sc
                .dst_mesh_view()
                .vertex_position_view()
                .values_view()
                .count()
    );

    let dst_ranges = sc
        .result_view()
        .push_run::<SubdivisionWeightRange>(num_vertices);
    let dst_weights = sc
        .result_view()
        .push_run::<SubdivisionWeight>(sc.total_weights());
    // C-parity: upstream checks the OUT parameters `ranges && weights`, not the
    // freshly pushed `dst_ranges && dst_weights` (ufbx.c:29671); both call
    // sites pass the address of a list field, so the condition holds for every
    // caller and the reference parameters carry it in the type.

    // C-parity: neither push is checked upstream (a failure faults on the first write).
    let (dst_ranges, dst_weights) = (dst_ranges.unwrap(), dst_weights.unwrap());
    // SAFETY: `subdivide_sum_vertex_weights` wrote `num_vertices` records of this type
    // into the output, which the push aligned for any type.
    let src_weights = unsafe {
        Run::<SubdivisionVertexWeights>::from_raw_parts(
            output
                .values
                .as_mut_ptr()
                .cast::<SubdivisionVertexWeights>(),
            num_vertices,
        )
    };

    let mut weight_offset: usize = 0;
    let mut vi: usize = 0;
    while vi < num_vertices {
        let ws = Run::from_list(src_weights.at(vi).weights_view());
        ufbxi_check_err!(
            sc.error_view(),
            (u32::MAX as usize).wrapping_sub(weight_offset) >= ws.len(),
            "(size_t)UINT32_MAX - weight_offset >= ws.len()"
        );

        dst_ranges.write_at(
            vi,
            SubdivisionWeightRange {
                weight_begin: weight_offset as u32,
                num_weights: ws.len() as u32,
            },
        );
        dst_weights.subrun(weight_offset, ws.len()).copy_from(ws);
        weight_offset = weight_offset.wrapping_add(ws.len());
        vi += 1;
    }

    ranges.set_run(dst_ranges);
    weights.set_run(dst_weights);

    Ok(())
}

// ufbx.c:29694-29727 `ufbxi_subdivide_vertex_crease`
// Safe `fn`: both crease attributes arrive as views; source reads use checked
// list access and the fresh destination runs use bounds-checked writes.
#[cfg(feature = "subdivision")]
#[inline(never)]
pub(crate) fn subdivide_vertex_crease<M: Mode>(
    sc: &SubdivideContext,
    dst: &View<VertexReal>,
    src: &View<VertexReal, M>,
) -> Result<(), crate::native::error::Fail> {
    let src_indices: usize = src.indices().count;
    let src_values: usize = src.values().count;

    let dst_values = sc
        .result_view()
        .push_run::<Real>(src_values.wrapping_add(1));
    ufbxi_check_err!(sc.error_view(), dst_values.is_some(), "dst->values.data");
    let dst_values = dst_values.unwrap();
    dst.values_view().set_run(dst_values);
    dst_values.write_at(src_values, 0.0);

    let dst_indices = sc
        .result_view()
        .push_run::<u32>(src_indices.wrapping_mul(4));
    ufbxi_check_err!(sc.error_view(), dst_indices.is_some(), "dst->indices.data");
    let dst_indices = dst_indices.unwrap();
    dst.indices_view().set_run(dst_indices);

    // Reduce the amount of vertex crease on each iteration
    // C: `ufbxi_nounroll for (size_t i = 0; i < src_values; i++)`
    let mut i: usize = 0;
    while i < src_values {
        let mut crease = src.values_view().copy_at(i);
        // C: `0.999f` / `0.1f` are `float` literals widened to `ufbx_real`.
        if crease < 0.999f32 as Real {
            crease -= 0.1f32 as Real;
        }
        if crease < 0.0 {
            crease = 0.0;
        }
        dst_values.write_at(i, crease);
        i += 1;
    }

    // Write the crease at the vertex corner and zero (at `src_values`) on other ones
    let zero_index: u32 = src_values as u32;
    // C: `ufbxi_nounroll for (size_t i = 0; i < src_indices; i++)`
    let mut i: usize = 0;
    while i < src_indices {
        let quad = i.wrapping_mul(4);
        dst_indices.write_at(quad, src.indices_view().copy_at(i));
        dst_indices.write_at(quad.wrapping_add(1), zero_index);
        dst_indices.write_at(quad.wrapping_add(2), zero_index);
        dst_indices.write_at(quad.wrapping_add(3), zero_index);
        i += 1;
    }

    Ok(())
}

// Normal arrays are initialized mutable list runs. Read each value by copy
// before replacing the same slot, matching the element-at-a-time C walk.
#[cfg(feature = "subdivision")]
fn normalize_vec3_list(values: &ListView<Vec3>) {
    let dst = Run::from_list(values);
    let mut i: usize = 0;
    while i < dst.len() {
        dst.write_at(i, slow_normalize3(&values.copy_at(i)));
        i += 1;
    }
}

// ufbx.c:29729-30034 `ufbxi_subdivide_mesh_level`
// Stays `unsafe fn`: the mesh fields run through `MeshView`, but topology
// construction and subdivision-weight propagation consume raw source runs
// whose relational validity comes from the source mesh/subdivision data.
// Source face ranges must also tile `num_indices` so topology construction is
// valid and the optional replicated face-attribute runs are fully initialized;
// the narrow blocks below cite their local obligations.
#[cfg(feature = "subdivision")]
#[inline(never)]
pub(crate) fn subdivide_mesh_level(
    sc: &SubdivideContext,
) -> Result<(), crate::native::error::Fail> {
    let mesh: &MeshView = sc.src_mesh_view();
    let result: &MeshView = sc.dst_mesh_view();

    // C: `*result = *mesh;` — struct assignment (memcpy).
    result.write_value(mesh.copied());

    let topo = sc.tmp_view().push_run::<TopoEdge>(mesh.num_indices());
    ufbxi_check_err!(sc.error_view(), topo.is_some(), "topo");
    let topo = topo.unwrap();
    compute_topology(mesh, topo);
    sc.topo_view().set_run(topo);
    let topo_view: Run<'_, TopoEdge, Const> = topo.as_const();

    subdivide_attrib(
        sc,
        result.vertex_position().attrib_view(),
        sc.opts_view().boundary(),
        false,
    )?;

    result.vertex_uv().set_zero();
    result.vertex_tangent().set_zero();
    result.vertex_bitangent().set_zero();
    result.vertex_color().set_zero();

    // The set-list views serve the arena copies, checked walks and guarded
    // first-element reads below.
    let uv_sets = result.uv_sets_view();
    let color_sets = result.color_sets_view();

    ufbxi_check_err!(
        sc.error_view(),
        uv_sets.push_dup(sc.result_view()),
        "result->uv_sets.data"
    );

    ufbxi_check_err!(
        sc.error_view(),
        color_sets.push_dup(sc.result_view()),
        "result->color_sets.data"
    );

    // C: `ufbxi_for_list(ufbx_uv_set, set, result->uv_sets)`
    {
        for set in Run::from_list(uv_sets).iter() {
            subdivide_attrib(
                sc,
                set.vertex_uv().attrib_view(),
                sc.opts_view().uv_boundary(),
                true,
            )?;
            if sc.opts_view().interpolate_tangents() {
                subdivide_attrib(
                    sc,
                    set.vertex_tangent().attrib_view(),
                    sc.opts_view().uv_boundary(),
                    true,
                )?;
                subdivide_attrib(
                    sc,
                    set.vertex_bitangent().attrib_view(),
                    sc.opts_view().uv_boundary(),
                    true,
                )?;
            } else {
                set.vertex_tangent().set_zero();
                set.vertex_bitangent().set_zero();
            }
        }
    }

    // C: `ufbxi_for_list(ufbx_color_set, set, result->color_sets)`
    {
        for set in Run::from_list(color_sets).iter() {
            subdivide_attrib(
                sc,
                set.vertex_color().attrib_view(),
                sc.opts_view().uv_boundary(),
                true,
            )?;
        }
    }

    if uv_sets.count() > 0 {
        // C: struct assignments from `uv_sets.data[0]`.
        let set0 = uv_sets.at(0);
        result.set_vertex_uv(set0.vertex_uv().copied());
        result.set_vertex_bitangent(set0.vertex_bitangent().copied());
        result.set_vertex_tangent(set0.vertex_tangent().copied());
    }
    if color_sets.count() > 0 {
        let set0 = color_sets.at(0);
        result.set_vertex_color(set0.vertex_color().copied());
    }

    if sc.opts_view().interpolate_normals() && !sc.opts_view().ignore_normals() {
        subdivide_attrib(
            sc,
            result.vertex_normal().attrib_view(),
            sc.opts_view().boundary(),
            true,
        )?;
        // C: `ufbxi_for_list(ufbx_vec3, normal, result->vertex_normal.values)`
        normalize_vec3_list(result.vertex_normal().values_view());
        if mesh.skinned_normal().values().data == mesh.vertex_normal().values().data {
            result.set_skinned_normal(result.vertex_normal().copied());
        } else {
            subdivide_attrib(
                sc,
                result.skinned_normal().attrib_view(),
                sc.opts_view().boundary(),
                true,
            )?;
            // C: `ufbxi_for_list(ufbx_vec3, normal, result->skinned_normal.values)`
            normalize_vec3_list(result.skinned_normal().values_view());
        }
    }

    if result.vertex_crease().exists() {
        subdivide_vertex_crease(sc, result.vertex_crease(), mesh.vertex_crease())?;
    }

    if mesh.skinned_position().values().data == mesh.vertex_position().values().data {
        result.set_skinned_position(result.vertex_position().copied());
    } else {
        subdivide_attrib(
            sc,
            result.skinned_position().attrib_view(),
            sc.opts_view().boundary(),
            false,
        )?;
    }

    let result_sub = sc.result_view().push_zero_one::<SubdivisionResult>();
    ufbxi_check_err!(sc.error_view(), result_sub.is_some(), "result_sub");
    let result_sub: &View<SubdivisionResult> = result_sub.unwrap();
    // SAFETY: `result_sub` is the fresh non-null result-arena push above, so the
    // view carries that buffer's write-capable provenance, and the result arena
    // outlives the destination mesh the ref is stored into (`to_ref` contract).
    result.set_subdivision_result(Some(unsafe { result_sub.to_ref() }));

    if sc.opts_view().evaluate_source_vertices() || sc.opts_view().evaluate_skin_weights() {
        // The source mesh's previous-level result is read-only in this scope, so
        // it is viewed `Const` (the frozen tag holds: every write below targets
        // `result_sub`, a distinct fresh allocation).
        let mesh_sub_view: Option<&View<SubdivisionResult, Const>> =
            mesh.subdivision_result().map(|sub| sub.view::<Const>());

        let mut skin: Option<&View<SkinDeformer>> = None;
        if sc.opts_view().evaluate_skin_weights() {
            if mesh.skin_deformers().count > 0 {
                ufbxi_check_err!(
                    sc.error_view(),
                    sc.opts_view().skin_deformer_index() < mesh.skin_deformers().count,
                    "sc->opts.skin_deformer_index < mesh->skin_deformers.count"
                );
                skin = Some(
                    mesh.skin_deformers_view()
                        .at(sc.opts_view().skin_deformer_index()),
                );
            }
        }

        let mut max_weights: usize = 0;
        if sc.opts_view().evaluate_source_vertices() {
            max_weights = max_sz(max_weights, mesh.num_vertices());
        }
        if let Some(skin_view) = skin {
            max_weights = max_sz(max_weights, skin_view.clusters().count);
        }

        let tmp_vertex_weights = sc.tmp_view().push_zero_run::<Real>(mesh.num_vertices());
        let tmp_weights = sc.tmp_view().push_run::<SubdivisionWeight>(max_weights);
        ufbxi_check_err!(
            sc.error_view(),
            tmp_vertex_weights.is_some() && tmp_weights.is_some(),
            "sc->tmp_vertex_weights && sc->tmp_weights"
        );
        sc.tmp_vertex_weights_view()
            .set_run(tmp_vertex_weights.unwrap());
        sc.tmp_weights_view().set_run(tmp_weights.unwrap());

        if sc.opts_view().evaluate_source_vertices() {
            sc.set_max_vertex_weights(if sc.opts_view().max_source_vertices() != 0 {
                sc.opts_view().max_source_vertices()
            } else {
                usize::MAX
            });

            let weights: Option<Run<'_, SubdivisionVertexWeights>>;
            if let Some(sub) = mesh_sub_view.filter(|sub| sub.source_vertex_ranges().count > 0) {
                weights = subdivision_copy_weights(
                    sc,
                    sub.source_vertex_ranges_view(),
                    sub.source_vertex_weights_view(),
                );
            } else {
                weights = init_source_vertex_weights(sc, mesh.num_vertices());
            }

            subdivide_weights(
                sc,
                result_sub.source_vertex_ranges_view(),
                result_sub.source_vertex_weights_view(),
                weights,
            )?;
        }

        if let Some(skin_view) = skin {
            sc.set_max_vertex_weights(if sc.opts_view().max_skin_weights() != 0 {
                sc.opts_view().max_skin_weights()
            } else {
                usize::MAX
            });

            let weights: Option<Run<'_, SubdivisionVertexWeights>>;
            // C-parity: the guard reads `source_vertex_ranges` here too
            // (ufbx.c:29848), not `skin_cluster_ranges`.
            if let Some(sub) = mesh_sub_view.filter(|sub| sub.source_vertex_ranges().count > 0) {
                weights = subdivision_copy_weights(
                    sc,
                    sub.skin_cluster_ranges_view(),
                    sub.skin_cluster_weights_view(),
                );
            } else {
                weights = init_skin_weights(sc, mesh.num_vertices(), skin_view);
            }

            subdivide_weights(
                sc,
                result_sub.skin_cluster_ranges_view(),
                result_sub.skin_cluster_weights_view(),
                weights,
            )?;
        }
    }

    // The quad-subdivision counts derive from the source `num_indices`.
    result.set_num_vertices(result.vertex_position().values().count);
    result.set_num_indices(mesh.num_indices().wrapping_mul(4));
    result.set_num_faces(mesh.num_indices());
    result.set_num_triangles(mesh.num_indices().wrapping_mul(2));

    let vertex_indices: &ListView<u32> = result.vertex_indices_view();
    vertex_indices.set_run(
        Run::from_list(result.vertex_position().indices_view()).subrun(0, result.num_indices()),
    );
    let vertices: &ListView<Vec3> = result.vertices_view();
    vertices.set_run(
        Run::from_list(result.vertex_position().values_view()).subrun(0, result.num_vertices()),
    );

    let num_faces = result.num_faces();
    let faces_write = sc.result_view().push_run::<Face>(num_faces);
    ufbxi_check_err!(sc.error_view(), faces_write.is_some(), "result->faces.data");
    let faces_write = faces_write.unwrap();

    let mut i: usize = 0;
    while i < num_faces {
        let face = faces_write.at(i);
        face.set_index_begin(i.wrapping_mul(4) as u32);
        face.set_num_indices(4);
        i += 1;
    }
    result.faces_view().set_run(faces_write);

    if !mesh.edges().data.is_null() {
        let edges: &ListView<Edge> = result.edges_view();
        let edge_crease: &ListView<Real> = result.edge_crease_view();
        let edge_smoothing: &ListView<bool> = result.edge_smoothing_view();
        let edge_visibility: &ListView<bool> = result.edge_visibility_view();

        result.set_num_edges(
            mesh.num_edges()
                .wrapping_mul(2)
                .wrapping_add(result.num_faces()),
        );
        let run = sc.result_view().push_run::<Edge>(result.num_edges());
        ufbxi_check_err!(sc.error_view(), run.is_some(), "result->edges.data");
        edges.set_run(run.unwrap());

        if !mesh.edge_crease().data.is_null() {
            let run = sc.result_view().push_run::<Real>(result.num_edges());
            ufbxi_check_err!(sc.error_view(), run.is_some(), "result->edge_crease.data");
            edge_crease.set_run(run.unwrap());
        }
        if !mesh.edge_smoothing().data.is_null() {
            let run = sc.result_view().push_run::<bool>(result.num_edges());
            ufbxi_check_err!(
                sc.error_view(),
                run.is_some(),
                "result->edge_smoothing.data"
            );
            edge_smoothing.set_run(run.unwrap());
        }
        if !mesh.edge_visibility().data.is_null() {
            let run = sc.result_view().push_run::<bool>(result.num_edges());
            ufbxi_check_err!(
                sc.error_view(),
                run.is_some(),
                "result->edge_visibility.data"
            );
            edge_visibility.set_run(run.unwrap());
        }

        let mut di: usize = 0;
        let mut i: usize = 0;
        while i < mesh.num_edges() {
            let edge = mesh.edges_view().copy_at(i);
            let face_ix = topo_view.at(edge.a as usize).face();
            let face = mesh.faces_view().copy_at(face_ix as usize);
            let offset: u32 = edge.a.wrapping_sub(face.index_begin);
            let next: u32 = (offset.wrapping_add(1)) % face.num_indices;

            let a: u32 = (face.index_begin.wrapping_add(offset)).wrapping_mul(4);
            let b: u32 = (face.index_begin.wrapping_add(next)).wrapping_mul(4);

            let (e0, e1) = (edges.at(di + 0), edges.at(di + 1));
            e0.set_a(a);
            e0.set_b(a.wrapping_add(1));
            e1.set_a(b.wrapping_add(3));
            e1.set_b(b);

            if !mesh.edge_crease().data.is_null() {
                let mut crease = mesh.edge_crease_view().copy_at(i);
                // C: `0.999f` is a `float` literal; `(ufbx_real)0.1` is not.
                if crease < 0.999f32 as Real {
                    crease -= 0.1 as Real;
                }
                if crease < 0.0 {
                    crease = 0.0;
                }
                let run = Run::from_list(edge_crease);
                run.write_at(di + 0, crease);
                run.write_at(di + 1, crease);
            }

            if !mesh.edge_smoothing().data.is_null() {
                let smoothing = mesh.edge_smoothing_view().copy_at(i);
                let run = Run::from_list(edge_smoothing);
                run.write_at(di + 0, smoothing);
                run.write_at(di + 1, smoothing);
            }

            if !mesh.edge_visibility().data.is_null() {
                let visibility = mesh.edge_visibility_view().copy_at(i);
                let run = Run::from_list(edge_visibility);
                run.write_at(di + 0, visibility);
                run.write_at(di + 1, visibility);
            }

            di += 2;
            i += 1;
        }

        let mut fi: usize = 0;
        while fi < result.num_faces() {
            let e = edges.at(di);
            e.set_a(fi.wrapping_mul(4).wrapping_add(1) as u32);
            e.set_b(fi.wrapping_mul(4).wrapping_add(2) as u32);

            if !edge_crease.data().is_null() {
                Run::from_list(edge_crease).write_at(di, 0.0);
            }

            if !edge_smoothing.data().is_null() {
                Run::from_list(edge_smoothing).write_at(di + 0, true);
            }

            if !edge_visibility.data().is_null() {
                Run::from_list(edge_visibility).write_at(di + 0, false);
            }

            di += 1;
            fi += 1;
        }
    }

    let face_material: &ListView<u32> = result.face_material_view();
    let face_smoothing: &ListView<bool> = result.face_smoothing_view();
    let face_group: &ListView<u32> = result.face_group_view();
    let face_hole: &ListView<bool> = result.face_hole_view();
    let face_smoothing_mask: &ListView<u32> = result.face_smoothing_mask_view();

    if !mesh.face_material().data.is_null() {
        let run = sc.result_view().push_run::<u32>(result.num_faces());
        ufbxi_check_err!(sc.error_view(), run.is_some(), "result->face_material.data");
        face_material.set_run(run.unwrap());
    }
    if !mesh.face_smoothing().data.is_null() {
        let run = sc.result_view().push_run::<bool>(result.num_faces());
        ufbxi_check_err!(
            sc.error_view(),
            run.is_some(),
            "result->face_smoothing.data"
        );
        face_smoothing.set_run(run.unwrap());
    }
    if !mesh.face_group().data.is_null() {
        let run = sc.result_view().push_run::<u32>(result.num_faces());
        ufbxi_check_err!(sc.error_view(), run.is_some(), "result->face_group.data");
        face_group.set_run(run.unwrap());
    }
    if !mesh.face_hole().data.is_null() {
        let run = sc.result_view().push_run::<bool>(result.num_faces());
        ufbxi_check_err!(sc.error_view(), run.is_some(), "result->face_hole.data");
        face_hole.set_run(run.unwrap());
    }
    if !mesh.face_smoothing_mask().data.is_null() {
        let run = sc.result_view().push_run::<u32>(result.num_faces());
        ufbxi_check_err!(
            sc.error_view(),
            run.is_some(),
            "result->face_smoothing_mask.data"
        );
        face_smoothing_mask.set_run(run.unwrap());
    }

    if result.material_parts().count > 0 {
        let material_parts: &ListView<MeshPart> = result.material_parts_view();
        // A failed push is not checked here (see below); it leaves the list empty.
        let _ = material_parts.push_zero(sc.result_view(), material_parts.count());
        // C-parity: upstream checks `result->materials.data` here
        // (ufbx.c:29985), not the freshly pushed `material_parts.data`.
        ufbxi_check_err!(
            sc.error_view(),
            !result.materials().data.is_null(),
            "result->materials.data"
        );
    }

    let mut index_offset: usize = 0;
    let mut i: usize = 0;
    while i < mesh.num_faces() {
        let face = mesh.faces_view().copy_at(i);

        let mut mat: u32 = 0;
        if !mesh.face_material().data.is_null() {
            mat = mesh.face_material_view().copy_at(i);
            let run = Run::from_list(face_material);
            let mut ci: usize = 0;
            while ci < face.num_indices as usize {
                run.write_at(index_offset.wrapping_add(ci), mat);
                ci += 1;
            }
        }
        // C: `mat` is otherwise unused (assigned and read only in the branch).
        let _ = mat;
        if !mesh.face_smoothing().data.is_null() {
            let flag = mesh.face_smoothing_view().copy_at(i);
            let run = Run::from_list(face_smoothing);
            let mut ci: usize = 0;
            while ci < face.num_indices as usize {
                run.write_at(index_offset.wrapping_add(ci), flag);
                ci += 1;
            }
        }
        if !mesh.face_group().data.is_null() {
            let group = mesh.face_group_view().copy_at(i);
            let run = Run::from_list(face_group);
            let mut ci: usize = 0;
            while ci < face.num_indices as usize {
                run.write_at(index_offset.wrapping_add(ci), group);
                ci += 1;
            }
        }
        if !mesh.face_hole().data.is_null() {
            let flag = mesh.face_hole_view().copy_at(i);
            let run = Run::from_list(face_hole);
            let mut ci: usize = 0;
            while ci < face.num_indices as usize {
                run.write_at(index_offset.wrapping_add(ci), flag);
                ci += 1;
            }
        }
        if !mesh.face_smoothing_mask().data.is_null() {
            let mask = mesh.face_smoothing_mask_view().copy_at(i);
            let run = Run::from_list(face_smoothing_mask);
            let mut ci: usize = 0;
            while ci < face.num_indices as usize {
                run.write_at(index_offset.wrapping_add(ci), mask);
                ci += 1;
            }
        }
        index_offset = index_offset.wrapping_add(face.num_indices as usize);
        i += 1;
    }

    // Will be filled in by `ufbxi_finalize_mesh()`.
    result.vertex_first_index_view().truncate(0);

    finalize_mesh_material(sc.result_view(), sc.error_view(), result)?;
    finalize_mesh(sc.result_view(), sc.error_view(), result)?;
    update_face_groups(sc.result_view(), sc.error_view(), result, true)?;

    Ok(())
}

// ufbx.c:30036-30143 `ufbxi_subdivide_mesh_imp`
#[cfg(feature = "subdivision")]
#[inline(never)]
pub(crate) fn subdivide_mesh_imp(
    sc: &SubdivideContext,
    level: usize,
) -> Result<FinishedImp<MeshImp>, crate::native::error::Fail> {
    if sc.opts_view().boundary() as u32 == SubdivisionBoundary::Default as u32 {
        sc.opts_view()
            .set_boundary(sc.src_mesh_view().subdivision_boundary());
    }

    if sc.opts_view().uv_boundary() as u32 == SubdivisionBoundary::Default as u32 {
        sc.opts_view()
            .set_uv_boundary(sc.src_mesh_view().subdivision_uv_boundary());
    }

    // Initializing sc's own two allocators from sc's own error slot and sc's
    // own opts allocator descriptors, named by `'static` NUL-terminated
    // literals.
    // SAFETY: `sc`'s allocators report into `sc`'s own error slot, which lives
    // in the same context and so outlives every use of them.
    unsafe {
        init_ator(
            sc.error_mut_ptr(),
            sc.ator_tmp_view(),
            Some(sc.opts_view().temp_allocator_view()),
            c"temp",
        );
        init_ator(
            sc.error_mut_ptr(),
            sc.ator_result_view(),
            Some(sc.opts_view().result_allocator_view()),
            c"result",
        );
    }

    sc.result_view().set_unordered(true);
    sc.source_view().set_unordered(true);
    sc.tmp_view().set_unordered(true);

    // SAFETY: both empty scratch buffers are owned by `sc` and use its live,
    // initialized temp allocator until teardown.
    unsafe {
        sc.source_view().set_ator(sc.ator_tmp_mut_ptr());
        sc.tmp_view().set_ator(sc.ator_tmp_mut_ptr());
    }

    let mut i: usize = 1;
    while i < level {
        // SAFETY: `result` is empty at the start of this level. Its allocations
        // are moved into `source` before the header is zeroed and reused; the
        // temp allocator stays live through that ownership rotation.
        unsafe { sc.result_view().set_ator(sc.ator_tmp_mut_ptr()) };

        subdivide_mesh_level(sc)?;

        // C: `sc->src_mesh = sc->dst_mesh;` — struct assignment (memcpy).
        sc.src_mesh_view().write_value(sc.dst_mesh_view().copied());

        buf_free(sc.source_view());
        buf_free(sc.tmp_view());
        sc.set_source(sc.take_result());
        sc.result_view()
            .write_value(crate::native::zeroed::zeroed());
        i += 1;
    }

    // SAFETY: the prior intermediate result was moved to `source` and this
    // result header was zeroed. Final-level chunks are owned by the live result
    // allocator and transferred together with its state into the result imp.
    unsafe { sc.result_view().set_ator(sc.ator_result_mut_ptr()) };
    subdivide_mesh_level(sc)?;
    buf_free(sc.tmp_view());

    let mesh: &MeshView = sc.dst_mesh_view();

    // Subdivision always results in a mesh that consists only of quads
    mesh.set_max_face_triangles(2);
    mesh.set_num_empty_faces(0);
    mesh.set_num_point_faces(0);
    mesh.set_num_line_faces(0);

    if !sc.opts_view().interpolate_normals() {
        mesh.vertex_normal().set_zero();
        mesh.skinned_normal().set_zero();
    }

    if !sc.opts_view().interpolate_normals() && !sc.opts_view().ignore_normals() {
        let topo = sc.tmp_view().push_run::<TopoEdge>(mesh.num_indices());
        ufbxi_check_err!(sc.error_view(), topo.is_some(), "topo");
        let topo = topo.unwrap();
        compute_topology(mesh, topo);

        let normal_indices = sc.result_view().push_run::<u32>(mesh.num_indices());
        ufbxi_check_err!(sc.error_view(), normal_indices.is_some(), "normal_indices");
        let normal_indices = normal_indices.unwrap();

        let num_normals: usize =
            generate_normal_mapping_run(mesh, topo.as_const(), normal_indices, true);
        if num_normals == mesh.num_vertices() {
            mesh.skinned_normal().set_unique_per_vertex(true);
        }

        let normal_data = sc
            .result_view()
            .push_run::<Vec3>(num_normals.wrapping_add(1));
        ufbxi_check_err!(sc.error_view(), normal_data.is_some(), "normal_data");
        let normal_data = normal_data.unwrap();

        // C: `normal_data[0] = ufbx_zero_vec3; normal_data++;`
        normal_data.write_at(0, ZERO_VEC3);
        let normal_data = normal_data.subrun(1, num_normals);

        compute_normals_run(
            None,
            mesh,
            mesh.skinned_position(),
            normal_indices.as_const(),
            normal_data,
            sc.opts_view().normal_weighting(),
        );

        mesh.set_generated_normals(true);
        mesh.vertex_normal().set_exists(true);
        mesh.vertex_normal().values_view().set_run(normal_data);
        mesh.vertex_normal().indices_view().set_run(normal_indices);

        mesh.set_skinned_normal(mesh.vertex_normal().copied());
    }

    // SAFETY: `src_mesh_ptr` is the mesh handed to `ufbx_subdivide_mesh`, live
    // for the call by the public-API contract; `Const` because that pointer
    // traces to a public `*const Mesh` parameter, and nothing writes those bytes
    // while the view is held.
    let src_mesh: &View<Mesh, Const> = unsafe { View::<Mesh, Const>::from_ptr(sc.src_mesh_ptr()) };
    // SAFETY: when the source is an evaluated tessellated-NURBS mesh its wide
    // allocation is a `MeshImp`, otherwise it belongs to a scene whose
    // `SceneImp` owns it — the same discrimination C's `ufbxi_get_imp` calls
    // encode, and either parent outlives this call. `element.scene` is read as
    // bare pointer bits (`ref_ptr`), NOT as a `Ref`: a standalone tessellated
    // mesh never has it set, and C feeds the NULL into the same arithmetic.
    let parent: *mut Refcount = unsafe {
        if src_mesh.subdivision_evaluated() && src_mesh.from_tessellated_nurbs() {
            ImpHandle::<MeshImp>::from_payload(sc.src_mesh_ptr()).refcount_ptr()
        } else {
            ImpHandle::<SceneImp>::from_payload(ref_ptr(src_mesh.element().scene_ptr()))
                .refcount_ptr()
        }
    };

    // Patch sc's own destination mesh in place.
    patch_mesh_reals(mesh);

    sc.set_imp(sc.result_view().push::<MeshImp>(1));
    ufbxi_check_err!(sc.error_view(), !sc.imp().is_null(), "sc->imp");

    // `subdivide_mesh_level` always installs a `SubdivisionResult` on the destination.
    let dst_sub: &View<SubdivisionResult> = mesh.subdivision_result().unwrap().view();
    dst_sub.set_result_memory_used(sc.ator_result_view().current_size());
    dst_sub.set_temp_memory_used(sc.ator_tmp_view().current_size());
    dst_sub.set_result_allocs(sc.ator_result_view().num_allocs());
    dst_sub.set_temp_allocs(sc.ator_tmp_view().num_allocs());

    // C: `ufbxi_init_ref(...)` / `sc->imp->magic = ...` / `sc->imp->mesh =
    // sc->dst_mesh` / `sc->imp->refcount.ator = sc->ator_result` /
    // `sc->imp->refcount.buf = sc->result` — the shared imp-finalization group.
    //
    // SAFETY: `sc.imp()` is the fresh non-null push just checked and the last
    // allocation of `sc->result`, so filling its header writes our own
    // allocation; `parent` is the live owner picked above; and `mesh.get()`
    // addresses sc's own `Mesh` slot, a distinct allocation from the pushed imp.
    let finished_imp = unsafe {
        finish_imp(
            sc.imp(),
            parent,
            mesh.get(),
            sc.ator_result(),
            sc.take_result(),
        )
    };

    // C: `sc->imp->mesh.subdivision_evaluated = true;`
    finished_imp.payload_view().set_subdivision_evaluated(true);

    Ok(finished_imp)
}

// ufbx.c:30145-30176 `ufbxi_subdivide_mesh`
#[cfg(feature = "subdivision")]
#[inline(never)]
pub(crate) unsafe fn subdivide_mesh(
    mesh: *const Mesh,
    level: usize,
    user_opts: *const RawSubdivideOpts,
) -> Result<*mut Mesh, Error> {
    // C: `ufbxi_subdivide_context sc = { 0 };`
    // C: `ufbxi_subdivide_context sc = { 0 };`
    let sc = SubdivideContext(core::cell::UnsafeCell::new(core::mem::MaybeUninit::zeroed()));
    let sc = &sc;
    if !user_opts.is_null() {
        // C: `sc->opts = *user_opts;` — struct assignment (memcpy).
        // SAFETY: `user_opts` is a non-null live `RawSubdivideOpts` (caller
        // contract); `opts_mut_ptr()` is `sc`'s own distinct opts slot, so the
        // one-element copy is non-overlapping.
        unsafe { core::ptr::copy_nonoverlapping(user_opts, sc.opts_mut_ptr(), 1) };
    }

    sc.set_src_mesh_ptr(mesh as *mut Mesh);
    // C: `sc->src_mesh = *mesh;` — struct assignment (memcpy).
    // SAFETY: `mesh` points to a live `Mesh` (caller contract); `src_mesh_mut_ptr`
    // is `sc`'s own distinct source slot, so the one-element copy is
    // non-overlapping.
    unsafe { core::ptr::copy_nonoverlapping(mesh, sc.src_mesh_mut_ptr(), 1) };

    // C: `int ok = ufbxi_subdivide_mesh_imp(sc, level);` — on success the
    // `FinishedImp` carries the finished imp through the shared teardown to the
    // return below.
    let result = subdivide_mesh_imp(sc, level);

    // SAFETY: `ator_tmp_view()`/`inputs()`/`inputs_cap()` are `sc`'s own
    // allocator and the `inputs` array (with its capacity) it allocated, the
    // free contract.
    unsafe { free::<SubdivideInput>(Some(sc.ator_tmp_view()), sc.inputs(), sc.inputs_cap()) };
    buf_free(sc.tmp_view());
    buf_free(sc.source_view());

    if let Ok(finished_imp) = result {
        // SAFETY: `ator_tmp_view()` is `sc`'s own live temp allocator, torn
        // down exactly once here.
        unsafe { free_ator(sc.ator_tmp_view()) };

        // C: `return &sc->imp->mesh;` — commit the finished imp across the ABI.
        // (The success-path `clear_error` of the caller's slot lives in the
        // boundary shim.)
        Ok(finished_imp.into_payload())
    } else {
        // C copies the fixed error into the caller's slot; the `Result` shape
        // carries it by value (the shim owns the slot writes).
        let mut fixed: Error = Error::default();
        let fixed_view = crate::native::error::ErrorView::from_mut(&mut fixed);
        fix_error_type(sc.error_view(), b"Failed to subdivide\0", Some(fixed_view));
        buf_free(sc.result_view());
        // SAFETY: both allocators are `sc`'s own live temp/result allocators,
        // torn down exactly once here.
        unsafe {
            free_ator(sc.ator_tmp_view());
            free_ator(sc.ator_result_view());
        }
        Err(fixed)
    }
}

// ufbx.c:30180-30188 `ufbxi_subdivide_mesh` (`#else` — feature disabled)
#[cfg(not(feature = "subdivision"))]
#[inline(never)]
pub(crate) unsafe fn subdivide_mesh(
    mesh: *const Mesh,
    level: usize,
    user_opts: *const RawSubdivideOpts,
) -> Result<*mut Mesh, Error> {
    // C: `mesh`/`level`/`user_opts` are unreferenced in the `#else` arm.
    let _ = (mesh, level, user_opts);
    // C zero-fills the caller slot then formats into it; the `Result` shape
    // builds the same bytes in a local carried by `Err` (the shim owns the
    // slot writes).
    let mut error: Error = Error::default();
    ufbxi_fmt_err_info!(
        Some(crate::native::error::ErrorView::from_mut(&mut error)),
        "UFBX_ENABLE_SUBDIVISION"
    );
    ufbxi_report_err_msg!(
        crate::native::error::ErrorView::from_mut(&mut error),
        "UFBXI_FEATURE_SUBDIVISION",
        "Feature disabled"
    );
    Err(error)
}
