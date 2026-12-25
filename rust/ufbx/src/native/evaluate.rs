//! Port of the `// -- Curve evaluation` / `// -- Animation evaluation` /
//! `// -- Animation baking` banner sections of ufbx.c.
//!
//! Ported: the `// -- Curve evaluation` section (ufbx.c:25100-25714) —
//! `ufbxi_find_cubic_bezier_t`, `ufbxi_evaluate_skinning` (both
//! `UFBXI_FEATURE_SKINNING_EVALUATION` arms), `ufbxi_fixup_opts_string`,
//! `ufbxi_resolve_warning_elements`, `ufbxi_load_imp`, `ufbxi_free_temp`,
//! `ufbxi_free_result` and `ufbxi_load` (the driver behind the `ufbx_load_*`
//! entry points in `native::api`) — and the whole `// -- Animation evaluation` section
//! (ufbx.c:25715-26758): the prop-override lookups, `ufbxi_combine_anim_layer`
//! and `ufbxi_evaluate_props`, the prop iterator, `ufbxi_evaluate_selected_props`,
//! `ufbxi_extrapolate_curve`, the `UFBXI_FEATURE_SCENE_EVALUATION` block
//! (`ufbxi_eval_context` .. `ufbxi_evaluate_scene`, `feature = "scene-eval"`)
//! and the `ufbxi_create_anim_*` machinery — and the whole
//! `// -- Animation baking` section (ufbx.c:26758-27855): `ufbxi_baked_anim_imp`
//! (which C declares OUTSIDE the feature `#if`, so it exists in every build for
//! the `ufbx_retain_baked_anim` / `ufbx_free_baked_anim` pair) plus the
//! `ufbxi_bake_context` .. `ufbxi_bake_anim_imp` block under
//! `feature = "baking"`, backing `ufbx_bake_anim` in `native::api`.
// A full `c-abi` + `dev` build requires every ported item to be reachable;
// reduced feature sets legitimately leave gated helpers unused.
#![cfg_attr(not(all(feature = "c-abi", feature = "dev")), allow(dead_code))]
#[cfg(feature = "skinning-eval")]
use crate::native::topology::compute_topology;
use crate::native::view::view_project_mut;
use crate::native::zeroed::enum_from_raw;
use core::ffi::c_void;
use core::mem::{size_of, MaybeUninit};
use core::ptr;

use crate::generated::{
    Anim, AnimCurve, AnimLayer, AnimProp, BakedAnim, Connection, DomNode, Element, Error,
    ErrorType, Extrapolation, ExtrapolationMode, FileFormat, IndexErrorHandling, InflateRetain,
    Keyframe, OpenFileInfo, OpenFileType, Prop, PropFlags, PropOverride, PropType, Quat,
    RawAnimOpts, RawGeometryCacheDataOpts, RawLoadOpts, RawOpenFileOpts, RawPropOverrideDesc,
    RawStream, RotationOrder, Scene, Tangent, TransformOverride, UnicodeErrorHandling, Vec3, Vec4,
    WarningType,
};
#[cfg(feature = "scene-eval")]
use crate::generated::{
    AnimStack, AudioLayer, BlendChannel, BlendKeyframe, BonePose, Constraint, ConstraintTarget,
    DisplayLayer, Material, MaterialMap, MaterialTexture, NameElement, Pose, RawEvaluateOpts,
    SelectionNode, SelectionSet, Shader, ShaderTexture, SkinCluster, StereoCamera, Texture,
    TextureLayer,
};
#[cfg(any(feature = "scene-eval", feature = "baking"))]
use crate::generated::{AnimValue, Node as UfbxNode};
#[cfg(feature = "baking")]
use crate::generated::{
    BakeStepHandling, BakedElement, BakedKeyFlags, BakedNode, BakedProp, BakedQuat, BakedVec3,
    ElementType, EvaluateFlags, Interpolation, RawBakeOpts, Transform, TransformFlags,
};
#[cfg(feature = "scene-eval")]
use crate::generated::{BlendDeformer, CacheDeformer, Mesh, SkinDeformer};
#[cfg(feature = "skinning-eval")]
use crate::generated::{CacheChannel, CacheInterpretation, Matrix, TopoEdge};
use crate::native::allocator::{
    free, free_ator, init_ator, Allocator, AllocatorView, SCENE_IMP_MAGIC, ZERO_SIZE_BUFFER,
};
#[cfg(feature = "baking")]
use crate::native::allocator::{grow_array, BAKED_ANIM_IMP_MAGIC};
#[cfg(feature = "scene-eval")]
use crate::native::api::ELEMENT_TYPE_SIZE;
#[cfg(feature = "skinning-eval")]
use crate::native::api::{
    add_blend_vertex_offsets_run, catch_get_skin_vertex_matrix, compute_normals_run,
    generate_normal_mapping_run, sample_geometry_cache_vec3, transform_position, ZERO_VEC3,
};
use crate::native::api::{coordinate_axes_valid, default_open_file, open_file_ctx, EMPTY_STRING};
use crate::native::api::{
    euler_to_quat, evaluate_anim_value_real_flags, evaluate_anim_value_vec3_flags,
    evaluate_curve_flags, evaluate_prop_flags_len_view, evaluate_prop_len_view, init_ref,
    quat_slerp, quat_to_euler, EvalPropName, IDENTITY_QUAT,
};
#[cfg(feature = "baking")]
use crate::native::api::{evaluate_baked_vec3_slice, evaluate_transform_flags, quat_fix_antipodal};
#[cfg(feature = "baking")]
use crate::native::buf::buf_clear;
use crate::native::buf::{buf_free, Buf, BufView};
use crate::native::cache::{load_external_files, scale_units, transform_to_axes};
#[cfg(not(feature = "skinning-eval"))]
use crate::native::error::ufbxi_report_err_msg;
use crate::native::error::{
    c_strcmp, fix_error_type, set_err_info, strlen, ufbxi_check, ufbxi_check_err,
    ufbxi_check_err_msg, ufbxi_check_msg, ufbxi_fail_err_msg, ufbxi_fail_msg, ufbxi_fmt_err_info,
    utf8_valid_length, Fail, EMPTY_CHAR,
};
use crate::native::float_parse::parse_double_init_flags;
use crate::native::hash::{
    map_cmp_const_char_ptr, map_cmp_ptr_id, map_cmp_uint64, map_cmp_uintptr, map_free, map_init,
};
use crate::native::obj::{mtl_load, obj_free, obj_load};
use crate::native::parse::{
    begin_parse, determine_format, finish_imp, get_name_key, get_name_key_c, load_maps,
    load_strings, Context, FinishedImp, ImpHandle, Node, Refcount, SceneImp, SceneMetadataView,
    SceneView, ELEMENT_TYPE_COUNT, MIN_FILE_FORMAT_LOOKAHEAD,
};
#[cfg(feature = "baking")]
use crate::native::parse::{find_prop, is_vec3_zero};
#[cfg(feature = "skinning-eval")]
use crate::native::platform::max_sz;
use crate::native::platform::{
    f64_to_i64, math, ufbx_assert, ufbxi_dev_assert, unstable_sort_run, PATH_SEPARATOR,
};
#[cfg(feature = "baking")]
use crate::native::platform::{macro_stable_sort_run, ufbxi_unreachable};
use crate::native::read::{
    init_file_paths, open_file, read_legacy_root, read_root, ref_ptr, supports_version,
    SYNTHETIC_ID_START,
};
use crate::native::scene_process::{
    finalize_scene, find_anim_prop_start, find_prop_connection, modify_geometry, mul_quat,
    postprocess_scene, pre_finalize_scene, update_adjust_transforms, update_scene,
    update_scene_metadata, update_scene_settings, update_scene_settings_obj, AnimImp,
    ConnectionPropKey,
};
use crate::native::string_pool as sp;
#[cfg(feature = "baking")]
use crate::native::string_pool::lerp3;
use crate::native::string_pool::{
    map_cmp_string, push_string_place_str, str_equal, str_less, string_pool_temp_free, STRINGS,
};
use crate::native::thread::{thread_pool_free, thread_pool_init, THREAD_GROUP_COUNT};
use crate::native::view::Run;
use crate::native::view::{view_project, view_raw_mut, view_read, view_read_shared, view_write};
use crate::native::view::{Const, Mode, Mut, View};
use crate::native::warnings::{pop_warnings, ufbxi_warnf};
use crate::prelude::as_f64;
#[cfg(feature = "baking")]
use crate::prelude::ListView;
use crate::prelude::{List, OpenFileContext, RawStringView, Real, Ref, String, StringView};

// -- Curve evaluation (ufbx.c:25100)

// ufbx.c:25102-25141 `ufbxi_find_cubic_bezier_t`
// C: `ufbxi_forceinline` — float order verbatim (PORTING.md "Floats"); all
// libm via the `platform::math` shims.
#[inline(always)]
pub(crate) fn find_cubic_bezier_t(p1: f64, p2: f64, x0: f64) -> f64 {
    use crate::native::platform::math;

    let p1_3: f64 = p1 * 3.0;
    let p2_3: f64 = p2 * 3.0;
    let a: f64 = p1_3 - p2_3 + 1.0;
    let b: f64 = p2_3 - p1_3 - p1_3;
    let c: f64 = p1_3;

    let a_3: f64 = 3.0 * a;
    let b_2: f64 = 2.0 * b;
    let mut t: f64 = x0;
    let mut x1: f64;
    let mut t2: f64;
    let mut t3: f64;

    // Manually unroll three iterations of Newton-Raphson, this is enough
    // for most tangents
    t2 = t * t;
    t3 = t2 * t;
    x1 = a * t3 + b * t2 + c * t - x0;
    t -= x1 / (a_3 * t2 + b_2 * t + c);

    t2 = t * t;
    t3 = t2 * t;
    x1 = a * t3 + b * t2 + c * t - x0;
    t -= x1 / (a_3 * t2 + b_2 * t + c);

    t2 = t * t;
    t3 = t2 * t;
    x1 = a * t3 + b * t2 + c * t - x0;
    t -= x1 / (a_3 * t2 + b_2 * t + c);

    // 4 ULP from 1.0
    // C: `const double eps = 8.881784197001252e-16;`
    let eps: f64 = 8.881784197001252e-16;
    if math::fabs(x1) <= eps {
        return t;
    }

    // Perform more iterations until we reach desired accuracy
    for _i in 0..4usize {
        t2 = t * t;
        t3 = t2 * t;
        x1 = a * t3 + b * t2 + c * t - x0;
        t -= x1 / (a_3 * t2 + b_2 * t + c);

        t2 = t * t;
        t3 = t2 * t;
        x1 = a * t3 + b * t2 + c * t - x0;
        t -= x1 / (a_3 * t2 + b_2 * t + c);

        if math::fabs(x1) <= eps {
            return t;
        }
    }

    t
}

// ufbx.c:25143-25257 `ufbxi_evaluate_skinning`
// C forks on `#if UFBXI_FEATURE_SKINNING_EVALUATION` inside the function; the
// arms are split into cfg-gated fns (the same split `ufbxi_obj_load` uses in
// `native::obj`). C return type `int` (1 = success) → `Result<(), Fail>`.
#[cfg(feature = "skinning-eval")]
#[inline(never)]
pub(crate) fn evaluate_skinning(
    scene: &SceneView,
    error: &crate::native::error::ErrorView,
    buf_result: &BufView,
    buf_tmp: &BufView,
    time: f64,
    load_caches: bool,
    cache_opts: &RawGeometryCacheDataOpts,
    normal_weighting: crate::generated::NormalWeighting,
) -> Result<(), Fail> {
    let mut max_skinned_indices: usize = 0;

    // C: `ufbxi_for_ptr_list(ufbx_mesh, p_mesh, scene->meshes)`
    let meshes = scene.meshes_view();
    for i_mesh in 0..meshes.count() {
        let mesh = meshes.at(i_mesh);
        if mesh.blend_deformers().count == 0
            && mesh.skin_deformers().count == 0
            && (mesh.cache_deformers().count == 0 || !load_caches)
        {
            continue;
        }
        max_skinned_indices = max_sz(max_skinned_indices, mesh.num_indices());
    }

    let topo = buf_tmp.push_run::<TopoEdge>(max_skinned_indices);
    ufbxi_check_err!(error, topo.is_some(), "topo");
    let topo = topo.unwrap();

    // C: `ufbxi_for_ptr_list(ufbx_mesh, p_mesh, scene->meshes)`
    let meshes = scene.meshes_view();
    for i_mesh in 0..meshes.count() {
        let mesh = meshes.at(i_mesh);
        if mesh.blend_deformers().count == 0
            && mesh.skin_deformers().count == 0
            && (mesh.cache_deformers().count == 0 || !load_caches)
        {
            continue;
        }
        if mesh.num_vertices() == 0 {
            continue;
        }

        let num_vertices: usize = mesh.num_vertices();
        let result_storage = buf_result.push_run::<Vec3>(num_vertices.wrapping_add(1));
        ufbxi_check_err!(error, result_storage.is_some(), "result_pos");
        let result_storage = result_storage.unwrap();

        // C: `result_pos[0] = ufbx_zero_vec3; result_pos++;`
        result_storage.write_at(0, ZERO_VEC3);
        // The `num_vertices` result slots past the sentinel; the capability
        // forms no exclusive slice over arena memory.
        let result_vertices: Run<'_, Vec3> = result_storage.subrun(1, num_vertices);

        let mut cached_position: bool = false;
        let mut cached_normals: bool = false;
        if load_caches && mesh.cache_deformers().count > 0 {
            // C: `ufbxi_for_ptr_list(ufbx_cache_deformer, p_cache, mesh->cache_deformers)`
            let cache_deformers = mesh.cache_deformers_view();
            for i_cache in 0..cache_deformers.count() {
                let p_cache = cache_deformers.at(i_cache);
                // C: `ufbx_cache_channel *channel = (*p_cache)->external_channel;
                // if (!channel) continue;` — the nullable ref reads as `None`.
                let Some(channel) = p_cache.external_channel() else {
                    continue;
                };
                let channel_view: &View<CacheChannel, Mut> = channel.view::<Mut>();

                if (channel_view.interpretation() == CacheInterpretation::VertexPosition
                    || channel_view.interpretation() == CacheInterpretation::Points)
                    && !cached_position
                {
                    // SAFETY: `channel` is a live scene-owned cache channel,
                    // `result_pos` addresses `num_vertices` writable `ufbx_vec3`
                    // slots of the result allocation, and `cache_opts` is
                    // derived from this fn's borrow of the caller's options —
                    // `sample_geometry_cache_vec3`'s contract.
                    let num_read: usize = unsafe {
                        sample_geometry_cache_vec3(
                            channel.ptr(),
                            time,
                            result_vertices.as_mut_ptr(),
                            num_vertices,
                            cache_opts,
                        )
                    };
                    if num_read == num_vertices {
                        mesh.set_skinned_is_local(true);
                        cached_position = true;
                    }
                } else if channel_view.interpretation() == CacheInterpretation::VertexNormal
                    && !cached_normals
                {
                    // TODO: Is this right at all?
                    let num_normals: usize = mesh.skinned_normal().values().count;
                    let normal_storage = buf_result.push_run::<Vec3>(num_normals.wrapping_add(1));
                    ufbxi_check_err!(error, normal_storage.is_some(), "normal_data");
                    let normal_storage = normal_storage.unwrap();

                    // C: `normal_data[0] = ufbx_zero_vec3; normal_data++;`
                    normal_storage.write_at(0, ZERO_VEC3);
                    let normal_data = normal_storage.subrun(1, num_normals);

                    // SAFETY: `channel` is a live scene-owned cache channel,
                    // `normal_data` addresses `num_normals` writable `ufbx_vec3`
                    // slots of the result allocation, and `cache_opts` is
                    // derived from this fn's borrow of the caller's options.
                    let num_read: usize = unsafe {
                        sample_geometry_cache_vec3(
                            channel.ptr(),
                            time,
                            normal_data.as_mut_ptr(),
                            num_normals,
                            cache_opts,
                        )
                    };
                    if num_read == num_normals {
                        cached_normals = true;

                        mesh.skinned_normal().values_view().set_run(normal_data);
                    }
                }
            }
        }

        if !cached_position {
            result_vertices.copy_from(Run::from_list(mesh.vertices_view()).subrun(0, num_vertices));

            // `result_vertices` is that same run, whose slots the copy above
            // just initialized.
            // C: `ufbxi_for_ptr_list(ufbx_blend_deformer, p_blend, mesh->blend_deformers)`
            let blend_deformers = mesh.blend_deformers_view();
            for i_blend in 0..blend_deformers.count() {
                let p_blend = blend_deformers.at(i_blend);
                add_blend_vertex_offsets_run(p_blend, Some(result_vertices), 1.0);
            }

            // TODO: What should we do about multiple skins??
            if mesh.skin_deformers().count > 0 {
                // C: `ufbx_matrix *fallback = mesh->instances.count > 0 ? &mesh->instances.data[0]->geometry_to_world : NULL;`
                // (`mesh->instances` reads through the anonymous `ufbx_element`
                // union member; the generated bindings spell it out.)
                let fallback: Option<&View<Matrix>> = if mesh.element().instances_view().count() > 0
                {
                    Some(view_project!(
                        mesh.element().instances_view().at(0),
                        geometry_to_world
                    ))
                } else {
                    None
                };
                let skin = mesh.skin_deformers_view().at(0);
                for i in 0..num_vertices {
                    // C: `ufbx_get_skin_vertex_matrix(skin, i, fallback)` — the
                    // `ufbx_inline` wrapper in ufbx.h (5601-5603) forwarding to
                    // the catch impl with a NULL panic.
                    // The optional view projects the first instance node's own
                    // matrix once before the loop; its bytes are read only if
                    // the skin vertex has no effective weight.
                    let mat: Matrix = catch_get_skin_vertex_matrix(None, skin, i, fallback);
                    let vertex = result_vertices.at(i);
                    vertex.set_vec3(transform_position(
                        View::<Matrix, Const>::from_ref(&mat),
                        vertex.vec3(),
                    ));
                }

                mesh.set_skinned_is_local(false);
            }
        }

        // SAFETY: the list keeps the count copied from `vertex_position.values`,
        // which a loaded mesh sizes at `num_vertices`; `result_vertices` is the
        // non-null `num_vertices`-slot sub-run past the sentinel of the
        // `buf_result` push, fully written either by the cache sample
        // (`num_read == num_vertices`) or by the vertex copy above, and the
        // result buffer lives with the evaluated scene.
        unsafe {
            mesh.skinned_position()
                .values_view()
                .set_data(result_vertices.as_ptr())
        };

        if !cached_normals {
            let num_indices: usize = mesh.num_indices();
            let normal_indices = buf_result.push_run::<u32>(num_indices);
            ufbxi_check_err!(error, normal_indices.is_some(), "normal_indices");
            let normal_indices = normal_indices.unwrap();

            let topo = topo.subrun(0, num_indices);
            compute_topology(mesh, topo);
            let num_normals: usize =
                generate_normal_mapping_run(mesh, topo.as_const(), normal_indices, false);

            if num_normals == mesh.num_vertices() {
                mesh.skinned_normal().set_unique_per_vertex(true);
            }

            let normal_storage = buf_result.push_run::<Vec3>(num_normals.wrapping_add(1));
            ufbxi_check_err!(error, normal_storage.is_some(), "normal_data");
            let normal_storage = normal_storage.unwrap();

            // C: `normal_data[0] = ufbx_zero_vec3; normal_data++;`
            normal_storage.write_at(0, ZERO_VEC3);
            let normal_data = normal_storage.subrun(1, num_normals);

            compute_normals_run(
                None,
                mesh,
                mesh.skinned_position(),
                normal_indices.as_const(),
                normal_data,
                normal_weighting,
            );

            mesh.set_generated_normals(true);
            mesh.skinned_normal().set_exists(true);
            mesh.skinned_normal().values_view().set_run(normal_data);
            mesh.skinned_normal().indices_view().set_run(normal_indices);
            mesh.skinned_normal().set_value_reals(3);
        }
    }

    Ok(())
}

// ufbx.c:25252-25256 `ufbxi_evaluate_skinning` (`#else` branch — feature
// disabled). C parity, NOT a stub: `ufbxi_report_err_msg` records the error
// and KEEPS GOING (PORTING.md trap #16); the `return 0` that follows carries
// the report's recording witness.
#[cfg(not(feature = "skinning-eval"))]
#[inline(never)]
pub(crate) fn evaluate_skinning(
    scene: &SceneView,
    error: &crate::native::error::ErrorView,
    buf_result: &BufView,
    buf_tmp: &BufView,
    time: f64,
    load_caches: bool,
    cache_opts: &RawGeometryCacheDataOpts,
    normal_weighting: crate::generated::NormalWeighting,
) -> Result<(), Fail> {
    // C: all parameters other than `error` are unreferenced in the `#else` arm.
    let _ = (
        scene,
        buf_result,
        buf_tmp,
        time,
        load_caches,
        cache_opts,
        normal_weighting,
    );
    ufbxi_fmt_err_info!(Some(error), "UFBX_ENABLE_SKINNING_EVALUATION");
    Err(ufbxi_report_err_msg!(
        error,
        "UFBXI_FEATURE_SKINNING_EVALUATION",
        "Feature disabled"
    ))
}

// ufbx.c:25259-25273 `ufbxi_fixup_opts_string`
#[inline(never)]
pub(crate) fn fixup_opts_string(uc: &Context, str: &RawStringView, push: bool) -> Result<(), Fail> {
    if str.length() > 0 {
        if str.length() == usize::MAX {
            // C: `str->length = str->data ? strlen(str->data) : 0;`
            str.set_length(if !str.data().is_null() {
                // SAFETY: `str->data` is non-null (checked) and, with
                // `length == SIZE_MAX`, the options author declares it a
                // NUL-terminated C string.
                unsafe { strlen(str.data()) }
            } else {
                0
            });
        }
        if push {
            // SAFETY: `str.get()` addresses the live `ufbx_string` this view
            // borrows (`RawString` and `String` are the same `#[repr(C)]` pair
            // of `data`/`length` fields), which the pool rewrites in place.
            let str_ = unsafe { StringView::from_ptr(str.get() as *mut String) };
            push_string_place_str(uc.string_pool_view(), str_, false)?;
        }
    } else {
        str.set_data(EMPTY_CHAR.as_ptr());
    }

    Ok(())
}

// ufbx.c:25275-25290 `ufbxi_resolve_warning_elements`
#[inline(never)]
pub(crate) fn resolve_warning_elements(uc: &Context) -> Result<(), Fail> {
    let num_elements: usize = uc.tmp_element_id_view().num_items();
    // Pops uc's element-id stack into uc's tmp buf; `num_elements` is that
    // stack's own item count, so the pop is exact.
    let element_ids = uc
        .tmp_view()
        .push_pop_run::<u32>(uc.tmp_element_id_view(), num_elements);
    ufbxi_check!(uc, element_ids.is_some(), "element_ids");
    let element_ids = element_ids.unwrap();

    // C: `ufbxi_for_list(ufbx_warning, warning, uc->scene.metadata.warnings)`
    // C: `ufbxi_for_list(ufbx_warning, warning, uc->scene.metadata.warnings)`
    for warning in Run::from_list(uc.scene_view().metadata_view().warnings_view()).iter() {
        // Untag encoded element IDs
        let element_id: u32 = warning.element_id();
        if (element_id & 0x80000000u32) != 0 && element_id != !0u32 {
            warning.set_element_id(element_ids.copy_at((element_id & !0x80000000u32) as usize));
        }
    }

    Ok(())
}

// Hand view accessors for `ufbxi_load_imp`: `ufbxi_scene_imp` and
// `ufbxi_refcount` are internal `#[repr(C)]` structs with no generated `View`
// impl, so the header fields this function navigates get single-level leaf
// accessors here (the `View<CacheChannel>` precedent above). The four
// `ufbx_metadata` memory-accounting setters join them for the same reason:
// they are written only here, so the generated-side handle never grew them.
impl View<SceneImp, Mut> {
    #[inline(always)]
    pub(crate) fn refcount_view(&self) -> &View<Refcount, Mut> {
        view_project!(self, refcount)
    }
    #[inline(always)]
    pub(crate) fn refcount_mut_ptr(&self) -> *mut Refcount {
        view_raw_mut!(self, refcount)
    }
    #[inline(always)]
    pub(crate) fn scene_view(&self) -> &SceneView {
        view_project!(self, scene)
    }
    #[inline(always)]
    pub(crate) fn set_magic(&self, magic: u32) {
        view_write!(self, magic, magic)
    }
    #[inline(always)]
    pub(crate) fn string_buf_view(&self) -> &BufView {
        view_project!(self, string_buf)
    }
    #[inline(always)]
    pub(crate) fn set_string_buf(&self, string_buf: Buf) {
        view_write!(self, string_buf, string_buf)
    }
}

impl View<Refcount, Mut> {
    #[inline(always)]
    pub(crate) fn ator_view(&self) -> &AllocatorView {
        view_project!(self, ator)
    }
    #[inline(always)]
    pub(crate) fn set_ator(&self, ator: Allocator) {
        view_write!(self, ator, ator)
    }
    #[inline(always)]
    pub(crate) fn buf_view(&self) -> &BufView {
        view_project!(self, buf)
    }
    #[inline(always)]
    pub(crate) fn set_buf(&self, buf: Buf) {
        view_write!(self, buf, buf)
    }
}

impl SceneMetadataView {
    #[inline(always)]
    pub(crate) fn set_result_memory_used(&self, result_memory_used: usize) {
        view_write!(self, result_memory_used, result_memory_used)
    }
    #[inline(always)]
    pub(crate) fn set_temp_memory_used(&self, temp_memory_used: usize) {
        view_write!(self, temp_memory_used, temp_memory_used)
    }
    #[inline(always)]
    pub(crate) fn set_result_allocs(&self, result_allocs: usize) {
        view_write!(self, result_allocs, result_allocs)
    }
    #[inline(always)]
    pub(crate) fn set_temp_allocs(&self, temp_allocs: usize) {
        view_write!(self, temp_allocs, temp_allocs)
    }
}

// ufbx.c:25292-25498 `ufbxi_load_imp`
// Stays `unsafe fn`: this is the load orchestrator, and nearly every statement
// in it is a call to another `unsafe fn` taking the same `&Context`
// (`load_strings`, `determine_format`, `read_root`, `finalize_scene`,
// `postprocess_scene`, ...). Flipping it today would mean ~20 blocks all
// citing the one uc construction invariant, restating it rather than
// discharging anything; the honest win arrives structurally once those
// callees themselves go safe.
#[inline(never)]
pub(crate) unsafe fn load_imp(uc: &Context) -> Result<(), Fail> {
    // Check for deferred failure
    if uc.deferred_failure() {
        return Err(Fail::unrecorded());
    }
    if uc.deferred_load() {
        // C: `ufbx_stream stream = { 0 };` / `ufbx_open_file_opts opts = { 0 };`
        let mut stream: RawStream = crate::native::zeroed::zeroed();
        let mut opts: RawOpenFileOpts = crate::native::zeroed::zeroed();
        let filename: *const u8 = uc.load_filename();
        let mut filename_len: usize = uc.load_filename_len();
        let ok: bool;
        if filename_len == usize::MAX {
            opts.filename_null_terminated = true;
            // SAFETY: a `SIZE_MAX` length is the caller's declaration that
            // `filename` is a NUL-terminated C string (the `ufbx_load_file`
            // contract), so it has a readable NUL.
            filename_len = unsafe { strlen(filename) };
        }
        if uc.opts_view().filename_view().length() == 0
            || uc.opts_view().filename_view().data().is_null()
        {
            uc.opts_view().filename_view().set_data(filename);
            uc.opts_view().filename_view().set_length(filename_len);
        }
        // C: `ufbx_error error; error.type = UFBX_ERROR_NONE;` — C initializes
        // only `type`; the struct is only copied below after the open-file
        // path fully wrote it (zero-filled here, C leaves the rest uninit).
        let mut error: Error = crate::native::zeroed::zeroed();
        error.type_ = ErrorType::None;
        // C: `uc->opts.open_file_cb.fn == &ufbx_default_open_file` — compare
        // by address against the ONE exported `ufbx_default_open_file` object
        // (`native::api::default_open_file` carries the `export_name`, so the
        // default stored by `ufbxi_load` and a C caller's assignment both
        // resolve to that symbol). The lint fears CGU-local duplicates; a
        // spurious mismatch here would only skip the fast path and route the
        // same callback through `ufbxi_open_file` below, but the address is
        // link-unique for the exported item, matching the C comparison.
        let default_fn: unsafe extern "C" fn(
            *mut c_void,
            *mut RawStream,
            *const u8,
            usize,
            *const OpenFileInfo,
        ) -> bool = default_open_file;
        #[allow(unpredictable_function_pointer_comparisons)]
        let open_with_default = uc.opts_view().open_main_file_with_default()
            || uc.opts_view().open_file_cb_view().fn_() == Some(default_fn);
        if open_with_default {
            let ctx: OpenFileContext = uc.ator_tmp_mut_ptr() as OpenFileContext;
            // SAFETY: `stream`/`opts`/`error` are live locals of this frame,
            // `ctx` is `uc`'s own temp allocator (live for the `&Context`
            // borrow), and `filename`/`filename_len` describe the caller's
            // filename run — `open_file_ctx`'s contract.
            ok = match unsafe {
                open_file_ctx(
                    &raw mut stream,
                    ctx,
                    filename,
                    filename_len,
                    &raw const opts,
                )
            } {
                Ok(()) => true,
                Err(e) => {
                    // C wrote the fixed error into the local slot; the
                    // `Result` shape hands it back by value.
                    error = e;
                    false
                }
            };
        } else {
            // SAFETY: `load_filename`/`filename_len` describe the caller's filename run.
            let filename = unsafe { String::new_c(uc.load_filename(), filename_len) };
            ok = open_file::<_, Mut>(
                uc.opts_view().open_file_cb_view(),
                crate::prelude::RawStreamView::from_mut(&mut stream),
                filename,
                None,
                Some(uc.ator_tmp_view()),
                OpenFileType::MainModel,
            );
        }
        if !ok {
            if error.type_ != ErrorType::None {
                uc.error_view().write_value(error);
            } else {
                // SAFETY: `filename`/`filename_len` describe the caller's
                // filename run.
                set_err_info(Some(uc.error_view()), unsafe {
                    crate::prelude::slice_from_ptr(filename, filename_len)
                });
            }
            ufbxi_fail_msg!(uc, "open_file_fn()", "File not found");
        }
        uc.set_read_fn(stream.read_fn);
        uc.set_skip_fn(stream.skip_fn);
        uc.set_size_fn(stream.size_fn);
        uc.set_close_fn(stream.close_fn);
        uc.set_read_user(stream.user);
    }

    if uc.opts_view().progress_cb().fn_.is_some()
        && uc.progress_bytes_total() == 0
        && uc.size_fn().is_some()
    {
        // SAFETY: `size_fn` is `Some` (checked in the condition above) and is
        // called with its paired `read_user`, per the C stream-callback contract.
        let total: u64 = unsafe { (uc.size_fn().unwrap())(uc.read_user()) };
        ufbxi_check!(uc, total != u64::MAX, "total != UINT64_MAX");
        uc.set_progress_bytes_total(total);
    }

    ufbxi_check!(
        uc,
        uc.opts_view().path_separator() >= 0x20 && uc.opts_view().path_separator() <= 0x7e,
        "uc->opts.path_separator >= 0x20 && uc->opts.path_separator <= 0x7e"
    );

    // C: `ufbxi_check(ufbxi_<callee>(uc))` — the caller-side check pushes its
    // own error-stack frame (function/line/#cond) on top of the callee's; a
    // bare `?` would drop that frame and shorten `ufbx_error.stack_size`
    // (checklist #13; test `error_format_long` asserts `stack_size >= 2`).
    ufbxi_check!(
        uc,
        fixup_opts_string(uc, uc.opts_view().filename_view(), false).is_ok(),
        "ufbxi_fixup_opts_string(uc, &uc->opts.filename, false)"
    );
    ufbxi_check!(
        uc,
        fixup_opts_string(uc, uc.opts_view().obj_mtl_path_view(), true).is_ok(),
        "ufbxi_fixup_opts_string(uc, &uc->opts.obj_mtl_path, true)"
    );
    ufbxi_check!(
        uc,
        fixup_opts_string(
            uc,
            uc.opts_view().geometry_transform_helper_name_view(),
            true
        )
        .is_ok(),
        "ufbxi_fixup_opts_string(uc, &uc->opts.geometry_transform_helper_name, true)"
    );
    ufbxi_check!(
        uc,
        fixup_opts_string(uc, uc.opts_view().scale_helper_name_view(), true).is_ok(),
        "ufbxi_fixup_opts_string(uc, &uc->opts.scale_helper_name, true)"
    );

    ufbxi_check!(
        uc,
        // SAFETY: the error slot and temp allocator are `uc`'s own fields, so
        // they live as long as its pool; the callbacks are the user's.
        unsafe {
            thread_pool_init(
                uc.thread_pool_view(),
                uc.error_view(),
                uc.ator_tmp_view(),
                uc.opts_view().thread_opts_view(),
            )
        }
        .is_ok(),
        "ufbxi_thread_pool_init(&uc->thread_pool, &uc->error, &uc->ator_tmp, &uc->opts.thread_opts)"
    );

    if !uc.opts_view().allow_unsafe() {
        ufbxi_check_msg!(
            uc,
            uc.opts_view().index_error_handling() != IndexErrorHandling::UnsafeIgnore,
            "Unsafe options",
            "uc->opts.index_error_handling != UFBX_INDEX_ERROR_HANDLING_UNSAFE_IGNORE"
        );
        ufbxi_check_msg!(
            uc,
            uc.opts_view().unicode_error_handling() != UnicodeErrorHandling::UnsafeIgnore,
            "Unsafe options",
            "uc->opts.unicode_error_handling != UFBX_UNICODE_ERROR_HANDLING_UNSAFE_IGNORE"
        );
    } else {
        uc.scene_view().metadata_view().set_is_unsafe(true);
    }

    if uc.opts_view().index_error_handling() == IndexErrorHandling::NoIndex {
        uc.scene_view()
            .metadata_view()
            .set_may_contain_no_index(true);
    }

    uc.set_retain_mesh_parts(
        !uc.opts_view().ignore_geometry() && !uc.opts_view().skip_mesh_parts(),
    );
    uc.scene_view()
        .metadata_view()
        .set_may_contain_missing_vertex_position(uc.opts_view().allow_missing_vertex_position());
    uc.scene_view()
        .metadata_view()
        .set_may_contain_broken_elements(uc.opts_view().connect_broken_elements());

    uc.scene_view()
        .metadata_view()
        .creator_view()
        .set(EMPTY_STRING.0);

    uc.set_unit_scale(1.0);
    if uc.data().is_null() {
        ufbxi_dev_assert!(uc.data_begin().is_null());
        // C: `uc->data_begin = uc->data = ufbxi_zero_size_buffer;`
        // SAFETY: `data` is null only when no bytes were supplied, so both
        // sizes are zero: the empty window over a live static instead of null.
        unsafe {
            uc.set_data(ZERO_SIZE_BUFFER.as_ptr());
            uc.set_data_begin(uc.data());
        }
    }

    uc.set_retain_vertex_w(
        (uc.opts_view().retain_dom() || uc.opts_view().retain_vertex_attrib_w())
            && !uc.opts_view().ignore_geometry(),
    );

    ufbxi_check!(uc, load_strings(uc).is_ok(), "ufbxi_load_strings(uc)");
    ufbxi_check!(uc, load_maps(uc).is_ok(), "ufbxi_load_maps(uc)");
    ufbxi_check!(
        uc,
        determine_format(uc).is_ok(),
        "ufbxi_determine_format(uc)"
    );

    let format: FileFormat = uc.scene_view().metadata_view().file_format();

    if format == FileFormat::Fbx {
        ufbxi_check!(uc, begin_parse(uc).is_ok(), "ufbxi_begin_parse(uc)");
        if uc.version() < 6000 {
            ufbxi_check!(
                uc,
                read_legacy_root(uc).is_ok(),
                "ufbxi_read_legacy_root(uc)"
            );
        } else {
            ufbxi_check!(uc, read_root(uc).is_ok(), "ufbxi_read_root(uc)");
        }
        if !supports_version(uc.version()) {
            ufbxi_check!(
                uc,
                ufbxi_warnf!(
                    uc,
                    WarningType::UnsupportedVersion,
                    "Unsupported FBX version (%u)",
                    uc.version()
                )
                .is_ok(),
                "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_UNSUPPORTED_VERSION, ~0u, \"Unsupported FBX version (%u)\", uc->version)"
            );
        }
        update_scene_metadata(uc.scene_view().metadata_view());
        ufbxi_check!(uc, init_file_paths(uc).is_ok(), "ufbxi_init_file_paths(uc)");
    } else if format == FileFormat::Obj {
        ufbxi_check!(uc, obj_load(uc).is_ok(), "ufbxi_obj_load(uc)");
        update_scene_metadata(uc.scene_view().metadata_view());
    } else if format == FileFormat::Mtl {
        ufbxi_check!(uc, mtl_load(uc).is_ok(), "ufbxi_mtl_load(uc)");
        update_scene_metadata(uc.scene_view().metadata_view());
    }

    // Fake DOM root if necessary
    if uc.opts_view().retain_dom() && uc.scene_view().dom_root().is_none() {
        let dom_root_view = uc.result_view().push_zero_one::<DomNode>();
        ufbxi_check!(uc, dom_root_view.is_some(), "dom_root");
        let dom_root_view = dom_root_view.unwrap();
        dom_root_view.name_view().set(EMPTY_STRING.0);
        // SAFETY: `dom_root` is that same non-null result-buffer node, which
        // lives as long as the scene the `Ref` is stored into.
        uc.scene_view()
            .set_dom_root(Some(unsafe { dom_root_view.to_ref() }));
    }

    ufbxi_check!(
        uc,
        pre_finalize_scene(uc).is_ok(),
        "ufbxi_pre_finalize_scene(uc)"
    );

    // We can free `tmp_parse` already here as all parsing is done by now.
    buf_free(uc.tmp_parse_view());

    ufbxi_check!(uc, finalize_scene(uc).is_ok(), "ufbxi_finalize_scene(uc)");

    update_scene_settings(uc.scene_view().settings_view());
    if uc.scene_view().metadata_view().file_format() == FileFormat::Obj {
        update_scene_settings_obj(uc);
    }

    // Axis conversion
    if coordinate_axes_valid(uc.opts_view().target_axes()) {
        transform_to_axes(uc, uc.opts_view().target_axes());
    }

    // Unit conversion
    if uc.opts_view().target_unit_meters() > 0.0 {
        ufbxi_check!(
            uc,
            scale_units(uc, uc.opts_view().target_unit_meters()).is_ok(),
            "ufbxi_scale_units(uc, uc->opts.target_unit_meters)"
        );
    }

    // TODO: This could be done in evaluate as well with refactoring
    update_adjust_transforms(uc, uc.scene_view());

    ufbxi_check!(uc, modify_geometry(uc).is_ok(), "ufbxi_modify_geometry(uc)");
    postprocess_scene(uc);

    update_scene(uc.scene_view(), true, &[]);

    // Force an empty anim to be always present. C does not check this push: on failure
    // the slot stays NULL.
    if uc.scene_view().anim_opt().is_none() {
        if let Some(anim) = uc.result_view().push_zero_one::<Anim>() {
            // SAFETY: the anim lives in the result buffer, with the scene.
            uc.scene_view().set_anim(unsafe { anim.to_ref() });
        }
    }

    if uc.opts_view().load_external_files() {
        ufbxi_check!(
            uc,
            load_external_files(uc).is_ok(),
            "ufbxi_load_external_files(uc)"
        );
    }

    // Evaluate skinning if requested
    if uc.opts_view().evaluate_skinning() {
        // C: `ufbx_geometry_cache_data_opts cache_opts = { 0 };`
        let mut cache_opts: RawGeometryCacheDataOpts = crate::native::zeroed::zeroed();
        // C: `cache_opts.open_file_cb = uc->opts.open_file_cb;` (struct assignment)
        cache_opts.open_file_cb = uc.opts_view().open_file_cb_view().copied();
        ufbxi_check!(
            uc,
            evaluate_skinning(
                uc.scene_view(),
                uc.error_view(),
                uc.result_view(),
                uc.tmp_view(),
                0.0,
                uc.opts_view().load_external_files() && uc.opts_view().evaluate_caches(),
                &cache_opts,
                uc.opts_view().normal_weighting(),
            )
            .is_ok(),
            "ufbxi_evaluate_skinning(&uc->scene, &uc->error, &uc->result, &uc->tmp, 0.0, uc->opts.load_external_files && uc->opts.evaluate_caches, &cache_opts, uc->opts.normal_weighting)"
        );
    }

    // Pop warnings to metadata
    ufbxi_check!(
        uc,
        pop_warnings(
            uc.warnings_view(),
            uc.scene_view().metadata_view().warnings_view(),
            uc.scene_view().metadata_view().has_warning_view(),
        )
        .is_ok(),
        "ufbxi_pop_warnings(&uc->warnings, &uc->scene.metadata.warnings, uc->scene.metadata.has_warning)"
    );
    ufbxi_check!(
        uc,
        resolve_warning_elements(uc).is_ok(),
        "ufbxi_resolve_warning_elements(uc)"
    );

    // Copy local data to the scene
    uc.scene_view().metadata_view().set_version(uc.version());
    uc.scene_view().metadata_view().set_ascii(uc.from_ascii());
    uc.scene_view()
        .metadata_view()
        .set_big_endian(uc.file_big_endian());
    uc.scene_view()
        .metadata_view()
        .set_geometry_ignored(uc.opts_view().ignore_geometry());
    uc.scene_view()
        .metadata_view()
        .set_animation_ignored(uc.opts_view().ignore_animation());
    uc.scene_view()
        .metadata_view()
        .set_embedded_ignored(uc.opts_view().ignore_embedded());

    // Retain the scene, this must be the final allocation as we copy
    // `ator_result` to `ufbx_scene_imp`.
    let imp = uc.result_view().push_one::<SceneImp>();
    ufbxi_check!(uc, imp.is_some(), "imp");
    let imp_view: &View<SceneImp> = imp.unwrap();

    // Expose the wide allocation so `get_imp` can recover this header from a
    // (possibly narrowed) public `&Scene` pointer via exposed provenance.
    (imp_view.get() as *mut u8).expose_provenance();

    // SAFETY: the projected pointer addresses `imp`'s own leading `Refcount`
    // field, live for the view above — `init_ref`'s raw-pointer contract; the
    // null parent is the "no parent to retain" case it handles.
    unsafe {
        init_ref(
            imp_view.refcount_mut_ptr(),
            SCENE_IMP_MAGIC,
            ptr::null_mut(),
        )
    };

    imp_view.set_magic(SCENE_IMP_MAGIC);
    // C: `imp->scene = uc->scene;` (struct copy)
    imp_view.scene_view().write_value(uc.scene_view().copied());
    imp_view.refcount_view().set_ator(uc.ator_result());
    // Copy retained buffers and translate the allocator struct to the one
    // contained within `ufbxi_scene_imp`
    imp_view.refcount_view().set_buf(uc.take_result());
    imp_view.set_string_buf(uc.string_pool_view().take_buf());
    // SAFETY: both buffers allocate through the allocator that was just moved into the
    // same imp, which now has no error slot to report to.
    unsafe {
        let imp_ator: *mut Allocator = imp_view.refcount_view().ator_view().get();
        imp_view
            .refcount_view()
            .ator_view()
            .set_error(ptr::null_mut());
        imp_view.refcount_view().buf_view().set_ator(imp_ator);
        imp_view.string_buf_view().set_ator(imp_ator);
    }

    let ator_tmp: &AllocatorView = uc.ator_tmp_view();
    imp_view
        .scene_view()
        .metadata_view()
        .set_result_memory_used(imp_view.refcount_view().ator_view().current_size());
    imp_view
        .scene_view()
        .metadata_view()
        .set_temp_memory_used(ator_tmp.current_size());
    imp_view
        .scene_view()
        .metadata_view()
        .set_result_allocs(imp_view.refcount_view().ator_view().num_allocs());
    imp_view
        .scene_view()
        .metadata_view()
        .set_temp_allocs(ator_tmp.num_allocs());

    // SAFETY: the imp owns the element buffer, so it outlives these back links.
    let imp_scene: Ref<Scene> = unsafe { imp_view.scene_view().to_ref() };
    // C: `ufbxi_for_ptr_list(ufbx_element, p_elem, imp->scene.elements)`
    let elements = imp_view.scene_view().elements_view();
    for i in 0..elements.count() {
        elements.at(i).set_scene(imp_scene);
    }

    uc.set_scene_imp(imp_view.get());

    Ok(())
}

// ufbx.c:25500-25550 `ufbxi_free_temp`
#[inline(never)]
pub(crate) fn free_temp(uc: &Context) {
    // SAFETY: `thread_pool` is uc's own thread pool, valid by construction, and
    // this teardown is its last use (mirrors C `ufbxi_free_temp`).
    unsafe {
        thread_pool_free(uc.thread_pool_view());
        string_pool_temp_free(uc.string_pool_view());
    }

    buf_free(uc.warnings_view().tmp_stack_view());

    map_free(uc.prop_type_map_view());
    map_free(uc.fbx_id_map_view());
    map_free(uc.ptr_fbx_id_map_view());
    map_free(uc.texture_file_map_view());
    map_free(uc.anim_stack_map_view());
    map_free(uc.fbx_attr_map_view());
    map_free(uc.node_prop_set_view());
    map_free(uc.dom_node_map_view());

    buf_free(uc.tmp_view());
    buf_free(uc.tmp_parse_view());
    for i in 0..THREAD_GROUP_COUNT {
        buf_free(uc.tmp_thread_parse_at(i));
    }
    buf_free(uc.tmp_stack_view());
    buf_free(uc.tmp_connections_view());
    buf_free(uc.tmp_node_ids_view());
    buf_free(uc.tmp_elements_view());
    buf_free(uc.tmp_element_offsets_view());
    buf_free(uc.tmp_element_fbx_ids_view());
    buf_free(uc.tmp_element_ptrs_view());
    for i in 0..ELEMENT_TYPE_COUNT {
        buf_free(uc.tmp_typed_element_offsets_at(i));
    }
    buf_free(uc.tmp_mesh_textures_view());
    buf_free(uc.tmp_full_weights_view());
    buf_free(uc.tmp_dom_nodes_view());
    buf_free(uc.tmp_element_id_view());
    buf_free(uc.tmp_ascii_spans_view());

    // SAFETY: each pointer/capacity pair is one array of this context, only ever grown
    // through its temp allocator and unused from here on; that allocator goes last,
    // after everything that was allocated from it.
    unsafe {
        free::<Node>(Some(uc.ator_tmp_view()), uc.top_nodes(), uc.top_nodes_cap());
        free::<*mut c_void>(
            Some(uc.ator_tmp_view()),
            uc.element_extra_arr(),
            uc.element_extra_cap(),
        );

        free::<u8>(
            Some(uc.ator_tmp_view()),
            uc.ascii_view().token_view().str_data(),
            uc.ascii_view().token_view().str_cap(),
        );
        free::<u8>(
            Some(uc.ator_tmp_view()),
            uc.ascii_view().prev_token_view().str_data(),
            uc.ascii_view().prev_token_view().str_cap(),
        );

        free::<u8>(
            Some(uc.ator_tmp_view()),
            uc.read_buffer(),
            uc.read_buffer_size(),
        );
        free::<u8>(Some(uc.ator_tmp_view()), uc.tmp_arr(), uc.tmp_arr_size());
        free::<u8>(Some(uc.ator_tmp_view()), uc.swap_arr(), uc.swap_arr_size());

        obj_free(uc);
        free_ator(uc.ator_tmp_view());
    }
}

// ufbx.c:25552-25558 `ufbxi_free_result`
#[inline(never)]
pub(crate) fn free_result(uc: &Context) {
    // The buffers come from `uc` accessors; mirrors C `ufbxi_free_result`'s
    // teardown.
    buf_free(uc.result_view());
    buf_free(uc.string_pool_view().buf_view());

    // SAFETY: `uc.ator_result_view()` is the context's own result allocator,
    // live for the borrow, torn down exactly once here.
    unsafe { free_ator(uc.ator_result_view()) };
}

// ufbx.c:25560-25713 `ufbxi_load`
#[inline(never)]
pub(crate) unsafe fn load(
    uc: &Context,
    user_opts: *const RawLoadOpts,
) -> Result<*mut Scene, Error> {
    // Test endianness
    {
        // C: `uint8_t buf[2]; uint16_t val = 0xbbaa; memcpy(buf, &val, 2);`
        let val: u16 = 0xbbaa;
        let buf: [u8; 2] = val.to_ne_bytes();
        uc.set_local_big_endian(buf[0] == 0xbb);
    }

    uc.set_double_parse_flags(parse_double_init_flags());

    if !user_opts.is_null() {
        // C: `uc->opts = *user_opts;` (struct copy)
        // SAFETY: `user_opts` is non-null (checked above) and points to the
        // caller's initialized `ufbx_load_opts` — the contract of this
        // `unsafe fn`; the destination is `uc`'s own opts field, live for the
        // `&Context` borrow and distinct from the caller's struct.
        unsafe { ptr::copy_nonoverlapping(user_opts, uc.opts_mut_ptr(), 1) };
    } else {
        // C: `memset(&uc->opts, 0, sizeof(uc->opts));`
        uc.opts_view().write_value(crate::native::zeroed::zeroed());
    }

    if uc.opts_view().file_size_estimate() != 0 {
        uc.set_progress_bytes_total(uc.opts_view().file_size_estimate());
    }

    if uc.opts_view().ignore_all_content() {
        uc.opts_view().set_ignore_geometry(true);
        uc.opts_view().set_ignore_animation(true);
        uc.opts_view().set_ignore_embedded(true);
    }

    // C: `ufbx_inflate_retain inflate_retain; inflate_retain.initialized = false;`
    // — only `initialized` is written before use, next to where it is published below.
    let mut inflate_retain = MaybeUninit::<InflateRetain>::uninit();
    // SAFETY: `uc`'s allocators report into `uc`'s own error slot, which lives
    // in the same context and so outlives every use of them.
    unsafe {
        init_ator(
            uc.error_mut_ptr(),
            uc.ator_tmp_view(),
            Some(uc.opts_view().temp_allocator_view()),
            c"temp",
        );
        init_ator(
            uc.error_mut_ptr(),
            uc.ator_result_view(),
            Some(uc.opts_view().result_allocator_view()),
            c"result",
        );
    }

    if uc.opts_view().read_buffer_size() == 0 {
        uc.opts_view().set_read_buffer_size(0x4000);
    }
    if uc.opts_view().read_buffer_size() <= 32 {
        uc.opts_view().set_read_buffer_size(32);
    }

    if uc.opts_view().file_format_lookahead() == 0 {
        uc.opts_view().set_file_format_lookahead(0x4000);
    } else if uc.opts_view().file_format_lookahead() < MIN_FILE_FORMAT_LOOKAHEAD {
        uc.opts_view()
            .set_file_format_lookahead(MIN_FILE_FORMAT_LOOKAHEAD);
    }

    if uc.opts_view().path_separator() == 0 {
        uc.opts_view().set_path_separator(PATH_SEPARATOR);
    }

    if uc.opts_view().progress_cb().fn_.is_none()
        || uc.opts_view().progress_interval_hint() >= usize::MAX as u64
    {
        uc.set_progress_interval(usize::MAX);
    } else if uc.opts_view().progress_interval_hint() > 0 {
        uc.set_progress_interval(uc.opts_view().progress_interval_hint() as usize);
    } else {
        uc.set_progress_interval(0x4000);
    }

    if uc.opts_view().open_file_cb_view().fn_().is_none() {
        // C: `uc->opts.open_file_cb.fn = &ufbx_default_open_file;`
        uc.opts_view()
            .open_file_cb_view()
            .set_fn_(Some(default_open_file));
    }

    if uc.opts_view().thread_opts_view().memory_limit() == 0 {
        uc.opts_view()
            .thread_opts_view()
            .set_memory_limit(32 * 1024 * 1024);
    }

    uc.set_synthetic_id_counter(SYNTHETIC_ID_START);

    // SAFETY: the pool, its error sink and both allocators are fields of the same live,
    // unmoved context. The empty map allocates from `ator_tmp` until `free_temp` releases
    // it, its comparator reads no user data, and the empty buffer uses `ator_result`.
    unsafe {
        uc.string_pool_view().set_error(uc.error_mut_ptr());
        map_init(
            uc.string_pool_view().map_view(),
            uc.ator_tmp_view(),
            map_cmp_string,
            ptr::null_mut(),
        );
        uc.string_pool_view()
            .buf_view()
            .set_ator(uc.ator_result_mut_ptr());
    }
    uc.string_pool_view().buf_view().set_unordered(true);
    uc.string_pool_view().set_initial_size(1024);
    uc.string_pool_view()
        .set_error_handling(uc.opts_view().unicode_error_handling());

    // SAFETY: these maps and buffers are empty fields of the live, unmoved load context,
    // and use its two initialized allocators, which are torn down only after them
    // (`free_temp`, `free_result`). The comparators read no user data.
    unsafe {
        map_init(
            uc.prop_type_map_view(),
            uc.ator_tmp_view(),
            map_cmp_const_char_ptr,
            ptr::null_mut(),
        );
        map_init(
            uc.fbx_id_map_view(),
            uc.ator_tmp_view(),
            map_cmp_uint64,
            ptr::null_mut(),
        );
        map_init(
            uc.ptr_fbx_id_map_view(),
            uc.ator_tmp_view(),
            map_cmp_ptr_id,
            ptr::null_mut(),
        );
        map_init(
            uc.texture_file_map_view(),
            uc.ator_tmp_view(),
            map_cmp_const_char_ptr,
            ptr::null_mut(),
        );
        map_init(
            uc.anim_stack_map_view(),
            uc.ator_tmp_view(),
            map_cmp_const_char_ptr,
            ptr::null_mut(),
        );
        map_init(
            uc.fbx_attr_map_view(),
            uc.ator_tmp_view(),
            map_cmp_uint64,
            ptr::null_mut(),
        );
        map_init(
            uc.node_prop_set_view(),
            uc.ator_tmp_view(),
            map_cmp_const_char_ptr,
            ptr::null_mut(),
        );
        map_init(
            uc.dom_node_map_view(),
            uc.ator_tmp_view(),
            map_cmp_uintptr,
            ptr::null_mut(),
        );

        uc.tmp_view().set_ator(uc.ator_tmp_mut_ptr());
        uc.tmp_parse_view().set_ator(uc.ator_tmp_mut_ptr());
        uc.tmp_stack_view().set_ator(uc.ator_tmp_mut_ptr());
        uc.tmp_connections_view().set_ator(uc.ator_tmp_mut_ptr());
        uc.tmp_node_ids_view().set_ator(uc.ator_tmp_mut_ptr());
        uc.tmp_elements_view().set_ator(uc.ator_tmp_mut_ptr());
        uc.tmp_element_offsets_view()
            .set_ator(uc.ator_tmp_mut_ptr());
        uc.tmp_element_fbx_ids_view()
            .set_ator(uc.ator_tmp_mut_ptr());
        uc.tmp_element_ptrs_view().set_ator(uc.ator_tmp_mut_ptr());
        for i in 0..ELEMENT_TYPE_COUNT {
            uc.tmp_typed_element_offsets_at(i)
                .set_ator(uc.ator_tmp_mut_ptr());
        }
        uc.tmp_mesh_textures_view().set_ator(uc.ator_tmp_mut_ptr());
        uc.tmp_full_weights_view().set_ator(uc.ator_tmp_mut_ptr());
        uc.tmp_dom_nodes_view().set_ator(uc.ator_tmp_mut_ptr());
        uc.tmp_element_id_view().set_ator(uc.ator_tmp_mut_ptr());
        uc.tmp_ascii_spans_view().set_ator(uc.ator_tmp_mut_ptr());

        for i in 0..THREAD_GROUP_COUNT {
            uc.tmp_thread_parse_at(i).set_ator(uc.ator_tmp_mut_ptr());
            uc.tmp_thread_parse_at(i).set_unordered(true);
            uc.tmp_thread_parse_at(i).set_clearable(true);
        }

        uc.result_view().set_ator(uc.ator_result_mut_ptr());
    }

    uc.tmp_view().set_unordered(true);
    uc.tmp_parse_view().set_unordered(true);
    uc.tmp_parse_view().set_clearable(true);
    uc.result_view().set_unordered(true);

    // SAFETY: the warning state, error sink, result buffer, temp allocator and string pool
    // are fields of the same live, unmoved context.
    unsafe {
        uc.warnings_view().set_error(uc.error_mut_ptr());
        uc.warnings_view().set_result(uc.result_mut_ptr());
        uc.warnings_view()
            .tmp_stack_view()
            .set_ator(uc.ator_tmp_mut_ptr());
        uc.string_pool_view().set_warnings(uc.warnings_mut_ptr());
    }

    // Set zero size `swap_arr` to a non-NULL buffer so we can tell the difference between empty
    // array and an allocation failure.
    // C: `uc->swap_arr = (char*)ufbxi_zero_size_buffer;` — the const cast is
    // C-parity: the buffer is replaced by `ufbxi_grow_array` before any write.
    uc.set_swap_arr(ZERO_SIZE_BUFFER.as_ptr() as *mut u8);

    // NOTE: Though `inflate_retain` leaks out of the scope we don't use it outside this function.
    // cppcheck-suppress autoVariables
    // SAFETY: `inflate_retain` is an allocated, aligned stack place reached
    // through its write-capable `MaybeUninit::as_mut_ptr`; its `initialized`
    // leaf is written here before anything reads it. The local is not moved
    // or dropped until after `load_imp` returns and `free_temp` has joined/freed
    // the thread pool, so synchronous inflation and every deferred task that
    // copies the pointer finish while the storage is live and unmoved.
    unsafe {
        (&raw mut (*inflate_retain.as_mut_ptr()).initialized).write(false);
        uc.set_inflate_retain(inflate_retain.as_mut_ptr());
    }

    // SAFETY: `load_imp` takes the same `&Context` this fn was handed, now fully
    // initialized by the setup above.
    let ok: bool = unsafe { load_imp(uc) }.is_ok();

    uc.close_stream();

    free_temp(uc);

    if ok {
        // SAFETY: `ok` means `load_imp` succeeded, and its last act is storing
        // the retained `ufbxi_scene_imp` into `uc`, so `scene_imp()` is the live
        // result-buffer header whose own `scene` field is projected here. (The
        // success-path `clear_error` of the caller's slot lives in the boundary
        // shim — PORTING.md "Trailing `ufbx_error *error`".)
        Ok(unsafe { &raw mut (*uc.scene_imp()).scene })
    } else {
        // C copies the fixed error into the caller's slot; the `Result` shape
        // carries it by value (the shim owns the slot writes; C's
        // unsupported-version rewrite ran only with a non-null slot, but the
        // rewrite is observable only through the slot, so applying it to the
        // carried value is byte-equivalent).
        let mut fixed: Error = Error::default();
        let fixed_view = crate::native::error::ErrorView::from_mut(&mut fixed);
        fix_error_type(uc.error_view(), b"Failed to load\0", Some(fixed_view));
        if fixed.type_ == ErrorType::Unknown
            && uc.scene_view().metadata_view().file_format() == FileFormat::Fbx
            && !supports_version(uc.version())
        {
            fixed.description = crate::prelude::String::from_static(
                b"Unsupported version\0",
                b"Unsupported version".len(),
            );
            fixed.type_ = ErrorType::UnsupportedVersion;
            ufbxi_fmt_err_info!(
                Some(crate::native::error::ErrorView::from_mut(&mut fixed)),
                "%u",
                uc.version()
            );
        }
        free_result(uc);
        Err(fixed)
    }
}

// -- Animation evaluation (ufbx.c:25715)

// ufbx.c:25717-25722 `ufbxi_override_less_than_prop`
// C: `ufbxi_forceinline`.
#[inline(always)]
pub(crate) fn override_less_than_prop<MO: Mode, MP: Mode>(
    over: &View<PropOverride, MO>,
    element_id: u32,
    prop: &View<Prop, MP>,
) -> bool {
    if over.element_id() != element_id {
        return over.element_id() < element_id;
    }
    if over._internal_key() != prop._internal_key() {
        return over._internal_key() < prop._internal_key();
    }
    // C: `return strcmp(over->prop_name.data, prop->name.data);` — the `int`
    // result converts to `bool` (nonzero == true), so ANY name difference
    // reports "less".
    // PORT DIVERGENCE (ufbx.c:25721): upstream `strcmp` scans `prop.name` to a
    // NUL, but on the NOT_FOUND path of `evaluate_prop_flags_len` it is the
    // caller's raw `_len` name and need not be NUL-terminated (over-read on an
    // element_id + `_internal_key` collision). `str_cmp` reads only `min(len)`
    // bytes with the same ordering for NUL-terminated names; reconcile on sync.
    sp::str_cmp(over.prop_name_view().bytes(), prop.name_view().bytes()) != 0
}

// ufbx.c:25724-25729 `ufbxi_override_equals_to_prop`
// C: `ufbxi_forceinline`.
#[inline(always)]
pub(crate) fn override_equals_to_prop<MO: Mode, MP: Mode>(
    over: &View<PropOverride, MO>,
    element_id: u32,
    prop: &View<Prop, MP>,
) -> bool {
    if over.element_id() != element_id {
        return false;
    }
    if over._internal_key() != prop._internal_key() {
        return false;
    }
    // PORT DIVERGENCE (ufbx.c:25728): as in `override_less_than_prop` — the
    // upstream `strcmp` over-reads a non-NUL `_len` `prop.name`; use the
    // length-bounded `str_cmp` instead; reconcile once upstream lands the fix.
    sp::str_cmp(over.prop_name_view().bytes(), prop.name_view().bytes()) == 0
}

// ufbx.c:25731-25752 `ufbxi_find_prop_override`
#[inline(never)]
pub(crate) fn find_prop_override(
    overrides: &View<List<PropOverride>, Const>,
    element_id: u32,
    prop: &View<Prop, Mut>,
) -> bool {
    let ix = overrides.lower_bound_eq(
        16,
        |a| override_less_than_prop(a, element_id, prop),
        |a| override_equals_to_prop(a, element_id, prop),
    );

    if let Some(ix) = ix {
        let over = overrides.at(ix);
        // C: `const uint32_t clear_flags = UFBX_PROP_FLAG_NO_VALUE | UFBX_PROP_FLAG_NOT_FOUND;`
        let clear_flags: u32 = PropFlags::NO_VALUE.raw() | PropFlags::NOT_FOUND.raw();
        prop.set_flags(PropFlags::from_raw(
            (prop.flags().raw() & !clear_flags) | PropFlags::OVERRIDDEN.raw(),
        ));
        // C: `prop->value_vec4 = over->value;` then `prop->value_real_arr[3] = 0.0f;`
        // — the union's four-real view; its trailing lane is `value_vec4.w`.
        let mut value = over.value();
        value.w = 0.0;
        prop.set_value_vec4(value);
        prop.set_value_int(over.value_int());
        prop.set_value_str(over.value_str());
        // C: `prop->value_blob.data = prop->value_str.data;` + `.size = ....length;`
        let mut blob = prop.value_blob();
        blob.data = prop.value_str().data;
        blob.size = prop.value_str().length;
        prop.set_value_blob(blob);
        true
    } else {
        false
    }
}

// ufbx.c:25754-25767 `ufbxi_find_element_prop_overrides`
#[inline(never)]
pub(crate) fn find_element_prop_overrides(
    overrides: &View<List<PropOverride>, Const>,
    element_id: u32,
) -> Run<'_, PropOverride, Const> {
    // C: `size_t begin = overrides->count, end = begin;` — the lower bound does
    // not write on a miss; `unwrap_or` reproduces the pre-init.
    let begin: usize = overrides
        .lower_bound_eq(
            32,
            |a| a.element_id() < element_id,
            |a| a.element_id() == element_id,
        )
        .unwrap_or(overrides.count());
    let end: usize = overrides.upper_bound_eq(32, begin, |a| a.element_id() == element_id);

    // C: `ufbx_prop_override_list result = { overrides->data + begin, end - begin };`
    Run::from_list(overrides).subrun(begin, end - begin)
}

// ufbx.c:25769-25775 `ufbxi_anim_layer_combine_ctx`
// C's `const ufbx_anim *anim` / `const ufbx_element *element` are read-only
// borrows of the objects being evaluated, so the ctx carries them as frozen
// `Const` views: the liveness contract is discharged once, at the view mint in
// `evaluate_props`, instead of riding untyped inside raw pointers that any safe
// construction site could fill with garbage — which is what lets
// `combine_anim_layer` be an honest safe fn.
#[repr(C)]
pub(crate) struct AnimLayerCombineCtx<'a> {
    pub anim: &'a View<Anim, Const>,
    pub element: &'a View<Element, Const>,
    pub time: f64,
    pub rotation_order: RotationOrder,
    pub has_rotation_order: bool,
}

// ufbx.c:25777-25783 `ufbxi_pow_abs`
#[inline(never)]
pub(crate) fn pow_abs(v: f64, e: f64) -> f64 {
    if e <= 0.0 {
        return 1.0;
    }
    if e >= 1.0 {
        return v;
    }
    let sign: f64 = if v < 0.0 { -1.0 } else { 1.0 };
    sign * math::pow(v * sign, e)
}

// `ufbx_vec3` in/out slot: `ufbxi_combine_anim_layer`'s `ufbx_vec3 *result`
// addresses the `ufbx_prop` value union inside the caller's prop run, which is
// arena memory, so its components are read and written one at a time through a
// view instead of a `&mut`.
impl<M: Mode> View<Vec3, M> {
    #[inline(always)]
    pub(crate) fn x(&self) -> Real {
        view_read_shared!(self, x)
    }
    #[inline(always)]
    pub(crate) fn y(&self) -> Real {
        view_read_shared!(self, y)
    }
    #[inline(always)]
    pub(crate) fn z(&self) -> Real {
        view_read_shared!(self, z)
    }
    // C reads the slot as a whole struct (`ufbx_euler_to_quat(*result, ...)`);
    // `ufbx_vec3` is three `ufbx_real`s with no padding, so the field-wise copy
    // moves the same bytes.
    #[inline(always)]
    pub(crate) fn vec3(&self) -> Vec3 {
        Vec3 {
            x: self.x(),
            y: self.y(),
            z: self.z(),
        }
    }
}

impl View<Vec3, Mut> {
    #[inline(always)]
    pub(crate) fn set_x(&self, value: Real) {
        view_write!(self, x, value)
    }
    #[inline(always)]
    pub(crate) fn set_y(&self, value: Real) {
        view_write!(self, y, value)
    }
    #[inline(always)]
    pub(crate) fn set_z(&self, value: Real) {
        view_write!(self, z, value)
    }
    // C assigns the slot as a whole struct (`*result = *value;`); field-wise
    // for the same reason as `vec3()`.
    #[inline(always)]
    pub(crate) fn set_vec3(&self, value: Vec3) {
        self.set_x(value.x);
        self.set_y(value.y);
        self.set_z(value.z);
    }
}

// Recursion is limited by the fact that we recurse only when the property name is "Lcl Rotation"
// and when recursing we always evaluate the property "RotationOrder"
// ufbx.c:25785-25837 `ufbxi_combine_anim_layer`
// `ufbxi_recursive_function_void(ufbxi_combine_anim_layer, ..., 2, ...)`
// (ufbx.c:25787-25788): under regression a thread-local depth guard wraps the
// recursive body; otherwise the macro is empty and the wrapper is a plain call.
// C's `const char *prop_name` is a string-pool pointer compared for interned
// identity only and never dereferenced, so it carries no contract and stays a
// bare `*const u8`.
#[inline(never)]
pub(crate) fn combine_anim_layer(
    ctx: &mut AnimLayerCombineCtx<'_>,
    layer: &View<AnimLayer>,
    weight: Real,
    prop_name: *const u8,
    result: &View<Vec3, Mut>,
    value: &Vec3,
) {
    #[cfg(feature = "regression")]
    {
        std::thread_local! {
            static UFBXI_RECURSION_DEPTH: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
        }
        UFBXI_RECURSION_DEPTH.with(|d| {
            ufbx_assert!(d.get() < 2);
            d.set(d.get() + 1);
        });
        combine_anim_layer_rec(ctx, layer, weight, prop_name, result, value);
        UFBXI_RECURSION_DEPTH.with(|d| d.set(d.get() - 1));
    }
    #[cfg(not(feature = "regression"))]
    combine_anim_layer_rec(ctx, layer, weight, prop_name, result, value);
}

// ufbx.c:25790-25837 `ufbxi_combine_anim_layer` body (the `_rec` half of the
// `ufbxi_recursive_function` body; see the wrapper above)
#[inline(never)]
fn combine_anim_layer_rec(
    ctx: &mut AnimLayerCombineCtx<'_>,
    layer: &View<AnimLayer>,
    weight: Real,
    prop_name: *const u8,
    result: &View<Vec3, Mut>,
    value: &Vec3,
) {
    if layer.compose_rotation()
        && layer.blended()
        && prop_name == sp::Lcl_Rotation.as_ptr()
        && !ctx.has_rotation_order
    {
        let rp: Prop = evaluate_prop_len_view(
            ctx.anim,
            ctx.element,
            EvalPropName::from_slice(&sp::RotationOrder[..sp::RotationOrder.len() - 1]),
            ctx.time,
        );
        // NOTE: Defaults to 0 (UFBX_ROTATION_XYZ) gracefully if property is not found
        if rp.value_int >= 0 && rp.value_int <= RotationOrder::Spheric as i64 {
            // C: `(ufbx_rotation_order)rp.value_int` — in-range by the guard.
            ctx.rotation_order = enum_from_raw::<RotationOrder>(rp.value_int);
        } else {
            ctx.rotation_order = RotationOrder::Xyz;
        }
        ctx.has_rotation_order = true;
    }

    if layer.additive() {
        if layer.compose_scale() && prop_name == sp::Lcl_Scaling.as_ptr() {
            // C: `result->x *= (ufbx_real)ufbxi_pow_abs(value->x, weight);`
            // — `ufbxi_pow_abs` takes `double`, so both args promote to double
            // and the result narrows back to `ufbx_real` before the multiply.
            result.set_x(result.x() * pow_abs(as_f64!(value.x), as_f64!(weight)) as Real);
            result.set_y(result.y() * pow_abs(as_f64!(value.y), as_f64!(weight)) as Real);
            result.set_z(result.z() * pow_abs(as_f64!(value.z), as_f64!(weight)) as Real);
        } else if layer.compose_rotation() && prop_name == sp::Lcl_Rotation.as_ptr() {
            let a: Quat = euler_to_quat(result.vec3(), ctx.rotation_order);
            let mut b: Quat = euler_to_quat(*value, ctx.rotation_order);
            b = quat_slerp(IDENTITY_QUAT, b, weight);
            let res: Quat = mul_quat(a, b);
            result.set_vec3(quat_to_euler(res, ctx.rotation_order));
        } else {
            result.set_x(result.x() + value.x * weight);
            result.set_y(result.y() + value.y * weight);
            result.set_z(result.z() + value.z * weight);
        }
    } else if layer.blended() {
        // C: `ufbx_real res_weight = 1.0f - weight;`
        let res_weight: Real = 1.0 - weight;
        if layer.compose_scale() && prop_name == sp::Lcl_Scaling.as_ptr() {
            // C: `result->x = (ufbx_real)(ufbxi_pow_abs(result->x, res_weight) * ufbxi_pow_abs(value->x, weight));`
            // — `ufbxi_pow_abs` takes `double`; the product stays in double and
            // narrows to `ufbx_real` only on the assignment.
            result.set_x(
                (pow_abs(as_f64!(result.x()), res_weight as f64)
                    * pow_abs(as_f64!(value.x), as_f64!(weight))) as Real,
            );
            result.set_y(
                (pow_abs(as_f64!(result.y()), res_weight as f64)
                    * pow_abs(as_f64!(value.y), as_f64!(weight))) as Real,
            );
            result.set_z(
                (pow_abs(as_f64!(result.z()), res_weight as f64)
                    * pow_abs(as_f64!(value.z), as_f64!(weight))) as Real,
            );
        } else if layer.compose_rotation() && prop_name == sp::Lcl_Rotation.as_ptr() {
            let a: Quat = euler_to_quat(result.vec3(), ctx.rotation_order);
            let b: Quat = euler_to_quat(*value, ctx.rotation_order);
            let res: Quat = quat_slerp(a, b, weight);
            result.set_vec3(quat_to_euler(res, ctx.rotation_order));
        } else {
            result.set_x(result.x() * res_weight + value.x * weight);
            result.set_y(result.y() * res_weight + value.y * weight);
            result.set_z(result.z() * res_weight + value.z * weight);
        }
    } else {
        result.set_vec3(*value);
    }
}

// ufbx.c:25839-25845 `ufbxi_anim_layer_might_contain_id`
// C: `ufbxi_forceinline`.
#[inline(always)]
pub(crate) fn anim_layer_might_contain_id<M: Mode>(layer: &View<AnimLayer, M>, id: u32) -> bool {
    let element_id_bitmask = layer._element_id_bitmask();
    // C: `uint32_t id_mask = ufbxi_arraycount(layer->_element_id_bitmask) - 1;`
    let id_mask: u32 = (element_id_bitmask.len() - 1) as u32;
    // C: `bool ok = id - layer->_min_element_id <= (layer->_max_element_id - layer->_min_element_id);`
    // — unsigned wrapping subtraction.
    let mut ok: bool = id.wrapping_sub(layer._min_element_id())
        <= layer
            ._max_element_id()
            .wrapping_sub(layer._min_element_id());
    // `id_mask` is the bitmask array's length minus one and that length is a
    // power of two, so `(id >> 5) & id_mask` indexes it.
    ok &= (element_id_bitmask[((id >> 5) & id_mask) as usize] & (1u32 << (id & 31))) != 0;
    ok
}

// Sentinel-tolerant read of `ufbx_anim_prop.element`: `layer->anim_props` is
// terminated by a zeroed sentinel entry (ufbx.c:22340, `num_anim_props + 1`)
// whose `element` slot is NULL, so the walk in `evaluate_props` reads the field
// as bare pointer bits instead of through the non-null `Ref<Element>`.
impl<M: Mode> View<AnimProp, M> {
    #[inline(always)]
    pub(crate) fn element_target_ptr(&self) -> *mut Element {
        // SAFETY: `element_ptr()` addresses the viewed prop's own `element`
        // field, which is `repr(transparent)` over `NonNull<Element>`, so
        // reading it as `*mut Element` reinterprets the same bytes in place and
        // tolerates the run's NULL sentinel.
        unsafe { ref_ptr(self.element_ptr()) }
    }
}

// ufbx.c:25847-25906 `ufbxi_evaluate_props`
#[inline(never)]
pub(crate) fn evaluate_props(
    anim: &View<Anim, Const>,
    element: &View<Element, Const>,
    time: f64,
    props: Run<'_, Prop>,
    flags: u32,
) {
    // C: `ufbxi_anim_layer_combine_ctx combine_ctx = { anim, element, time };`
    let mut combine_ctx = AnimLayerCombineCtx {
        anim,
        element,
        time,
        rotation_order: RotationOrder::Xyz,
        has_rotation_order: false,
    };

    let element_id: u32 = element.element_id();
    let num_layers: usize = anim.layers_view().count();
    for layer_ix in 0..num_layers {
        // C: `ufbx_anim_layer *layer = anim->layers.data[layer_ix];` — loaded
        // as the STORED pointer out of the ref list (never re-derived from a
        // read-only view), so it keeps the scene's write-capable provenance
        // that the callees' non-const `ufbx_anim_layer *` parameters
        // (ufbx.c:19408, ufbx.c:25787) are entitled to.
        let layer: Ref<AnimLayer> = anim.layers_view().ref_at(layer_ix);
        let layer_view: &View<AnimLayer> = layer.view();
        if !anim_layer_might_contain_id(layer_view, element_id) {
            continue;
        }

        // Find the weight for the current layer
        // TODO: Should this be searched from multiple layers?
        let mut weight: Real = if layer_ix < anim.override_layer_weights_view().count() {
            anim.override_layer_weights_view().copy_at(layer_ix)
        } else {
            layer_view.weight()
        };
        if layer_view.weight_is_animated() && layer_view.blended() {
            // C: `ufbx_anim_prop *weight_aprop = ufbxi_find_anim_prop_start(layer, &layer->element);`
            let weight_aprop = find_anim_prop_start(layer_view, layer_view.element());
            if let Some(weight_aprop) = weight_aprop {
                // C: `weight = ufbx_evaluate_anim_value_real_flags(...) / (ufbx_real)100.0;`
                weight = evaluate_anim_value_real_flags(
                    Some(weight_aprop.at(0).anim_value().view::<Const>()),
                    time,
                    flags,
                ) / (100.0 as Real);
                // C: `if (weight < 0.0f) weight = 0.0f;`
                if weight < 0.0 {
                    weight = 0.0;
                }
                // C: `if (weight > 0.99999f) weight = 1.0f;` — the FLOAT
                // literal is compared in `ufbx_real`; when that is double the
                // conversion is (double)(float)0.99999.
                if weight > 0.99999f32 as Real {
                    weight = 1.0;
                }
            }
        }

        let Some(aprops) = find_anim_prop_start(layer_view, element) else {
            continue;
        };
        // C walks `aprop` up to the zeroed sentinel after the list, which matches no
        // element and no name; past the end is that same non-match here.
        let mut ix: usize = 0;
        let aprop_at = |ix: usize| (ix < aprops.len()).then(|| aprops.at(ix));

        // C: `for (size_t i = 0; i < num_props; i++) { ufbx_prop *prop = &props[i]; ... }`
        for prop in props.iter() {
            // Don't evaluate on top of overridden properties
            if (prop.flags().raw() & PropFlags::OVERRIDDEN.raw()) != 0 {
                continue;
            }

            // Connections override animation by default
            if (prop.flags().raw() & PropFlags::CONNECTED.raw()) != 0 && !anim.ignore_connections()
            {
                continue;
            }

            // C: `while (aprop->element == element && aprop->_internal_key < prop->_internal_key) aprop++;`
            while aprop_at(ix).is_some_and(|aprop| {
                std::ptr::eq(aprop.element_target_ptr(), element.as_ptr())
                    && aprop._internal_key() < prop._internal_key()
            }) {
                ix += 1;
            }
            // C: `if (aprop->prop_name.data != prop->name.data)`
            //    `while (aprop->element == element && strcmp(aprop->prop_name.data, prop->name.data) < 0) aprop++;`
            if aprop_at(ix).is_some_and(|aprop| aprop.prop_name_view().data() != prop.name().data) {
                while aprop_at(ix).is_some_and(|aprop| {
                    std::ptr::eq(aprop.element_target_ptr(), element.as_ptr())
                        && c_strcmp(aprop.prop_name_view().bytes(), prop.name_view().bytes()) < 0
                }) {
                    ix += 1;
                }
            }

            // TODO: Should we skip the blending for the first layer _per property_
            // This could be done by having `UFBX_PROP_FLAG_ANIMATION_EVALUATED`
            // that gets set for the first layer of animation that is applied.
            if let Some(aprop) =
                aprop_at(ix).filter(|aprop| aprop.prop_name_view().data() == prop.name().data)
            {
                let v: Vec3 = evaluate_anim_value_vec3_flags(
                    Some(aprop.anim_value().view::<Const>()),
                    time,
                    flags,
                );
                if layer_ix == 0 {
                    // C: `prop->value_vec3 = v;` — the `ufbx_prop` value
                    // union's 3-real view over `value_vec4`.
                    prop.value_vec4_view().xyz_view().set_vec3(v);
                } else {
                    // C: the in/out slot is `prop`'s own `value_vec4` union
                    // viewed as a `ufbx_vec3`.
                    let result: &View<Vec3, Mut> = prop.value_vec4_view().xyz_view();
                    combine_anim_layer(
                        &mut combine_ctx,
                        layer_view,
                        weight,
                        prop.name().data,
                        result,
                        &v,
                    );
                }
            }
        }
    }

    // C: `ufbxi_for(ufbx_prop, prop, props, num_props)`
    for prop in props.iter() {
        if (prop.flags().raw() & PropFlags::OVERRIDDEN.raw()) != 0 {
            continue;
        }
        // C: `prop->value_int = ufbxi_f64_to_i64(prop->value_real);` — the
        // value union's first real is `value_vec4.x`; `ufbxi_f64_to_i64` takes
        // `double`, so the `ufbx_real` argument promotes.
        prop.set_value_int(f64_to_i64(as_f64!(prop.value_vec4().x)));
    }
}

// Recursion limited by not calling `ufbx_evaluate_prop_len()` with a connected property,
// meaning it will never call `ufbxi_evaluate_connected_prop()` again indirectly.
// ufbx.c:25908-25933 `ufbxi_evaluate_connected_prop`
// `ufbxi_recursive_function_void(..., 3, ...)` (ufbx.c:25911-25912): see
// `combine_anim_layer` above for the guard shape.
#[inline(never)]
pub(crate) fn evaluate_connected_prop(
    prop: &View<Prop, Mut>,
    anim: &View<Anim, Const>,
    element: &View<Element, Const>,
    name: ConnectionPropKey<'_>,
    time: f64,
    flags: u32,
) {
    #[cfg(feature = "regression")]
    {
        std::thread_local! {
            static UFBXI_RECURSION_DEPTH: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
        }
        UFBXI_RECURSION_DEPTH.with(|d| {
            ufbx_assert!(d.get() < 3);
            d.set(d.get() + 1);
        });
        evaluate_connected_prop_rec(prop, anim, element, name, time, flags);
        UFBXI_RECURSION_DEPTH.with(|d| d.set(d.get() - 1));
    }
    #[cfg(not(feature = "regression"))]
    evaluate_connected_prop_rec(prop, anim, element, name, time, flags)
}

// ufbx.c:25914-25933 `ufbxi_evaluate_connected_prop` body (the `_rec` half of
// the `ufbxi_recursive_function` body; see the wrapper above)
#[inline(never)]
fn evaluate_connected_prop_rec(
    prop: &View<Prop, Mut>,
    anim: &View<Anim, Const>,
    element: &View<Element, Const>,
    name: ConnectionPropKey<'_>,
    time: f64,
    flags: u32,
) {
    let mut conn: Option<&View<Connection, Const>> = find_prop_connection(element, name);

    // C: `for (size_t i = 0; i < 1000 && conn; i++)`
    let mut i: usize = 0;
    while i < 1000 && conn.is_some() {
        let current = conn.expect("connection checked by loop condition");
        let next_conn = find_prop_connection(current.src_view(), connection_src_prop_key(current));
        if next_conn.is_none() {
            break;
        }
        conn = next_conn;
        i += 1;
    }

    // Found a non-cyclic connection
    let terminal = match conn {
        Some(conn) => {
            find_prop_connection(conn.src_view(), connection_src_prop_key(conn)).is_none()
        }
        None => false,
    };
    if terminal {
        let conn = conn.expect("terminal connection checked above");
        let ep: Prop = evaluate_prop_flags_len_view(
            anim,
            conn.src_view(),
            EvalPropName::from_string(conn.src_prop_view()),
            time,
            flags,
        );
        prop.set_value_vec4(ep.value_vec4);
        prop.set_value_int(ep.value_int);
        prop.set_value_str(ep.value_str);
        prop.set_value_blob(ep.value_blob);
    } else {
        // Connection not found, maybe it's animated?
        prop.set_flags(PropFlags::from_raw(
            prop.flags().raw() & !PropFlags::CONNECTED.raw(),
        ));
    }
}

#[inline(always)]
fn connection_src_prop_key<'a>(conn: &'a View<Connection, Const>) -> ConnectionPropKey<'a> {
    let src_prop = conn.src_prop_view();
    if src_prop.data().is_null() {
        ConnectionPropKey::from_option(None)
    } else {
        ConnectionPropKey::from_string(src_prop)
    }
}

// ufbx.c:25935-25939 `ufbxi_prop_iter`
// C's `prop`/`prop_end` and `over`/`over_end` pointer pairs are the runs of the
// items that remain, so "`prop != prop_end`" is "`prop` is not empty".
pub(crate) struct PropIter<'a> {
    pub prop: Run<'a, Prop, Const>,
    pub over: Run<'a, PropOverride, Const>,
    pub tmp: Prop,
}

/// C: `iter->prop++` / `iter->over++`: the run without its first item.
#[inline(always)]
fn run_next<T>(run: Run<'_, T, Const>) -> Run<'_, T, Const> {
    run.subrun(1, run.len() - 1)
}

// ufbx.c:25941-25952 `ufbxi_init_prop_iter_slow`
#[inline(never)]
pub(crate) fn init_prop_iter_slow<'a>(
    iter: &mut PropIter<'a>,
    anim: &'a View<Anim, Const>,
    element: &'a View<Element, Const>,
) {
    iter.prop = Run::from_list(element.props().props_view());
    iter.over = find_element_prop_overrides(anim.prop_overrides_view(), element.element_id());
    // C clears `iter->tmp` here when there are overrides; `init_prop_iter` already
    // constructed it zeroed.
}

// ufbx.c:25954-25962 `ufbxi_init_prop_iter`
// C fills an uninitialized `iter`; the iterator is returned by value instead.
#[inline(always)]
pub(crate) fn init_prop_iter<'a>(
    anim: &'a View<Anim, Const>,
    element: &'a View<Element, Const>,
) -> PropIter<'a> {
    let mut iter = PropIter {
        prop: Run::from_list(element.props().props_view()),
        over: Run::from_slice(&[]),
        tmp: crate::native::zeroed::zeroed(),
    };
    if anim.prop_overrides_view().count() > 0 {
        init_prop_iter_slow(&mut iter, anim, element);
    }
    iter
}

// ufbx.c:25964-26002 `ufbxi_next_prop_slow`
// The merged override lives in `iter.tmp`, which the next call rewrites: the
// returned view borrows the iterator, so it cannot outlive that call.
#[inline(never)]
pub(crate) fn next_prop_slow<'b>(iter: &'b mut PropIter<'_>) -> Option<&'b View<Prop, Const>> {
    let (prop, over) = (iter.prop, iter.over);
    if prop.len() == 0 && over.len() == 0 {
        return None;
    }

    // We can use `UINT32_MAX` as a terminating key (aka prefix) as prop names must
    // be valid UTF-8 and the byte sequence "\xff\xff\xff\xff" is not valid.
    let prop_key: u32 = if prop.len() != 0 {
        prop.at(0)._internal_key()
    } else {
        u32::MAX
    };
    let over_key: u32 = if over.len() != 0 {
        over.at(0)._internal_key()
    } else {
        u32::MAX
    };

    let cmp: i32;
    if prop_key != over_key {
        cmp = if prop_key < over_key { -1 } else { 1 };
    } else {
        cmp = c_strcmp(
            prop.at(0).name_view().bytes(),
            over.at(0).prop_name_view().bytes(),
        );
    }

    if cmp >= 0 {
        let over_view: &View<PropOverride, Const> = over.at(0);
        let dst: &mut Prop = &mut iter.tmp;
        dst.name = over_view.prop_name();
        dst._internal_key = over_view._internal_key();
        dst.type_ = PropType::Unknown;
        dst.flags = PropFlags::OVERRIDDEN;
        dst.value_str = over_view.value_str();
        dst.value_blob.data = dst.value_str.data;
        dst.value_blob.size = dst.value_str.length;
        dst.value_int = over_view.value_int();
        dst.value_vec4 = over_view.value();
        iter.over = run_next(over);
        if cmp == 0 {
            iter.prop = run_next(prop);
        }
        Some(View::from_ref(&iter.tmp))
    } else {
        iter.prop = run_next(prop);
        Some(prop.at(0))
    }
}

// ufbx.c:26004-26012 `ufbxi_next_prop`
#[inline(always)]
pub(crate) fn next_prop<'b>(iter: &'b mut PropIter<'_>) -> Option<&'b View<Prop, Const>> {
    if iter.over.len() == 0 {
        if iter.prop.len() == 0 {
            return None;
        }
        let prop = iter.prop;
        iter.prop = run_next(prop);
        Some(prop.at(0))
    } else {
        next_prop_slow(iter)
    }
}

// ufbx.c:26014-26062 `ufbxi_evaluate_selected_props`
#[inline(never)]
pub(crate) fn evaluate_selected_props(
    anim: &View<Anim, Const>,
    element: &View<Element, Const>,
    time: f64,
    props: Run<'_, Prop>,
    prop_names: &[&'static [u8]],
    flags: u32,
) -> crate::generated::Props {
    let max_props: usize = prop_names.len();
    // The names are interned NUL-terminated statics, compared by address below.
    let mut name: &'static [u8] = prop_names[0];
    let mut key: u32 = get_name_key_c(name);
    let mut num_props: usize = 0;

    #[cfg(feature = "regression")]
    {
        for i in 1..max_props {
            ufbx_assert!(c_strcmp(prop_names[i - 1], prop_names[i]) < 0);
        }
    }

    let mut name_ix: usize = 0;

    let mut iter = init_prop_iter(anim, element);
    // C: `while ((prop = ufbxi_next_prop(&iter)) != NULL)`
    while let Some(prop) = next_prop(&mut iter) {
        while name_ix < max_props {
            if key > prop._internal_key() {
                break;
            }
            if name.as_ptr() == prop.name().data {
                if (prop.flags().raw() & PropFlags::CONNECTED.raw()) != 0
                    && !anim.ignore_connections()
                {
                    // C: `ufbx_prop *dst = &props[num_props++];`
                    let dst: &View<Prop> = props.at(num_props);
                    num_props += 1;
                    dst.write_value(prop.copied());
                    evaluate_connected_prop(
                        dst,
                        anim,
                        element,
                        ConnectionPropKey::from_option(Some(&name[..name.len() - 1])),
                        time,
                        flags,
                    );
                } else if (prop.flags().raw()
                    & (PropFlags::ANIMATED.raw() | PropFlags::OVERRIDDEN.raw()))
                    != 0
                {
                    props.write_at(num_props, prop.copied());
                    num_props += 1;
                }
                break;
            } else if c_strcmp(name, prop.name_view().bytes()) < 0 {
                name_ix += 1;
                if name_ix < max_props {
                    // `name_ix < max_props` bounds the read inside the caller's
                    // name table, which the run re-checks.
                    name = prop_names[name_ix];
                    key = get_name_key_c(name);
                }
            } else {
                break;
            }
        }
    }

    evaluate_props(anim, element, time, props.subrun(0, num_props), flags);

    // C: `ufbx_props prop_list;` — every field is written below.
    let mut prop_list: crate::generated::Props = crate::native::zeroed::zeroed();
    prop_list.props.data = props.as_ptr();
    // C: `prop_list.props.count = prop_list.num_animated = num_props;`
    prop_list.props.count = num_props;
    prop_list.num_animated = num_props;
    // C: `prop_list.defaults = (ufbx_props*)&element->props;` — raw pointer
    // store into the `Option<Ref<Props>>` slot (same layout).
    // SAFETY: the destination is a field of the live local `prop_list`, reached
    // through a borrow, and the stored address is the caller's live element's own
    // `props` field.
    unsafe {
        *(&raw mut prop_list.defaults as *mut *const crate::generated::Props) =
            element.props().as_ptr()
    };
    prop_list
}

// Recursion limited by not calling `ufbx_evaluate_curve()` with `UFBX_EVALUATE_FLAG_NO_EXTRAPOLATION`.
// ufbx.c:26063-26130 `ufbxi_extrapolate_curve`
// `ufbxi_recursive_function(ufbx_real, ..., 3, ...)` (ufbx.c:26065-26066): see
// `combine_anim_layer` above for the guard shape.
#[inline(never)]
pub(crate) fn extrapolate_curve(
    curve: &View<AnimCurve, Const>,
    real_time: f64,
    flags: u32,
) -> Real {
    #[cfg(feature = "regression")]
    {
        std::thread_local! {
            static UFBXI_RECURSION_DEPTH: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
        }
        UFBXI_RECURSION_DEPTH.with(|d| {
            ufbx_assert!(d.get() < 3);
            d.set(d.get() + 1);
        });
        let ret = extrapolate_curve_rec(curve, real_time, flags);
        UFBXI_RECURSION_DEPTH.with(|d| d.set(d.get() - 1));
        ret
    }
    #[cfg(not(feature = "regression"))]
    extrapolate_curve_rec(curve, real_time, flags)
}

// ufbx.c:26067-26130 `ufbxi_extrapolate_curve` body (the `_rec` half of the
// `ufbxi_recursive_function` body; see the wrapper above)
#[inline(never)]
fn extrapolate_curve_rec(curve: &View<AnimCurve, Const>, real_time: f64, flags: u32) -> Real {
    let keys = curve.keyframes_view();
    let pre: bool = real_time < curve.min_time();
    let key: &View<Keyframe, Const>;
    // C: `ufbx_extrapolation ext;` — copied by value, matching C.
    let ext: Extrapolation;
    if pre {
        // `ufbx_evaluate_curve_flags` only extrapolates once it has established
        // `keyframes.count > 1`, so slot 0 is in bounds of the `at` check.
        key = keys.at(0);
        ext = curve.pre_extrapolation();
    } else {
        // As above — the keyframe list holds more than one element, so
        // `count - 1` does not underflow and indexes the last slot.
        key = keys.at(keys.count() - 1);
        ext = curve.post_extrapolation();
    }

    if ext.mode == ExtrapolationMode::Constant {
        return key.value();
    } else if ext.mode == ExtrapolationMode::Slope {
        // C: `ufbx_tangent tangent = *(pre ? &key->right : &key->left);`
        let tangent: Tangent = if pre { key.right() } else { key.left() };
        // C: `key->value + (ufbx_real)(tangent.dy * ((real_time - key->time) / tangent.dx))`
        // — `dx`/`dy` are float, promoted to double in the expression.
        return key.value()
            + (tangent.dy as f64 * ((real_time - key.time()) / tangent.dx as f64)) as Real;
    } else if ext.repeat_count == 0 {
        return key.value();
    }

    // Perform all operations in KTime ticks to be frame perfect
    let scene: Ref<Scene> = curve.element().scene();
    let scale: f64 = scene.view::<Const>().metadata_view().ktime_second() as f64;
    let min_time: f64 = math::rint(curve.min_time() * scale);
    let max_time: f64 = math::rint(curve.max_time() * scale);
    let time: f64 = real_time * scale;

    let delta: f64 = if pre {
        min_time - time
    } else {
        time - max_time
    };
    let duration: f64 = max_time - min_time;

    // Require at least one KTime unit
    if !(duration >= 1.0) {
        return key.value();
    }

    let rep: f64 = delta / duration;
    let mut rep_n: f64 = math::floor(rep);
    let mut rep_d: f64 = delta - rep_n * duration;

    if ext.repeat_count > 0 && rep_n >= ext.repeat_count as f64 {
        // Clamp to the repeat count to handle mirroring
        rep_n = (ext.repeat_count - 1) as f64;
        rep_d = duration;
    }

    if ext.mode == ExtrapolationMode::Mirror {
        let rep_parity: f64 = rep_n * 0.5 - math::floor(rep_n * 0.5);
        if rep_parity <= 0.25 {
            rep_d = duration - rep_d;
        }
    }

    if pre {
        rep_d = duration - rep_d;
    }
    let new_time: f64 = (min_time + rep_d) / scale;

    let mut value: Real = evaluate_curve_flags(
        Some(curve),
        new_time,
        key.value(),
        flags | crate::generated::EvaluateFlags::NO_EXTRAPOLATION.raw(),
    );

    if ext.mode == ExtrapolationMode::RepeatRelative {
        // The keyframe list holds more than one element (the caller only
        // extrapolates past that check), so both slots are in bounds.
        let mut val_delta: Real = keys.at(keys.count() - 1).value() - keys.at(0).value();
        if pre {
            val_delta = -val_delta;
        }
        // C: `value += val_delta * (ufbx_real)(rep_n + 1.0);`
        value += val_delta * ((rep_n + 1.0) as Real);
    }

    value
}

// C: `#if UFBXI_FEATURE_SCENE_EVALUATION` (ufbx.c:26132) — the whole eval
// context block below is gated on `feature = "scene-eval"`.

// ufbx.c:26134-26156 `ufbxi_eval_context`
#[cfg(feature = "scene-eval")]
#[repr(C)]
pub(crate) struct InnerEvalContext {
    pub src_element: *mut u8,
    pub dst_element: *mut u8,

    pub src_imp: *mut SceneImp,
    pub src_scene: Scene,
    pub opts: RawEvaluateOpts,
    pub anim: *mut Anim,
    pub time: f64,

    pub error: Error,

    // Allocators
    pub ator_result: Allocator,
    pub ator_tmp: Allocator,

    pub result: Buf,
    pub tmp: Buf,

    pub scene: Scene,

    pub scene_imp: *mut SceneImp,
}

// Safe `&EvalContext` handle over the fields-struct `InnerEvalContext`, mirroring
// the `Context`/`InnerContext` seam in `parse.rs`. `MaybeUninit` because it embeds
// the public `Scene` (enum-bearing) in `src_scene`/`scene`, so a plain
// `&InnerEvalContext` could not be formed soundly; `UnsafeCell` gives the interior
// mutability every `&EvalContext` site needs. Field is `pub(crate)` — the sole
// construction site lives in `native::api`.
#[repr(transparent)]
#[cfg(feature = "scene-eval")]
pub(crate) struct EvalContext(
    pub(crate) core::cell::UnsafeCell<core::mem::MaybeUninit<InnerEvalContext>>,
);

// Typed interior-mutable view over the `opts` field, reinterpreted in place.
// Generated ABI-fixed `RawEvaluateOpts` is the inner storage;
// `MaybeUninit` makes forming `&EvaluateOptsView` assert no validity — each leaf getter
// asserts only the field it reads.
#[cfg(feature = "scene-eval")]
pub(crate) type EvaluateOptsView = crate::native::view::View<RawEvaluateOpts>;

#[cfg(feature = "scene-eval")]
impl EvaluateOptsView {
    #[inline(always)]
    pub(crate) fn evaluate_caches(&self) -> bool {
        view_read!(self, evaluate_caches)
    }

    #[inline(always)]
    pub(crate) fn evaluate_flags(&self) -> u32 {
        view_read!(self, evaluate_flags)
    }

    #[inline(always)]
    pub(crate) fn evaluate_skinning(&self) -> bool {
        view_read!(self, evaluate_skinning)
    }

    #[inline(always)]
    pub(crate) fn load_external_files(&self) -> bool {
        view_read!(self, load_external_files)
    }

    #[inline(always)]
    pub(crate) fn open_file_cb_view(&self) -> &View<crate::generated::RawOpenFileCb> {
        view_project_mut!(self, open_file_cb)
    }

    #[inline(always)]
    pub(crate) fn normal_weighting(&self) -> crate::generated::NormalWeighting {
        view_read!(self, normal_weighting)
    }
}

// Mode-generic nested views over the allocator descriptors: `init_ator` only
// reads them, so the accessor serves a `Mut` context field and a `Const`
// boundary mint alike.
#[cfg(feature = "scene-eval")]
impl<M: crate::native::view::Mode> View<RawEvaluateOpts, M> {
    #[inline(always)]
    pub(crate) fn temp_allocator_view(&self) -> &View<crate::generated::RawAllocatorOpts, M> {
        view_project!(self, temp_allocator)
    }
    #[inline(always)]
    pub(crate) fn result_allocator_view(&self) -> &View<crate::generated::RawAllocatorOpts, M> {
        view_project!(self, result_allocator)
    }
}

#[cfg(feature = "scene-eval")]
impl EvalContext {
    #[inline(always)]
    pub(crate) fn get(&self) -> *mut InnerEvalContext {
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

    // `scene` (Scene) — typed VIEW handle (reinterpret-in-place); accessors on SceneView.
    #[inline(always)]
    pub(crate) fn scene_view(&self) -> &crate::native::parse::SceneView {
        view_project_mut!(self, scene)
    }

    // `src_scene` (Scene) — typed VIEW handle (reinterpret-in-place); accessors on SceneView.
    #[inline(always)]
    pub(crate) fn src_scene_view(&self) -> &crate::native::parse::SceneView {
        view_project_mut!(self, src_scene)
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

    // `opts` — typed VIEW handle (reinterpret-in-place); leaf accessors on `EvaluateOptsView`.
    #[inline(always)]
    pub(crate) fn opts_view(&self) -> &EvaluateOptsView {
        view_project_mut!(self, opts)
    }

    // `src_scene` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn src_scene_mut_ptr(&self) -> *mut Scene {
        view_raw_mut!(self, src_scene)
    }

    // `opts` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn opts_mut_ptr(&self) -> *mut RawEvaluateOpts {
        view_raw_mut!(self, opts)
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

    // `scene_imp` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn scene_imp(&self) -> *mut SceneImp {
        view_read!(self, scene_imp)
    }

    #[inline(always)]
    pub(crate) fn set_scene_imp(&self, scene_imp: *mut SceneImp) {
        view_write!(self, scene_imp, scene_imp)
    }

    // `time` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn time(&self) -> f64 {
        view_read!(self, time)
    }

    #[inline(always)]
    pub(crate) fn set_time(&self, time: f64) {
        view_write!(self, time, time)
    }

    // `anim` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn anim(&self) -> *mut Anim {
        view_read!(self, anim)
    }

    #[inline(always)]
    pub(crate) fn set_anim(&self, anim: *mut Anim) {
        view_write!(self, anim, anim)
    }

    // `src_imp` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn src_imp(&self) -> *mut SceneImp {
        view_read!(self, src_imp)
    }

    #[inline(always)]
    pub(crate) fn set_src_imp(&self, src_imp: *mut SceneImp) {
        view_write!(self, src_imp, src_imp)
    }

    #[inline(always)]
    pub(crate) fn dst_element(&self) -> *mut u8 {
        view_read!(self, dst_element)
    }

    #[inline(always)]
    pub(crate) fn set_dst_element(&self, dst_element: *mut u8) {
        view_write!(self, dst_element, dst_element)
    }

    // `src_element` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn src_element(&self) -> *mut u8 {
        view_read!(self, src_element)
    }

    #[inline(always)]
    pub(crate) fn set_src_element(&self, src_element: *mut u8) {
        view_write!(self, src_element, src_element)
    }
}

// ufbx.c:26158-26161 `ufbxi_translate_element`
// C: `ufbxi_forceinline`. C goes through `void*`; a typed reference keeps its own
// `T` on both sides. The offset is checked against the element buffer, so the only
// trust left is the arena one: the matching slot of the destination buffer holds
// (or will hold, before it is read) a copy of the same element.
#[cfg(feature = "scene-eval")]
#[inline(always)]
pub(crate) fn translate_ref<T>(ec: &EvalContext, elem: Ref<T>) -> Ref<T> {
    // C: `(ufbx_element*)(ec->dst_element + ((char*)elem - ec->src_element))`
    let offset = (elem.ptr() as usize).wrapping_sub(ec.src_element() as usize);
    assert!(offset < ec.scene_view().metadata_view().element_buffer_size());
    // SAFETY: `dst_element` is the base of a live result-buffer allocation of
    // `element_buffer_size` bytes, so the offset stays inside it; the element there
    // is a byte copy of the `T` at the same offset of the source buffer.
    unsafe { Ref::from_ptr(ec.dst_element().add(offset) as *mut T) }
}

// `ufbxi_translate_element` for nullable fields: `elem ? ... : NULL`.
#[cfg(feature = "scene-eval")]
#[inline(always)]
fn translate_opt<T>(ec: &EvalContext, elem: Option<Ref<T>>) -> Option<Ref<T>> {
    elem.map(|elem| translate_ref(ec, elem))
}

// ufbx.c:26163-26175 `ufbxi_translate_element_list`
// C takes `void *p_list` to accept every `ufbx_*_list`; the typed list view
// says the same without the cast.
#[cfg(feature = "scene-eval")]
#[inline(never)]
pub(crate) fn translate_element_list<T>(
    ec: &EvalContext,
    list: &crate::prelude::RefListView<T>,
) -> Result<(), Fail> {
    let count: usize = list.count();
    let src = list.as_run();
    let dst = ec.result_view().push_run::<Ref<T>>(count);
    ufbxi_check_err!(ec.error_view(), dst.is_some(), "dst");
    let dst = dst.unwrap();
    list.set_run(dst);
    for i in 0..count {
        dst.write_at(i, translate_ref(ec, src.copy_at(i)));
    }
    Ok(())
}

// ufbx.c:26177-26182 `ufbxi_translate_maps`
#[cfg(feature = "scene-eval")]
#[inline(never)]
pub(crate) fn translate_maps(ec: &EvalContext, maps: Run<'_, MaterialMap>) {
    // C: `ufbxi_nounroll ufbxi_for(ufbx_material_map, map, maps, count)`
    for map in maps.iter() {
        map.set_texture(translate_opt(ec, map.texture()));
    }
}

// ufbx.c:26184-26191 `ufbxi_translate_anim`
// C takes `ufbx_anim **p_anim` and replaces the pointer in place; here the anim
// comes in as a view and the copy is returned for the caller to store.
#[cfg(feature = "scene-eval")]
#[inline(never)]
pub(crate) fn translate_anim(
    ec: &EvalContext,
    p_anim: &View<Anim, Const>,
) -> Result<Ref<Anim>, Fail> {
    let anim = ec.result_view().push_copy_run(p_anim.one_run());
    ufbxi_check_err!(ec.error_view(), anim.is_some(), "anim");
    let anim: &View<Anim> = anim.unwrap().at(0);
    translate_element_list(ec, anim.layers_view())?;
    // C: `*p_anim = anim;`
    // SAFETY: `anim` lives in the result buffer, with the evaluated scene.
    Ok(unsafe { anim.to_ref() })
}

// The rebasing C spells inline in `ufbxi_evaluate_imp`:
// `list->data = dst->data + (list->data - src->data)`.
#[cfg(feature = "scene-eval")]
fn translate_connections(
    list: &ListView<Connection>,
    src: &ListView<Connection>,
    dst: &ListView<Connection>,
) {
    let offset = (list.data() as usize).wrapping_sub(src.data() as usize);
    list.set_sub_list(dst, offset / size_of::<Connection>(), list.count());
}

// ufbx.c:26193-26532 `ufbxi_evaluate_imp`
// Rebuilds the scene in one byte copy of the element buffer: every element is copied
// to the same offset of `element_data`, and every reference is then translated by
// that offset, which `translate_ref` checks against the buffer size.
#[cfg(feature = "scene-eval")]
#[inline(never)]
pub(crate) fn evaluate_imp(ec: &EvalContext) -> Result<(), Fail> {
    // C: `ec->scene = ec->src_scene;` — struct assignment (memcpy).
    ec.scene_view().write_value(ec.src_scene_view().copied());
    let num_elements: usize = ec.scene_view().elements_view().count();

    // C: `char *element_data = (char*)ufbxi_push(&ec->result, uint64_t, ec->scene.metadata.element_buffer_size/8);`
    let element_data: *mut u8 = ec
        .result_view()
        .push::<u64>(ec.scene_view().metadata_view().element_buffer_size() / 8)
        as *mut u8;
    ufbxi_check_err!(ec.error_view(), !element_data.is_null(), "element_data");

    // The element loop below writes every slot before the list is read.
    let elements_run = ec.result_view().push_run::<Ref<Element>>(num_elements);
    ufbxi_check_err!(
        ec.error_view(),
        elements_run.is_some(),
        "ec->scene.elements.data"
    );
    ec.scene_view()
        .elements_view()
        .set_run(elements_run.unwrap());

    // C: `ec->src_element = (char*)ec->src_scene.elements.data[0];` — read
    // through the source ref list's own bounds-checked slot accessor: per the
    // source-scene premise the source element list is a live array and holds at
    // least the root node, so index 0 is in bounds and yields the base element
    // of the source element buffer.
    ec.set_src_element(ec.src_scene_view().elements_view().at(0).get() as *mut u8);
    ec.set_dst_element(element_data);

    // Every element is listed once in its per-type list at `typed_id`, so the element
    // loop below writes every slot before the lists are read.
    for i in 0..ELEMENT_TYPE_COUNT {
        let list = ec.scene_view().elements_by_type_at(i);
        let elements_run = ec.result_view().push_run::<Ref<Element>>(list.count());
        ufbxi_check_err!(
            ec.error_view(),
            elements_run.is_some(),
            "ec->scene.elements_by_type[i].data"
        );
        list.set_run(elements_run.unwrap());
    }

    let num_connections: usize = ec.scene_view().connections_dst_view().count();
    let connections_src = ec.result_view().push_run::<Connection>(num_connections);
    let connections_dst = ec.result_view().push_run::<Connection>(num_connections);
    ufbxi_check_err!(
        ec.error_view(),
        connections_src.is_some(),
        "ec->scene.connections_src.data"
    );
    ufbxi_check_err!(
        ec.error_view(),
        connections_dst.is_some(),
        "ec->scene.connections_dst.data"
    );
    ec.scene_view()
        .connections_src_view()
        .set_run(connections_src.unwrap());
    ec.scene_view()
        .connections_dst_view()
        .set_run(connections_dst.unwrap());
    for i in 0..num_connections {
        // C: `ufbx_connection *src = &ec->scene.connections_src.data[i];` and
        // the `connections_dst` sibling — the destination slots as views: both
        // runs were pushed with `num_connections` elements (non-null, checked
        // just above) and per the source-scene premise both lists carry that
        // count, so the indexing is in bounds of each.
        let src: &View<Connection> = ec.scene_view().connections_src_view().at(i);
        let dst: &View<Connection> = ec.scene_view().connections_dst_view().at(i);
        // C: `*src = ec->src_scene.connections_src.data[i];` (struct
        // assignment) and its `connections_dst` sibling — each source slot read
        // through that list's own bounds-checked accessor: per the source-scene
        // premise both source runs hold `num_connections` live
        // `ufbx_connection`s, so slot `i` is in bounds of each, and the
        // destination views the matching slot of the freshly pushed run, a
        // separate allocation.
        src.write_value(ec.src_scene_view().connections_src_view().copy_at(i));
        dst.write_value(ec.src_scene_view().connections_dst_view().copy_at(i));
        src.set_src(translate_ref(ec, src.src()));
        src.set_dst(translate_ref(ec, src.dst()));
        dst.set_src(translate_ref(ec, dst.src()));
        dst.set_dst(translate_ref(ec, dst.dst()));
    }

    let elements_by_name = ec.result_view().push_run::<NameElement>(num_elements);
    ufbxi_check_err!(
        ec.error_view(),
        elements_by_name.is_some(),
        "ec->scene.elements_by_name.data"
    );
    ec.scene_view()
        .elements_by_name_view()
        .set_run(elements_by_name.unwrap());

    ec.scene_view()
        .set_root_node(translate_ref(ec, ec.scene_view().root_node()));
    // C: `ufbxi_translate_anim(ec, &ec->scene.anim)`, which asserts a non-NULL source.
    let anim = translate_anim(ec, ec.scene_view().anim_opt().unwrap().view())?;
    ec.scene_view().set_anim(anim);

    for i in 0..num_elements {
        let src: Ref<Element> = ec.src_scene_view().elements_view().ref_at(i);
        let dst: Ref<Element> = translate_ref(ec, src);
        let type_: usize = src.type_() as usize;
        let size: usize = ELEMENT_TYPE_SIZE[type_];
        ufbx_assert!(size > 0);
        // C: `memcpy(dst, src, size);`
        // SAFETY: `src` is a live element of the type whose size was just looked up,
        // and `dst` is its slot in the destination element buffer, which is laid out
        // identically and disjoint from the source.
        unsafe { ptr::copy_nonoverlapping(src.ptr() as *const u8, dst.ptr() as *mut u8, size) };

        // C: `ec->scene.elements.data[i] = dst;`
        ec.scene_view().elements_view().set_ref_at(i, dst);
        // C: `ec->scene.elements_by_type[src->type].data[src->typed_id] = dst;`
        ec.scene_view()
            .elements_by_type_at(type_)
            .set_ref_at(src.view::<Const>().typed_id() as usize, dst);

        let dst_view: &View<Element> = dst.view();

        // C: `dst->connections_src.data = ec->scene.connections_src.data +
        // (dst->connections_src.data - ec->src_scene.connections_src.data);`
        translate_connections(
            dst_view.connections_src_view(),
            ec.src_scene_view().connections_src_view(),
            ec.scene_view().connections_src_view(),
        );
        translate_connections(
            dst_view.connections_dst_view(),
            ec.src_scene_view().connections_dst_view(),
            ec.scene_view().connections_dst_view(),
        );
        if dst_view.instances_view().count() > 0 {
            translate_element_list(ec, dst_view.instances_view())?;
        }

        // C: `ufbx_name_element named = ec->src_scene.elements_by_name.data[i];`
        // then `named.element = ...; ec->scene.elements_by_name.data[i] = named;`
        // — copied straight into the destination slot here (same writes).
        // The destination entry as a view: the array was pushed with
        // `num_elements` entries (non-null, checked above) and per the
        // source-scene premise the list carries that count, so the indexing is
        // in bounds.
        let named: &View<NameElement> = ec.scene_view().elements_by_name_view().at(i);
        // The source entry is read through that list's own bounds-checked
        // accessor: per the source-scene premise `elements_by_name` holds
        // `num_elements` live entries, so slot `i` is in bounds, and `named`
        // views the matching slot of the freshly pushed destination array, a
        // separate allocation.
        named.write_value(ec.src_scene_view().elements_by_name_view().copy_at(i));
        named.set_element(translate_ref(ec, named.element()));
    }

    // C: `ufbxi_for_ptr_list(ufbx_node, p_node, ec->scene.nodes)` — the walk is
    // the destination scene's own node list, so each `*p_node` is one of the
    // element copies the loop above wrote into the destination buffer, viewed
    // in place.
    let nodes = ec.scene_view().nodes_view();
    for i in 0..nodes.count() {
        // C: `ufbx_node *node = *p_node;`
        let node: &View<UfbxNode> = nodes.at(i);
        node.set_parent(translate_opt(ec, node.parent()));

        translate_element_list(ec, node.children_view())?;

        node.set_attrib(translate_opt(ec, node.attrib()));
        node.set_mesh(translate_opt(ec, node.mesh()));
        node.set_light(translate_opt(ec, node.light()));
        node.set_camera(translate_opt(ec, node.camera()));
        node.set_bone(translate_opt(ec, node.bone()));
        node.set_inherit_scale_node(translate_opt(ec, node.inherit_scale_node()));
        node.set_scale_helper(translate_opt(ec, node.scale_helper()));
        node.set_bind_pose(translate_opt(ec, node.bind_pose()));

        if node.all_attribs_view().count() > 1 {
            translate_element_list(ec, node.all_attribs_view())?;
        } else if node.all_attribs_view().count() == 1 {
            // SAFETY: the one-element list is the node's own non-null `attrib` slot, set
            // just above and living with the node.
            unsafe {
                node.all_attribs_view()
                    .set_data(node.attrib_ptr() as *const Ref<Element>)
            };
        }

        node.set_geometry_transform_helper(translate_opt(ec, node.geometry_transform_helper()));

        translate_element_list(ec, node.materials_view())?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_mesh, p_mesh, ec->scene.meshes)` — see the
    // node walk above for the list-view iteration.
    let meshes = ec.scene_view().meshes_view();
    for i in 0..meshes.count() {
        // C: `ufbx_mesh *mesh = *p_mesh;`
        let mesh: &View<Mesh> = meshes.at(i);

        translate_element_list(ec, mesh.materials_view())?;
        translate_element_list(ec, mesh.skin_deformers_view())?;
        translate_element_list(ec, mesh.blend_deformers_view())?;
        translate_element_list(ec, mesh.cache_deformers_view())?;
        translate_element_list(ec, mesh.all_deformers_view())?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_stereo_camera, p_stereo, ec->scene.stereo_cameras)`
    let stereo_cameras = ec.scene_view().stereo_cameras_view();
    for i in 0..stereo_cameras.count() {
        // C: `ufbx_stereo_camera *stereo = *p_stereo;`
        let stereo: &View<StereoCamera> = stereo_cameras.at(i);
        stereo.set_left(translate_opt(ec, stereo.left()));
        stereo.set_right(translate_opt(ec, stereo.right()));
    }

    // C: `ufbxi_for_ptr_list(ufbx_skin_deformer, p_skin, ec->scene.skin_deformers)`
    let skin_deformers = ec.scene_view().skin_deformers_view();
    for i in 0..skin_deformers.count() {
        // C: `ufbx_skin_deformer *skin = *p_skin;`
        let skin: &View<SkinDeformer> = skin_deformers.at(i);
        translate_element_list(ec, skin.clusters_view())?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_skin_cluster, p_cluster, ec->scene.skin_clusters)`
    let skin_clusters = ec.scene_view().skin_clusters_view();
    for i in 0..skin_clusters.count() {
        // C: `ufbx_skin_cluster *cluster = *p_cluster;`
        let cluster: &View<SkinCluster> = skin_clusters.at(i);
        cluster.set_bone_node(translate_opt(ec, cluster.bone_node()));
    }

    // C: `ufbxi_for_ptr_list(ufbx_blend_deformer, p_blend, ec->scene.blend_deformers)`
    let blend_deformers = ec.scene_view().blend_deformers_view();
    for i in 0..blend_deformers.count() {
        // C: `ufbx_blend_deformer *blend = *p_blend;`
        let blend: &View<BlendDeformer> = blend_deformers.at(i);
        translate_element_list(ec, blend.channels_view())?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_blend_channel, p_chan, ec->scene.blend_channels)`
    let blend_channels = ec.scene_view().blend_channels_view();
    for i_chan in 0..blend_channels.count() {
        // C: `ufbx_blend_channel *chan = *p_chan;`
        let chan: &View<BlendChannel> = blend_channels.at(i_chan);

        // `keyframes` is that channel's own list, whose byte copy still
        // describes the source scene's keyframe run.
        let count = chan.keyframes_view().count();
        let keys_run = ec.result_view().push_run::<BlendKeyframe>(count);
        ufbxi_check_err!(ec.error_view(), keys_run.is_some(), "keys");
        let keys_run = keys_run.unwrap();

        // C: `for (size_t i = 0; i < chan->keyframes.count; i++)`
        for (i, key) in keys_run.iter().enumerate() {
            // C: `keys[i] = chan->keyframes.data[i];` (struct assignment)
            // Slot `i` is read through the source list's bounds-checked accessor.
            key.write_value(chan.keyframes_view().copy_at(i));
            key.set_shape(translate_ref(ec, key.shape()));
        }
        // C: `chan->keyframes.data = keys;` — the destination channel retargeted
        // at the translated keyframe array, retaining its inherited count.
        chan.keyframes_view().set_run(keys_run);
        chan.set_target_shape(translate_opt(ec, chan.target_shape()));
    }

    // C: `ufbxi_for_ptr_list(ufbx_cache_deformer, p_deformer, ec->scene.cache_deformers)`
    let cache_deformers = ec.scene_view().cache_deformers_view();
    for i in 0..cache_deformers.count() {
        // C: `ufbx_cache_deformer *deformer = *p_deformer;`
        let deformer: &View<CacheDeformer> = cache_deformers.at(i);
        deformer.set_file(translate_opt(ec, deformer.file()));
    }

    // C: `ufbxi_for_ptr_list(ufbx_material, p_material, ec->scene.materials)`
    let materials = ec.scene_view().materials_view();
    for i_material in 0..materials.count() {
        // C: `ufbx_material *material = *p_material;`
        let material: &View<Material> = materials.at(i_material);

        material.set_shader(translate_opt(ec, material.shader()));

        translate_maps(ec, material.fbx_maps_run());
        translate_maps(ec, material.pbr_maps_run());

        // `textures` is that material's own list, whose byte copy still
        // describes the source scene's material-texture run.
        let count = material.textures_view().count();
        let textures_run = ec.result_view().push_run::<MaterialTexture>(count);
        ufbxi_check_err!(ec.error_view(), textures_run.is_some(), "textures");
        let textures_run = textures_run.unwrap();

        // C: `for (size_t i = 0; i < material->textures.count; i++)`
        for (i, texture) in textures_run.iter().enumerate() {
            // C: `textures[i] = material->textures.data[i];` (struct assignment)
            // Slot `i` is read through the source list's bounds-checked accessor.
            texture.write_value(material.textures_view().copy_at(i));
            texture.set_texture(translate_ref(ec, texture.texture()));
        }
        // C: `material->textures.data = textures;` — the destination material
        // retargeted at the translated texture array, retaining its count.
        material.textures_view().set_run(textures_run);
    }

    // C: `ufbxi_for_ptr_list(ufbx_texture, p_texture, ec->scene.textures)`
    let textures = ec.scene_view().textures_view();
    for i_texture in 0..textures.count() {
        // C: `ufbx_texture *texture = *p_texture;`
        let texture: &View<Texture> = textures.at(i_texture);
        texture.set_video(translate_opt(ec, texture.video()));

        // `layers` is that texture's own list, whose byte copy still describes
        // the source scene's texture-layer run.
        let count = texture.layers_view().count();
        let layers_run = ec.result_view().push_run::<TextureLayer>(count);
        ufbxi_check_err!(ec.error_view(), layers_run.is_some(), "layers");
        let layers_run = layers_run.unwrap();

        // C: `for (size_t i = 0; i < texture->layers.count; i++)`
        for (i, layer) in layers_run.iter().enumerate() {
            // C: `layers[i] = texture->layers.data[i];` (struct assignment)
            // Slot `i` is read through the source list's bounds-checked accessor.
            layer.write_value(texture.layers_view().copy_at(i));
            layer.set_texture(translate_ref(ec, layer.texture()));
        }
        // C: `texture->layers.data = layers;` — the destination texture
        // retargeted at the translated layer array, retaining its count.
        texture.layers_view().set_run(layers_run);

        translate_element_list(ec, texture.file_textures_view())?;

        // C: `if (texture->shader) { ... }` — the texture's own nullable
        // `Option<Ref<ShaderTexture>>` field, whose `Some` case carries the
        // source-scene shader texture's address.
        if let Some(shader_ref) = texture.shader() {
            let shader = ec
                .result_view()
                .push_copy_run(shader_ref.view::<Const>().one_run());
            ufbxi_check_err!(ec.error_view(), shader.is_some(), "shader");
            let shader_view: &View<ShaderTexture> = shader.unwrap().at(0);
            // C: `texture->shader = shader;`
            // SAFETY: the copy lives in the result buffer, with the evaluated scene.
            texture.set_shader(Some(unsafe { shader_view.to_ref() }));

            let inputs = ec
                .result_view()
                .push_copy_run(Run::from_list(shader_view.inputs_view()));
            ufbxi_check_err!(ec.error_view(), inputs.is_some(), "inputs");
            shader_view.inputs_view().set_run(inputs.unwrap());
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_shader, p_shader, ec->scene.shaders)` — the
    // walk is the destination scene's own shader list, so each `*p_shader` is one
    // of the element copies written into the destination buffer above, viewed in
    // place (see the node walk earlier for the list-view iteration).
    let shaders = ec.scene_view().shaders_view();
    for i in 0..shaders.count() {
        // C: `ufbx_shader *shader = *p_shader;`
        let shader: &View<Shader> = shaders.at(i);
        translate_element_list(ec, shader.bindings_view())?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_display_layer, p_layer, ec->scene.display_layers)`
    let display_layers = ec.scene_view().display_layers_view();
    for i in 0..display_layers.count() {
        // C: `ufbx_display_layer *layer = *p_layer;`
        let layer: &View<DisplayLayer> = display_layers.at(i);

        translate_element_list(ec, layer.nodes_view())?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_selection_set, p_set, ec->scene.selection_sets)`
    let selection_sets = ec.scene_view().selection_sets_view();
    for i in 0..selection_sets.count() {
        // C: `ufbx_selection_set *set = *p_set;`
        let set: &View<SelectionSet> = selection_sets.at(i);

        translate_element_list(ec, set.nodes_view())?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_selection_node, p_node, ec->scene.selection_nodes)`
    let selection_nodes = ec.scene_view().selection_nodes_view();
    for i in 0..selection_nodes.count() {
        // C: `ufbx_selection_node *node = *p_node;`
        let node: &View<SelectionNode> = selection_nodes.at(i);

        node.set_target_node(translate_opt(ec, node.target_node()));
        node.set_target_mesh(translate_opt(ec, node.target_mesh()));
    }

    // C: `ufbxi_for_ptr_list(ufbx_constraint, p_constraint, ec->scene.constraints)`
    let constraints = ec.scene_view().constraints_view();
    for i_constraint in 0..constraints.count() {
        // C: `ufbx_constraint *constraint = *p_constraint;`
        let constraint: &View<Constraint> = constraints.at(i_constraint);

        constraint.set_node(translate_opt(ec, constraint.node()));
        constraint.set_aim_up_node(translate_opt(ec, constraint.aim_up_node()));
        constraint.set_ik_effector(translate_opt(ec, constraint.ik_effector()));
        constraint.set_ik_end_node(translate_opt(ec, constraint.ik_end_node()));

        // `targets` is that constraint's own list, whose byte copy still
        // describes the source scene's target run.
        let count = constraint.targets_view().count();
        let targets_run = ec.result_view().push_run::<ConstraintTarget>(count);
        ufbxi_check_err!(ec.error_view(), targets_run.is_some(), "targets");
        let targets_run = targets_run.unwrap();
        for (i, target) in targets_run.iter().enumerate() {
            // C: `targets[i] = constraint->targets.data[i];` (struct assignment)
            // Slot `i` is read through the source list's bounds-checked accessor.
            target.write_value(constraint.targets_view().copy_at(i));
            target.set_node(translate_ref(ec, target.node()));
        }
        // C: `constraint->targets.data = targets;` — the destination constraint
        // retargeted at the translated target array, retaining its count.
        constraint.targets_view().set_run(targets_run);
    }

    // C: `ufbxi_for_ptr_list(ufbx_audio_layer, p_layer, ec->scene.audio_layers)`
    let audio_layers = ec.scene_view().audio_layers_view();
    for i in 0..audio_layers.count() {
        // C: `ufbx_audio_layer *layer = *p_layer;`
        let layer: &View<AudioLayer> = audio_layers.at(i);

        translate_element_list(ec, layer.clips_view())?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_anim_stack, p_stack, ec->scene.anim_stacks)`
    let anim_stacks = ec.scene_view().anim_stacks_view();
    for i in 0..anim_stacks.count() {
        // C: `ufbx_anim_stack *stack = *p_stack;`
        let stack: &View<AnimStack> = anim_stacks.at(i);

        translate_element_list(ec, stack.layers_view())?;
        stack.set_anim(translate_anim(ec, stack.anim().view())?);
    }

    // C: `ufbxi_for_ptr_list(ufbx_anim_layer, p_layer, ec->scene.anim_layers)`
    let anim_layers = ec.scene_view().anim_layers_view();
    for i_layer in 0..anim_layers.count() {
        // C: `ufbx_anim_layer *layer = *p_layer;`
        let layer: &View<AnimLayer> = anim_layers.at(i_layer);

        translate_element_list(ec, layer.anim_values_view())?;
        // `anim_props` is that layer's own list, whose byte copy still describes
        // the source scene's anim-prop run.
        let count = layer.anim_props_view().count();
        let props = ec.result_view().push_run::<AnimProp>(count + 1);
        ufbxi_check_err!(ec.error_view(), props.is_some(), "props");
        let props = props.unwrap();
        for (i, prop) in props.subrun(0, count).iter().enumerate() {
            // C: `props[i] = layer->anim_props.data[i];` (struct assignment)
            // Slot `i` is read through the source list's bounds-checked accessor.
            prop.write_value(layer.anim_props_view().copy_at(i));
            prop.set_element(translate_ref(ec, prop.element()));
            prop.set_anim_value(translate_ref(ec, prop.anim_value()));
        }
        // SAFETY: slot `count` is the spare one of the pushed run. It stays outside
        // the published list, so no `Ref` is ever read from its zero bytes.
        unsafe { ptr::write_bytes(props.at(count).get(), 0, 1) };
        // C: `layer->anim_props.data = props;` — the destination layer retargeted
        // at the translated anim-prop array, retaining its count and trailing
        // sentinel.
        layer.anim_props_view().set_run(props.subrun(0, count));
    }

    // C: `ufbxi_for_ptr_list(ufbx_pose, p_pose, ec->scene.poses)`
    let poses = ec.scene_view().poses_view();
    for i_pose in 0..poses.count() {
        // C: `ufbx_pose *pose = *p_pose;`
        let pose: &View<Pose> = poses.at(i_pose);

        // `bone_poses` is that pose's own list, whose byte copy still describes
        // the source scene's bone-pose run.
        let count = pose.bone_poses_view().count();
        let bones_run = ec.result_view().push_run::<BonePose>(count);
        ufbxi_check_err!(ec.error_view(), bones_run.is_some(), "bones");
        let bones_run = bones_run.unwrap();

        // C: `for (size_t i = 0; i < pose->bone_poses.count; i++)`
        for (i, bone) in bones_run.iter().enumerate() {
            // C: `bones[i] = pose->bone_poses.data[i];` (struct assignment)
            // Slot `i` is read through the source list's bounds-checked accessor.
            bone.write_value(pose.bone_poses_view().copy_at(i));
            bone.set_bone_node(translate_ref(ec, bone.bone_node()));
        }
        // C: `pose->bone_poses.data = bones;` — the destination pose retargeted
        // at the translated bone-pose array, retaining its count.
        pose.bone_poses_view().set_run(bones_run);
    }

    // C: `ufbxi_translate_anim(ec, &ec->anim)`
    // SAFETY: the anim `evaluate_scene` was given, or the source scene's own; live for
    // the call either way.
    let ec_anim = unsafe { View::<Anim, Const>::from_ptr(ec.anim()) };
    let ec_anim: &View<Anim> = translate_anim(ec, ec_anim)?.view();
    ec.set_anim(ec_anim.get());

    // C: `ufbxi_for_ptr_list(ufbx_anim_value, p_value, ec->scene.anim_values)`
    let anim_values = ec.scene_view().anim_values_view();
    for i in 0..anim_values.count() {
        // C: `ufbx_anim_value *value = *p_value;`
        let value: &View<AnimValue> = anim_values.at(i);
        for i in 0..3 {
            value.set_curve_ref(i, translate_opt(ec, value.curve_ref(i)));
        }
    }

    // C: `ufbx_anim anim = *ec->anim;` — local working copy.
    let mut anim: Anim = ec_anim.copied();
    // C: `const ufbx_prop_override *over = anim.prop_overrides.data, *over_end = over +
    // anim.prop_overrides.count;` — walked by index, because the loop below re-points
    // `anim.prop_overrides` at sub-runs of the same run.
    let overrides: Run<'_, PropOverride, Const> =
        Run::from_list(ec_anim.prop_overrides_view()).as_const();
    let over_end: usize = overrides.len();
    let mut over: usize = 0;

    // Evaluate the properties
    // C: `ufbxi_for_ptr_list(ufbx_element, p_elem, ec->scene.elements)`
    let elements = ec.scene_view().elements_view();
    for i_elem in 0..elements.count() {
        // C: `ufbx_element *elem = *p_elem;`
        let elem: &View<Element> = elements.at(i_elem);
        let mut num_animated: usize = elem.props().num_animated();
        let mut num_override: usize = 0;

        // Setup the overrides for this element if found. `over` is only read
        // once it is known to be below `over_end`, its run's own length, so the
        // indexed entry is inside the run vouched above.
        while over != over_end && overrides.at(over).element_id() == elem.element_id() {
            num_override += 1;
            over += 1;
        }

        num_animated += num_override;
        if num_animated == 0 {
            continue;
        }

        // C: `anim.prop_overrides.data = ufbxi_sub_ptr(over, num_override);` —
        // the loop above advanced `over` by exactly `num_override` steps from a
        // position inside the override run, so the sub-run starting that far
        // back is bounded by the same run.
        anim.prop_overrides.data = overrides.subrun(over - num_override, num_override).as_ptr();
        anim.prop_overrides.count = num_override;

        let props = ec.result_view().push_run::<Prop>(num_animated);
        ufbxi_check_err!(ec.error_view(), props.is_some(), "props");

        // The evaluation only reads the element, and writes the separate `props` run.
        let elem_const: &View<Element, Const> = elements.ref_at(i_elem).view();
        elem.set_props(crate::native::api::evaluate_props_flags_run(
            View::<Anim, Const>::from_ref(&anim),
            elem_const,
            ec.time(),
            props.unwrap(),
            ec.opts_view().evaluate_flags(),
        ));
        // C: `elem->props.defaults = &ec->src_scene.elements.data[elem->element_id]->props;`
        let src_elem = ec
            .src_scene_view()
            .elements_view()
            .at(elem.element_id() as usize);
        // SAFETY: the source scene is retained by the evaluated one, so its elements
        // outlive every reader of this link.
        elem.props()
            .set_defaults(Some(unsafe { src_elem.props().to_ref() }));
    }

    update_scene(ec.scene_view(), false, &anim.transform_overrides);

    // Evaluate skinning if requested
    if ec.opts_view().evaluate_skinning() {
        // C: `ufbx_geometry_cache_data_opts cache_opts = { 0 };`
        let mut cache_opts: RawGeometryCacheDataOpts = crate::native::zeroed::zeroed();
        // C: `cache_opts.open_file_cb = ec->opts.open_file_cb;` (struct assignment)
        cache_opts.open_file_cb = ec.opts_view().open_file_cb_view().copied();
        evaluate_skinning(
            ec.scene_view(),
            ec.error_view(),
            ec.result_view(),
            ec.tmp_view(),
            ec.time(),
            ec.opts_view().load_external_files() && ec.opts_view().evaluate_caches(),
            &cache_opts,
            ec.opts_view().normal_weighting(),
        )?;
    }

    // Retain the scene, this must be the final allocation as we copy
    // `ator_result` to `ufbx_scene_imp`
    let imp = ec.result_view().push_zero_one::<SceneImp>();
    ufbxi_check_err!(ec.error_view(), imp.is_some(), "imp");
    let imp_view: &View<SceneImp> = imp.unwrap();

    // Expose the wide allocation so `get_imp` can recover this header from a
    // (possibly narrowed) public `&Scene` pointer via exposed provenance.
    (imp_view.get() as *mut u8).expose_provenance();

    // SAFETY: `src_imp` is the source scene's own live header, retained as the parent of
    // the fresh one.
    unsafe {
        ufbx_assert!((*ec.src_imp()).magic == SCENE_IMP_MAGIC);
        init_ref(
            imp_view.refcount_mut_ptr(),
            SCENE_IMP_MAGIC,
            &raw mut (*ec.src_imp()).refcount,
        );
    }

    imp_view.set_magic(SCENE_IMP_MAGIC);
    // C: `imp->scene = ec->scene;` (struct assignment)
    imp_view.scene_view().write_value(ec.scene_view().copied());
    imp_view.refcount_view().set_ator(ec.ator_result());

    // Copy retained buffers and translate the allocator struct to the one
    // contained within `ufbxi_scene_imp`
    imp_view.refcount_view().set_buf(ec.take_result());
    let imp_ator = imp_view.refcount_view().ator_view();
    // SAFETY: the buffer allocates through the allocator that was just moved into the same
    // imp, which now has no error slot to report to. The moved-from context buffer is
    // only pointed back at its still-live sibling allocator and not used again.
    unsafe {
        imp_ator.set_error(ptr::null_mut());
        imp_view.refcount_view().buf_view().set_ator(imp_ator.get());
        ec.result_view().set_ator(ec.ator_result_mut_ptr());
    }

    let metadata = imp_view.scene_view().metadata_view();
    metadata.set_result_memory_used(imp_ator.current_size());
    metadata.set_temp_memory_used(ec.ator_tmp_view().current_size());
    metadata.set_result_allocs(imp_ator.num_allocs());
    metadata.set_temp_allocs(ec.ator_tmp_view().num_allocs());

    // C: `ufbxi_for_ptr_list(ufbx_element, p_elem, imp->scene.elements)`
    // SAFETY: the imp owns the element buffer, so it outlives these back links.
    let imp_scene: Ref<Scene> = unsafe { imp_view.scene_view().to_ref() };
    let imp_elements = imp_view.scene_view().elements_view();
    for i in 0..imp_elements.count() {
        // C: `(*p_elem)->scene = &imp->scene;`
        imp_elements.at(i).set_scene(imp_scene);
    }

    ec.set_scene_imp(imp_view.get());

    Ok(())
}
// ufbx.c:26534-26571 `ufbxi_evaluate_scene`
#[cfg(feature = "scene-eval")]
#[inline(never)]
pub(crate) unsafe fn evaluate_scene(
    ec: &EvalContext,
    scene: *mut Scene,
    anim: *const Anim,
    time: f64,
    user_opts: *const RawEvaluateOpts,
) -> Result<*mut Scene, Error> {
    if !user_opts.is_null() {
        // C: `ec->opts = *user_opts;` (struct assignment)
        // SAFETY: `user_opts` is the caller's live `ufbx_evaluate_opts` (this
        // `unsafe fn`'s contract), non-null on this arm; `ec.opts_mut_ptr()` is
        // `ec`'s own distinct `opts` field, so the two spans do not overlap.
        unsafe { ptr::copy_nonoverlapping(user_opts, ec.opts_mut_ptr(), 1) };
    } else {
        // C: `memset(&ec->opts, 0, sizeof(ec->opts));`
        ec.opts_view().write_value(crate::native::zeroed::zeroed());
    }

    // C: `ec->src_scene = *scene;` (struct assignment)
    // SAFETY: `scene` is the caller's live scene, the payload of a `SceneImp` handed out by
    // this library (fn contract), and not `ec`'s own copy of it.
    unsafe {
        ec.set_src_imp(ImpHandle::<SceneImp>::from_payload(scene).as_ptr());
        ptr::copy_nonoverlapping(scene as *const Scene, ec.src_scene_mut_ptr(), 1);
    }
    ec.set_anim(if !anim.is_null() {
        anim as *mut Anim
    } else {
        // The default anim can be NULL: its push is not checked at load. C copies the
        // NULL along here.
        ec.src_scene_view()
            .anim_opt()
            .map_or(ptr::null_mut(), |anim| anim.ptr())
    });
    ec.set_time(time);

    // SAFETY: the allocators report into the error slot of the same context, and its empty
    // buffers use them; each allocator lives until its buffer is transferred or freed.
    unsafe {
        init_ator(
            ec.error_mut_ptr(),
            ec.ator_tmp_view(),
            Some(ec.opts_view().temp_allocator_view()),
            c"temp",
        );
        init_ator(
            ec.error_mut_ptr(),
            ec.ator_result_view(),
            Some(ec.opts_view().result_allocator_view()),
            c"result",
        );

        ec.result_view().set_ator(ec.ator_result_mut_ptr());
        ec.tmp_view().set_ator(ec.ator_tmp_mut_ptr());
    }

    ec.result_view().set_unordered(true);
    ec.tmp_view().set_unordered(true);

    if evaluate_imp(ec).is_ok() {
        buf_free(ec.tmp_view());
        // SAFETY: this is the last use of the temp allocator, and `evaluate_imp` ended by
        // storing the live retained imp, whose `scene` is projected here. (The success-path
        // `clear_error` of the caller's slot lives in the boundary shim.)
        unsafe {
            free_ator(ec.ator_tmp_view());
            Ok(&raw mut (*ec.scene_imp()).scene)
        }
    } else {
        // C copies the fixed error into the caller's slot; the `Result` shape
        // carries it by value instead (the shim owns the slot writes).
        let mut fixed: Error = Error::default();
        let fixed_view = crate::native::error::ErrorView::from_mut(&mut fixed);
        fix_error_type(ec.error_view(), b"Failed to evaluate\0", Some(fixed_view));
        buf_free(ec.tmp_view());
        buf_free(ec.result_view());
        // SAFETY: `ec`'s temp and result allocators are its own fields, live
        // for the borrow; the failure path discards the result, so this is the
        // last use of each.
        unsafe {
            free_ator(ec.ator_tmp_view());
            free_ator(ec.ator_result_view());
        }
        Err(fixed)
    }
}

// C: `#endif` (ufbx.c:26573) — end of the `UFBXI_FEATURE_SCENE_EVALUATION`
// block; the create-anim machinery below is unconditional in C.

// ufbx.c:26575-26584 `ufbxi_create_anim_context`
#[repr(C)]
pub(crate) struct InnerCreateAnimContext<'a> {
    pub error: Error,
    pub ator_result: Allocator,
    pub result: Buf,
    pub scene: Option<&'a View<Scene, Const>>,
    pub opts: RawAnimOpts,

    pub anim: Anim,
    pub imp: *mut AnimImp,
}

// Safe `&CreateAnimContext` handle over `InnerCreateAnimContext`, mirroring the
// `Context`/`InnerContext` seam in `parse.rs`. `MaybeUninit` because it embeds the
// public `Anim` (enum-bearing) in `anim`; `UnsafeCell` gives the interior
// mutability every `&CreateAnimContext` site needs. Field is `pub(crate)` — the
// sole construction site lives in `native::api`.
#[repr(transparent)]
pub(crate) struct CreateAnimContext<'a>(
    pub(crate) core::cell::UnsafeCell<core::mem::MaybeUninit<InnerCreateAnimContext<'a>>>,
);

// Typed interior-mutable view over `CreateAnimContext.opts`. Non-Copy
// list fields recurse into `RawListView`; addr-of fields use `_ptr` getters.
pub(crate) type AnimOptsView = crate::native::view::View<RawAnimOpts>;

impl AnimOptsView {
    #[inline(always)]
    pub(crate) fn ignore_connections(&self) -> bool {
        view_read!(self, ignore_connections)
    }

    #[inline(always)]
    pub(crate) fn layer_ids_view(&self) -> &crate::prelude::RawListView<u32> {
        view_project_mut!(self, layer_ids)
    }

    #[inline(always)]
    pub(crate) fn override_layer_weights_view(
        &self,
    ) -> &crate::prelude::RawListView<crate::prelude::Real> {
        view_project_mut!(self, override_layer_weights)
    }

    #[inline(always)]
    pub(crate) fn transform_overrides_view(
        &self,
    ) -> &crate::prelude::RawListView<crate::generated::TransformOverride> {
        view_project_mut!(self, transform_overrides)
    }

    #[inline(always)]
    pub(crate) fn prop_overrides_view(
        &self,
    ) -> &crate::prelude::RawListView<crate::generated::RawPropOverrideDesc> {
        view_project_mut!(self, prop_overrides)
    }
}

// Mode-generic nested views over the allocator descriptors: `init_ator` only
// reads them, so the accessor serves a `Mut` context field and a `Const`
// boundary mint alike.
impl<M: crate::native::view::Mode> View<RawAnimOpts, M> {
    #[inline(always)]
    pub(crate) fn result_allocator_view(&self) -> &View<crate::generated::RawAllocatorOpts, M> {
        view_project!(self, result_allocator)
    }
}

impl<'a> CreateAnimContext<'a> {
    #[inline(always)]
    pub(crate) fn get(&self) -> *mut InnerCreateAnimContext<'a> {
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

    // `result` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn result_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, result)
    }

    // `opts` — typed VIEW handle (reinterpret-in-place); leaf accessors on `AnimOptsView`.
    #[inline(always)]
    pub(crate) fn opts_view(&self) -> &AnimOptsView {
        view_project_mut!(self, opts)
    }

    // `opts` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn opts_mut_ptr(&self) -> *mut RawAnimOpts {
        view_raw_mut!(self, opts)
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

    // `anim` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn anim_mut_ptr(&self) -> *mut Anim {
        view_raw_mut!(self, anim)
    }

    // `anim` — typed VIEW handle (reinterpret-in-place); accessors on the
    // generated `View<Anim, M>` surface.
    #[inline(always)]
    pub(crate) fn anim_view(&self) -> &View<Anim> {
        view_project_mut!(self, anim)
    }

    // `imp` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn imp(&self) -> *mut AnimImp {
        view_read!(self, imp)
    }

    #[inline(always)]
    pub(crate) fn set_imp(&self, imp: *mut AnimImp) {
        view_write!(self, imp, imp)
    }

    // `scene` — set before `ufbxi_create_anim_imp` runs.
    #[inline(always)]
    pub(crate) fn scene_view(&self) -> &'a View<Scene, Const> {
        view_read!(self, scene).unwrap()
    }

    #[inline(always)]
    pub(crate) fn set_scene(&self, scene: &'a View<Scene, Const>) {
        view_write!(self, scene, Some(scene))
    }
}

// Typed view over one caller-supplied `ufbx_prop_override_desc`
// (`ac->opts.prop_overrides.data[i]`). The generator emits views for the public
// `ufbx_*` structs only, so the `Raw*` boundary twin carries hand accessors:
// one leaf each, mode-generic so the frozen `Const` mint over caller memory is
// served by the same surface.
impl<M: Mode> View<RawPropOverrideDesc, M> {
    #[inline(always)]
    pub(crate) fn element_id(&self) -> u32 {
        view_read_shared!(self, element_id)
    }
    #[inline(always)]
    pub(crate) fn prop_name_view(&self) -> &View<crate::prelude::RawString, M> {
        view_project!(self, prop_name)
    }
    #[inline(always)]
    pub(crate) fn value(&self) -> Vec4 {
        view_read_shared!(self, value)
    }
    #[inline(always)]
    pub(crate) fn value_str_view(&self) -> &View<crate::prelude::RawString, M> {
        view_project!(self, value_str)
    }
    #[inline(always)]
    pub(crate) fn value_int(&self) -> i64 {
        view_read_shared!(self, value_int)
    }
}

// ufbx.c:26586-26598 `ufbxi_check_string`
///
/// # Safety
/// `src` must hold one of the two shapes this entry accepts: `length !=
/// SIZE_MAX` with `data` readable for `length` bytes, or the `SIZE_MAX`
/// sentinel with `data` addressing a NUL-terminated run. `RawString` asserts
/// neither, which is why the source is viewed in that form: both obligations
/// are the caller's, and `dst` receives the normalized `String` pair.
#[inline(never)]
pub(crate) unsafe fn check_string(
    error: &crate::native::error::ErrorView,
    dst: &StringView,
    src: &View<crate::prelude::RawString, Const>,
) -> Result<(), Fail> {
    // SAFETY: with a length, `data` is readable for it; without, it is NUL-terminated
    // (fn contract).
    let bytes: &[u8] = unsafe {
        let length: usize = if src.length() != usize::MAX {
            src.length()
        } else {
            strlen(src.data())
        };
        crate::prelude::slice_from_ptr(src.data(), length)
    };
    let length: usize = bytes.len();
    let data: *const u8 = if length != 0 {
        src.data()
    } else {
        EMPTY_CHAR.as_ptr()
    };
    if length > 0 {
        let valid_length: usize = utf8_valid_length(bytes);
        ufbxi_check_err_msg!(error, valid_length == length, "Invalid UTF-8");
    }
    // SAFETY: the validated caller string, or the static empty one.
    dst.set(unsafe { String::new_c(data, length) });
    Ok(())
}
// ufbx.c:26600-26614 `ufbxi_push_anim_string`
#[inline(never)]
pub(crate) fn push_anim_string(ac: &CreateAnimContext, str_: &StringView) -> Result<(), Fail> {
    let length: usize = str_.length();
    if length > 0 {
        let copy = ac.result_view().push_copy_string(str_);
        ufbxi_check_err!(ac.error_view(), copy.is_some(), "copy");
        str_.set(copy.unwrap());
    } else {
        ufbx_assert!(str_.data() == EMPTY_CHAR.as_ptr());
    }

    Ok(())
}

// ufbx.c:26616-26622 `ufbxi_prop_override_prop_name_less`
pub(crate) fn prop_override_prop_name_less(
    a: &View<PropOverride, Const>,
    b: &View<PropOverride, Const>,
) -> bool {
    if a._internal_key() != b._internal_key() {
        return a._internal_key() < b._internal_key();
    }
    str_less(a.prop_name_view().bytes(), b.prop_name_view().bytes())
}

// ufbx.c:26624-26631 `ufbxi_prop_override_less`
pub(crate) fn prop_override_less(
    a: &View<PropOverride, Const>,
    b: &View<PropOverride, Const>,
) -> bool {
    if a.element_id() != b.element_id() {
        return a.element_id() < b.element_id();
    }
    if a._internal_key() != b._internal_key() {
        return a._internal_key() < b._internal_key();
    }
    c_strcmp(a.prop_name_view().bytes(), b.prop_name_view().bytes()) < 0
}

// ufbx.c:26633-26638 `ufbxi_transform_override_less`
pub(crate) fn transform_override_less(
    a: &View<TransformOverride, Const>,
    b: &View<TransformOverride, Const>,
) -> bool {
    a.copied().node_id < b.copied().node_id
}

// ufbx.c:26640-26756 `ufbxi_create_anim_imp`
#[inline(never)]
pub(crate) unsafe fn create_anim_imp(ac: &CreateAnimContext) -> Result<FinishedImp<AnimImp>, Fail> {
    let scene: &View<Scene, Const> = ac.scene_view();
    let anim: &View<Anim> = ac.anim_view();

    // SAFETY: the allocator reports into the error slot of the same context, and the result
    // buffer is its sibling field: both move together into the finished imp.
    unsafe {
        init_ator(
            ac.error_mut_ptr(),
            ac.ator_result_view(),
            Some(ac.opts_view().result_allocator_view()),
            c"result",
        );
        ac.result_view().set_unordered(true);
        ac.result_view().set_ator(ac.ator_result_mut_ptr());
    }

    let opts = ac.opts_view();
    // SAFETY: each option list is `count` caller values, live for this call (fn contract).
    let (layer_ids, override_layer_weights, prop_overrides, transform_overrides) = unsafe {
        (
            opts.layer_ids_view().caller_run(),
            opts.override_layer_weights_view().caller_run(),
            opts.prop_overrides_view().caller_run(),
            opts.transform_overrides_view().caller_run(),
        )
    };

    anim.set_ignore_connections(ac.opts_view().ignore_connections());
    anim.set_custom(true);

    let num_layers: usize = layer_ids.len();
    // C zeroes the slots and publishes them here; `Ref`s are written first and then published.
    let layers = ac.result_view().push_run::<Ref<AnimLayer>>(num_layers);
    ufbxi_check_err!(ac.error_view(), layers.is_some(), "anim->layers.data");
    let layers = layers.unwrap();

    if override_layer_weights.len() > 0 {
        ufbxi_check_err_msg!(
            ac.error_view(),
            override_layer_weights.len() == num_layers,
            "override_layer_weights[] count must match layer_ids[] count",
            "ac->opts.override_layer_weights.count == num_layers"
        );
        let data = ac.result_view().push_copy_run(override_layer_weights);
        ufbxi_check_err!(
            ac.error_view(),
            data.is_some(),
            "anim->override_layer_weights.data"
        );
        anim.override_layer_weights_view().set_run(data.unwrap());
    }

    let scene_anim_layers = scene.anim_layers_view();

    for i in 0..num_layers {
        let index: u32 = layer_ids.copy_at(i);
        ufbxi_check_err_msg!(
            ac.error_view(),
            (index as usize) < scene_anim_layers.count(),
            "layer_ids out of bounds",
            "index < scene->anim_layers.count"
        );
        // C: `anim->layers.data[i] = ac->scene->anim_layers.data[index];`
        layers.write_at(i, scene_anim_layers.ref_at(index as usize));
    }
    anim.layers_view().set_run(layers);

    if prop_overrides.len() > 0 {
        let data = ac
            .result_view()
            .push_zero_run::<PropOverride>(prop_overrides.len());
        ufbxi_check_err!(ac.error_view(), data.is_some(), "anim->prop_overrides.data");
        anim.prop_overrides_view().set_run(data.unwrap());

        for i in 0..prop_overrides.len() {
            let src: &View<RawPropOverrideDesc, Const> = prop_overrides.at(i);
            let dst: &View<PropOverride> = anim.prop_overrides_view().at(i);

            dst.set_element_id(src.element_id());
            dst.set_value(src.value());
            dst.set_value_int(src.value_int());

            if dst.value().x != 0.0 && dst.value_int() == 0 {
                // C: `(int64_t)dst->value.x` — bare float→int cast; Rust `as`
                // saturates (PORTING.md integer-semantics table, accepted
                // divergence class).
                dst.set_value_int(dst.value().x as i64);
            } else if dst.value_int() != 0 && dst.value().x == 0.0 {
                // C assigns the single `.x` lane; the view surface carries no
                // sub-field setter for it, so the write goes through the
                // element's own `value` place.
                dst.value_view().set_x(dst.value_int() as Real);
            }

            // C: `ufbxi_check_err(&ac->error, ufbxi_check_string(&ac->error, &dst->prop_name, &src->prop_name));`
            // SAFETY (both calls): each mint reinterprets one `RawString` field
            // address of the frozen descriptor view above, and that view's own
            // freeze is what keeps the member unwritten for the call.
            // `check_string`'s string-shape obligation is NOT discharged here:
            // `ufbx_prop_override_desc` (ufbx.h:5000-5012) documents no
            // `SIZE_MAX` sentinel for these members, unlike `ufbx_load_opts`
            // (ufbx.h:4824, 4919), yet ufbx.c:26588 `strlen`s that case
            // regardless — so the obligation is the one `create_anim`'s own
            // `*const RawAnimOpts` contract passes through to the API caller,
            // exactly as the C does.
            unsafe {
                check_string(ac.error_view(), dst.prop_name_view(), src.prop_name_view())?;
                check_string(ac.error_view(), dst.value_str_view(), src.value_str_view())?;
            }

            dst.set_internal_key(get_name_key(dst.prop_name_view().bytes()));
        }

        unstable_sort_run(
            Run::from_list(anim.prop_overrides_view()),
            prop_override_prop_name_less,
        );

        // C: `const ufbx_string *global_str = ufbxi_strings, *global_end = global_str + ufbxi_arraycount(ufbxi_strings);`
        let globals: Run<'_, String, Const> = Run::from_slice(&STRINGS.0);
        let mut global_str: usize = 0;
        let global_end: usize = globals.len();
        // C: `ufbx_string prev_name = { ufbxi_empty_char };`
        let mut prev_name: String = String::empty();
        for over in Run::from_list(anim.prop_overrides_view()).iter() {
            if over.value_str_view().length() > 0 {
                // C: `ufbxi_check_err(&ac->error, ufbxi_push_anim_string(ac, &over->value_str));`
                push_anim_string(ac, over.value_str_view())?;
            }

            if str_equal(
                over.prop_name_view().bytes(),
                View::<String, Const>::from_ref(&prev_name).bytes(),
            ) {
                over.set_prop_name(prev_name);
                continue;
            }

            while global_str != global_end
                && str_less(
                    globals.at(global_str).bytes(),
                    over.prop_name_view().bytes(),
                )
            {
                global_str += 1;
            }

            if global_str != global_end
                && str_equal(
                    globals.at(global_str).bytes(),
                    over.prop_name_view().bytes(),
                )
            {
                over.set_prop_name(STRINGS.0[global_str]);
            } else {
                push_anim_string(ac, over.prop_name_view())?;
            }

            prev_name = over.prop_name();
        }

        unstable_sort_run(
            Run::from_list(anim.prop_overrides_view()),
            prop_override_less,
        );

        for i in 1..prop_overrides.len() {
            // C: `const ufbx_prop_override *prev/next = &anim->prop_overrides.data[i - 1 / i];`
            let prev: &View<PropOverride> = anim.prop_overrides_view().at(i - 1);
            let next: &View<PropOverride> = anim.prop_overrides_view().at(i);
            if prev.element_id() == next.element_id()
                && prev.prop_name_view().data() == next.prop_name_view().data()
            {
                ufbxi_fmt_err_info!(
                    Some(ac.error_view()),
                    "element %u prop \"%s\"",
                    prev.element_id(),
                    prev.prop_name_view().bytes()
                );
                ufbxi_fail_err_msg!(ac.error_view(), "Duplicate override", "Duplicate override");
            }
        }
    }

    if transform_overrides.len() > 0 {
        let data = ac.result_view().push_copy_run(transform_overrides);
        ufbxi_check_err!(
            ac.error_view(),
            data.is_some(),
            "anim->transform_overrides.data"
        );
        anim.transform_overrides_view().set_run(data.unwrap());
        unstable_sort_run(
            Run::from_list(anim.transform_overrides_view()),
            transform_override_less,
        );
    }

    ac.set_imp(ac.result_view().push::<AnimImp>(1));
    ufbxi_check_err!(ac.error_view(), !ac.imp().is_null(), "ac->imp");

    // C: `ufbxi_init_ref(...)` / `ac->imp->magic = ...` / `ac->imp->anim =
    // ac->anim` / `ac->imp->refcount.ator = ac->ator_result` /
    // `ac->imp->refcount.buf = ac->result` — the shared imp-finalization group.
    //
    // SAFETY: `ac.imp()` is the fresh non-null push just checked and the last
    // allocation of `ac->result`; the parent refcount is the `SceneImp` behind
    // the scene this anim was created for, which owns it for the duration of
    // this call; and `ac.anim_mut_ptr()` is ac's own `Anim` slot, a distinct
    // allocation from the pushed imp.
    let finished_imp = unsafe {
        finish_imp(
            ac.imp(),
            ImpHandle::<SceneImp>::from_payload(scene.as_ptr() as *mut Scene).refcount_ptr(),
            ac.anim_mut_ptr(),
            ac.ator_result(),
            ac.take_result(),
        )
    };

    Ok(finished_imp)
}

// -- Animation baking (ufbx.c:26758)

// ufbx.c:26760-26764 `ufbxi_baked_anim_imp`
// C declares this OUTSIDE the `#if UFBXI_FEATURE_ANIMATION_BAKING` guard
// (opened at ufbx.c:26766) precisely so `ufbx_retain_baked_anim` /
// `ufbx_free_baked_anim` (ufbx.c:31400-31418) compile in both builds; it
// therefore carries no `cfg` here either. C declares no `ufbx_static_assert`
// for it (contrast `ufbxi_scene_imp`), but `ufbxi_get_imp(ufbxi_baked_anim_imp,
// bake)` (ufbx.c:31404) depends on the header-then-payload layout, so the
// offset is pinned here (same treatment as `ufbxi_anim_imp` in
// `native::scene_process`).
#[repr(C)]
pub(crate) struct BakedAnimImp {
    pub refcount: Refcount,
    pub bake: BakedAnim,
    pub magic: u32,
}

const _: () = assert!(core::mem::offset_of!(BakedAnimImp, bake) == size_of::<Refcount>());

// SAFETY: `#[repr(C)]` with `refcount` leading, `BAKED_ANIM_IMP_MAGIC` is the
// magic `ufbxi_get_imp(ufbxi_baked_anim_imp, ...)` users check, `Payload` is
// the public struct at the pinned offset, and `header_parts` projects the two
// named fields of the passed `imp`. Recovery-only: baked anims are finalized
// manually (the C statement group is interleaved with the metadata writes in
// `bake_anim_imp`), not through `finish_imp`.
unsafe impl crate::native::parse::ImpRecover for BakedAnimImp {
    type Payload = BakedAnim;
    const MAGIC: u32 = crate::native::allocator::BAKED_ANIM_IMP_MAGIC;

    #[inline(always)]
    unsafe fn header_parts(imp: *mut Self) -> (*mut Refcount, *mut u32) {
        // SAFETY: the caller vouches `imp` addresses a live `BakedAnimImp`, so
        // these field projections stay inside that allocation.
        unsafe { (&raw mut (*imp).refcount, &raw mut (*imp).magic) }
    }
}

// C: `#if UFBXI_FEATURE_ANIMATION_BAKING` (ufbx.c:26766, closed at
// ufbx.c:27855) — every item from here to the end of the section carries
// `#[cfg(feature = "baking")]`, the Rust spelling of that guard.

// ufbx.c:26768-26771 `ufbxi_bake_time`
#[cfg(feature = "baking")]
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct BakeTime {
    pub time: f64,
    pub flags: u32,
}

// ufbx.c:26773 `UFBX_LIST_TYPE(ufbxi_bake_time_list, ufbxi_bake_time)`
// The context's `layer_weight_times` is one; the lists `ufbxi_finalize_bake_times` hands
// back are arrays its callers keep mutating, so those are `Run`s.
#[cfg(feature = "baking")]
pub(crate) type BakeTimeList = List<BakeTime>;

// Typed interior-mutable VIEW over one `BakeTime` element of such a run
// (leaf getters + setters over the two Copy fields).
#[cfg(feature = "baking")]
pub(crate) type BakeTimeView = crate::native::view::View<BakeTime>;

#[cfg(feature = "baking")]
impl BakeTimeView {
    #[inline(always)]
    pub(crate) fn time(&self) -> f64 {
        view_read!(self, time)
    }
    #[inline(always)]
    pub(crate) fn flags(&self) -> u32 {
        view_read!(self, flags)
    }
    #[inline(always)]
    pub(crate) fn set_time(&self, time: f64) {
        view_write!(self, time, time)
    }
    #[inline(always)]
    pub(crate) fn set_flags(&self, flags: u32) {
        view_write!(self, flags, flags)
    }
    /// The C `ufbxi_bake_time` value copy (`t = times[i]`), assembled from the
    /// two leaf reads.
    #[inline(always)]
    pub(crate) fn value(&self) -> BakeTime {
        BakeTime {
            time: self.time(),
            flags: self.flags(),
        }
    }
    /// The C `ufbxi_bake_time` value assignment (`times[i] = t`), as the two
    /// leaf writes.
    #[inline(always)]
    pub(crate) fn set_value(&self, value: BakeTime) {
        self.set_time(value.time);
        self.set_flags(value.flags);
    }
}

// ufbx.c:26775-26811 `ufbxi_bake_context`
#[cfg(feature = "baking")]
#[repr(C)]
pub(crate) struct InnerBakeContext<'a> {
    pub error: Error,
    pub ator_tmp: Allocator,
    pub ator_result: Allocator,

    pub result: Buf,
    pub tmp: Buf,
    pub tmp_prop: Buf,
    pub tmp_times: Buf,
    pub tmp_bake_props: Buf,
    pub tmp_nodes: Buf,
    pub tmp_elements: Buf,
    pub tmp_props: Buf,
    pub tmp_bake_stack: Buf,

    pub layer_weight_times: BakeTimeList,

    // C: `ufbx_baked_node **baked_nodes; bool *nodes_to_bake;`, each `scene->nodes.count`
    // long, or NULL without node transforms.
    pub baked_nodes: List<Option<Ref<BakedNode>>>,
    pub nodes_to_bake: List<bool>,

    // C: `char *tmp_arr;` — the `ufbxi_macro_stable_sort` scratch.
    pub tmp_arr: *mut u8,
    pub tmp_arr_size: usize,

    pub scene: Option<&'a View<Scene, Const>>,
    pub anim: Option<&'a View<Anim, Const>>,
    pub opts: RawBakeOpts,

    pub ktime_offset: f64,

    pub time_begin: f64,
    pub time_end: f64,
    pub time_min: f64,
    pub time_max: f64,

    pub bake: BakedAnim,
    pub imp: *mut BakedAnimImp,
}

// Typed interior-mutable view over the `opts` field of `BakeContext`, reinterpreted in
// place. The generated ABI-fixed `RawBakeOpts` is the inner storage;
// `MaybeUninit` makes forming `&BakeOptsView` assert no validity — each leaf getter
// asserts only the field it reads.
#[cfg(feature = "baking")]
pub(crate) type BakeOptsView = crate::native::view::View<RawBakeOpts>;

#[cfg(feature = "baking")]
impl BakeOptsView {
    #[inline(always)]
    pub(crate) fn trim_start_time(&self) -> bool {
        view_read!(self, trim_start_time)
    }

    #[inline(always)]
    pub(crate) fn resample_rate(&self) -> f64 {
        view_read!(self, resample_rate)
    }

    #[inline(always)]
    pub(crate) fn minimum_sample_rate(&self) -> f64 {
        view_read!(self, minimum_sample_rate)
    }

    #[inline(always)]
    pub(crate) fn maximum_sample_rate(&self) -> f64 {
        view_read!(self, maximum_sample_rate)
    }

    #[inline(always)]
    pub(crate) fn bake_transform_props(&self) -> bool {
        view_read!(self, bake_transform_props)
    }

    #[inline(always)]
    pub(crate) fn skip_node_transforms(&self) -> bool {
        view_read!(self, skip_node_transforms)
    }

    #[inline(always)]
    pub(crate) fn no_resample_rotation(&self) -> bool {
        view_read!(self, no_resample_rotation)
    }

    #[inline(always)]
    pub(crate) fn ignore_layer_weight_animation(&self) -> bool {
        view_read!(self, ignore_layer_weight_animation)
    }

    #[inline(always)]
    pub(crate) fn max_keyframe_segments(&self) -> usize {
        view_read!(self, max_keyframe_segments)
    }

    #[inline(always)]
    pub(crate) fn step_handling(&self) -> BakeStepHandling {
        view_read!(self, step_handling)
    }

    #[inline(always)]
    pub(crate) fn step_custom_duration(&self) -> f64 {
        view_read!(self, step_custom_duration)
    }

    #[inline(always)]
    pub(crate) fn step_custom_epsilon(&self) -> f64 {
        view_read!(self, step_custom_epsilon)
    }

    #[inline(always)]
    pub(crate) fn evaluate_flags(&self) -> u32 {
        view_read!(self, evaluate_flags)
    }

    #[inline(always)]
    pub(crate) fn key_reduction_enabled(&self) -> bool {
        view_read!(self, key_reduction_enabled)
    }

    #[inline(always)]
    pub(crate) fn key_reduction_rotation(&self) -> bool {
        view_read!(self, key_reduction_rotation)
    }

    #[inline(always)]
    pub(crate) fn key_reduction_threshold(&self) -> f64 {
        view_read!(self, key_reduction_threshold)
    }

    #[inline(always)]
    pub(crate) fn key_reduction_passes(&self) -> usize {
        view_read!(self, key_reduction_passes)
    }

    #[inline(always)]
    pub(crate) fn set_resample_rate(&self, resample_rate: f64) {
        view_write!(self, resample_rate, resample_rate)
    }

    #[inline(always)]
    pub(crate) fn set_minimum_sample_rate(&self, minimum_sample_rate: f64) {
        view_write!(self, minimum_sample_rate, minimum_sample_rate)
    }

    #[inline(always)]
    pub(crate) fn set_max_keyframe_segments(&self, max_keyframe_segments: usize) {
        view_write!(self, max_keyframe_segments, max_keyframe_segments)
    }

    #[inline(always)]
    pub(crate) fn set_key_reduction_threshold(&self, key_reduction_threshold: f64) {
        view_write!(self, key_reduction_threshold, key_reduction_threshold)
    }

    #[inline(always)]
    pub(crate) fn set_key_reduction_passes(&self, key_reduction_passes: usize) {
        view_write!(self, key_reduction_passes, key_reduction_passes)
    }
}

// Mode-generic nested views over the allocator descriptors: `init_ator` only
// reads them, so the accessor serves a `Mut` context field and a `Const`
// boundary mint alike.
#[cfg(feature = "baking")]
impl<M: crate::native::view::Mode> View<RawBakeOpts, M> {
    #[inline(always)]
    pub(crate) fn temp_allocator_view(&self) -> &View<crate::generated::RawAllocatorOpts, M> {
        view_project!(self, temp_allocator)
    }
    #[inline(always)]
    pub(crate) fn result_allocator_view(&self) -> &View<crate::generated::RawAllocatorOpts, M> {
        view_project!(self, result_allocator)
    }
}

// Safe `&BakeContext` handle over the fields-struct `InnerBakeContext`, mirroring
// the `Context`/`InnerContext` seam in `parse.rs`. `MaybeUninit` because it embeds
// the public `BakedAnim` (enum-bearing) in `bake`, so a plain `&InnerBakeContext`
// could not be formed soundly; `UnsafeCell` gives the interior mutability every
// `&BakeContext` site needs. Field is `pub(crate)` — the sole construction site
// lives in `native::api`.
#[repr(transparent)]
#[cfg(feature = "baking")]
pub(crate) struct BakeContext<'a>(
    pub(crate) core::cell::UnsafeCell<core::mem::MaybeUninit<InnerBakeContext<'a>>>,
);

// Typed interior-mutable VIEW over `BakedAnimMetadata` (non-Copy substruct).
pub(crate) type BakedAnimMetadataView =
    crate::native::view::View<crate::generated::BakedAnimMetadata>;

impl BakedAnimMetadataView {
    #[inline(always)]
    pub(crate) fn set_result_memory_used(&self, result_memory_used: usize) {
        view_write!(self, result_memory_used, result_memory_used)
    }
    #[inline(always)]
    pub(crate) fn set_temp_memory_used(&self, temp_memory_used: usize) {
        view_write!(self, temp_memory_used, temp_memory_used)
    }
    #[inline(always)]
    pub(crate) fn set_result_allocs(&self, result_allocs: usize) {
        view_write!(self, result_allocs, result_allocs)
    }
    #[inline(always)]
    pub(crate) fn set_temp_allocs(&self, temp_allocs: usize) {
        view_write!(self, temp_allocs, temp_allocs)
    }
}

// Typed interior-mutable VIEW over `BakeContext.bake` (public `BakedAnim`).
pub(crate) type BakedAnimView = crate::native::view::View<crate::generated::BakedAnim>;

impl BakedAnimView {
    #[inline(always)]
    pub(crate) fn nodes_view(&self) -> &crate::prelude::ListView<crate::generated::BakedNode> {
        view_project_mut!(self, nodes)
    }

    #[inline(always)]
    pub(crate) fn elements_view(
        &self,
    ) -> &crate::prelude::ListView<crate::generated::BakedElement> {
        view_project_mut!(self, elements)
    }

    #[inline(always)]
    pub(crate) fn set_key_time_min(&self, key_time_min: f64) {
        view_write!(self, key_time_min, key_time_min)
    }
    #[inline(always)]
    pub(crate) fn set_key_time_max(&self, key_time_max: f64) {
        view_write!(self, key_time_max, key_time_max)
    }
    #[inline(always)]
    pub(crate) fn set_playback_time_begin(&self, playback_time_begin: f64) {
        view_write!(self, playback_time_begin, playback_time_begin)
    }
    #[inline(always)]
    pub(crate) fn set_playback_time_end(&self, playback_time_end: f64) {
        view_write!(self, playback_time_end, playback_time_end)
    }
    #[inline(always)]
    pub(crate) fn set_playback_duration(&self, playback_duration: f64) {
        view_write!(self, playback_duration, playback_duration)
    }

    #[inline(always)]
    pub(crate) fn metadata_view(&self) -> &BakedAnimMetadataView {
        view_project_mut!(self, metadata)
    }
}

#[cfg(feature = "baking")]
impl<'a> BakeContext<'a> {
    #[inline(always)]
    pub(crate) fn get(&self) -> *mut InnerBakeContext<'a> {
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

    // `layer_weight_times` — typed VIEW handle (reinterpret-in-place).
    #[inline(always)]
    pub(crate) fn layer_weight_times_view(&self) -> &crate::prelude::ListView<BakeTime> {
        view_project_mut!(self, layer_weight_times)
    }

    #[inline(always)]
    pub(crate) fn bake_view(&self) -> &BakedAnimView {
        view_project_mut!(self, bake)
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

    // `tmp_bake_props` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn tmp_bake_props_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, tmp_bake_props)
    }

    // `tmp_bake_stack` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn tmp_bake_stack_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, tmp_bake_stack)
    }

    // `tmp_elements` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn tmp_elements_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, tmp_elements)
    }

    // `tmp_nodes` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn tmp_nodes_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, tmp_nodes)
    }

    // `tmp_prop` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn tmp_prop_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, tmp_prop)
    }

    // `tmp_props` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn tmp_props_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, tmp_props)
    }

    // `tmp_times` (Buf) — typed VIEW handle (reinterpret-in-place); accessors on BufView.
    #[inline(always)]
    pub(crate) fn tmp_times_view(&self) -> &crate::native::buf::BufView {
        view_project_mut!(self, tmp_times)
    }

    // `opts` — typed VIEW handle (reinterpret-in-place). Leaf accessors live on
    // `BakeOptsView`; no validity asserted until a field is read.
    #[inline(always)]
    pub(crate) fn opts_view(&self) -> &BakeOptsView {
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

    // `opts` — raw-ptr getter (address of field for out-param/mutation sites).
    #[inline(always)]
    pub(crate) fn opts_mut_ptr(&self) -> *mut RawBakeOpts {
        view_raw_mut!(self, opts)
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

    // `scene` — set before the first pass runs.
    #[inline(always)]
    pub(crate) fn scene_view(&self) -> &'a View<Scene, Const> {
        view_read!(self, scene).unwrap()
    }

    #[inline(always)]
    pub(crate) fn set_scene(&self, scene: &'a View<Scene, Const>) {
        view_write!(self, scene, Some(scene))
    }

    // `anim` — set before the first pass runs.
    #[inline(always)]
    pub(crate) fn anim_view(&self) -> &'a View<Anim, Const> {
        view_read!(self, anim).unwrap()
    }

    #[inline(always)]
    pub(crate) fn set_anim(&self, anim: &'a View<Anim, Const>) {
        view_write!(self, anim, Some(anim))
    }

    // `imp` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn imp(&self) -> *mut BakedAnimImp {
        view_read!(self, imp)
    }

    #[inline(always)]
    pub(crate) fn set_imp(&self, imp: *mut BakedAnimImp) {
        view_write!(self, imp, imp)
    }

    // `time_max` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn time_max(&self) -> f64 {
        view_read!(self, time_max)
    }

    #[inline(always)]
    pub(crate) fn set_time_max(&self, time_max: f64) {
        view_write!(self, time_max, time_max)
    }

    // `time_min` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn time_min(&self) -> f64 {
        view_read!(self, time_min)
    }

    #[inline(always)]
    pub(crate) fn set_time_min(&self, time_min: f64) {
        view_write!(self, time_min, time_min)
    }

    // `time_end` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn time_end(&self) -> f64 {
        view_read!(self, time_end)
    }

    #[inline(always)]
    pub(crate) fn set_time_end(&self, time_end: f64) {
        view_write!(self, time_end, time_end)
    }

    // `time_begin` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn time_begin(&self) -> f64 {
        view_read!(self, time_begin)
    }

    #[inline(always)]
    pub(crate) fn set_time_begin(&self, time_begin: f64) {
        view_write!(self, time_begin, time_begin)
    }

    // `ktime_offset` — scalar value accessor.
    #[inline(always)]
    pub(crate) fn ktime_offset(&self) -> f64 {
        view_read!(self, ktime_offset)
    }

    #[inline(always)]
    pub(crate) fn set_ktime_offset(&self, ktime_offset: f64) {
        view_write!(self, ktime_offset, ktime_offset)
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

    #[inline(always)]
    pub(crate) fn nodes_to_bake_view(&self) -> &crate::prelude::ListView<bool> {
        view_project_mut!(self, nodes_to_bake)
    }

    #[inline(always)]
    pub(crate) fn baked_nodes_view(&self) -> &crate::prelude::ListView<Option<Ref<BakedNode>>> {
        view_project_mut!(self, baked_nodes)
    }
}

// ufbx.c:26813-26818 `ufbxi_bake_prop`
#[cfg(feature = "baking")]
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct BakeProp<'a> {
    pub sort_id: u32,
    pub element_id: u32,
    // C: `const char *prop_name;` — the anim prop's string, to have its length too.
    pub prop_name: &'a View<String, Const>,
    pub anim_value: Ref<AnimValue>,
}

// Rust-port infra (not a ufbx.c type): mode-generic because the pipeline holds `Mut`
// runs while `ufbxi_bake_prop_less` compares `Const` elements; these only read.
#[cfg(feature = "baking")]
impl<'a, M: Mode> View<BakeProp<'a>, M> {
    #[inline(always)]
    pub(crate) fn sort_id(&self) -> u32 {
        view_read_shared!(self, sort_id)
    }

    #[inline(always)]
    pub(crate) fn prop_name_view(&self) -> &'a View<String, Const> {
        view_read_shared!(self, prop_name)
    }

    /// C's `const char *`, for the identity compares of interned names.
    #[inline(always)]
    pub(crate) fn prop_name(&self) -> *const u8 {
        self.prop_name_view().data()
    }

    #[inline(always)]
    pub(crate) fn anim_value_view(&self) -> &View<AnimValue, Const> {
        view_read_shared!(self, anim_value).view()
    }

    #[inline(always)]
    pub(crate) fn element_id(&self) -> u32 {
        view_read_shared!(self, element_id)
    }
}

// ufbx.c:26820-26829 `ufbxi_bake_prop_less`
#[cfg(feature = "baking")]
pub(crate) fn bake_prop_less(a: &View<BakeProp, Const>, b: &View<BakeProp, Const>) -> bool {
    if a.sort_id() != b.sort_id() {
        return a.sort_id() < b.sort_id();
    }
    if a.element_id() != b.element_id() {
        return a.element_id() < b.element_id();
    }
    // C compares the two `prop_name` pointers themselves before `strcmp`.
    if a.prop_name() != b.prop_name() {
        return c_strcmp(a.prop_name_view().bytes(), b.prop_name_view().bytes()) < 0;
    }
    false
}

// ufbx.c:26831-26833 `ufbx_static_assert(bake_step_left/right/key, ...)`
#[cfg(feature = "baking")]
const _: () = assert!(BakedKeyFlags::STEP_LEFT.raw() == 0x1);
#[cfg(feature = "baking")]
const _: () = assert!(BakedKeyFlags::STEP_RIGHT.raw() == 0x2);
#[cfg(feature = "baking")]
const _: () = assert!(BakedKeyFlags::STEP_KEY.raw() == 0x4);

// ufbx.c:26834-26842 `ufbxi_cmp_bake_time`
// C: `ufbxi_forceinline`.
#[cfg(feature = "baking")]
#[inline(always)]
pub(crate) fn cmp_bake_time(a: BakeTime, b: BakeTime) -> i32 {
    if a.time != b.time {
        return if a.time < b.time { -1 } else { 1 };
    }
    // Bit twiddling for a fast sorting of `0x1 (LEFT) < 0x0 < 0x2 (RIGHT)`
    // by `step ^ 1`: `0x0 (LEFT) < 0x1 < 0x3 (RIGHT)`
    let a_step: u32 = a.flags & 0x3;
    let b_step: u32 = b.flags & 0x3;
    if a_step != b_step {
        return if (a_step ^ 0x1) < (b_step ^ 0x1) {
            -1
        } else {
            1
        };
    }
    0
}

// ufbx.c:26844-26851 `ufbxi_bake_push_time`
// C returns `int` (1/0) and sets NO error of its own — the caller's
// `ufbxi_check_err` does that. Mapping this to `Result` would swallow the
// error entirely, so it stays a `bool` returned into `ufbxi_check_err!`.
#[cfg(feature = "baking")]
#[inline(always)]
#[must_use]
pub(crate) fn bake_push_time(bc: &BakeContext, time: f64, flags: u32) -> bool {
    let Some(p_key) = bc.tmp_times_view().push_fast_one::<BakeTime>() else {
        return false;
    };
    p_key.set_time(time);
    p_key.set_flags(flags);
    true
}
// ufbx.c:26853-26901 `ufbxi_bake_times`
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn bake_times(
    bc: &BakeContext,
    anim_value: &View<AnimValue, Const>,
    resample_linear: bool,
    key_flag: u32,
) -> Result<(), Fail> {
    let sample_rate: f64 = bc.opts_view().resample_rate();
    let min_duration: f64 = if bc.opts_view().minimum_sample_rate() > 0.0 {
        1.0 / bc.opts_view().minimum_sample_rate()
    } else {
        0.0
    };

    for curve_ix in 0..3usize {
        let Some(curve) = anim_value.curve_view(curve_ix) else {
            continue;
        };

        let keys = curve.keyframes_view();
        let num_keys: usize = keys.count();
        for key_ix in 0..num_keys {
            let a = keys.at(key_ix);
            let a_time: f64 = a.time();
            ufbxi_check_err!(
                bc.error_view(),
                bake_push_time(bc, a_time, key_flag),
                "ufbxi_bake_push_time(bc, a_time, key_flag)"
            );
            if key_ix + 1 >= num_keys {
                break;
            }
            // The `break` above establishes `key_ix + 1 < num_keys`, in bounds
            // of the `at` check.
            let b = keys.at(key_ix + 1);
            let b_time: f64 = b.time();

            // Skip fully flat sections
            if a.value() == b.value() && a.right().dy == 0.0f32 && b.left().dy == 0.0f32 {
                continue;
            }

            if a.interpolation() as u32 == Interpolation::ConstantPrev as u32 {
                ufbxi_check_err!(
                    bc.error_view(),
                    bake_push_time(bc, b_time, BakedKeyFlags::STEP_LEFT.raw()),
                    "ufbxi_bake_push_time(bc, b_time, UFBX_BAKED_KEY_STEP_LEFT)"
                );
            } else if a.interpolation() as u32 == Interpolation::ConstantNext as u32 {
                ufbxi_check_err!(
                    bc.error_view(),
                    bake_push_time(bc, a_time, BakedKeyFlags::STEP_RIGHT.raw()),
                    "ufbxi_bake_push_time(bc, a_time, UFBX_BAKED_KEY_STEP_RIGHT)"
                );
            } else if (resample_linear || a.interpolation() as u32 == Interpolation::Cubic as u32)
                && sample_rate > 0.0
            {
                let duration: f64 = b_time - a_time;
                if duration <= min_duration {
                    continue;
                }

                let mut factor: f64 = 1.0;
                while duration * sample_rate / factor
                    >= bc.opts_view().max_keyframe_segments() as f64
                {
                    factor *= 2.0;
                }

                let padding: f64 = 0.5 / sample_rate;
                let start: f64 = math::ceil((a_time + padding) * sample_rate / factor) * factor;
                let stop: f64 = b_time - padding;
                for i in 0..bc.opts_view().max_keyframe_segments() {
                    let time: f64 = (start + i as f64 * factor) / sample_rate;
                    if time >= stop {
                        break;
                    }
                    ufbxi_check_err!(
                        bc.error_view(),
                        bake_push_time(bc, time, 0),
                        "ufbxi_bake_push_time(bc, time, 0)"
                    );
                }
            }
        }
    }

    Ok(())
}

// The name tables spell C's `const char*` entries as the interned strings, NUL included.
// ufbx.c:26903-26906 `ufbxi_transform_props`
#[cfg(feature = "baking")]
static TRANSFORM_PROPS: [&[u8]; 10] = [
    &sp::Lcl_Translation,
    &sp::Lcl_Rotation,
    &sp::Lcl_Scaling,
    &sp::PreRotation,
    &sp::PostRotation,
    &sp::RotationOffset,
    &sp::ScalingOffset,
    &sp::RotationPivot,
    &sp::ScalingPivot,
    &sp::RotationOrder,
];

// ufbx.c:26908-26910 `ufbxi_complex_translation_props`
#[cfg(feature = "baking")]
static COMPLEX_TRANSLATION_PROPS: [&[u8]; 4] = [
    &sp::ScalingPivot,
    &sp::RotationPivot,
    &sp::RotationOffset,
    &sp::ScalingOffset,
];

// ufbx.c:26912-26914 `ufbxi_complex_rotation_props`
#[cfg(feature = "baking")]
static COMPLEX_ROTATION_PROPS: [&[u8]; 3] =
    [&sp::PreRotation, &sp::PostRotation, &sp::RotationOrder];

// ufbx.c:26916-26918 `ufbxi_complex_rotation_sources`
#[cfg(feature = "baking")]
static COMPLEX_ROTATION_SOURCES: [&[u8]; 4] = [
    &sp::Lcl_Rotation,
    &sp::PreRotation,
    &sp::PostRotation,
    &sp::RotationOrder,
];

// ufbx.c:26920-26926 `ufbxi_in_list`
#[cfg(feature = "baking")]
#[inline(never)]
#[must_use]
pub(crate) fn in_list(items: &[&[u8]], item: *const u8) -> bool {
    for &candidate in items {
        if candidate.as_ptr() == item {
            return true;
        }
    }
    false
}

// ufbx.c:26928-26933 `ufbxi_sort_bake_times`
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn sort_bake_times(bc: &BakeContext, times: Run<'_, BakeTime>) -> Result<(), Fail> {
    // C: `ufbxi_grow_array(&bc->ator_tmp, &bc->tmp_arr, &bc->tmp_arr_size, count * sizeof(ufbxi_bake_time))`
    // — `bc->tmp_arr` is `char*`, so the element size is 1 and the count is in
    // bytes (PORTING.md "Sorting & searching": this paired grow is the
    // allocation-parity invariant).
    ufbxi_check_err!(
        bc.error_view(),
        bc.grow_tmp_arr(times.len().wrapping_mul(size_of::<BakeTime>())),
        "ufbxi_grow_array_size((&bc->ator_tmp), sizeof(**(&bc->tmp_arr)), (&bc->tmp_arr), (&bc->tmp_arr_size), (count * sizeof(ufbxi_bake_time)))"
    );
    macro_stable_sort_run(32, times, bc.tmp_arr_run(), |a, b| {
        cmp_bake_time(a.copied(), b.copied()) < 0
    });
    Ok(())
}

// ufbx.c:26935-27056 `ufbxi_finalize_bake_times`
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn finalize_bake_times<'a>(
    bc: &'a BakeContext<'_>,
    p_dst: &mut Run<'a, BakeTime>,
) -> Result<(), Fail> {
    if bc.layer_weight_times_view().count() > 0 {
        ufbxi_check_err!(
            bc.error_view(),
            bc.tmp_times_view().push_copy_run(Run::from_list(bc.layer_weight_times_view())).is_some(),
            "((ufbxi_bake_time*)ufbxi_push_size_copy((&bc->tmp_times), sizeof(ufbxi_bake_time), (bc->layer_weight_times.count), (bc->layer_weight_times.data)))"
        );
    }

    if bc.tmp_times_view().num_items() == 0 {
        ufbxi_check_err!(
            bc.error_view(),
            bake_push_time(bc, bc.time_begin(), 0),
            "ufbxi_bake_push_time(bc, bc->time_begin, 0)"
        );
        ufbxi_check_err!(
            bc.error_view(),
            bake_push_time(bc, bc.time_end(), 0),
            "ufbxi_bake_push_time(bc, bc->time_end, 0)"
        );
    }

    let mut num_times: usize = bc.tmp_times_view().num_items();
    let times = bc
        .tmp_prop_view()
        .push_pop_run::<BakeTime>(bc.tmp_times_view(), num_times);
    ufbxi_check_err!(bc.error_view(), times.is_some(), "times");
    let times = times.unwrap();
    sort_bake_times(bc, times)?;

    // Deduplicate times
    if num_times > 0 {
        let mut dst: usize = 0;
        let mut prev: BakeTime = times.at(0).value();
        let mut src: usize = 1;
        while src < num_times {
            let mut next: BakeTime = times.at(src).value();
            // Merge keys with the same time and step flags `(0x1, 0x2)`
            if next.time == prev.time {
                if ((next.flags ^ prev.flags) & 0x3) == 0 {
                    prev.flags |= next.flags;
                    // C: `continue` — the `for` increment still runs.
                    src += 1;
                    continue;
                } else if (prev.flags & BakedKeyFlags::STEP_LEFT.raw()) != 0 {
                    next.flags |= BakedKeyFlags::STEP_KEY.raw();
                } else if (next.flags & BakedKeyFlags::STEP_RIGHT.raw()) != 0 {
                    prev.flags |= BakedKeyFlags::STEP_KEY.raw();
                }
            }

            times.at(dst).set_value(prev);
            dst += 1;
            prev = next;
            src += 1;
        }
        times.at(dst).set_value(prev);
        dst += 1;
        num_times = dst;
    }

    // Cull too close resampled keys, these may arise during merging multiple times
    if num_times > 0 {
        let min_dist: f64 = 0.25 / bc.opts_view().resample_rate();
        let keep_flags: u32 = BakedKeyFlags::STEP_LEFT.raw()
            | BakedKeyFlags::STEP_RIGHT.raw()
            | BakedKeyFlags::STEP_KEY.raw()
            | BakedKeyFlags::KEYFRAME.raw();

        let mut dst: usize = 0;
        for src in 0..num_times {
            let cur: BakeTime = times.at(src).value();
            let mut delta: f64 = math::INFINITY;

            let mut keep: bool = true;
            if (cur.flags & keep_flags) == 0 {
                if dst > 0 {
                    delta = cur.time - times.at(dst - 1).time();
                }
                if src + 1 < num_times {
                    delta = math::fmin(delta, times.at(src + 1).time() - cur.time);
                }
                if delta < min_dist {
                    keep = false;
                }
            }
            if keep {
                times.at(dst).set_value(cur);
                dst += 1;
            }
        }
        num_times = dst;
    }

    // Enforce maximum sample rate
    if bc.opts_view().maximum_sample_rate() > 0.0 {
        let epsilon: f64 = 0.0078125 / bc.opts_view().maximum_sample_rate();
        let sample_rate: f64 = bc.opts_view().maximum_sample_rate();
        let max_interval: f64 = 1.0 / bc.opts_view().maximum_sample_rate();
        let min_interval: f64 = 1.0 / bc.opts_view().maximum_sample_rate() - epsilon;
        let mut dst: usize = 0;
        let mut src: usize = 0;

        // Pre-expand constant keyframes
        for i in 0..num_times {
            if (times.at(i).flags()
                & (BakedKeyFlags::STEP_LEFT.raw() | BakedKeyFlags::STEP_RIGHT.raw()))
                != 0
            {
                let sign: f64 = if (times.at(i).flags() & BakedKeyFlags::STEP_LEFT.raw()) != 0 {
                    -1.0
                } else {
                    1.0
                };
                let mut time: f64 = times.at(i).time() + sign * max_interval;
                if i > 0 {
                    time = math::fmax(time, times.at(i - 1).time());
                }
                if i + 1 < num_times {
                    time = math::fmin(time, times.at(i + 1).time());
                }
                times.at(i).set_time(time);
                times.at(i).set_flags(BakedKeyFlags::REDUCED.raw());
            }
        }

        // C: `ufbxi_bake_time prev_time = { -UFBX_INFINITY };`
        let mut prev_time: BakeTime = BakeTime {
            time: -math::INFINITY,
            flags: 0,
        };
        while src < num_times {
            let src_time: BakeTime = times.at(src).value();
            src += 1;

            let start_src: usize = src;
            // C: `ufbxi_bake_time next_time;` — both members assigned below.
            let mut next_time: BakeTime = BakeTime {
                time: 0.0,
                flags: 0,
            };
            next_time.time = math::ceil(src_time.time * sample_rate - epsilon) / sample_rate;
            next_time.flags = BakedKeyFlags::REDUCED.raw();
            while src < num_times && times.at(src).time() <= next_time.time + epsilon {
                src += 1;
            }

            if src != start_src || src_time.time - prev_time.time <= min_interval {
                prev_time = next_time;
            } else {
                prev_time = src_time;
            }

            if dst == 0 || prev_time.time > times.at(dst - 1).time() {
                times.at(dst).set_value(prev_time);
                dst += 1;
            }
        }

        num_times = dst;
    }

    if num_times > 0 {
        if times.at(0).time() < bc.time_min() {
            bc.set_time_min(times.at(0).time());
        }
        if times.at(num_times - 1).time() > bc.time_max() {
            bc.set_time_max(times.at(num_times - 1).time());
        }
    }

    *p_dst = times.subrun(0, num_times);

    Ok(())
}

// ufbx.c:27058 `#define ufbxi_add_epsilon(a, epsilon)`
#[cfg(feature = "baking")]
#[inline(always)]
pub(crate) fn add_epsilon(a: f64, epsilon: f64) -> f64 {
    if a > 0.0 {
        a * epsilon
    } else {
        a / epsilon
    }
}

// ufbx.c:27059 `#define ufbxi_sub_epsilon(a, epsilon)`
#[cfg(feature = "baking")]
#[inline(always)]
pub(crate) fn sub_epsilon(a: f64, epsilon: f64) -> f64 {
    if a > 0.0 {
        a / epsilon
    } else {
        a * epsilon
    }
}

// ufbx.c:27061-27103 `ufbxi_postprocess_step`
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn postprocess_step(
    bc: &BakeContext,
    prev_time: f64,
    next_time: f64,
    p_time: &mut f64,
    flags: BakedKeyFlags,
) -> bool {
    ufbxi_dev_assert!(
        (flags.raw() & (BakedKeyFlags::STEP_LEFT.raw() | BakedKeyFlags::STEP_RIGHT.raw())) != 0
    );
    let left: bool = (flags.raw() & BakedKeyFlags::STEP_LEFT.raw()) != 0;

    let mut step: f64 = 0.001;
    // C: `1.0 + UFBX_FLT_EPSILON * 4.0f` — the multiply is `float` arithmetic,
    // widened to `double` only for the add.
    let mut epsilon: f64 = 1.0 + (math::FLT_EPSILON * 4.0f32) as f64;

    let mut time: f64 = *p_time;
    // C: `switch (bc->opts.step_handling)` — an if-ladder over the discriminant
    // value, with the trailing `else` standing in for C's `default:` arm, which
    // is reachable because `bc->opts` is a verbatim copy of unvalidated user
    // options. The `as u32` read does not make an out-of-range user value safe:
    // `step_handling` is typed as the generated `BakeStepHandling` enum, so an
    // invalid discriminant is already materialized by the options copy in
    // `api::bake_anim` — the generated-type/read-idiom question is tree-wide
    // (same shape as `subdivision::subdivide_mesh_imp`'s `opts.boundary`) and
    // belongs to the generator, per PORTING.md ground rule 0.
    let step_handling: u32 = bc.opts_view().step_handling() as u32;
    if step_handling == BakeStepHandling::Default as u32 {
        // C: `break;`
    } else if step_handling == BakeStepHandling::CustomDuration as u32 {
        step = bc.opts_view().step_custom_duration();
        epsilon = 1.0 + bc.opts_view().step_custom_epsilon();
    } else if step_handling == BakeStepHandling::IdenticalTime as u32 {
        return true;
    } else if step_handling == BakeStepHandling::AdjacentDouble as u32 {
        if left {
            time = math::nextafter(time, -math::INFINITY);
            *p_time = time;
            return time > prev_time;
        } else {
            time = math::nextafter(time, math::INFINITY);
            *p_time = time;
            return time < next_time;
        }
    } else if step_handling == BakeStepHandling::Ignore as u32 {
        return false;
    } else {
        ufbxi_unreachable!("Unhandled bake step handling");
        return false;
    }

    if left {
        let min_time: f64 = math::fmax(prev_time + step, add_epsilon(prev_time, epsilon));
        time = math::fmin(time - step, sub_epsilon(time, epsilon));
        *p_time = time;
        time > min_time
    } else {
        let max_time: f64 = math::fmin(next_time - step, sub_epsilon(next_time, epsilon));
        time = math::fmax(time + step, add_epsilon(time, epsilon));
        *p_time = time;
        time < max_time
    }
}

// ufbx.c:27105-27185 `ufbxi_bake_postprocess_vec3`
//
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn bake_postprocess_vec3(
    bc: &BakeContext,
    p_dst: &ListView<BakedVec3>,
    p_constant: &View<bool>,
    src: Run<'_, BakedVec3>,
) -> Result<(), Fail> {
    if src.len() == 0 {
        return Ok(());
    }

    let mut count = src.len();

    // Offset times
    if bc.ktime_offset() != 0.0 {
        let scale: f64 = bc.scene_view().metadata_view().ktime_second() as f64;
        let offset: f64 = bc.ktime_offset();
        for i in 0..count {
            src.at(i)
                .set_time(math::rint(src.at(i).time() * scale + offset) / scale);
        }
    }

    // Postprocess stepped tangents
    {
        let mut dst: usize = 0;
        let mut prev_time: f64 = src.at(0).time();
        for i in 0..count {
            let mut cur = src.at(i).copied();
            let next_time: f64 = if i + 1 < count {
                src.at(i + 1).time()
            } else {
                math::INFINITY
            };
            let mut keep: bool = true;
            if (cur.flags.raw()
                & (BakedKeyFlags::STEP_LEFT.raw() | BakedKeyFlags::STEP_RIGHT.raw()))
                != 0
            {
                keep = postprocess_step(bc, prev_time, next_time, &mut cur.time, cur.flags);
            }
            if keep {
                // C: `src.data[dst] = cur; dst++; prev_time = cur.time;`
                let cur_time: f64 = cur.time;
                src.write_at(dst, cur);
                dst += 1;
                prev_time = cur_time;
            }
        }
        count = dst;
    }

    if bc.opts_view().key_reduction_enabled() {
        let threshold: f64 =
            bc.opts_view().key_reduction_threshold() * bc.opts_view().key_reduction_threshold();
        for _pass in 0..bc.opts_view().key_reduction_passes() {
            let mut dst: usize = 1;
            let mut i: usize = 1;
            while i < count {
                let prev = src.at(i - 1).copied();
                let cur = src.at(i).copied();
                if i + 1 < count {
                    let next = src.at(i + 1).copied();
                    let delta: f64 = (cur.time - prev.time) / (next.time - prev.time);
                    let tmp: Vec3 = lerp3(prev.value, next.value, delta as Real);
                    let mut error: f64 = 0.0;
                    error += (as_f64!(tmp.x) - as_f64!(cur.value.x))
                        * (as_f64!(tmp.x) - as_f64!(cur.value.x));
                    error += (as_f64!(tmp.y) - as_f64!(cur.value.y))
                        * (as_f64!(tmp.y) - as_f64!(cur.value.y));
                    error += (as_f64!(tmp.z) - as_f64!(cur.value.z))
                        * (as_f64!(tmp.z) - as_f64!(cur.value.z));
                    if error <= threshold {
                        src.write_at(dst, next);
                        i += 1;
                        dst += 1;
                        // C: `continue` — the `for` increment still runs.
                        i += 1;
                        continue;
                    }
                }

                src.write_at(dst, cur);
                dst += 1;
                i += 1;
            }
            if dst == count {
                break;
            }
            count = dst;
        }
    }

    let mut constant: bool = true;
    let ref_: Vec3 = src.at(0).value();
    for i in 1..count {
        let v: Vec3 = src.at(i).value();
        if v.x != ref_.x || v.y != ref_.y || v.z != ref_.z {
            constant = false;
            break;
        }
    }
    p_constant.write_value(constant);

    let data = bc.result_view().push_copy_run(src.subrun(0, count));
    ufbxi_check_err!(bc.error_view(), data.is_some(), "p_dst->data");
    p_dst.set_run(data.unwrap());

    Ok(())
}

// ufbx.c:27187-27287 `ufbxi_bake_postprocess_quat`
//
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn bake_postprocess_quat(
    bc: &BakeContext,
    p_dst: &ListView<BakedQuat>,
    p_constant: &View<bool>,
    src: Run<'_, BakedQuat>,
) -> Result<(), Fail> {
    if src.len() == 0 {
        return Ok(());
    }

    let mut count = src.len();

    // Offset times
    if bc.ktime_offset() != 0.0 {
        let scale: f64 = bc.scene_view().metadata_view().ktime_second() as f64;
        let offset: f64 = bc.ktime_offset();
        for i in 0..count {
            src.at(i)
                .set_time(math::rint(src.at(i).time() * scale + offset) / scale);
        }
    }

    // Postprocess stepped tangents
    {
        let mut dst: usize = 0;
        let mut prev_time: f64 = src.at(0).time();
        for i in 0..count {
            let mut cur = src.at(i).copied();
            let next_time: f64 = if i + 1 < count {
                src.at(i + 1).time()
            } else {
                math::INFINITY
            };
            let mut keep: bool = true;
            if (cur.flags.raw()
                & (BakedKeyFlags::STEP_LEFT.raw() | BakedKeyFlags::STEP_RIGHT.raw()))
                != 0
            {
                keep = postprocess_step(bc, prev_time, next_time, &mut cur.time, cur.flags);
            }
            if keep {
                prev_time = cur.time;
                src.write_at(dst, cur);
                dst += 1;
            }
        }
        count = dst;
    }

    // Fix quaternion antipodality
    for i in 1..count {
        let value = src.at(i).value();
        let prev_value = src.at(i - 1).value();
        src.at(i).set_value(quat_fix_antipodal(value, prev_value));
    }

    if bc.opts_view().key_reduction_enabled() {
        let threshold: f64 =
            bc.opts_view().key_reduction_threshold() * bc.opts_view().key_reduction_threshold();
        for _pass in 0..bc.opts_view().key_reduction_passes() {
            let mut dst: usize = 1;
            let mut i: usize = 1;
            while i < count {
                let prev = src.at(i - 1).copied();
                let cur = src.at(i).copied();
                if i + 1 < count {
                    let next = src.at(i + 1).copied();
                    let delta: f64 = (cur.time - prev.time) / (next.time - prev.time);
                    let mut error: f64 = 0.0;

                    if bc.opts_view().key_reduction_rotation() {
                        let tmp: Quat = quat_slerp(prev.value, next.value, delta as Real);
                        error += (as_f64!(tmp.x) - as_f64!(cur.value.x))
                            * (as_f64!(tmp.x) - as_f64!(cur.value.x));
                        error += (as_f64!(tmp.y) - as_f64!(cur.value.y))
                            * (as_f64!(tmp.y) - as_f64!(cur.value.y));
                        error += (as_f64!(tmp.z) - as_f64!(cur.value.z))
                            * (as_f64!(tmp.z) - as_f64!(cur.value.z));
                        error += (as_f64!(tmp.w) - as_f64!(cur.value.w))
                            * (as_f64!(tmp.w) - as_f64!(cur.value.w));
                    } else {
                        error += (as_f64!(prev.value.x) - as_f64!(cur.value.x))
                            * (as_f64!(prev.value.x) - as_f64!(cur.value.x));
                        error += (as_f64!(prev.value.y) - as_f64!(cur.value.y))
                            * (as_f64!(prev.value.y) - as_f64!(cur.value.y));
                        error += (as_f64!(prev.value.z) - as_f64!(cur.value.z))
                            * (as_f64!(prev.value.z) - as_f64!(cur.value.z));
                        error += (as_f64!(prev.value.w) - as_f64!(cur.value.w))
                            * (as_f64!(prev.value.w) - as_f64!(cur.value.w));
                        error += (as_f64!(next.value.x) - as_f64!(cur.value.x))
                            * (as_f64!(next.value.x) - as_f64!(cur.value.x));
                        error += (as_f64!(next.value.y) - as_f64!(cur.value.y))
                            * (as_f64!(next.value.y) - as_f64!(cur.value.y));
                        error += (as_f64!(next.value.z) - as_f64!(cur.value.z))
                            * (as_f64!(next.value.z) - as_f64!(cur.value.z));
                        error += (as_f64!(next.value.w) - as_f64!(cur.value.w))
                            * (as_f64!(next.value.w) - as_f64!(cur.value.w));
                        error *= 0.5;
                    }

                    if error <= threshold {
                        src.write_at(dst, next);
                        i += 1;
                        dst += 1;
                        // C: `continue` — the `for` increment still runs.
                        i += 1;
                        continue;
                    }
                }

                src.write_at(dst, cur);
                dst += 1;
                i += 1;
            }
            if dst == count {
                break;
            }
            count = dst;
        }
    }

    let mut constant: bool = true;
    let ref_: Quat = src.at(0).value();
    for i in 1..count {
        let v: Quat = src.at(i).value();
        if v.x != ref_.x || v.y != ref_.y || v.z != ref_.z || v.w != ref_.w {
            constant = false;
            break;
        }
    }
    p_constant.write_value(constant);

    let data = bc.result_view().push_copy_run(src.subrun(0, count));
    ufbxi_check_err!(bc.error_view(), data.is_some(), "p_dst->data");
    p_dst.set_run(data.unwrap());

    Ok(())
}

// ufbx.c:27289-27298 `ufbxi_bake_time_sample_time`
// C: `ufbxi_forceinline`.
#[cfg(feature = "baking")]
#[inline(always)]
pub(crate) fn bake_time_sample_time(time: BakeTime) -> f64 {
    // Move an infinitesimal step for stepped tangents
    if (time.flags & (BakedKeyFlags::STEP_LEFT.raw() | BakedKeyFlags::STEP_RIGHT.raw())) != 0 {
        let dir: f64 = if (time.flags & BakedKeyFlags::STEP_LEFT.raw()) != 0 {
            -math::INFINITY
        } else {
            math::INFINITY
        };
        math::nextafter(time.time, dir)
    } else {
        time.time
    }
}

// ufbx.c:27300-27319 `ufbxi_push_resampled_times`
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn push_resampled_times<M: Mode>(
    bc: &BakeContext,
    p_keys: &View<List<BakedVec3>, M>,
) -> Result<(), Fail> {
    // C: `ufbx_baked_vec3_list keys = *p_keys;` — the by-value copy of the list
    // header collapses into the view; nothing writes the list while it is read.
    let keys: &View<List<BakedVec3>, M> = p_keys;

    let times = bc.tmp_times_view().push_run::<BakeTime>(keys.count());
    ufbxi_check_err!(bc.error_view(), times.is_some(), "times");
    let times = times.unwrap();
    for i in 0..keys.count() {
        let flags: BakedKeyFlags = keys.at(i).flags();
        let mut time: f64 = keys.at(i).time();
        if (flags.raw() & BakedKeyFlags::STEP_LEFT.raw()) != 0
            && i + 1 < keys.count()
            && (keys.at(i + 1).flags().raw() & BakedKeyFlags::STEP_KEY.raw()) != 0
        {
            time = keys.at(i + 1).time();
        } else if (flags.raw() & BakedKeyFlags::STEP_RIGHT.raw()) != 0
            && i > 0
            && (keys.at(i - 1).flags().raw() & BakedKeyFlags::STEP_KEY.raw()) != 0
        {
            time = keys.at(i - 1).time();
        }
        times.at(i).set_time(time);
        times.at(i).set_flags(flags.raw() & 0x7);
    }

    Ok(())
}

// Rust-port infra (not a ufbx.c type): reinterpret-in-place VIEWs over one
// baked key of a `ufbx_baked_vec3_list` / `ufbx_baked_quat_list`, so the merge
// loop below writes `keys.data[ix]` through `View<List<T>, Mut>::at` instead of
// walking the run with raw pointers. Leaf accessors only — the generator emits
// no view for these two public key structs.
#[cfg(feature = "baking")]
impl<M: Mode> View<BakedVec3, M> {
    #[inline(always)]
    pub(crate) fn time(&self) -> f64 {
        view_read_shared!(self, time)
    }
    #[inline(always)]
    pub(crate) fn value(&self) -> Vec3 {
        view_read_shared!(self, value)
    }
    #[inline(always)]
    pub(crate) fn flags(&self) -> BakedKeyFlags {
        view_read_shared!(self, flags)
    }
}

#[cfg(feature = "baking")]
impl View<BakedVec3, Mut> {
    #[inline(always)]
    pub(crate) fn set_time(&self, time: f64) {
        view_write!(self, time, time)
    }
    #[inline(always)]
    pub(crate) fn set_value(&self, value: Vec3) {
        view_write!(self, value, value)
    }
    #[inline(always)]
    pub(crate) fn set_flags(&self, flags: BakedKeyFlags) {
        view_write!(self, flags, flags)
    }
}

#[cfg(feature = "baking")]
impl View<BakedQuat, Mut> {
    #[inline(always)]
    pub(crate) fn time(&self) -> f64 {
        view_read!(self, time)
    }
    #[inline(always)]
    pub(crate) fn value(&self) -> Quat {
        view_read!(self, value)
    }
    #[inline(always)]
    pub(crate) fn set_time(&self, time: f64) {
        view_write!(self, time, time)
    }
    #[inline(always)]
    pub(crate) fn set_value(&self, value: Quat) {
        view_write!(self, value, value)
    }
    #[inline(always)]
    pub(crate) fn set_flags(&self, flags: BakedKeyFlags) {
        view_write!(self, flags, flags)
    }
}

#[cfg(feature = "baking")]
impl View<BakedNode> {
    #[inline(always)]
    pub(crate) fn constant_translation_view(&self) -> &View<bool> {
        view_project_mut!(self, constant_translation)
    }
    #[inline(always)]
    pub(crate) fn constant_rotation_view(&self) -> &View<bool> {
        view_project_mut!(self, constant_rotation)
    }
    #[inline(always)]
    pub(crate) fn constant_scale_view(&self) -> &View<bool> {
        view_project_mut!(self, constant_scale)
    }
}

#[cfg(feature = "baking")]
impl View<BakedProp> {
    #[inline(always)]
    pub(crate) fn constant_value_view(&self) -> &View<bool> {
        view_project_mut!(self, constant_value)
    }
}

#[cfg(feature = "baking")]
impl View<BakedAnimImp> {
    #[inline(always)]
    pub(crate) fn refcount_view(&self) -> &View<Refcount> {
        view_project_mut!(self, refcount)
    }
    #[inline(always)]
    pub(crate) fn set_magic(&self, magic: u32) {
        view_write!(self, magic, magic)
    }
    #[inline(always)]
    pub(crate) fn bake_view(&self) -> &BakedAnimView {
        view_project_mut!(self, bake)
    }
}

// ufbx.c:27321-27578 `ufbxi_bake_node_imp`
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn bake_node_imp(
    bc: &BakeContext,
    element_id: u32,
    props: Run<'_, BakeProp>,
) -> Result<(), Fail> {
    let baked_nodes = bc.baked_nodes_view();
    let nodes_to_bake = bc.nodes_to_bake_view();
    ufbx_assert!(!baked_nodes.data().is_null() && !nodes_to_bake.data().is_null());
    // C: `ufbx_node *node = (ufbx_node*)bc->scene->elements.data[element_id];`
    let node: &View<UfbxNode, Const> = bc
        .scene_view()
        .elements_view()
        .ref_at(element_id as usize)
        .downcast::<UfbxNode>()
        .unwrap()
        .view();
    ufbxi_dev_assert!(node.element().type_() as u32 == ElementType::Node as u32);

    let mut complex_translation: bool = false;
    let mut complex_rotation: bool = false;

    for i in 0..COMPLEX_TRANSLATION_PROPS.len() {
        let name: &[u8] = COMPLEX_TRANSLATION_PROPS[i];
        let prop: Option<&View<Prop, Const>> =
            find_prop(node.element().props(), &name[..name.len() - 1]);
        // C: `prop->value_vec3` — the `ufbx_prop` value union's 3-real view
        // over `value_vec4`.
        if prop.is_some_and(|prop| !is_vec3_zero(prop.value_vec3())) {
            complex_translation = true;
        }
        // C: `ufbxi_for(ufbxi_bake_prop, bprop, props, count)`
        for bprop in props.iter() {
            if bprop.prop_name() == name.as_ptr() {
                complex_translation = true;
            }
        }
    }

    for i in 0..COMPLEX_ROTATION_PROPS.len() {
        let name: &[u8] = COMPLEX_ROTATION_PROPS[i];
        for bprop in props.iter() {
            if bprop.prop_name() == name.as_ptr() {
                complex_rotation = true;
            }
        }
    }

    // C: `ufbxi_bake_time_list times_t, times_r, times_s;` — each is filled in
    // by the `ufbxi_finalize_bake_times` call below.
    // C: `ufbxi_bake_time_list times_t, times_r, times_s;` + zero-fill
    let mut times_t: Run<'_, BakeTime> = Run::empty();
    let mut times_r: Run<'_, BakeTime> = Run::empty();
    let mut times_s: Run<'_, BakeTime> = Run::empty();

    // Translation
    let mut resample_translation: bool = false;

    // Account for the _resampled_ scale helper scale animation to keep the
    // translation scale consistent with the parent scaling.
    let mut scale_helper_t: Option<&View<BakedNode>> = None;
    let mut constant_scale_t: Vec3 = Vec3 {
        x: 1.0,
        y: 1.0,
        z: 1.0,
    };
    // C: `node->parent`, the parent every later `node->parent->…` chain starts
    // from.
    let parent: Option<&View<UfbxNode, Const>> = node.parent().map(|parent| parent.view::<Const>());
    // C: `!node->is_scale_helper && node->parent && node->parent->scale_helper`
    // — a short-circuit chain, so each load only happens once the preceding
    // test passes.
    let parent_scale_helper: Option<&View<UfbxNode, Const>> = if !node.is_scale_helper() {
        parent
            .and_then(|parent| parent.scale_helper())
            .map(|scale_helper| scale_helper.view::<Const>())
    } else {
        None
    };
    if let Some(parent_scale_helper) = parent_scale_helper {
        // `parent_scale_helper` is a live scene node, so its `typed_id` is
        // inside the `baked_nodes` run vouched above.
        scale_helper_t = baked_nodes
            .at(parent_scale_helper.element().typed_id() as usize)
            .copied()
            .map(|baked| baked.view());
        if let Some(scale_helper_t) = scale_helper_t {
            if !scale_helper_t.constant_scale() {
                resample_translation = true;
            }
            push_resampled_times(bc, scale_helper_t.scale_keys_view())?;
        } else {
            constant_scale_t = parent_scale_helper.inherit_scale();
        }
    }

    if complex_translation {
        // C: `ufbxi_for(ufbxi_bake_prop, prop, props, count)`
        for prop in props.iter() {
            // Literally any transform related property can affect complex translation
            if in_list(&TRANSFORM_PROPS, prop.prop_name()) {
                let resample_linear: bool =
                    resample_translation || prop.prop_name() != sp::Lcl_Translation.as_ptr();
                let key_flag: u32 = if prop.prop_name() == sp::Lcl_Translation.as_ptr() {
                    BakedKeyFlags::KEYFRAME.raw()
                } else {
                    0
                };
                bake_times(bc, prop.anim_value_view(), resample_linear, key_flag)?;
            }
        }
    } else {
        for prop in props.iter() {
            if prop.prop_name() == sp::Lcl_Translation.as_ptr() {
                bake_times(
                    bc,
                    prop.anim_value_view(),
                    resample_translation,
                    BakedKeyFlags::KEYFRAME.raw(),
                )?;
            }
        }
    }

    finalize_bake_times(bc, &mut times_t)?;

    // Rotation
    if complex_rotation {
        for prop in props.iter() {
            if in_list(&COMPLEX_ROTATION_SOURCES, prop.prop_name()) {
                let resample_linear: bool = !bc.opts_view().no_resample_rotation()
                    || prop.prop_name() != sp::Lcl_Rotation.as_ptr();
                let key_flag: u32 = if prop.prop_name() == sp::Lcl_Rotation.as_ptr() {
                    BakedKeyFlags::KEYFRAME.raw()
                } else {
                    0
                };
                bake_times(bc, prop.anim_value_view(), resample_linear, key_flag)?;
            }
        }
    } else {
        for prop in props.iter() {
            if prop.prop_name() == sp::Lcl_Rotation.as_ptr() {
                bake_times(
                    bc,
                    prop.anim_value_view(),
                    !bc.opts_view().no_resample_rotation(),
                    BakedKeyFlags::KEYFRAME.raw(),
                )?;
            }
        }
    }
    finalize_bake_times(bc, &mut times_r)?;

    // Scaling
    let mut resample_scale: bool = false;

    // Account for the resampled scale
    let mut scale_helper_s: Option<&View<BakedNode>> = None;
    let mut constant_scale_s: Vec3 = Vec3 {
        x: 1.0,
        y: 1.0,
        z: 1.0,
    };
    // C: `node->is_scale_helper && node->parent && node->parent->inherit_scale_node
    // && node->parent->inherit_scale_node->scale_helper`, then
    // `ufbx_node *inherit_helper = node->parent->inherit_scale_node->scale_helper;`
    // — a short-circuit chain, so each load only happens once the preceding
    // test passes.
    let inherit_helper: Option<&View<UfbxNode, Const>> = if node.is_scale_helper() {
        parent
            .and_then(|parent| parent.inherit_scale_node())
            .map(|inherit_scale_node| inherit_scale_node.view::<Const>())
            .and_then(|inherit_scale_node| inherit_scale_node.scale_helper())
            .map(|scale_helper| scale_helper.view::<Const>())
    } else {
        None
    };
    if let Some(inherit_helper) = inherit_helper {
        // `inherit_helper` is a live scene node, so its `typed_id` is inside
        // the `baked_nodes` run vouched above.
        scale_helper_s = baked_nodes
            .at(inherit_helper.element().typed_id() as usize)
            .copied()
            .map(|baked| baked.view());
        if let Some(scale_helper_s) = scale_helper_s {
            if !scale_helper_s.constant_scale() {
                resample_scale = true;
            }
            push_resampled_times(bc, scale_helper_s.scale_keys_view())?;
        } else {
            constant_scale_s = inherit_helper.local_transform().scale;
        }
    }

    {
        for prop in props.iter() {
            if prop.prop_name() == sp::Lcl_Scaling.as_ptr() {
                bake_times(
                    bc,
                    prop.anim_value_view(),
                    resample_scale,
                    BakedKeyFlags::KEYFRAME.raw(),
                )?;
            }
        }
    }
    finalize_bake_times(bc, &mut times_s)?;

    // The keys live in `tmp_prop`; every slot is written by the merge loop below.
    let keys_t = bc.tmp_prop_view().push_run::<BakedVec3>(times_t.len());
    ufbxi_check_err!(bc.error_view(), keys_t.is_some(), "keys_t.data");
    let keys_t = keys_t.unwrap();

    let keys_r = bc.tmp_prop_view().push_run::<BakedQuat>(times_r.len());
    ufbxi_check_err!(bc.error_view(), keys_r.is_some(), "keys_r.data");
    let keys_r = keys_r.unwrap();

    let keys_s = bc.tmp_prop_view().push_run::<BakedVec3>(times_s.len());
    ufbxi_check_err!(bc.error_view(), keys_s.is_some(), "keys_s.data");
    let keys_s = keys_s.unwrap();

    let mut ix_t: usize = 0;
    let mut ix_r: usize = 0;
    let mut ix_s: usize = 0;
    while ix_t < times_t.len() || ix_r < times_r.len() || ix_s < times_s.len() {
        // C: `ufbxi_bake_time bake_time = { UFBX_INFINITY };`
        let mut bake_time: BakeTime = BakeTime {
            time: math::INFINITY,
            flags: 0,
        };
        let mut flags_r: u32 = 0;
        let mut flags_t: u32 = 0;
        let mut flags_s: u32 = 0;

        let mut flags: u32 = 0;
        if ix_r < times_r.len() {
            bake_time = times_r.at(ix_r).value();
            flags_r = bake_time.flags;
            bake_time.flags &= 0x7;
            flags |= TransformFlags::INCLUDE_ROTATION.raw();
        }
        if ix_t < times_t.len() {
            let t: BakeTime = times_t.at(ix_t).value();
            let cmp: i32 = cmp_bake_time(t, bake_time);
            if cmp <= 0 {
                if cmp < 0 {
                    bake_time = t;
                    flags = 0;
                }
                bake_time.flags |= t.flags & 0x7;
                flags_t = t.flags;
                flags |= TransformFlags::INCLUDE_TRANSLATION.raw();
            }
        }
        if ix_s < times_s.len() {
            let t: BakeTime = times_s.at(ix_s).value();
            let cmp: i32 = cmp_bake_time(t, bake_time);
            if cmp <= 0 {
                if cmp < 0 {
                    bake_time = t;
                    flags = 0;
                }
                bake_time.flags |= t.flags & 0x7;
                flags_s = t.flags;
                flags |= TransformFlags::INCLUDE_SCALE.raw();
            }
        }

        flags |= TransformFlags::IGNORE_SCALE_HELPER.raw()
            | TransformFlags::IGNORE_COMPONENTWISE_SCALE.raw()
            | TransformFlags::EXPLICIT_INCLUDES.raw();
        if (bc.opts_view().evaluate_flags() & EvaluateFlags::NO_EXTRAPOLATION.raw()) != 0 {
            flags |= TransformFlags::NO_EXTRAPOLATION.raw();
        }

        let eval_time: f64 = bake_time_sample_time(bake_time);
        let mut transform: Transform =
            evaluate_transform_flags(Some(bc.anim_view()), Some(node), eval_time, flags);

        if (flags & TransformFlags::INCLUDE_TRANSLATION.raw()) != 0 {
            if let Some(scale_helper_t) = scale_helper_t {
                let scale: Vec3 =
                    evaluate_baked_vec3_slice(scale_helper_t.scale_keys().as_ref(), eval_time);
                transform.translation.x *= scale.x;
                transform.translation.y *= scale.y;
                transform.translation.z *= scale.z;
            }

            transform.translation.x *= constant_scale_t.x;
            transform.translation.y *= constant_scale_t.y;
            transform.translation.z *= constant_scale_t.z;

            // C: `keys_t.data[ix_t]` — `INCLUDE_TRANSLATION` is only set where
            // `ix_t` was found below `times_t.len()`, which is `keys_t.count`.
            let key: &View<BakedVec3> = keys_t.at(ix_t);
            key.set_time(bake_time.time);
            key.set_value(transform.translation);
            key.set_flags(BakedKeyFlags::from_raw(bake_time.flags | flags_t));
            ix_t += 1;
        }
        if (flags & TransformFlags::INCLUDE_ROTATION.raw()) != 0 {
            // C: `keys_r.data[ix_r]` — `INCLUDE_ROTATION` is only set where
            // `ix_r` was found below `times_r.len()`, which is `keys_r.count`.
            let key: &View<BakedQuat> = keys_r.at(ix_r);
            key.set_time(bake_time.time);
            key.set_value(transform.rotation);
            key.set_flags(BakedKeyFlags::from_raw(bake_time.flags | flags_r));
            ix_r += 1;
        }
        if (flags & TransformFlags::INCLUDE_SCALE.raw()) != 0 {
            if let Some(scale_helper_s) = scale_helper_s {
                let scale: Vec3 =
                    evaluate_baked_vec3_slice(scale_helper_s.scale_keys().as_ref(), eval_time);
                transform.scale.x *= scale.x;
                transform.scale.y *= scale.y;
                transform.scale.z *= scale.z;
            }

            transform.scale.x *= constant_scale_s.x;
            transform.scale.y *= constant_scale_s.y;
            transform.scale.z *= constant_scale_s.z;

            // C: `keys_s.data[ix_s]` — `INCLUDE_SCALE` is only set where `ix_s`
            // was found below `times_s.len()`, which is `keys_s.count`.
            let key: &View<BakedVec3> = keys_s.at(ix_s);
            key.set_time(bake_time.time);
            key.set_value(transform.scale);
            key.set_flags(BakedKeyFlags::from_raw(bake_time.flags | flags_s));
            ix_s += 1;
        }
    }

    let baked_node = bc.tmp_nodes_view().push_zero_one::<BakedNode>();
    ufbxi_check_err!(bc.error_view(), baked_node.is_some(), "baked_node");
    let baked_node = baked_node.unwrap();

    baked_node.set_element_id(node.element().element_id());
    baked_node.set_typed_id(node.element().typed_id());
    // C: `ufbxi_check_err(&bc->error, ufbxi_bake_postprocess_vec3(bc, &baked_node->translation_keys, &baked_node->constant_translation, keys_t));`
    bake_postprocess_vec3(
        bc,
        baked_node.translation_keys_view(),
        baked_node.constant_translation_view(),
        keys_t,
    )?;
    // C: `ufbxi_check_err(&bc->error, ufbxi_bake_postprocess_quat(bc, &baked_node->rotation_keys, &baked_node->constant_rotation, keys_r));`
    bake_postprocess_quat(
        bc,
        baked_node.rotation_keys_view(),
        baked_node.constant_rotation_view(),
        keys_r,
    )?;
    // C: `ufbxi_check_err(&bc->error, ufbxi_bake_postprocess_vec3(bc, &baked_node->scale_keys, &baked_node->constant_scale, keys_s));`
    bake_postprocess_vec3(
        bc,
        baked_node.scale_keys_view(),
        baked_node.constant_scale_view(),
        keys_s,
    )?;

    // SAFETY: the baked node stays in `tmp_nodes` until every node is baked.
    let baked_node = unsafe { baked_node.to_ref() };
    baked_nodes
        .at(node.element().typed_id() as usize)
        .write_value(Some(baked_node));

    buf_clear(bc.tmp_prop_view());

    // If this node is a scale helper, make sure to bake its siblings and
    // potentially their scale helpers if they are not a part of the animation.
    if node.is_scale_helper() {
        ufbx_assert!(parent.is_some());
        // C: `ufbxi_for_ptr_list(ufbx_node, p_child, node->parent->children)` —
        // a scale helper always has a parent (asserted above), and the walk is
        // over that parent's own children ref list.
        if let Some(parent) = parent {
            let children = parent.children_view();
            for i in 0..children.count() {
                let child: &View<UfbxNode, Const> = children.at(i);
                if child.as_ptr() == node.as_ptr() {
                    continue;
                }
                // `child` is a live scene node, so its `typed_id` is inside the
                // `nodes_to_bake` run vouched above.
                if !nodes_to_bake
                    .at(child.element().typed_id() as usize)
                    .copied()
                {
                    nodes_to_bake
                        .at(child.element().typed_id() as usize)
                        .write_value(true);
                    ufbxi_check_err!(
                        bc.error_view(),
                        !bc.tmp_bake_stack_view()
                            .push_copy_ref::<u32>(&child.element().element_id())
                            .is_null(),
                        "((uint32_t*)ufbxi_push_size_copy((&bc->tmp_bake_stack), sizeof(uint32_t), (1), (&child->element_id)))"
                    );
                }
                // C: `child->inherit_scale_node && child->inherit_scale_node->scale_helper && child->scale_helper
                // && bc->nodes_to_bake[child->inherit_scale_node->scale_helper->typed_id]`
                // — one short-circuit chain, nested here because each later
                // term needs the pointer the earlier one produced.
                let child_inherit_scale_helper: Option<&View<UfbxNode, Const>> = child
                    .inherit_scale_node()
                    .map(|inherit_scale_node| inherit_scale_node.view::<Const>())
                    .and_then(|inherit_scale_node| inherit_scale_node.scale_helper())
                    .map(|scale_helper| scale_helper.view::<Const>());
                let child_scale_helper: Option<&View<UfbxNode, Const>> = child
                    .scale_helper()
                    .map(|scale_helper| scale_helper.view::<Const>());
                if let (Some(child_inherit_scale_helper), Some(child_scale_helper)) =
                    (child_inherit_scale_helper, child_scale_helper)
                {
                    // `child_inherit_scale_helper` and `child_scale_helper` are
                    // live scene nodes, so their `typed_id`s are inside both
                    // equally sized runs vouched above.
                    if nodes_to_bake
                        .at(child_inherit_scale_helper.element().typed_id() as usize)
                        .copied()
                    {
                        ufbx_assert!(baked_nodes
                            .at(child_inherit_scale_helper.element().typed_id() as usize)
                            .copied()
                            .is_some());
                        if !nodes_to_bake
                            .at(child_scale_helper.element().typed_id() as usize)
                            .copied()
                        {
                            nodes_to_bake
                                .at(child_scale_helper.element().typed_id() as usize)
                                .write_value(true);
                            ufbxi_check_err!(
                                bc.error_view(),
                                !bc.tmp_bake_stack_view()
                                    .push_copy_ref::<u32>(
                                        &child_scale_helper.element().element_id()
                                    )
                                    .is_null(),
                                "((uint32_t*)ufbxi_push_size_copy((&bc->tmp_bake_stack), sizeof(uint32_t), (1), (&child->scale_helper->element_id)))"
                            );
                        }
                    }
                }
            }
        }
    }

    Ok(())
}

// ufbx.c:27580-27593 `ufbxi_bake_node`
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn bake_node(
    bc: &BakeContext,
    element_id: u32,
    props: Run<'_, BakeProp>,
) -> Result<(), Fail> {
    bake_node_imp(bc, element_id, props)?;

    // Baking a node may cause further nodes to be baked, so keep going
    // until all dependencies are baked.
    // Bake nodes that were marked to be baked during baking
    while bc.tmp_bake_stack_view().num_items() > 0 {
        let child_id: u32 = bc.tmp_bake_stack_view().pop_one::<u32>();
        // C passes `NULL, 0`: the child has no baked props.
        bake_node_imp(bc, child_id, Run::empty())?;
    }

    Ok(())
}
// ufbx.c:27595-27634 `ufbxi_bake_anim_prop`
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn bake_anim_prop(
    bc: &BakeContext,
    element: &View<Element, Const>,
    prop_name: &View<String, Const>,
    props: Run<'_, BakeProp>,
) -> Result<(), Fail> {
    // C: `ufbxi_for(ufbxi_bake_prop, prop, props, count)`
    for prop in props.iter() {
        bake_times(
            bc,
            prop.anim_value_view(),
            false,
            BakedKeyFlags::KEYFRAME.raw(),
        )?;
    }

    let mut times: Run<'_, BakeTime> = Run::empty();
    finalize_bake_times(bc, &mut times)?;

    let keys = bc.tmp_prop_view().push_run::<BakedVec3>(times.len());
    ufbxi_check_err!(bc.error_view(), keys.is_some(), "keys.data");
    let keys = keys.unwrap();

    // C: `ufbx_string name; name.data = prop_name; name.length = strlen(prop_name);`
    let length: usize = prop_name
        .bytes()
        .iter()
        .position(|&c| c == b'\0')
        .unwrap_or(prop_name.length());
    let name: String = prop_name.substr(0, length);
    let name: &View<String, Const> = View::<String, Const>::from_ref(&name);

    for i in 0..times.len() {
        let bake_time: BakeTime = times.at(i).value();
        let eval_time: f64 = bake_time_sample_time(bake_time);
        let prop: Prop = evaluate_prop_flags_len_view(
            bc.anim_view(),
            element,
            EvalPropName::from_string(name),
            eval_time,
            bc.opts_view().evaluate_flags(),
        );
        // C: `keys.data[i].value = prop.value_vec3;` (union member)
        let value: Vec4 = prop.value_vec4;
        keys.at(i).set_time(bake_time.time);
        keys.at(i).set_value(Vec3 {
            x: value.x,
            y: value.y,
            z: value.z,
        });
        keys.at(i)
            .set_flags(BakedKeyFlags::from_raw(bake_time.flags));
    }

    let baked_prop = bc.tmp_props_view().push_zero_one::<BakedProp>();
    ufbxi_check_err!(bc.error_view(), baked_prop.is_some(), "baked_prop");
    let baked_prop = baked_prop.unwrap();

    // C: `baked_prop->name.data = ufbxi_push_copy(&bc->result, char, name.length + 1, prop_name);`
    let name = bc.result_view().push_copy_string(name);
    ufbxi_check_err!(bc.error_view(), name.is_some(), "baked_prop->name.data");
    baked_prop.set_name(name.unwrap());

    // C: `ufbxi_check_err(&bc->error, ufbxi_bake_postprocess_vec3(bc, &baked_prop->keys, &baked_prop->constant_value, keys));`
    bake_postprocess_vec3(
        bc,
        baked_prop.keys_view(),
        baked_prop.constant_value_view(),
        keys,
    )?;

    buf_clear(bc.tmp_prop_view());

    Ok(())
}
// ufbx.c:27636-27673 `ufbxi_bake_element`
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn bake_element(
    bc: &BakeContext,
    element_id: u32,
    props: Run<'_, BakeProp>,
) -> Result<(), Fail> {
    let element: &View<Element, Const> = bc
        .scene_view()
        .elements_view()
        .ref_at(element_id as usize)
        .view();
    if element.type_() as u32 == ElementType::Node as u32 && !bc.opts_view().skip_node_transforms()
    {
        bake_node(bc, element_id, props)?;
    }

    let mut begin: usize = 0;
    while begin < props.len() {
        let prop_name: *const u8 = props.at(begin).prop_name();
        let mut end: usize = begin + 1;
        while end < props.len() && props.at(end).prop_name() == prop_name {
            end += 1;
        }

        // Don't bake transform related props for nodes unless specifically requested
        if element.type_() as u32 == ElementType::Node as u32
            && !bc.opts_view().bake_transform_props()
            && in_list(&TRANSFORM_PROPS, prop_name)
        {
            begin = end;
            continue;
        }

        bake_anim_prop(
            bc,
            element,
            props.at(begin).prop_name_view(),
            props.subrun(begin, end - begin),
        )?;
        begin = end;
    }

    let num_props: usize = bc.tmp_props_view().num_items();
    if num_props > 0 {
        let baked_elem = bc.tmp_elements_view().push_zero_one::<BakedElement>();
        ufbxi_check_err!(bc.error_view(), baked_elem.is_some(), "baked_elem");
        let baked_elem = baked_elem.unwrap();

        baked_elem.set_element_id(element.element_id());
        ufbxi_check_err!(
            bc.error_view(),
            baked_elem
                .props_view()
                .push_pop(bc.result_view(), bc.tmp_props_view(), num_props),
            "baked_elem->props.data"
        );
    }

    Ok(())
}
// ufbx.c:27675-27680 `ufbxi_baked_node_less`
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn baked_node_less(a: &View<BakedNode, Const>, b: &View<BakedNode, Const>) -> bool {
    a.typed_id() < b.typed_id()
}

// ufbx.c:27682-27687 `ufbxi_baked_element_less`
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn baked_element_less(
    a: &View<BakedElement, Const>,
    b: &View<BakedElement, Const>,
) -> bool {
    a.element_id() < b.element_id()
}

// ufbx.c:27689-27793 `ufbxi_bake_anim`
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn bake_anim(bc: &BakeContext) -> Result<(), Fail> {
    let anim: &View<Anim, Const> = bc.anim_view();
    let scene: &View<Scene, Const> = bc.scene_view();

    if !bc.opts_view().skip_node_transforms() {
        // The slots start out zeroed: no node is baked (`None`) or to be baked.
        let baked_nodes = bc
            .result_view()
            .push_zero_run::<Option<Ref<BakedNode>>>(scene.nodes().count);
        ufbxi_check_err!(bc.error_view(), baked_nodes.is_some(), "bc->baked_nodes");
        bc.baked_nodes_view().set_run(baked_nodes.unwrap());
        let nodes_to_bake = bc.result_view().push_zero_run::<bool>(scene.nodes().count);
        ufbxi_check_err!(
            bc.error_view(),
            nodes_to_bake.is_some(),
            "bc->nodes_to_bake"
        );
        bc.nodes_to_bake_view().set_run(nodes_to_bake.unwrap());
    }

    // C: `ufbxi_for_ptr_list(ufbx_anim_layer, p_layer, anim->layers)`
    let layers = anim.layers_view();
    for layer_ix in 0..layers.count() {
        let layer: &View<AnimLayer, Const> = layers.ref_at(layer_ix).view();
        // C: `ufbxi_for_list(ufbx_anim_prop, anim_prop, layer->anim_props)`
        for anim_prop in Run::from_list(layer.anim_props_view()).iter() {
            let prop = bc.tmp_bake_props_view().push_one::<BakeProp>();
            ufbxi_check_err!(bc.error_view(), prop.is_some(), "prop");
            let prop = prop.unwrap();

            let element: &View<Element, Const> = anim_prop.element().view();
            let sort_id: u32 = if element.type_() as u32 == ElementType::Node as u32 {
                if !bc.nodes_to_bake_view().data().is_null() {
                    bc.nodes_to_bake_view()
                        .at(element.typed_id() as usize)
                        .write_value(true);
                }
                element.typed_id()
            } else {
                u32::MAX
            };

            prop.write_value(BakeProp {
                sort_id,
                element_id: element.element_id(),
                prop_name: anim_prop.prop_name_view(),
                anim_value: anim_prop.anim_value(),
            });
        }
    }

    let num_props: usize = bc.tmp_bake_props_view().num_items();
    // Pops bc's bake-prop stack into bc's tmp buf; `num_props` is that stack's
    // own item count, so the pop is exact, and the sort is then over exactly
    // the popped run.
    let props = bc
        .tmp_view()
        .push_pop_run::<BakeProp>(bc.tmp_bake_props_view(), num_props);
    ufbxi_check_err!(bc.error_view(), props.is_some(), "props");
    let props = props.unwrap();

    unstable_sort_run(props, bake_prop_less);

    // Pre-bake layer weight times
    if !bc.opts_view().ignore_layer_weight_animation() {
        let mut has_weight_times: bool = false;
        for prop in props.iter() {
            if prop.prop_name() != sp::Weight.as_ptr() {
                continue;
            }
            let element: &View<Element, Const> = scene
                .elements_view()
                .ref_at(prop.element_id() as usize)
                .view();
            if element.type_() as u32 == ElementType::AnimLayer as u32 {
                // C: `ufbxi_check_err(&bc->error, ufbxi_bake_times(bc, prop->anim_value, true, 0));`
                bake_times(bc, prop.anim_value_view(), true, 0)?;
                has_weight_times = true;
            }
        }

        if has_weight_times {
            // C: `ufbxi_bake_time_list weight_times = { 0 };`
            let mut weight_times: Run<'_, BakeTime> = Run::empty();
            finalize_bake_times(bc, &mut weight_times)?;

            let layer_weight_times = bc.tmp_view().push_copy_run(weight_times);
            ufbxi_check_err!(
                bc.error_view(),
                layer_weight_times.is_some(),
                "bc->layer_weight_times.data"
            );
            bc.layer_weight_times_view()
                .set_run(layer_weight_times.unwrap());

            buf_clear(bc.tmp_prop_view());
        }
    }

    let mut begin: usize = 0;
    while begin < props.len() {
        let element_id: u32 = props.at(begin).element_id();
        let mut end: usize = begin + 1;
        while end < props.len() && props.at(end).element_id() == element_id {
            end += 1;
        }
        bake_element(bc, element_id, props.subrun(begin, end - begin))?;
        begin = end;
    }

    let num_nodes: usize = bc.tmp_nodes_view().num_items();
    let num_elements: usize = bc.tmp_elements_view().num_items();

    // Pops bc's node stack into bc's result buf; `num_nodes` is that stack's
    // own item count, so the pop is exact.
    ufbxi_check_err!(
        bc.error_view(),
        bc.bake_view()
            .nodes_view()
            .push_pop(bc.result_view(), bc.tmp_nodes_view(), num_nodes),
        "bc->bake.nodes.data"
    );
    ufbxi_check_err!(
        bc.error_view(),
        bc.bake_view().elements_view().push_pop(
            bc.result_view(),
            bc.tmp_elements_view(),
            num_elements
        ),
        "bc->bake.elements.data"
    );

    unstable_sort_run(Run::from_list(bc.bake_view().nodes_view()), baked_node_less);
    unstable_sort_run(
        Run::from_list(bc.bake_view().elements_view()),
        baked_element_less,
    );

    if bc.time_min() < bc.time_max() {
        bc.bake_view().set_key_time_min(bc.time_min());
        bc.bake_view().set_key_time_max(bc.time_max());
    }

    if bc.time_begin() < bc.time_end() {
        bc.bake_view().set_playback_time_begin(bc.time_begin());
        bc.bake_view().set_playback_time_end(bc.time_end());
        bc.bake_view()
            .set_playback_duration(bc.time_end() - bc.time_begin());
    }

    Ok(())
}

// ufbx.c:27795-27853 `ufbxi_bake_anim_imp`
#[cfg(feature = "baking")]
#[inline(never)]
pub(crate) fn bake_anim_imp<'a>(
    bc: &BakeContext<'a>,
    anim: &'a View<Anim, Const>,
) -> Result<(), Fail> {
    if bc.opts_view().resample_rate() <= 0.0 {
        bc.opts_view().set_resample_rate(30.0);
    }
    if bc.opts_view().minimum_sample_rate() <= 0.0 {
        bc.opts_view().set_minimum_sample_rate(19.5);
    }
    if bc.opts_view().max_keyframe_segments() == 0 {
        bc.opts_view().set_max_keyframe_segments(32);
    }
    if bc.opts_view().key_reduction_threshold() == 0.0 {
        bc.opts_view().set_key_reduction_threshold(0.000001);
    }
    if bc.opts_view().key_reduction_passes() == 0 {
        bc.opts_view().set_key_reduction_passes(4);
    }

    if bc.opts_view().trim_start_time() && anim.time_begin() > 0.0 {
        bc.set_ktime_offset(
            -anim.time_begin() * bc.scene_view().metadata_view().ktime_second() as f64,
        );
    }

    // SAFETY: `bc`'s allocators report into `bc`'s own error slot, which lives
    // in the same context and so outlives every use of them.
    unsafe {
        init_ator(
            bc.error_mut_ptr(),
            bc.ator_tmp_view(),
            Some(bc.opts_view().temp_allocator_view()),
            c"temp",
        );
        init_ator(
            bc.error_mut_ptr(),
            bc.ator_result_view(),
            Some(bc.opts_view().result_allocator_view()),
            c"result",
        );

        bc.result_view().set_unordered(true);
        bc.result_view().set_ator(bc.ator_result_mut_ptr());

        bc.tmp_view().set_unordered(true);
        bc.tmp_view().set_ator(bc.ator_tmp_mut_ptr());

        bc.tmp_prop_view().set_ator(bc.ator_tmp_mut_ptr());
        bc.tmp_prop_view().set_unordered(true);
        bc.tmp_prop_view().set_clearable(true);

        bc.tmp_times_view().set_ator(bc.ator_tmp_mut_ptr());
        bc.tmp_bake_props_view().set_ator(bc.ator_tmp_mut_ptr());
        bc.tmp_nodes_view().set_ator(bc.ator_tmp_mut_ptr());
        bc.tmp_elements_view().set_ator(bc.ator_tmp_mut_ptr());
        bc.tmp_props_view().set_ator(bc.ator_tmp_mut_ptr());
        bc.tmp_bake_stack_view().set_ator(bc.ator_tmp_mut_ptr());
    }

    bc.set_anim(anim);
    if anim.time_begin() < anim.time_end() {
        bc.set_time_begin(anim.time_begin());
        bc.set_time_end(anim.time_end());
    }
    bc.set_time_min(math::INFINITY);
    bc.set_time_max(-math::INFINITY);

    let imp = bc.result_view().push_one::<BakedAnimImp>();
    ufbxi_check_err!(bc.error_view(), imp.is_some(), "bc->imp");
    let imp: &View<BakedAnimImp> = imp.unwrap();
    bc.set_imp(imp.get());
    // Expose the wide allocation so the `BakedAnim` refcount path can recover this header
    // from a (possibly narrowed) public `&BakedAnim` pointer via exposed provenance.
    (imp.get() as *mut u8).expose_provenance();

    // C: `ufbxi_check_err(&bc->error, ufbxi_bake_anim(bc));`
    bake_anim(bc)?;

    // SAFETY: the refcount is a field of the live header pushed above.
    unsafe {
        init_ref(
            imp.refcount_view().get(),
            BAKED_ANIM_IMP_MAGIC,
            ptr::null_mut(),
        )
    };

    bc.bake_view()
        .metadata_view()
        .set_result_memory_used(bc.ator_result_view().current_size());
    bc.bake_view()
        .metadata_view()
        .set_temp_memory_used(bc.ator_tmp_view().current_size());
    bc.bake_view()
        .metadata_view()
        .set_result_allocs(bc.ator_result_view().num_allocs());
    bc.bake_view()
        .metadata_view()
        .set_temp_allocs(bc.ator_tmp_view().num_allocs());

    imp.set_magic(BAKED_ANIM_IMP_MAGIC);
    imp.bake_view().write_value(bc.bake_view().copied());
    imp.refcount_view().set_ator(bc.ator_result());
    imp.refcount_view().set_buf(bc.take_result());

    Ok(())
}
