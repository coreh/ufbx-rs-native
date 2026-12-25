//! Port of `// -- Scene pre-processing` (ufbx.c:18145-18622),
//! `// -- Scene processing` (ufbx.c:18624-22707),
//! `// -- Interpret the read scene` (ufbx.c:22709-22824), and
//! `// -- Updating state from properties` (ufbx.c:22826-24027).
//!
//! Coverage: ufbx.c:18145-18622 — the `ufbxi_pre_*` scratch records, the two
//! pivot helpers and `ufbxi_pre_finalize_scene`: the multi-pass connection
//! walk that runs between parsing and `ufbxi_finalize_scene()` and builds the
//! parent/child linked list, the per-attribute instance counts, the constant
//! scale/anim-value analysis, the pivot adjustment (synthetic
//! `RotationPivot`/`ScalingPivot`/`ScalingOffset`/`GeometricTranslation`
//! properties + `adjust_pre_translation` fixups) and the geometry-transform /
//! scale helper node setup.
//!
//! Coverage: ufbx.c:18624-19074 — the element-graph builders: the
//! comparators and their paired `ufbxi_grow_array`+`ufbxi_macro_stable_sort`
//! wrappers, `ufbxi_resolve_connections` (fbx-id → element pointers, with the
//! pre-7000 property-to-attribute hack and the geometry-transform / scale
//! helper remapping), `ufbxi_add_connections_to_elements` (per-element
//! connection ranges + synthetic animated properties) and
//! `ufbxi_linearize_nodes` (parent hookup, depths, node ordering and the
//! `tmp_typed_element_offsets` bookkeeping that `ufbxi_finalize_scene()` later
//! turns into typed element pointers).
//!
//! Coverage: ufbx.c:19076-19520 — the connection-query layer the finalize
//! pass is built on: the `ufbxi_find_(dst|src)_connections` bounded searches
//! over the per-element connection ranges, the `ufbxi_fetch_*` helpers that
//! materialize typed element/texture/material/deformer/keyframe/layer lists
//! into `uc->result`, `ufbxi_find_prop_connection`, the index-sentinel patcher,
//! the remaining comparator + paired `ufbxi_grow_array`+sort wrappers, and the
//! head of the material tables (transform functions, mapping/feature flags and
//! the `ufbxi_shader_mapping(_list)` record types).
//!
//! Coverage: ufbx.c:19522-20039 — the material mapping tables themselves:
//! the `ufbxi_mat_string` initializer helper, the 21 per-shader
//! `ufbxi_shader_mapping` property/feature tables (FBX, OBJ/MTL, OSL/Arnold
//! standard surface, 3ds Max physical + PBR, glTF, OpenPBR, ShaderFX, Blender
//! phong), the `UFBXI_MAT_*` feature bit constants and the
//! `ufbxi_shader_pbr_mappings` per-`ufbx_shader_type` dispatch table that
//! `ufbxi_fetch_mapping_maps()` walks. Pure data: no allocation and no control
//! flow, so the parity surface is entry order, the flag/transform values and
//! the NULL-vs-empty texture prefix/suffix strings.
//!
//! Coverage: ufbx.c:20041-20509 — the table consumers and the first
//! per-element finalizers: the `UFBXI_MAPPING_FETCH_*` flags and
//! `ufbxi_fetch_mapping_maps()` (the prefix/suffix name assembly into a
//! 512-byte stack buffer, the shader-prop-binding indirection with its
//! identity fallback, and the value/texture/texture-enabled/feature arms),
//! `ufbxi_update_factor`, the `ufbxi_glossiness_remap` table and
//! `ufbxi_fetch_maps()` that drives all of it, then
//! `ufbxi_add_constraint_prop` (+ its `ufbxi_constraint_props` name table),
//! `ufbxi_finalize_nurbs_basis`, `ufbxi_finalize_lod_group` and
//! `ufbxi_push_prop_prefix`.
//!
//! Coverage: ufbx.c:20511-20949 — the shader-texture and texture-file
//! finalizers: `ufbxi_shader_texture_find_prefix` (the two-pass compound /
//! pre-7000 property-prefix search), the `ufbxi_file_shader` quirk table,
//! `ufbxi_update_shader_texture`, `ufbxi_finalize_shader_texture` (3ds Max
//! ClassID / MaxTexture shader-type detection, the `uc->tmp_arr`-backed
//! input list that is searched while it is being built, and the
//! `ufbx_texture_file` promotion quirk), `ufbxi_propagate_main_textures`,
//! the texture-file interning pair `ufbxi_insert_texture_file` /
//! `ufbxi_pop_texture_files` and the `ufbxi_ordered_texture` comparators +
//! `ufbxi_deduplicate_textures`.
//!
//! Coverage: ufbx.c:20951-21533 — `ufbxi_fetch_file_textures` (the
//! `tmp_stack`-as-worklist two-visit walk over the texture graph that tolerates
//! cycles via the compressed `ufbxi_file_texture_fetch_state` byte array and
//! reuses `tmp_parse` as scratch for the two `ufbxi_deduplicate_textures`
//! passes), the geometry-transform / vec3-list helpers
//! (`ufbxi_get_geometry_transform_node`, `ufbxi_mirror_vec3_list`,
//! `ufbxi_scale_vec3_list`, `ufbxi_transform_vec3_list`,
//! `ufbxi_normalize_vec3_list`), the winding flip pair
//! (`ufbxi_flip_attrib_winding` / `ufbxi_flip_winding` with its
//! `index_mapping[-1] = UFBX_NO_INDEX` sentinel slot for edge endpoints),
//! `ufbxi_postprocess_scene`, and the filename relativization trio
//! `ufbxi_next_path_segment` / `ufbxi_absolute_to_relative_path` /
//! `ufbxi_resolve_filenames`. `ufbxi_modify_geometry` (ufbx.c:21247-21414)
//! lives at its C-order slot; its dependencies are defined later below.
//!
//! Coverage: ufbx.c:21535-21721 — the last helpers `ufbxi_finalize_scene()`
//! is built on: the `ufbxi_file_content` interning family
//! (`ufbxi_file_content_less` + its paired `ufbxi_grow_array`/
//! `ufbxi_stable_sort` wrapper, `ufbxi_push_file_content`,
//! `ufbxi_fetch_file_content`'s pointer-identity `lower_bound` and
//! `ufbxi_resolve_file_content`, which pushes every video/audio-clip blob onto
//! `tmp_stack`, pops the run into `uc->tmp`, sorts it and then hands the
//! deduplicated content back to the elements), `ufbxi_validate_indices`,
//! `ufbxi_finalize_mesh_material` (the two-pass per-material face-index
//! partition plus the `ufbxi_unstable_sort`ed usage order) and the
//! `ufbxi_anim_imp` refcount record with `ufbxi_push_anim`.
//! The related transform helpers follow `ufbxi_finalize_scene`
//! (ufbx.c:21723-22707) and cover
//! `// -- Interpret the read scene` in full (ufbx.c:22709-22824: the transform
//! composition family `ufbxi_add_translate` … `ufbxi_mul_inv_rotate`) plus the
//! head of `// -- Updating state from properties` (ufbx.c:22826-22867:
//! `ufbxi_mirror_translation` / `ufbxi_mirror_rotation` /
//! `ufbxi_get_geometry_transform`), which `ufbxi_modify_geometry`
//! (ufbx.c:21247-21414) calls. Related public leaves are `ufbx_find_blob(_len)`,
//! `ufbx_quat_rotate_vec3`, `ufbx_euler_to_quat`, `ufbx_matrix_determinant` and
//! `ufbx_matrix_for_normals` in `native::api`; `ufbxi_matrix_all_zero`,
//! `ufbxi_is_quat_identity`, `ufbxi_is_vec3_equal`, `ufbxi_is_quat_equal` and
//! `ufbxi_is_transform_identity` fill the ufbx.c:11570-11611 gap in
//! `native::parse`.
//!
//! Coverage: ufbx.c:21724-22707 — `ufbxi_finalize_scene` alone, the single
//! ~985-line pass that materializes the public element graph: the
//! `tmp_elements`/`tmp_element_offsets` byte blob turned into `ufbx_element*`
//! pointers (with the `scale_helper` self-reference patched through
//! `ufbxi_node_extra`), the per-type `tmp_typed_element_offsets` drained into
//! the `elements_by_type[]` union view, the sorted `elements_by_name` table,
//! the connection-driven node children/attribute hookup, the bind-pose bone
//! filter, the skin vertex/weight prefix-sum build, the blend-channel full
//! weights, the procedural zero/consecutive index buffers and the per-mesh
//! material/deformer fetch, then the anim stack/layer/value/curve, shader,
//! material, legacy LayerElement-texture, texture-file, display-layer,
//! selection, constraint, audio and LOD passes and the closing metadata.
//! Every `ufbxi_push*`/`ufbxi_buf_free` and every paired
//! `ufbxi_grow_array`+sort inside it is allocation-observable, so the
//! statement order is verbatim.
//!
//! Coverage: ufbx.c:22869-23145 — the node-transform derivation head of
//! `// -- Updating state from properties`: `ufbxi_get_rotation` /
//! `ufbxi_get_scale` (the rotation-only and scale-only fast paths that
//! `ufbxi_get_transform`'s `ufbxi_regression_assert`s pin to it),
//! `ufbxi_get_transform` itself (the
//! `T * Roff * Rp * Rpre * R * Rpost * Rp-1 * Soff * Sp * S * Sp-1`
//! composition with the inverted PostRotation, the `use_rotation_space`
//! fork and the `has_adjust_transform` pre/post fixups),
//! `ufbxi_get_texture_transform`, `ufbxi_get_constraint_transform`,
//! `ufbxi_update_node` (rotation order, the scale-helper /
//! `inherit_scale_node` chain, the sorted `ufbx_transform_override` lookup and
//! the three inherit-mode matrix products) and `ufbxi_update_light`. Pure float
//! composition: no allocation, so the parity surface is the operation ORDER
//! (PORTING.md "Floats") — every `ufbxi_mul_*`/`ufbxi_add_translate` call and
//! every `ufbx_matrix_mul` operand order is verbatim.
//! Public leaf pulled forward for it: `ufbx_matrix_mul` in `native::api`.
//!
//! Coverage: ufbx.c:23147-23578 — the rest of
//! `// -- Updating state from properties`'s per-element finalizers: the
//! `ufbxi_aperture_format` record + `ufbxi_aperture_formats` fixed-point table
//! and `ufbxi_update_camera` (the aspect/film-size/gate-fit/aperture-mode
//! cascade that derives `resolution`, `aspect_ratio`, `aperture_size_inch`,
//! `orthographic_size`, `field_of_view_deg`/`_tan` and `projection_plane`),
//! then `ufbxi_update_bone`, `ufbxi_update_line_curve`, `ufbxi_update_pose`
//! (the bind-pose parent walk through `ufbx_get_bone_pose`),
//! `ufbxi_update_skin_cluster`, `ufbxi_update_blend_channel` (the
//! split-around-zero keyframe scan and its `{ NULL }` sentinel keyframe),
//! `ufbxi_update_material`, `ufbxi_update_texture`, `ufbxi_update_anim_stack`,
//! `ufbxi_update_display_layer`, `ufbxi_find_bool3` (the `X`/`Y`/`Z`-suffixed
//! name assembly in a 64-byte stack buffer), `ufbxi_update_constraint` (the
//! `ufbx_find_prop_concat` per-target `.Weight`/`.Offset T|R|S` lookups and the
//! per-constraint-type `constrain_*` flag fills) and `ufbxi_update_anim`.
//! Pure property reads and float composition: no allocation, so the parity
//! surface is the operation ORDER plus `ufbxi_find_*` (internal, 4-byte key)
//! vs `ufbx_find_*` (public, `ufbxi_get_name_key`) at every call site.
//! Public leaves pulled forward for it: `ufbx_find_vec3(_len)`,
//! `ufbx_find_prop_concat`, `ufbx_get_bone_pose`, `ufbx_matrix_invert`,
//! `ufbx_matrix_to_transform` and the `ufbx_identity_quat` datum in
//! `native::api`.
//!
//! TWELFTH UNIT: ufbx.c:23580-24027 — the tail of
//! `// -- Updating state from properties`, i.e. the scene-wide drivers: the
//! `ufbxi_mirror_matrix_dst`/`_src`/`ufbxi_mirror_matrix` trio (dst mirrors a
//! ROW across all four columns, src mirrors ONE column — not the same walk),
//! `ufbxi_update_initial_clusters` (bind-matrix space conversion followed by
//! the `mesh_node_to_bone` patch-up through `ufbxi_fetch_src_element` and the
//! geometry-transform-helper HACK), `ufbxi_find_axis`, the
//! `ufbxi_time_mode_fps` table, `ufbxi_axis_matrix` (the axis-enum remap whose
//! `>> 1` selects the axis and whose parity selects the sign),
//! `ufbxi_update_adjust_transforms` (the root/unit-scale split between
//! `geometry_scale` and `root_scale`, the per-node `adjust_*` fills and the
//! light/camera post-rotations), `ufbxi_update_scene` (the fixed per-list
//! update ORDER, with `ufbxi_update_initial_clusters` + `ufbxi_update_pose`
//! only under `initial`), `ufbxi_update_scene_metadata`, the
//! `ufbxi_pow10_targets` table + `ufbxi_round_if_near`,
//! `ufbxi_update_scene_settings` and `ufbxi_update_scene_settings_obj`.
//! Still no allocation, so the parity surface is operation ORDER plus two
//! literal-width traps: `ufbxi_time_mode_fps` is an `ufbx_real[]` initialized
//! from `float` constants (29.97/23.976/59.94 are `(double)(float)x`, NOT the
//! `double` nearest values) while `ufbxi_pow10_targets` uses `double`
//! constants.
//! Public leaves pulled forward for it: `ufbx_coordinate_axes_valid` and
//! `ufbx_transform_direction` in `native::api`.
// A full `c-abi` + `dev` build requires every ported item to be reachable;
// reduced feature sets legitimately leave gated helpers unused.
#![cfg_attr(not(all(feature = "c-abi", feature = "dev")), allow(dead_code))]
use crate::native::components::Reals;
use crate::native::parse::element_extra;
use crate::native::view::view_fields;
use crate::native::view::view_project_mut;
use crate::native::zeroed::enum_from_raw;
use crate::native::zeroed::zeroed;
use core::mem::{size_of, MaybeUninit};
use core::ptr;

use crate::generated::{
    Anim, AnimCurve, AnimLayer, AnimProp, AnimStack, AnimValue, ApertureFormat, ApertureMode,
    Application, AspectMode, AudioClip, AudioLayer, BlendChannel, BlendDeformer, BlendKeyframe,
    BlendMode, BlendShape, Bone, BonePose, CacheDeformer, CacheFile, CacheFileFormat, Camera,
    ColorSet, Connection, Constraint, ConstraintAimUpType, ConstraintTarget, ConstraintType,
    CoordinateAxes, CoordinateAxis, DisplayLayer, Element, ElementType, Exporter, Face, FileFormat,
    GateFit, GeometryTransformHandling, IndexErrorHandling, InheritMode, InheritModeHandling,
    Light, LightAreaShape, LightDecay, LightType, LineCurve, LodDisplay, LodGroup, LodLevel,
    Material, MaterialFbxMap, MaterialFbxMaps, MaterialFeature, MaterialFeatureInfo,
    MaterialFeatures, MaterialMap, MaterialPbrMap, MaterialPbrMaps, MaterialTexture, Matrix, Mesh,
    MeshPart, MirrorAxis, NameElement, Node, NurbsBasis, NurbsCurve, NurbsSurface, NurbsTopology,
    PivotHandling, Pose, ProjectionMode, Prop, PropFlags, PropType, Props, Quat, RotationOrder,
    Scene, SelectionNode, SelectionSet, Shader, ShaderBinding, ShaderPropBinding, ShaderTexture,
    ShaderTextureInput, ShaderTextureType, ShaderType, SkinCluster, SkinDeformer, SkinVertex,
    SkinWeight, SkinningMethod, SnapMode, SpaceConversion, StereoCamera, Texture, TextureFile,
    TextureLayer, TextureType, TimeMode, TimeProtocol, TopoEdge, Transform, TransformOverride,
    UvSet, Vec2, Vec3, Vec4, Video, WarningType, WrapMode,
};
use crate::native::api::{
    compute_normals_run, coordinate_axes_valid, euler_to_quat, find_blob_len,
    find_bool_len as api_find_bool_len, find_int_len as api_find_int_len, find_prop_concat,
    find_prop_len, find_prop_texture_entry, find_real_len as api_find_real_len,
    find_shader_prop_bindings_len, find_shader_texture_input_len, find_string_len,
    find_vec3_len as api_find_vec3_len, generate_normal_mapping_run, get_bone_pose_entry,
    matrix_for_normals, matrix_invert, matrix_mul, matrix_to_transform, quat_rotate_vec3,
    transform_direction, transform_position, transform_to_matrix, EMPTY_BLOB, EMPTY_STRING,
    IDENTITY_MATRIX, IDENTITY_QUAT, IDENTITY_TRANSFORM, ZERO_VEC3,
};
use crate::native::buf::{buf_clear, buf_free, pop, BufView};
use crate::native::element::ElementKind;
use crate::native::error::{
    c_strcmp, memcmp, strcmp, ufbxi_check, ufbxi_check_err, ufbxi_check_msg, ufbxi_snprintf, Fail,
    EMPTY_CHAR,
};
use crate::native::hash::{hash64, hash_ptr};
use crate::native::parse::{
    find_enum, find_int, find_prop, find_prop_with_key, find_real, find_vec3, get_name_key,
    is_node_property_name, is_quat_identity, is_transform_identity, is_vec3_zero, is_vec4_zero,
    matrix_all_zero, name_key_less, Context, FileContent, PropView, PropsView, Refcount,
    SceneMetadataView, SceneSettingsView, SceneView, TextureExtra, TextureFileEntry, TmpBonePose,
    TmpConnection, TmpMaterialTexture, ELEMENT_TYPE_COUNT,
};
// Only reachable from the two `ufbxi_regression_assert`s in `ufbxi_get_transform`
// (ufbx.c:22984-22985), which is why C marks both `ufbxi_unused` (11594/11599).
#[cfg(feature = "regression")]
use crate::native::parse::{is_quat_equal, is_vec3_equal};
use crate::native::platform::{
    f64_to_i64, macro_lower_bound_eq, macro_stable_sort_ptr_views, macro_stable_sort_run, math,
    max32, max_sz, min32, min_sz, pack_version, stable_sort_run, ufbx_assert, ufbxi_dev_assert,
    ufbxi_ignore, ufbxi_regression_assert, ufbxi_string_literal, ufbxi_unreachable,
    unstable_sort_run, NO_INDEX,
};
use crate::native::read::{
    deduplicate_properties, find_fbx_id, fix_index, init_synthetic_vec3_prop, mesh_part_add_face,
    opt_ref, resolve_relative_filename, set_own_prop_vec3_uniform, setup_geometry_transform_helper,
    setup_scale_helper, sort_properties, strblob_bytes, strblob_length, strblob_set_blob,
    strblob_set_string, unscaled_transform_to_matrix, update_vertex_first_index, NodeExtra,
    Strblob, SENTINEL_INDEX_CONSECUTIVE, SENTINEL_INDEX_ZERO,
};
use crate::native::string_pool::{
    self as sp, add3, concat_str_cmp, min3, neg3, normalize3, str_cmp, str_less, sub3, ConcatParts,
    ONE_VEC3,
};
use crate::native::view::{view_project, view_read, view_read_shared, Const, Mode, Mut, Run, View};
use crate::native::warnings::ufbxi_warnf_tag;
use crate::prelude::as_f64;
use crate::prelude::{Blob, List, ListView, Real, Ref, RefList, RefListView, String, StringView};

// Rust-port infrastructure (not a ufbx.c section): reinterpret-in-place VIEWS
// over the scene-graph element structs the `ufbxi_update_*` family mutates.
//
// Each alias is `View<T>` (the shared reinterpret type) plus a `props_view()`
// accessor that hands back a `&PropsView` correlated to `&self`. Because the
// returned lifetime is tied to the element borrow — which the dispatch
// (`ufbxi_update_scene`) anchors to `uc.scene_view()` — a property table found
// through an element view can never outlive the arena-anchored `uc` scope, so
// the property finders it feeds stay provably `<= uc` with no free-lifetime
// bridge minted per call site.
macro_rules! element_props_view {
    ($alias:ident, $ty:ty) => {
        pub(crate) type $alias = crate::native::view::View<$ty>;
        impl crate::native::view::View<$ty> {
            #[inline(always)]
            pub(crate) fn props_view(&self) -> &PropsView {
                // SAFETY: reinterpret the embedded `element.props` field in place
                // (never a `&mut`, so writes through the element view do not
                // retag it); interior-mutable, asserts no validity, correlated
                // to `&self` (<= uc).
                unsafe { PropsView::from_ptr(&raw mut (*self.get()).element.props) }
            }
        }
    };
}

element_props_view!(NodeView, Node);
element_props_view!(LightView, Light);
element_props_view!(CameraView, Camera);
element_props_view!(BoneView, Bone);
element_props_view!(LineCurveView, LineCurve);
element_props_view!(BlendChannelView, BlendChannel);
element_props_view!(TextureView, Texture);
element_props_view!(AnimStackView, AnimStack);
element_props_view!(DisplayLayerView, DisplayLayer);
element_props_view!(ConstraintView, Constraint);
element_props_view!(MaterialView, Material);
element_props_view!(LodGroupView, LodGroup);
element_props_view!(CacheDeformerView, CacheDeformer);
element_props_view!(CacheFileView, CacheFile);
element_props_view!(AudioClipView, AudioClip);
element_props_view!(AnimValueView, AnimValue);
element_props_view!(AnimLayerView, AnimLayer);
element_props_view!(ShaderView, Shader);

// Plain view aliases (no `props_view()` accessor) for the remaining
// `ufbxi_update_*` targets: `update_pose`/`update_skin_cluster` never consult
// the property table, and `ufbx_shader_texture`/`ufbx_material_map` are not
// elements (no `element.props` header to project).
pub(crate) type PoseView = crate::native::view::View<Pose>;
pub(crate) type SkinClusterView = crate::native::view::View<SkinCluster>;
pub(crate) type ShaderTextureView = crate::native::view::View<ShaderTexture>;
pub(crate) type MaterialMapView = crate::native::view::View<MaterialMap>;

// The finalize path also walks the untyped `ufbx_element` run (the arena
// `element_data` block); an `ElementView` reinterprets those `*mut Element`
// pointers so the property table reached through them anchors to `uc` exactly
// like the typed element views above, differing only in that `ufbx_element`
// carries its `props` field directly (no embedded `element` member).
pub(crate) type ElementView = crate::native::view::View<Element>;
impl crate::native::view::View<Element> {
    #[inline(always)]
    pub(crate) fn props_view(&self) -> &PropsView {
        view_project_mut!(self, props)
    }
}

// C indexes `uc->scene.elements_by_type[type]`, the `ufbx_element_list` array
// view of the `ufbx_scene` per-type list union (ufbx.h:4016); the generated
// struct keeps only the named branch, whose first member (`unknowns`) is the
// array base. The finalize pass reaches every branch through that base, so the
// index lives here once rather than at each walk.
impl crate::native::view::View<Scene> {
    #[inline(always)]
    pub(crate) fn elements_by_type_at(
        &self,
        type_: usize,
    ) -> &crate::prelude::RefListView<Element> {
        assert!(type_ < ELEMENT_TYPE_COUNT);
        // SAFETY: `unknowns_mut_ptr` addresses the first of the scene's
        // `ELEMENT_TYPE_COUNT` per-type list members, which share one flat
        // layout of identically shaped `ufbx_element_list`s, so the
        // bounds-checked index stays inside the scene's own allocation and
        // inherits its write-capable provenance.
        unsafe {
            crate::prelude::RefListView::<Element>::from_ptr(
                (self.unknowns_mut_ptr() as *mut RefList<Element>).add(type_),
            )
        }
    }
}

// C passes each `ufbx_*_list` out-parameter to `ufbxi_fetch_dst_elements` as a
// `void *p_dst_list` and casts it back to `ufbx_element_list *` inside
// (ufbx.c:19156). The Rust fetch takes a `&RefListView<Element>`, so the same
// erasure is one named projection on the caller's own typed list view rather
// than a pun re-argued at each fetch site.
impl<T> crate::prelude::RefListView<T> {
    #[inline(always)]
    pub(crate) fn as_element_list(&self) -> &crate::prelude::RefListView<Element> {
        // SAFETY: every generated `ufbx_*_list` is layout-identical to
        // `ufbx_element_list` — a `data` pointer plus a `count` — so the re-view
        // addresses exactly the two leaves this Mut view already covers and
        // inherits its write-capable provenance. The projection reads neither
        // leaf and may therefore carry an uninitialized out-parameter header;
        // before any getter/index operation, data/count must describe `Ref<T>`
        // slots naming `ufbx_element`-headed elements.
        unsafe { crate::prelude::RefListView::<Element>::mint(self.get() as *mut RefList<Element>) }
    }
}

// `ufbxi_update_scene` (ufbx.c:23889) dispatches over the scene's per-type
// element lists; the three whose `*_view()` projections are not among the
// `SceneView` accessors in `native/parse.rs` live here.
impl crate::native::view::View<Scene> {
    #[inline(always)]
    pub(crate) fn lights_view(&self) -> &crate::prelude::RefListView<Light> {
        view_project!(self, lights)
    }
    #[inline(always)]
    pub(crate) fn cameras_view(&self) -> &crate::prelude::RefListView<Camera> {
        view_project!(self, cameras)
    }
    #[inline(always)]
    pub(crate) fn bones_view(&self) -> &crate::prelude::RefListView<Bone> {
        view_project!(self, bones)
    }
}

// `ufbxi_update_initial_clusters` (ufbx.c:23606) reads four `ufbx_metadata`
// leaves whose getters are not among the `SceneMetadataView` accessors in
// `native/parse.rs`; they live here, together with the one `ufbxi_update_camera`
// needs.
impl SceneMetadataView {
    #[inline(always)]
    pub(crate) fn space_conversion(&self) -> SpaceConversion {
        view_read!(self, space_conversion)
    }
    #[inline(always)]
    pub(crate) fn root_rotation(&self) -> Quat {
        view_read!(self, root_rotation)
    }
    #[inline(always)]
    pub(crate) fn root_scale(&self) -> Real {
        view_read!(self, root_scale)
    }
    #[inline(always)]
    pub(crate) fn mirror_axis(&self) -> MirrorAxis {
        view_read!(self, mirror_axis)
    }
    // `ufbxi_update_camera` (ufbx.c:23176) reads the orthographic size unit,
    // whose getter is likewise absent from `native/parse.rs`.
    #[inline(always)]
    pub(crate) fn ortho_size_unit(&self) -> Real {
        view_read!(self, ortho_size_unit)
    }
}

// Internal scratch records with no generated view.
view_fields! {
    TmpBonePose {
        bone_fbx_id set_bone_fbx_id: u64,
        bone_to_world set_bone_to_world (bone_to_world_view): Matrix,
    }
}
view_fields! {
    TmpMaterialTexture {
        material_id set_material_id: i32,
        texture_id set_texture_id: i32,
        prop_name set_prop_name (prop_name_view): String,
    }
}

// -- Scene pre-processing (ufbx.c:18145-18622)

// ufbx.h:738 `UFBX_ELEMENT_TYPE_FIRST_ATTRIB = UFBX_ELEMENT_MESH`
pub(crate) const ELEMENT_TYPE_FIRST_ATTRIB: u32 = ElementType::Mesh as u32;
// ufbx.h:739 `UFBX_ELEMENT_TYPE_LAST_ATTRIB = UFBX_ELEMENT_LOD_GROUP`
pub(crate) const ELEMENT_TYPE_LAST_ATTRIB: u32 = ElementType::LodGroup as u32;

// ufbx.c:18147-18149 `ufbxi_pre_connection`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PreConnection {
    pub src: Option<Ref<Element>>,
    pub dst: Option<Ref<Element>>,
}

// ufbx.c:18151-18160 `ufbxi_pre_node`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PreNode {
    pub has_constant_scale: bool,
    pub has_recursive_scale_helper: bool,
    pub has_skin_deformer: bool,
    pub constant_scale: Vec3,
    pub element_id: u32,
    pub first_child: u32,
    pub next_child: u32,
    pub parent: u32,
}

// ufbx.c:18162-18164 `ufbxi_pre_mesh`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PreMesh {
    pub has_skin_deformer: bool,
}

// ufbx.c:18166-18169 `ufbxi_pre_anim_value`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PreAnimValue {
    pub has_constant_value: bool,
    pub constant_value: Vec3,
}

view_fields! {
    PreConnection {
        src set_src: Option<Ref<Element>>,
        dst set_dst: Option<Ref<Element>>,
    }
}
view_fields! {
    PreNode {
        has_constant_scale set_has_constant_scale: bool,
        has_recursive_scale_helper set_has_recursive_scale_helper: bool,
        has_skin_deformer set_has_skin_deformer: bool,
        constant_scale set_constant_scale: Vec3,
        element_id set_element_id: u32,
        first_child set_first_child: u32,
        next_child set_next_child: u32,
        parent set_parent: u32,
    }
}
view_fields! {
    PreMesh {
        has_skin_deformer set_has_skin_deformer: bool,
    }
}
view_fields! {
    PreAnimValue {
        has_constant_value set_has_constant_value: bool,
        constant_value set_constant_value (constant_value_view): Vec3,
    }
}

// ufbx.c:18171-18176 `ufbxi_pivot_nonzero`
pub(crate) fn pivot_nonzero(offset: Vec3) -> bool {
    // TODO: Expose this as a setting?
    let epsilon: f64 = 0.0009765625;
    // C: `ufbx_fabs(offset.x) >= epsilon` — `ufbx_fabs` takes `double`, so each
    // component promotes to double and the comparison is in double.
    math::fabs(as_f64!(offset.x)) >= epsilon
        || math::fabs(as_f64!(offset.y)) >= epsilon
        || math::fabs(as_f64!(offset.z)) >= epsilon
}

// ufbx.c:18178-18186 `ufbxi_pivot_div`
pub(crate) fn pivot_div(offset: Real, initial_scale: Real) -> Real {
    let epsilon: f64 = 0.0078125;
    if math::fabs(as_f64!(initial_scale)) >= epsilon {
        offset / initial_scale
    } else {
        offset
    }
}

// Called between parsing and `ufbxi_finalize_scene()`.
// This is a very messy function reminiscent of the _old_ ufbx, where we do
// multiple passes over connections without having a proper scene graph.
// This, however gives us the advantage of allowing us to modify elements
// and connections. We can, for example, add new helper nodes and redirect
// animated properties from source nodes to the helpers. The rest of ufbx
// will treat these as if they were a part of the source file.
// ufbx.c:18188-18622 `ufbxi_pre_finalize_scene`
#[inline(never)]
// The `UFBX_REGRESSION` `required = true` (ufbx.c:18201-18203) makes the three
// preceding option tests dead in regression builds — kept verbatim.
#[cfg_attr(feature = "regression", allow(unused_assignments))]
pub(crate) fn pre_finalize_scene<'a>(uc: &'a Context) -> Result<(), Fail> {
    let mut required: bool = false;
    if uc.opts_view().geometry_transform_handling() == GeometryTransformHandling::HelperNodes
        || uc.opts_view().geometry_transform_handling() == GeometryTransformHandling::ModifyGeometry
    {
        required = true;
    }
    if uc.opts_view().inherit_mode_handling() == InheritModeHandling::HelperNodes
        || uc.opts_view().inherit_mode_handling() == InheritModeHandling::Compensate
        || uc.opts_view().inherit_mode_handling() == InheritModeHandling::CompensateNoFallback
    {
        required = true;
    }
    if uc.opts_view().pivot_handling() == PivotHandling::AdjustToPivot
        || uc.opts_view().pivot_handling() == PivotHandling::AdjustToRotationPivot
    {
        required = true;
    }
    #[cfg(feature = "regression")]
    {
        required = true;
    }

    if !required {
        return Ok(());
    }

    let num_elements: u32 = uc.num_elements();
    let num_nodes: usize = uc.tmp_node_ids_view().num_items();
    // Every allocation in this prologue pops from, or pushes onto, uc's own
    // buffers, with the element/node/connection counts read from those same
    // buffers — so each returned run is exactly as long as the loops below
    // assume.
    let elements = uc
        .tmp_parse_view()
        .push_pop_run::<Ref<Element>>(uc.tmp_element_ptrs_view(), num_elements as usize);
    ufbxi_check!(uc, elements.is_some(), "elements");
    let elements = elements.unwrap();

    let num_connections: usize = uc.tmp_connections_view().num_items();
    let tmp_connections = uc
        .tmp_parse_view()
        .push_peek_run::<TmpConnection>(uc.tmp_connections_view(), num_connections);
    ufbxi_check!(uc, tmp_connections.is_some(), "tmp_connections");
    let tmp_connections = tmp_connections.unwrap();

    let pre_connections = uc
        .tmp_parse_view()
        .push_run::<PreConnection>(num_connections);
    ufbxi_check!(uc, pre_connections.is_some(), "pre_connections");
    let pre_connections = pre_connections.unwrap();

    let instance_counts = uc
        .tmp_parse_view()
        .push_zero_run::<u32>(num_elements as usize);
    ufbxi_check!(uc, instance_counts.is_some(), "instance_counts");
    let instance_counts = instance_counts.unwrap();

    let modify_not_supported = uc
        .tmp_parse_view()
        .push_zero_run::<bool>(num_elements as usize);
    ufbxi_check!(uc, modify_not_supported.is_some(), "modify_not_supported");
    let modify_not_supported = modify_not_supported.unwrap();

    let node_attrib_type = uc.tmp_parse_view().push_zero_run::<ElementType>(num_nodes);
    ufbxi_check!(uc, node_attrib_type.is_some(), "node_attrib_type");
    let node_attrib_type = node_attrib_type.unwrap();

    let has_unscaled_children = uc.tmp_parse_view().push_zero_run::<bool>(num_nodes);
    ufbxi_check!(uc, has_unscaled_children.is_some(), "has_unscaled_children");
    let has_unscaled_children = has_unscaled_children.unwrap();

    let has_scale_animation = uc.tmp_parse_view().push_zero_run::<bool>(num_nodes);
    ufbxi_check!(uc, has_scale_animation.is_some(), "has_scale_animation");
    // C-parity: `has_scale_animation` is allocated and checked but never read
    // upstream; the allocation is observable so it stays.

    let pre_nodes = uc.tmp_parse_view().push_zero_run::<PreNode>(num_nodes);
    ufbxi_check!(uc, pre_nodes.is_some(), "pre_nodes");
    let pre_nodes = pre_nodes.unwrap();

    let num_meshes: usize = uc
        .tmp_typed_element_offsets_at(ElementType::Mesh as usize)
        .num_items();
    let pre_meshes = uc.tmp_parse_view().push_zero_run::<PreMesh>(num_meshes);
    ufbxi_check!(uc, pre_meshes.is_some(), "pre_meshes");
    let pre_meshes = pre_meshes.unwrap();

    let num_anim_values: usize = uc
        .tmp_typed_element_offsets_at(ElementType::AnimValue as usize)
        .num_items();
    let pre_anim_values = uc
        .tmp_parse_view()
        .push_zero_run::<PreAnimValue>(num_anim_values);
    ufbxi_check!(uc, pre_anim_values.is_some(), "pre_anim_values");
    let pre_anim_values = pre_anim_values.unwrap();

    let fbx_ids = uc
        .tmp_parse_view()
        .push_pop_run::<u64>(uc.tmp_element_fbx_ids_view(), num_elements as usize);
    ufbxi_check!(uc, fbx_ids.is_some(), "fbx_ids");
    let fbx_ids = fbx_ids.unwrap();

    // TODO
    // C-parity: `0.001f`/`0.01f` are `float` literals widened to `ufbx_real`
    // (double) — NOT the decimal values (PORTING.md "Floats").
    let scale_epsilon: Real = 0.001f32 as Real;
    let pivot_epsilon: Real = 0.001f32 as Real;
    let compensate_epsilon: Real = 0.01f32 as Real;

    for i in 0..num_elements as usize {
        let element_view: &'a ElementView = elements.at(i).copied().view();
        let id: u32 = element_view.typed_id();

        if element_view.type_() == ElementType::Node {
            let pre_node: &View<PreNode> = pre_nodes.at(id as usize);
            pre_node.set_has_constant_scale(true);
            pre_node.set_constant_scale(find_vec3(
                element_view.props_view(),
                &sp::Lcl_Scaling,
                1.0,
                1.0,
                1.0,
            ));
            pre_node.set_element_id(element_view.element_id());
            pre_node.set_first_child(!0u32);
            pre_node.set_next_child(!0u32);
            pre_node.set_parent(!0u32);
        }
        // C-parity: ufbx.c:18265 is `} if (...)`, not `} else if (...)` — the
        // two element-type tests are independent statements.
        if element_view.type_() == ElementType::AnimValue {
            let pre_value: &View<PreAnimValue> = pre_anim_values.at(id as usize);
            pre_value.set_has_constant_value(true);
            pre_value.constant_value().x =
                find_real(element_view.props_view(), &sp::X, math::NAN as Real);
            let mut constant_value: Vec3 = ZERO_VEC3;
            constant_value.x = find_real(element_view.props_view(), &sp::d_X, constant_value.x);
            constant_value.y = find_real(element_view.props_view(), &sp::Y, math::NAN as Real);
            constant_value.y = find_real(element_view.props_view(), &sp::d_Y, constant_value.y);
            constant_value.z = find_real(element_view.props_view(), &sp::Z, math::NAN as Real);
            constant_value.z = find_real(element_view.props_view(), &sp::d_Z, constant_value.z);
            pre_value.set_constant_value(constant_value);
        }
    }

    for i in 0..num_connections {
        let tmp: &View<TmpConnection> = tmp_connections.at(i);
        let pre: &View<PreConnection> = pre_connections.at(i);

        let src_entry = find_fbx_id(uc, tmp.src());
        let dst_entry = find_fbx_id(uc, tmp.dst());

        let src: Option<Ref<Element>> =
            src_entry.map(|entry| elements.at(entry.get().element_id as usize).copied());
        let dst: Option<Ref<Element>> =
            dst_entry.map(|entry| elements.at(entry.get().element_id as usize).copied());
        pre.set_src(src);
        pre.set_dst(dst);
        let (Some(src_ref), Some(dst_ref)) = (src, dst) else {
            continue;
        };
        let src: &ElementView = src_ref.view();
        let dst: &ElementView = dst_ref.view();

        if tmp.src_prop_view().length() == 0 && tmp.dst_prop_view().length() == 0 {
            // Count number of instances of each attribute
            if dst.type_() == ElementType::Node {
                let dst_node: &NodeView = dst_ref.downcast::<Node>().unwrap().view();

                if src.type_() as u32 >= ELEMENT_TYPE_FIRST_ATTRIB
                    && src.type_() as u32 <= ELEMENT_TYPE_LAST_ATTRIB
                {
                    let p_count: &View<u32> = instance_counts.at(src.element_id() as usize);
                    let count: u32 = p_count.copied().wrapping_add(1);
                    p_count.write_value(count);
                    node_attrib_type.write_at(
                        dst.typed_id() as usize,
                        if count == 1 {
                            src.type_()
                        } else {
                            ElementType::Unknown
                        },
                    );

                    // These must match what can be trasnsformed in `ufbxi_modify_geometry()`
                    match src.type_() {
                        ElementType::Mesh
                        | ElementType::LineCurve
                        | ElementType::NurbsCurve
                        | ElementType::NurbsSurface => {} // Nop, supported
                        _ => {
                            modify_not_supported.write_at(dst.element_id() as usize, true);
                        }
                    }
                }

                if src.type_() == ElementType::Node {
                    let src_node: &NodeView = src_ref.downcast::<Node>().unwrap().view();
                    let pre_dst: &View<PreNode> =
                        pre_nodes.at(dst_node.element().typed_id() as usize);
                    let pre_src: &View<PreNode> =
                        pre_nodes.at(src_node.element().typed_id() as usize);

                    // Remember parent and add children into a linked list
                    if pre_src.parent() == !0u32 {
                        pre_src.set_parent(dst_node.element().typed_id());
                        pre_src.set_next_child(pre_dst.first_child());
                        pre_dst.set_first_child(src_node.element().typed_id());
                    }

                    if uc.opts_view().inherit_mode_handling() != InheritModeHandling::Preserve {
                        if !dst_node.is_root()
                            && src_node.original_inherit_mode() != InheritMode::Normal
                        {
                            has_unscaled_children.write_at(dst.typed_id() as usize, true);
                        }
                    }
                }
            } else if dst.type_() == ElementType::Mesh {
                if src.type_() == ElementType::SkinDeformer {
                    let pre_mesh: &View<PreMesh> = pre_meshes.at(dst.typed_id() as usize);
                    pre_mesh.set_has_skin_deformer(true);
                }
            }
        } else if tmp.src_prop_view().length() == 0 && tmp.dst_prop_view().length() != 0 {
            let dst_prop: *const u8 = tmp.dst_prop().data;
            if dst.type_() == ElementType::AnimValue && src.type_() == ElementType::AnimCurve {
                let src_curve: &View<AnimCurve> = src_ref.downcast::<AnimCurve>().unwrap().view();
                let mut index: u32 = 0;
                if dst_prop == sp::Y.as_ptr() || dst_prop == sp::d_Y.as_ptr() {
                    index = 1;
                } else if dst_prop == sp::Z.as_ptr() || dst_prop == sp::d_Z.as_ptr() {
                    index = 2;
                }

                let pre_value: &View<PreAnimValue> = pre_anim_values.at(dst.typed_id() as usize);
                if src_curve.max_value() - src_curve.min_value() >= scale_epsilon {
                    pre_value.set_has_constant_value(false);
                } else {
                    let constant_value: Real =
                        (src_curve.min_value() + src_curve.max_value()) * 0.5;
                    // C: `pre_value->constant_value.v[index]` — the `ufbx_vec3`
                    // union's array view.
                    let v: &View<Real> = pre_value.constant_value_view().reals().at(index as usize);
                    if math::isnan(as_f64!(v.copied())) {
                        v.write_value(constant_value);
                    }
                    // C: `(ufbx_real)ufbx_fabs(v - constant_value) > scale_epsilon`
                    // — the subtraction is in `ufbx_real`, only `fabs` runs in
                    // double, and its result narrows back before the compare.
                    if math::fabs((v.copied() - constant_value) as f64) as Real > scale_epsilon {
                        pre_value.set_has_constant_value(false);
                    }
                }
            }
        }
    }

    for i in 0..num_connections {
        let tmp: &View<TmpConnection> = tmp_connections.at(i);
        let pre: &View<PreConnection> = pre_connections.at(i);
        let src: Option<Ref<Element>> = pre.src();
        let dst: Option<Ref<Element>> = pre.dst();
        let (Some(src_ref), Some(dst_ref)) = (src, dst) else {
            continue;
        };
        let src: &ElementView = src_ref.view();
        let dst: &ElementView = dst_ref.view();

        if tmp.src_prop_view().length() == 0 && tmp.dst_prop_view().length() == 0 {
            // Count maximum number of instanced attributes in a node
            if dst.type_() == ElementType::Node {
                if src.type_() as u32 >= ELEMENT_TYPE_FIRST_ATTRIB
                    && src.type_() as u32 <= ELEMENT_TYPE_LAST_ATTRIB
                {
                    instance_counts.write_at(
                        dst.element_id() as usize,
                        max32(
                            instance_counts.at(dst.element_id() as usize).copied(),
                            instance_counts.at(src.element_id() as usize).copied(),
                        ),
                    );
                    if src.type_() == ElementType::Mesh {
                        let pre_mesh: &View<PreMesh> = pre_meshes.at(src.typed_id() as usize);
                        if pre_mesh.has_skin_deformer() {
                            pre_nodes
                                .at(dst.typed_id() as usize)
                                .set_has_skin_deformer(true);
                        }
                    }
                } else if src.type_() == ElementType::SkinDeformer {
                    pre_nodes
                        .at(dst.typed_id() as usize)
                        .set_has_skin_deformer(true);
                }
            }
        } else if tmp.src_prop_view().length() == 0 && tmp.dst_prop_view().length() != 0 {
            if dst.type_() == ElementType::Node {
                if src.type_() == ElementType::AnimValue {
                    if tmp.dst_prop().data == sp::Lcl_Scaling.as_ptr() {
                        let pre_node: &View<PreNode> = pre_nodes.at(dst.typed_id() as usize);
                        if pre_node.has_constant_scale() {
                            let pre_value: &View<PreAnimValue> =
                                pre_anim_values.at(src.typed_id() as usize);
                            if !pre_value.has_constant_value() {
                                pre_node.set_has_constant_scale(false);
                            } else {
                                // C: `error += (ufbx_real)ufbx_fabs(a - b)` — real
                                // subtraction, double `fabs`, narrowed back to
                                // real before accumulating.
                                let mut error: Real = 0.0;
                                error += math::fabs(as_f64!(
                                    pre_value.constant_value().x - pre_node.constant_scale().x
                                )) as Real;
                                error += math::fabs(as_f64!(
                                    pre_value.constant_value().y - pre_node.constant_scale().y
                                )) as Real;
                                error += math::fabs(as_f64!(
                                    pre_value.constant_value().z - pre_node.constant_scale().z
                                )) as Real;
                                if error >= scale_epsilon {
                                    pre_node.set_has_constant_scale(false);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if uc.opts_view().pivot_handling() == PivotHandling::AdjustToPivot
        || uc.opts_view().pivot_handling() == PivotHandling::AdjustToRotationPivot
    {
        for i in 0..num_nodes {
            let pre_node: &View<PreNode> = pre_nodes.at(i);
            let node: &'a NodeView = elements
                .at(pre_node.element_id() as usize)
                .copied()
                .downcast::<Node>()
                .unwrap()
                .view();

            let rotation_pivot: Vec3 =
                find_vec3(node.props_view(), &sp::RotationPivot, 0.0, 0.0, 0.0);
            let scaling_pivot: Vec3 =
                find_vec3(node.props_view(), &sp::ScalingPivot, 0.0, 0.0, 0.0);
            let scaling_offset: Vec3 =
                find_vec3(node.props_view(), &sp::ScalingOffset, 0.0, 0.0, 0.0);

            let mut should_modify_pivot: bool = false;
            if uc.opts_view().pivot_handling() == PivotHandling::AdjustToPivot {
                should_modify_pivot = !is_vec3_zero(rotation_pivot);
            } else if uc.opts_view().pivot_handling() == PivotHandling::AdjustToRotationPivot {
                should_modify_pivot = pivot_nonzero(rotation_pivot)
                    || pivot_nonzero(scaling_pivot)
                    || pivot_nonzero(scaling_offset);
            }

            if should_modify_pivot {
                let mut skip_geometry_transform: bool = false;
                let mut can_modify_geometry_transform: bool = true;
                if uc.opts_view().pivot_handling() == PivotHandling::AdjustToRotationPivot {
                    if node_attrib_type
                        .at(node.element().typed_id() as usize)
                        .copied()
                        == ElementType::Empty
                    {
                        if !uc.opts_view().pivot_handling_retain_empties() {
                            skip_geometry_transform = true;
                        } else {
                            can_modify_geometry_transform = false;
                        }
                    }
                }

                if uc.opts_view().geometry_transform_handling()
                    == GeometryTransformHandling::ModifyGeometryNoFallback
                {
                    if instance_counts
                        .at(node.element().element_id() as usize)
                        .copied()
                        > 1
                        || modify_not_supported
                            .at(node.element().element_id() as usize)
                            .copied()
                    {
                        can_modify_geometry_transform = false;
                    }
                }
                // Currently, geometry transform messes up skinning
                if pre_node.has_skin_deformer() {
                    can_modify_geometry_transform = false;
                }

                let mut can_modify_pivot: bool = true;
                if uc.opts_view().pivot_handling() == PivotHandling::AdjustToPivot {
                    // C: `err += (ufbx_real)ufbx_fabs(a - b)` — real subtraction,
                    // double `fabs`, narrowed back to real before accumulating.
                    let mut err: Real = 0.0;
                    err += math::fabs(as_f64!(rotation_pivot.x - scaling_pivot.x)) as Real;
                    err += math::fabs(as_f64!(rotation_pivot.y - scaling_pivot.y)) as Real;
                    err += math::fabs(as_f64!(rotation_pivot.z - scaling_pivot.z)) as Real;
                    if err > pivot_epsilon {
                        can_modify_pivot = false;
                    }
                }

                if can_modify_pivot && (can_modify_geometry_transform || skip_geometry_transform) {
                    let mut geometric_translation: Vec3 =
                        find_vec3(node.props_view(), &sp::GeometricTranslation, 0.0, 0.0, 0.0);

                    let mut child_offset: Vec3 = Vec3 {
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                    };
                    let mut new_props: Run<'_, Prop> = Run::empty();
                    let num_props: usize = node.props_view().props_count();
                    let mut new_prop_count: usize = num_props;
                    if uc.opts_view().pivot_handling() == PivotHandling::AdjustToPivot {
                        ufbx_assert!(!skip_geometry_transform); // not supporeted in legacy mode
                        child_offset = neg3(rotation_pivot);
                        geometric_translation = add3(geometric_translation, child_offset);

                        let pushed = uc.result_view().push_zero_run::<Prop>(num_props + 3);
                        ufbxi_check!(uc, pushed.is_some(), "new_props");
                        new_props = pushed.unwrap();
                        new_props
                            .subrun(0, num_props)
                            .copy_from(Run::from_list(node.props_view().props_view()));

                        init_synthetic_vec3_prop(
                            new_props.at(new_prop_count),
                            &sp::RotationPivot,
                            &ZERO_VEC3,
                            PropType::Vector,
                        );
                        new_prop_count += 1;
                        init_synthetic_vec3_prop(
                            new_props.at(new_prop_count),
                            &sp::ScalingPivot,
                            &ZERO_VEC3,
                            PropType::Vector,
                        );
                        new_prop_count += 1;
                        init_synthetic_vec3_prop(
                            new_props.at(new_prop_count),
                            &sp::GeometricTranslation,
                            &geometric_translation,
                            PropType::Vector,
                        );
                        new_prop_count += 1;
                    } else if uc.opts_view().pivot_handling()
                        == PivotHandling::AdjustToRotationPivot
                    {
                        // We can eliminate the post-rotation translation and move it to the geometry/children as follows.
                        // Let Z be the initial value of S in the transform (aka `initial_scale`):
                        //
                        //   (Rp-1+Soff+Sp) + S * (Sp-1)
                        //   S * (Sp-1 + (Rp-1+Soff+Sp)/S)
                        //   S * (Sp-1 + (Rp-1+Soff+Sp)/S - (Rp-1+Soff+Sp)/Z + (Rp-1+Soff+Sp)/Z)
                        //
                        //   (Rp-1 + Soff + Sp) + S * (-(Rp-1 + Soff + Sp)/Z + (Sp-1 + (Rp-1 + Soff + Sp)/Z))
                        //   ^-scaled_offset--^         ^-unscaled_offset--^           ^-unscaled_offset--^
                        //   ^---------------- 0, when S=Z ----------------^   ^------- child_offset ------^
                        //
                        // We need to be careful when doing this in case any component of Z is 0. Fortunately,
                        // the above holds for all `Z != 0`, it will just result in non-zero translation in the parent.
                        let initial_scale: Vec3 =
                            find_vec3(node.props_view(), &sp::Lcl_Scaling, 1.0, 1.0, 1.0);
                        let scaled_offset: Vec3 =
                            sub3(add3(scaling_offset, scaling_pivot), rotation_pivot);
                        // C: `ufbx_vec3 unscaled_offset;` — all three components
                        // assigned below before any read (no upstream
                        // `ufbxi_uninit` marker).
                        let mut unscaled_offset: Vec3 = Vec3 {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                        };
                        unscaled_offset.x = pivot_div(scaled_offset.x, initial_scale.x);
                        unscaled_offset.y = pivot_div(scaled_offset.y, initial_scale.y);
                        unscaled_offset.z = pivot_div(scaled_offset.z, initial_scale.z);

                        // Convert `scaled_offset + S*unscaled_offset` to FBX scaling pivot and offset.
                        let new_scaling_pivot: Vec3 = unscaled_offset;
                        let new_scaling_offset: Vec3 = sub3(scaled_offset, new_scaling_pivot);
                        child_offset = sub3(unscaled_offset, scaling_pivot);

                        let pushed = uc.result_view().push_zero_run::<Prop>(num_props + 4);
                        ufbxi_check!(uc, pushed.is_some(), "new_props");
                        new_props = pushed.unwrap();
                        new_props
                            .subrun(0, num_props)
                            .copy_from(Run::from_list(node.props_view().props_view()));

                        init_synthetic_vec3_prop(
                            new_props.at(new_prop_count),
                            &sp::RotationPivot,
                            &ZERO_VEC3,
                            PropType::Vector,
                        );
                        new_prop_count += 1;
                        init_synthetic_vec3_prop(
                            new_props.at(new_prop_count),
                            &sp::ScalingPivot,
                            &new_scaling_pivot,
                            PropType::Vector,
                        );
                        new_prop_count += 1;
                        init_synthetic_vec3_prop(
                            new_props.at(new_prop_count),
                            &sp::ScalingOffset,
                            &new_scaling_offset,
                            PropType::Vector,
                        );
                        new_prop_count += 1;
                        if !skip_geometry_transform {
                            geometric_translation = add3(geometric_translation, child_offset);
                            init_synthetic_vec3_prop(
                                new_props.at(new_prop_count),
                                &sp::GeometricTranslation,
                                &geometric_translation,
                                PropType::Vector,
                            );
                            new_prop_count += 1;
                        }
                    }

                    node.props_view()
                        .props_view()
                        .set_run(new_props.subrun(0, new_prop_count));
                    sort_properties(uc, Run::from_list(node.props_view().props_view()))?;
                    deduplicate_properties(node.props_view().props_view());

                    node.set_adjust_pre_translation(add3(
                        node.adjust_pre_translation(),
                        rotation_pivot,
                    ));
                    node.set_has_adjust_transform(true);
                    let mut ix: u32 = pre_node.first_child();
                    while ix != !0u32 {
                        let pre_child: &View<PreNode> = pre_nodes.at(ix as usize);
                        let child: &NodeView = elements
                            .at(pre_child.element_id() as usize)
                            .copied()
                            .downcast::<Node>()
                            .unwrap()
                            .view();

                        child.set_adjust_pre_translation(add3(
                            child.adjust_pre_translation(),
                            child_offset,
                        ));
                        child.set_has_adjust_transform(true);

                        ix = pre_child.next_child();
                    }
                }
            }
        }
    }

    for i in 0..num_elements as usize {
        let element_view: &'a ElementView = elements.at(i).copied().view();
        let fbx_id: u64 = fbx_ids.at(i).copied();

        if element_view.type_() == ElementType::Node {
            // The widening view over the arena pointer carries provenance
            // spanning the whole node; `element_view` only covers the
            // `Element` header and so serves solely as the `type_()` reader.
            let node: &NodeView = elements.at(i).copied().downcast::<Node>().unwrap().view();
            let mut requires_helper_node: bool = false;
            if uc.opts_view().geometry_transform_handling()
                == GeometryTransformHandling::HelperNodes
            {
                requires_helper_node = true;
            } else if uc.opts_view().geometry_transform_handling()
                == GeometryTransformHandling::ModifyGeometry
            {
                // Setup a geometry transform helper for nodes that have instanced attributes
                requires_helper_node =
                    instance_counts.at(i).copied() > 1 || modify_not_supported.at(i).copied();
            }
            if requires_helper_node {
                setup_geometry_transform_helper(uc, node, fbx_id)?;
            }
        }
    }

    for i in 0..num_elements as usize {
        let element_view: &'a ElementView = elements.at(i).copied().view();
        let fbx_id: u64 = fbx_ids.at(i).copied();

        if element_view.type_() == ElementType::Node {
            // The widening cast to `*mut Node` uses the arena pointer, whose
            // provenance spans the whole node; `element_view` only covers the
            // `Element` header and so serves solely as the `type_()` reader.
            let node: &NodeView = elements.at(i).copied().downcast::<Node>().unwrap().view();
            if has_unscaled_children
                .at(node.element().typed_id() as usize)
                .copied()
                && node.scale_helper().is_none()
            {
                let pre_node: &View<PreNode> = pre_nodes.at(node.element().typed_id() as usize);
                let r#ref: Real =
                    if uc.opts_view().inherit_mode_handling() == InheritModeHandling::Compensate {
                        pre_node.constant_scale().x
                    } else {
                        1.0
                    };
                let scale: Vec3 = pre_node.constant_scale();
                // C: `(ufbx_real)ufbx_fabs(scale.x - ref)` — real subtraction,
                // double `fabs`, narrowed back to real.
                let dx: Real = math::fabs((scale.x - r#ref) as f64) as Real;
                let dy: Real = math::fabs((scale.y - r#ref) as f64) as Real;
                let dz: Real = math::fabs((scale.z - r#ref) as f64) as Real;
                if (dx + dy + dz >= scale_epsilon
                    || !pre_node.has_constant_scale()
                    || math::fabs(as_f64!(scale.x)) as Real <= compensate_epsilon)
                    && uc.opts_view().inherit_mode_handling()
                        != InheritModeHandling::CompensateNoFallback
                {
                    setup_scale_helper(uc, node, fbx_id)?;

                    // If we added a geometry transform helper that may scale further helpers
                    // recursively for all child nodes using `UFBX_INHERIT_MODE_COMPONENTWISE_SCALE`
                    // This is guaranteed to terminate as `ufbxi_pre_node` may only have one parent,
                    // meaning any cycles must contain `node` itself.
                    let mut ix: u32 = pre_node.first_child();
                    while ix != !0u32 && ix != node.element().typed_id() {
                        let mut pre_child: &View<PreNode> = pre_nodes.at(ix as usize);
                        let child: &NodeView = elements
                            .at(pre_child.element_id() as usize)
                            .copied()
                            .downcast::<Node>()
                            .unwrap()
                            .view();

                        if pre_child.parent() != node.element().typed_id()
                            || child.original_inherit_mode() == InheritMode::ComponentwiseScale
                        {
                            if !pre_child.has_recursive_scale_helper()
                                && child.original_inherit_mode() != InheritMode::Normal
                            {
                                pre_child.set_has_recursive_scale_helper(true);

                                let child_fbx_id: u64 =
                                    fbx_ids.at(pre_child.element_id() as usize).copied();
                                setup_scale_helper(uc, child, child_fbx_id)?;
                                child.set_is_scale_compensate_parent(false);

                                // Traverse to children if any
                                if pre_child.first_child() != !0u32 {
                                    ix = pre_child.first_child();
                                    continue;
                                }
                            }
                        }

                        // Move to next child, popping parents until we find one
                        while pre_child.next_child() == !0u32 {
                            ix = pre_child.parent();
                            if ix == node.element().typed_id() {
                                break;
                            }
                            pre_child = pre_nodes.at(ix as usize);
                        }
                        if ix != node.element().typed_id() {
                            ix = pre_child.next_child();
                        }
                    }
                } else if uc.opts_view().inherit_mode_handling() == InheritModeHandling::Compensate
                    || uc.opts_view().inherit_mode_handling()
                        == InheritModeHandling::CompensateNoFallback
                {
                    // C: `(ufbx_real)ufbx_fabs(scale.x - 1.0f)` — real
                    // subtraction, double `fabs`, narrowed back to real.
                    if math::fabs(as_f64!(scale.x - 1.0)) as Real >= scale_epsilon {
                        node.set_is_scale_compensate_parent(true);
                    }
                }
            }
        }
    }

    Ok(())
}

// `// -- Scene pre-processing` section complete (ufbx.c:18145-18622).

// -- Scene processing (ufbx.c:18624-...)

// ufbx.c:18626-18633 `ufbxi_find_element_by_fbx_id`
#[inline(never)]
pub(crate) fn find_element_by_fbx_id(uc: &Context, fbx_id: u64) -> Option<Ref<Element>> {
    if let Some(entry) = find_fbx_id(uc, fbx_id) {
        // C: `return uc->scene.elements.data[entry->element_id];`
        return Some(
            uc.scene_view()
                .elements_view()
                .ref_at(entry.get().element_id as usize),
        );
    }
    None
}

// ufbx.c:18635-18641 `ufbxi_cmp_name_element_less`
// Comparator over views: the sort adapter mints them (PORTING.md "Sorting").
#[inline(always)]
pub(crate) fn cmp_name_element_less<M: crate::native::view::Mode>(
    a: &View<NameElement, M>,
    b: &View<NameElement, M>,
) -> bool {
    if a._internal_key() != b._internal_key() {
        return a._internal_key() < b._internal_key();
    }
    // C: `strcmp(a->name.data, b->name.data)` over interned (NUL-terminated)
    // names — `c_strcmp` stops at the first NUL like `strcmp`.
    let cmp: i32 = c_strcmp(a.name_view().bytes(), b.name_view().bytes());
    if cmp != 0 {
        return cmp < 0;
    }
    (a.type_() as u32) < (b.type_() as u32)
}

// ufbx.c:18643-18649 `ufbxi_cmp_name_element_less_ref`
// `name: &[u8]` carries C's `ufbx_string` query key (see `find_prop_len`).
#[inline(always)]
pub(crate) fn cmp_name_element_less_ref<M: crate::native::view::Mode>(
    a: &crate::native::view::View<NameElement, M>,
    name: &[u8],
    type_: ElementType,
    key: u32,
) -> bool {
    if a._internal_key() != key {
        return a._internal_key() < key;
    }
    let cmp: i32 = str_cmp(a.name_view().bytes(), name);
    if cmp != 0 {
        return cmp < 0;
    }
    (a.type_() as u32) < type_ as u32
}

// ufbx.c:18651-18655 `ufbxi_cmp_prop_less_ref`
// `name: &[u8]` carries C's `ufbx_string` query key (see `find_prop_len`).
#[inline(always)]
pub(crate) fn cmp_prop_less_ref<M: crate::native::view::Mode>(
    a: &crate::native::view::View<Prop, M>,
    name: &[u8],
    key: u32,
) -> bool {
    if a._internal_key() != key {
        return a._internal_key() < key;
    }
    str_less(a.name_view().bytes(), name)
}

// ufbx.c:18657-18661 `ufbxi_cmp_prop_less_concat`
#[inline(always)]
pub(crate) fn cmp_prop_less_concat<M: crate::native::view::Mode>(
    a: &crate::native::view::View<Prop, M>,
    parts: ConcatParts<'_>,
    key: u32,
) -> bool {
    if a._internal_key() != key {
        return a._internal_key() < key;
    }
    concat_str_cmp(a.name_view().bytes(), parts) < 0
}

// ufbx.c:18663-18669 `ufbxi_sort_name_elements`
#[inline(never)]
pub(crate) fn sort_name_elements(
    uc: &Context,
    name_elems: Run<'_, NameElement>,
) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(name_elems.len().wrapping_mul(size_of::<NameElement>())),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbx_name_element)))"
    );
    macro_stable_sort_run(32, name_elems, uc.tmp_arr_run(), cmp_name_element_less);
    Ok(())
}

// ufbx.c:18671-18689 `ufbxi_cmp_node_less`
// Comparator over views: the sort adapter mints them (PORTING.md "Sorting").
// `parent` links resolve through `Ref`'s safe deref: a non-null parent is a
// live scene node for the whole sort.
#[inline(never)]
pub(crate) fn cmp_node_less<M: crate::native::view::Mode>(
    a: &View<Node, M>,
    b: &View<Node, M>,
) -> bool {
    if a.node_depth() != b.node_depth() {
        return a.node_depth() < b.node_depth();
    }
    match (a.parent(), b.parent()) {
        (Some(a_parent), Some(b_parent)) => {
            let a_pid: u32 = a_parent.element.element_id;
            let b_pid: u32 = b_parent.element.element_id;
            if a_pid != b_pid {
                return a_pid < b_pid;
            }
        }
        (a_parent, b_parent) => {
            ufbx_assert!(a_parent.is_none() && b_parent.is_none());
        }
    }
    if a.is_geometry_transform_helper() != b.is_geometry_transform_helper() {
        // Sort geometry transform helpers always before rest of the children.
        return a.is_geometry_transform_helper() as u32 > b.is_geometry_transform_helper() as u32;
    }
    if a.is_scale_helper() != b.is_scale_helper() {
        // Sort scale helpers after geometry transform helpers.
        return a.is_scale_helper() as u32 > b.is_scale_helper() as u32;
    }
    a.element().element_id() < b.element().element_id()
}

// ufbx.c:18691-18697 `ufbxi_sort_node_ptrs`
#[inline(never)]
pub(crate) fn sort_node_ptrs(uc: &Context, nodes: Run<'_, Ref<Node>>) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(nodes.len().wrapping_mul(size_of::<*mut Node>())),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbx_node*)))"
    );
    // SAFETY: `nodes` carries non-null references to live nodes and `tmp_arr` was
    // just grown to `nodes.len() * size_of::<*mut Node>()` bytes, so the two
    // disjoint runs `macro_stable_sort` needs are in place. `Ref<Node>` is
    // transparent over the stored node pointer; the sort only copies those
    // pointer values, and the comparator receives pointees from the two runs.
    unsafe {
        macro_stable_sort_ptr_views::<Node>(
            32,
            nodes.as_mut_ptr().cast::<*mut Node>(),
            uc.tmp_arr() as *mut *mut Node,
            nodes.len(),
            cmp_node_less,
        )
    };
    Ok(())
}

// ufbx.c:18699-18704 `ufbxi_cmp_tmp_material_texture_less`
// C declares this `int`-returning, but every `return` is a boolean expression
// and the only caller is a sort comparator.
// Comparator over views: the sort adapter mints them (PORTING.md "Sorting").
// Both `prop_name`s are interned string-pool spans, which is what `str_less`
// compares.
#[inline(never)]
#[must_use]
pub(crate) fn cmp_tmp_material_texture_less<M: Mode>(
    a: &View<TmpMaterialTexture, M>,
    b: &View<TmpMaterialTexture, M>,
) -> bool {
    if a.material_id() != b.material_id() {
        return a.material_id() < b.material_id();
    }
    if a.texture_id() != b.texture_id() {
        return a.texture_id() < b.texture_id();
    }
    str_less(a.prop_name_view().bytes(), b.prop_name_view().bytes())
}

// ufbx.c:18706-18712 `ufbxi_sort_tmp_material_textures`
#[inline(never)]
pub(crate) fn sort_tmp_material_textures(
    uc: &Context,
    mat_texs: Run<'_, TmpMaterialTexture>,
) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(mat_texs
                    .len()
                    .wrapping_mul(size_of::<TmpMaterialTexture>())),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbxi_tmp_material_texture)))"
    );
    macro_stable_sort_run(
        32,
        mat_texs,
        uc.tmp_arr_run(),
        cmp_tmp_material_texture_less,
    );
    Ok(())
}

// We need to be able to assume no padding!
// ufbx.c:18715 `ufbx_static_assert(connection_size, sizeof(ufbx_connection) == sizeof(ufbx_element*)*2 + sizeof(ufbx_string)*2);`
const _: () =
    assert!(size_of::<Connection>() == size_of::<*mut Element>() * 2 + size_of::<String>() * 2);

// ufbx.c:18717-18725 `ufbxi_cmp_connection_less`
// Comparator over views: the sort adapter mints them (PORTING.md "Sorting").
#[inline(always)]
pub(crate) fn cmp_connection_less<M: Mode>(
    a: &View<Connection, M>,
    b: &View<Connection, M>,
    index: usize,
) -> bool {
    ufbx_assert!(index < 2);
    // C-parity: `(&a->src)[index]` / `(&a->src_prop)[index]` index across the
    // two adjacent element pointers and the two adjacent strings of
    // `ufbx_connection`, which the static assert above pins as unpadded; both
    // projections are derived from the whole connection, keeping its provenance
    // (PORTING.md "Raw pointers from places").
    let a_src: *const Ref<Element> = a.src_ptr();
    let b_src: *const Ref<Element> = b.src_ptr();
    // SAFETY: `index` is 0 or 1 (asserted above), so the offset stays inside the
    // viewed connection, where a live, initialized `Ref<Element>` sits.
    let a_elem: *mut Element = unsafe { ptr::read(a_src.add(index)) }.ptr();
    // SAFETY: as above, for `b`.
    let b_elem: *mut Element = unsafe { ptr::read(b_src.add(index)) }.ptr();
    if a_elem != b_elem {
        return a_elem < b_elem;
    }
    let a_prop: *const String = a.src_prop_ptr();
    let b_prop: *const String = b.src_prop_ptr();
    // SAFETY: `index` is 0 or 1 (asserted above), so both offsets stay inside the
    // two adjacent `src_prop`/`dst_prop` strings of their connection; each is
    // an interned string-pool span, hence NUL-terminated for `strcmp`.
    let mut cmp: i32 = unsafe { strcmp((*a_prop.add(index)).data, (*b_prop.add(index)).data) };
    if cmp != 0 {
        return cmp < 0;
    }
    // SAFETY: as above, with `index ^ 1` naming the other of the two strings.
    cmp = unsafe { strcmp((*a_prop.add(index ^ 1)).data, (*b_prop.add(index ^ 1)).data) };
    cmp < 0
}

// ufbx.c:18727-18732 `ufbxi_sort_connections`
#[inline(never)]
pub(crate) fn sort_connections(
    uc: &Context,
    connections: Run<'_, Connection>,
    index: usize,
) -> Result<(), Fail> {
    ufbx_assert!(index < 2);
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(connections
                    .len()
                    .wrapping_mul(size_of::<Connection>())),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbx_connection)))"
    );
    macro_stable_sort_run(32, connections, uc.tmp_arr_run(), |a, b| {
        cmp_connection_less(a, b, index)
    });
    Ok(())
}

// ufbx.c:18734-18742 `ufbxi_find_attribute_fbx_id`
pub(crate) fn find_attribute_fbx_id(uc: &Context, node_fbx_id: u64) -> u64 {
    let hash: u32 = hash64(node_fbx_id);
    if let Some(entry) = uc.fbx_attr_map().find(hash, &node_fbx_id) {
        return entry.get().attr_fbx_id;
    }
    node_fbx_id
}

// ufbx.c:18744-18859 `ufbxi_resolve_connections`
#[inline(never)]
pub(crate) fn resolve_connections(uc: &Context) -> Result<(), Fail> {
    let num_connections: usize = uc.tmp_connections_view().num_items();
    // Pops the `num_connections` recorded connections from uc's
    // `tmp_connections` buffer into uc's tmp buffer.
    let tmp_connections = uc
        .tmp_view()
        .push_pop_run::<TmpConnection>(uc.tmp_connections_view(), num_connections);
    buf_free(uc.tmp_connections_view());
    ufbxi_check!(uc, tmp_connections.is_some(), "tmp_connections");
    let tmp_connections = tmp_connections.unwrap();

    // NOTE: We truncate this array in case not all connections are resolved

    // C appends to `uc->scene.connections_src` in place; the list is published
    // below, once its count is known.
    let connections_src = uc.result_view().push_run::<Connection>(num_connections);
    ufbxi_check!(
        uc,
        connections_src.is_some(),
        "uc->scene.connections_src.data"
    );
    let connections_src = connections_src.unwrap();
    let mut num_connections_src: usize = 0;

    // HACK: Translate property connections from node to attribute if the property name is not included
    // in the known node properties and is not a property of the node.
    if uc.version() > 0 && uc.version() < 7000 {
        // C: `ufbxi_for(ufbxi_tmp_connection, tmp_conn, tmp_connections, num_connections)`
        for tmp_conn in tmp_connections.iter() {
            if tmp_conn.src_prop_view().length() > 0
                && !is_node_property_name(uc, tmp_conn.src_prop().data)
            {
                let src: Option<Ref<Element>> = find_element_by_fbx_id(uc, tmp_conn.src());
                if src.is_none_or(|src| {
                    find_prop_len(
                        src.view::<Mut>().props_view(),
                        tmp_conn.src_prop_view().bytes(),
                    )
                    .is_none()
                }) {
                    tmp_conn.set_src(find_attribute_fbx_id(uc, tmp_conn.src()));
                }
            }
            if tmp_conn.dst_prop_view().length() > 0
                && !is_node_property_name(uc, tmp_conn.dst_prop().data)
            {
                let dst: Option<Ref<Element>> = find_element_by_fbx_id(uc, tmp_conn.dst());
                if dst.is_none_or(|dst| {
                    find_prop_len(
                        dst.view::<Mut>().props_view(),
                        tmp_conn.dst_prop_view().bytes(),
                    )
                    .is_none()
                }) {
                    tmp_conn.set_dst(find_attribute_fbx_id(uc, tmp_conn.dst()));
                }
            }
        }
    }

    // C: `ufbxi_for(ufbxi_tmp_connection, tmp_conn, tmp_connections, num_connections)`
    // — indexed here because the body `continue`s (the C `for` advances the
    // iterator in its increment clause).
    for conn_ix in 0..num_connections {
        let tmp_conn: &View<TmpConnection> = tmp_connections.at(conn_ix);
        let src: Option<Ref<Element>> = find_element_by_fbx_id(uc, tmp_conn.src());
        let dst: Option<Ref<Element>> = find_element_by_fbx_id(uc, tmp_conn.dst());
        let (Some(mut src), Some(mut dst)) = (src, dst) else {
            continue;
        };

        if !uc.opts_view().disable_quirks() {
            // Some exporters connect arbitrary non-nodes to root breaking further code, ignore those connections here!
            if dst.type_() == ElementType::Node
                && src.type_() != ElementType::Node
                && dst.downcast::<Node>().unwrap().view::<Mut>().is_root()
            {
                ufbxi_check!(
                        uc,
                        ufbxi_warnf_tag!(
                            uc,
                            WarningType::BadElementConnectedToRoot,
                            src.view::<Mut>().element_id(),
                            "Non-node element connected to root"
                        )
                        .is_ok(),
                        "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_BAD_ELEMENT_CONNECTED_TO_ROOT, (src->element_id), \"Non-node element connected to root\")"
                    );
                continue;
            }
        }

        // Remap connections to geometry transform helpers if necessary, see `ufbxi_setup_geometry_transform_helper()` for how these are setup.
        if uc.has_geometry_transform_nodes() {
            if dst.type_() == ElementType::Node
                && src.type_() as u32 >= ELEMENT_TYPE_FIRST_ATTRIB
                && src.type_() as u32 <= ELEMENT_TYPE_LAST_ATTRIB
            {
                let node: &NodeView = dst.downcast::<Node>().unwrap().view();
                if node.has_geometry_transform() {
                    let extra: Option<&View<NodeExtra>> = element_extra(uc, node);
                    ufbx_assert!(extra.is_some());
                    dst = uc
                        .scene_view()
                        .elements_view()
                        .ref_at(extra.unwrap().geometry_helper_id() as usize);
                    ufbx_assert!(
                        dst.type_() == ElementType::Node
                            && dst
                                .downcast::<Node>()
                                .unwrap()
                                .view::<Mut>()
                                .is_geometry_transform_helper()
                    );
                }
            }
        }

        // Remap connections to scale helpers if necessary, see `ufbxi_setup_scale_helper()` for how these are setup.
        if uc.has_scale_helper_nodes() {
            if dst.type_() == ElementType::Node {
                let dst_node: &NodeView = dst.downcast::<Node>().unwrap().view();
                let scale_helper: Option<Ref<Node>> = dst_node.scale_helper();
                if let Some(scale_helper) = scale_helper {
                    if src.type_() == ElementType::Node {
                        let src_node: &NodeView = src.downcast::<Node>().unwrap().view();
                        if !src_node.is_scale_helper()
                            && src_node.original_inherit_mode() == InheritMode::Normal
                        {
                            dst = scale_helper.upcast();
                        }
                    } else if src.type_() == ElementType::AnimValue {
                        if tmp_conn.dst_prop().data == sp::Lcl_Scaling.as_ptr() {
                            dst = scale_helper.upcast();
                        }
                    } else {
                        dst = scale_helper.upcast();
                    }
                }
            } else if src.type_() == ElementType::Node {
                let src_node: &NodeView = src.downcast::<Node>().unwrap().view();
                let scale_helper: Option<Ref<Node>> = src_node.scale_helper();
                if let Some(scale_helper) = scale_helper {
                    if dst.type_() == ElementType::SkinCluster {
                        src = scale_helper.upcast();
                    }
                }
            }
        }

        // Translate deformers to point to the geometry in 6100, we don't need to worry about
        // blend shapes here as they're always connected synthetically in older files.
        if uc.version() > 0 && uc.version() < 7000 && dst.type_() == ElementType::Node {
            if src.type_() == ElementType::SkinDeformer || src.type_() == ElementType::CacheDeformer
            {
                let dst_id: u64 = find_attribute_fbx_id(uc, tmp_conn.dst());
                let dst_elem: Option<Ref<Element>> = find_element_by_fbx_id(uc, dst_id);
                if let Some(dst_elem) = dst_elem {
                    dst = dst_elem;
                }
            }
        }

        connections_src.write_at(
            num_connections_src,
            Connection {
                src,
                dst,
                src_prop: tmp_conn.src_prop(),
                dst_prop: tmp_conn.dst_prop(),
            },
        );
        num_connections_src += 1;
    }

    let scene = uc.scene_view();
    scene
        .connections_src_view()
        .set_run(connections_src.subrun(0, num_connections_src));
    let connections_dst = uc
        .result_view()
        .push_copy_run(Run::from_list(scene.connections_src_view()));
    ufbxi_check!(
        uc,
        connections_dst.is_some(),
        "uc->scene.connections_dst.data"
    );
    scene
        .connections_dst_view()
        .set_run(connections_dst.unwrap());

    sort_connections(
        uc,
        Run::from_list(uc.scene_view().connections_src_view()),
        0,
    )?;
    sort_connections(
        uc,
        Run::from_list(uc.scene_view().connections_dst_view()),
        1,
    )?;

    // We don't need the temporary connections at this point anymore
    buf_free(uc.tmp_connections_view());

    Ok(())
}

// ufbx.c:18861-18991 `ufbxi_add_connections_to_elements`
#[inline(never)]
pub(crate) fn add_connections_to_elements(uc: &Context) -> Result<(), Fail> {
    let connections_src: &ListView<Connection> = uc.scene_view().connections_src_view();
    let mut conn_src: usize = 0;
    let conn_src_end: usize = connections_src.count();
    let connections_dst: &ListView<Connection> = uc.scene_view().connections_dst_view();
    let mut conn_dst: usize = 0;
    let conn_dst_end: usize = connections_dst.count();

    // C: `ufbxi_for_ptr(ufbx_element, p_elem, uc->scene.elements.data, uc->scene.elements.count)`
    for elem in uc.scene_view().elements_view().iter() {
        let id: u32 = elem.element_id();

        while conn_src < conn_src_end
            && connections_src
                .at(conn_src)
                .src()
                .view::<Mut>()
                .element_id()
                < id
        {
            conn_src += 1;
        }
        while conn_dst < conn_dst_end
            && connections_dst
                .at(conn_dst)
                .dst()
                .view::<Mut>()
                .element_id()
                < id
        {
            conn_dst += 1;
        }
        let mut src_end: usize = conn_src;
        let mut dst_end: usize = conn_dst;

        while src_end < conn_src_end
            && connections_src.at(src_end).src().view::<Mut>().element_id() == id
        {
            src_end += 1;
        }
        while dst_end < conn_dst_end
            && connections_dst.at(dst_end).dst().view::<Mut>().element_id() == id
        {
            dst_end += 1;
        }

        elem.connections_src_view()
            .set_sub_list(connections_src, conn_src, src_end - conn_src);
        elem.connections_dst_view()
            .set_sub_list(connections_dst, conn_dst, dst_end - conn_dst);

        // Setup animated properties
        // TODO: It seems we're invalidating a lot of properties here actually, maybe they
        // should be initially pushed to `tmp` instead of result if this happens so much..
        {
            let props: Run<'_, Prop> = Run::from_list(elem.props_view().props_view());
            let mut prop: usize = 0;
            let prop_end: usize = props.len();
            let mut copy_start: usize = prop;
            let mut needs_copy: bool = false;
            let mut num_animated: usize = 0;
            let mut num_synthetic: usize = 0;

            loop {
                // Scan to the next animation connection
                while conn_dst < dst_end {
                    if connections_dst.at(conn_dst).dst_prop_view().length() == 0 {
                        conn_dst += 1;
                        continue;
                    }
                    if connections_dst.at(conn_dst).src_prop_view().length() > 0 {
                        break;
                    }
                    if connections_dst.at(conn_dst).src().type_() == ElementType::AnimValue {
                        break;
                    }
                    conn_dst += 1;
                }

                let mut name: String = EMPTY_STRING.0;
                if conn_dst < dst_end {
                    name = connections_dst.at(conn_dst).dst_prop();
                }
                let name_view: &View<String, Const> = View::<String, Const>::from_ref(&name);
                if name.length == 0 {
                    break;
                }

                // NOTE: "Animated" properties also include connected ones as we need
                // to resolve them during evaluation
                num_animated = num_animated.wrapping_add(1);

                let mut anim_value: Option<Ref<AnimValue>> = None;
                let mut flags: u32 = 0;
                while conn_dst < dst_end
                    && connections_dst.at(conn_dst).dst_prop_view().data() == name.data
                {
                    if connections_dst.at(conn_dst).src_prop_view().length() > 0 {
                        flags |= PropFlags::CONNECTED.raw();
                    } else if connections_dst.at(conn_dst).src().type_() == ElementType::AnimValue {
                        anim_value = connections_dst.at(conn_dst).src().downcast::<AnimValue>();
                        flags |= PropFlags::ANIMATED.raw();
                    }
                    conn_dst += 1;
                }

                let key: u32 = get_name_key(name_view.bytes());
                while prop != prop_end && name_key_less(props.at(prop), name_view.bytes(), key) {
                    prop += 1;
                }

                if prop != prop_end && props.at(prop).name_view().data() == name.data {
                    let prop: &PropView = props.at(prop);
                    prop.set_flags(PropFlags::from_raw(prop.flags().raw() | flags));
                } else {
                    // Animated property that is not in the element property list
                    // Copy the preceding properties to the stack, then push a
                    // synthetic property for the animated property.
                    ufbxi_check!(
                            uc,
                            uc.tmp_stack_view().push_copy_run(props.subrun(copy_start, prop - copy_start)).is_some(),
                            "((ufbx_prop*)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbx_prop), (((size_t)(prop - copy_start))), (copy_start)))"
                        );
                    copy_start = prop;
                    needs_copy = true;

                    // Let's hope we can find the property in the defaults at least
                    // C: `ufbx_prop anim_def_prop;` — only read after the
                    // `memset` below (no upstream `ufbxi_uninit` marker).
                    let mut anim_def_prop: Prop = zeroed();
                    let mut def_prop: Option<&PropView> = None;
                    if let Some(defaults) = elem.props_view().defaults() {
                        def_prop = find_prop_with_key(
                            defaults.view(),
                            // `find_prop_with_key` matches on the interned
                            // run's ADDRESS, so the borrow must be over
                            // `name`'s own bytes.
                            name_view.bytes(),
                            key,
                        );
                    } else if let Some(anim_value) = anim_value {
                        let anim_def: &PropView = PropView::from_mut(&mut anim_def_prop);
                        anim_def.set_zero();
                        // Hack a couple of common types
                        let mut type_: PropType = PropType::Unknown;
                        if name.data == sp::Lcl_Translation.as_ptr() {
                            type_ = PropType::Translation;
                        } else if name.data == sp::Lcl_Rotation.as_ptr() {
                            type_ = PropType::Rotation;
                        } else if name.data == sp::Lcl_Scaling.as_ptr() {
                            type_ = PropType::Scaling;
                            // C-parity: `value_vec3` is the `ufbx_prop` value union's
                            // 3-real view; the generated struct keeps only `value_vec4`.
                            anim_def.value_vec4_view().xyz_view().set_vec3(ONE_VEC3);
                        }
                        // Property values are only defined in anim_props on legacy files
                        if uc.version() < 6000 {
                            anim_def
                                .value_vec4_view()
                                .xyz_view()
                                .set_vec3(anim_value.view::<Mut>().default_value());
                        }
                        anim_def.set_type(type_);
                        def_prop = Some(anim_def);
                    } else {
                        flags |= PropFlags::NO_VALUE.raw();
                    }

                    let new_prop = uc.tmp_stack_view().push_zero_one::<Prop>();
                    ufbxi_check!(uc, new_prop.is_some(), "new_prop");
                    let new_prop: &PropView = new_prop.unwrap();
                    if let Some(def_prop) = def_prop {
                        new_prop.write_value(def_prop.copied());
                    }
                    flags |= new_prop.flags().raw();
                    new_prop.set_flags(PropFlags::from_raw(
                        PropFlags::ANIMATABLE.raw() | PropFlags::SYNTHETIC.raw() | flags,
                    ));
                    new_prop.set_name(name);
                    new_prop.set_internal_key(key);
                    new_prop.set_value_str(EMPTY_STRING.0);
                    new_prop.set_value_blob(EMPTY_BLOB.0);
                    num_synthetic = num_synthetic.wrapping_add(1);
                }
            }

            // Copy the properties if necessary
            if needs_copy {
                let num_new_props: usize = props.len().wrapping_add(num_synthetic);
                ufbxi_check!(
                        uc,
                        uc.tmp_stack_view().push_copy_run(props.subrun(copy_start, prop_end - copy_start)).is_some(),
                        "((ufbx_prop*)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbx_prop), (((size_t)(prop_end - copy_start))), (copy_start)))"
                    );
                ufbxi_check!(
                    uc,
                    elem.props_view().props_view().push_pop(
                        uc.result_view(),
                        uc.tmp_stack_view(),
                        num_new_props
                    ),
                    "elem->props.props.data"
                );
            }
            elem.props_view().set_num_animated(num_animated);
        }

        conn_src = src_end;
        conn_dst = dst_end;
    }

    Ok(())
}

// ufbx.c:18993-19073 `ufbxi_linearize_nodes`
#[inline(never)]
pub(crate) fn linearize_nodes(uc: &Context) -> Result<(), Fail> {
    let num_nodes: usize = uc.tmp_node_ids_view().num_items();
    // Pops the `num_nodes` recorded ids from uc's `tmp_node_ids` buffer into
    // uc's tmp buffer.
    let node_ids = uc
        .tmp_view()
        .push_pop_run::<u32>(uc.tmp_node_ids_view(), num_nodes);
    buf_free(uc.tmp_node_ids_view());
    ufbxi_check!(uc, node_ids.is_some(), "node_ids");
    let node_ids = node_ids.unwrap();

    let node_ptrs = uc.tmp_stack_view().push_run::<Ref<Node>>(num_nodes);
    ufbxi_check!(uc, node_ptrs.is_some(), "node_ptrs");
    let node_ptrs = node_ptrs.unwrap();

    // Fetch the node pointers
    for i in 0..num_nodes {
        let elem: Ref<Element> = uc
            .scene_view()
            .elements_view()
            .ref_at(node_ids.at(i).copied() as usize);
        ufbx_assert!(elem.type_() == ElementType::Node);
        node_ptrs.write_at(i, elem.downcast::<Node>().unwrap());
    }

    // C reads `node_ptrs[0]` unconditionally; there is always at least the root
    // node in `tmp_node_ids` by the time this runs.
    uc.scene_view().set_root_node(node_ptrs.at(0).copied());

    // Pops the `num_nodes` node offsets recorded in uc's typed element-offset
    // buffer onto uc's tmp stack.
    let node_offsets = uc.tmp_stack_view().push_pop_run::<usize>(
        uc.tmp_typed_element_offsets_at(ElementType::Node as usize),
        num_nodes,
    );
    ufbxi_check!(uc, node_offsets.is_some(), "node_offsets");
    let node_offsets = node_offsets.unwrap();

    // Hook up the parent nodes, we'll assume that there's no cycles at this point
    // C: `ufbxi_for_ptr(ufbx_node, p_node, node_ptrs, num_nodes)`
    for node_ref in node_ptrs.iter() {
        let node_ref: Ref<Node> = node_ref.copied();
        let node: &NodeView = node_ref.view();

        // Pre-6000 files don't have any explicit root connections so they must always
        // be connected to the root..
        if node.parent().is_none()
            && !(uc.opts_view().allow_nodes_out_of_root() && uc.version() >= 6000)
        {
            if node_ref.ptr() != uc.scene_view().root_node().ptr() {
                node.set_parent(Some(uc.scene_view().root_node()));
            }
        }

        // C: `ufbxi_for_list(ufbx_connection, conn, node->element.connections_dst)`
        for conn in Run::from_list(node.element().connections_dst_view()).iter() {
            if conn.src_prop_view().length() > 0 || conn.dst_prop_view().length() > 0 {
                continue;
            }
            let Some(child) = conn.src().downcast::<Node>() else {
                continue;
            };
            child.view::<Mut>().set_parent(Some(node_ref));
        }
    }

    // Count the parent depths and child amounts
    for node_ref in node_ptrs.iter() {
        let node_ref: Ref<Node> = node_ref.copied();
        let node: &NodeView = node_ref.view();
        let mut depth: u32 = 0;

        // C: `for (ufbx_node *p = node->parent; p; p = p->parent)`
        let mut p: Option<&View<Node>> = node.parent().map(Ref::view);
        while let Some(p_view) = p {
            depth = depth.wrapping_add(p_view.node_depth().wrapping_add(1));
            if p_view.node_depth() > 0 {
                break;
            }
            ufbxi_check_msg!(
                uc,
                depth as usize <= num_nodes,
                "Cyclic node hierarchy",
                "depth <= num_nodes"
            );
            p = p_view.parent_view();
        }

        if uc.opts_view().node_depth_limit() > 0 {
            ufbxi_check_msg!(
                uc,
                depth <= uc.opts_view().node_depth_limit(),
                "Node depth limit exceeded",
                "depth <= uc->opts.node_depth_limit"
            );
        }
        node.set_node_depth(depth);

        // Second pass to cache the depths to avoid O(n^2)
        let mut p: Option<&View<Node>> = node.parent().map(Ref::view);
        while let Some(p_view) = p {
            depth = depth.wrapping_sub(1);
            if depth <= p_view.node_depth() {
                break;
            }
            p_view.set_node_depth(depth);
            p = p_view.parent_view();
        }
    }

    sort_node_ptrs(uc, node_ptrs)?;

    for i in 0..num_nodes as u32 {
        let p_offset = uc
            .tmp_typed_element_offsets_at(ElementType::Node as usize)
            .push_one::<usize>();
        ufbxi_check!(uc, p_offset.is_some(), "p_offset");
        let node: &NodeView = node_ptrs.at(i as usize).copied().view();

        let original_id: u32 = node.element().typed_id();
        node.element().set_typed_id(i);
        p_offset
            .unwrap()
            .write_value(node_offsets.at(original_id as usize).copied());
    }

    // Pop the temporary arrays
    uc.tmp_stack_view().pop_discard::<usize>(num_nodes);
    uc.tmp_stack_view().pop_discard::<*mut Node>(num_nodes);

    Ok(())
}

/// Connection-property lookup key preserving both byte contents and the
/// interned pointer identity used by C's equality probes.
#[derive(Clone, Copy)]
pub(crate) struct ConnectionPropKey<'a> {
    bytes: &'a [u8],
    data: *const u8,
}

impl<'a> ConnectionPropKey<'a> {
    /// C's nullable `const char *prop`: null selects `ufbxi_empty_char`, while
    /// a present slice keeps its original base address.
    #[inline(always)]
    pub(crate) fn from_option(prop: Option<&'a [u8]>) -> Self {
        match prop {
            Some(bytes) => Self {
                bytes,
                data: bytes.as_ptr(),
            },
            None => Self {
                bytes: &EMPTY_CHAR[..0],
                data: EMPTY_CHAR.as_ptr(),
            },
        }
    }

    /// Key from a stored `ufbx_string`. Reading `data` separately is
    /// load-bearing for zero-length interned names: `bytes()` may use the
    /// canonical empty slice, while C compares the stored pointer itself.
    #[inline(always)]
    pub(crate) fn from_string<M: Mode>(prop: &'a View<String, M>) -> Self {
        Self {
            bytes: prop.bytes(),
            data: prop.data(),
        }
    }

    /// Key from the nullable stored string accepted by `ufbx_get_prop_element`:
    /// a null data pointer selects `ufbxi_empty_char`, while every non-null
    /// pointer — including a distinct zero-length interned name — keeps its
    /// stored identity.
    #[inline(always)]
    pub(crate) fn from_nullable_string<M: Mode>(prop: &'a View<String, M>) -> Self {
        if prop.data().is_null() {
            Self::from_option(None)
        } else {
            Self::from_string(prop)
        }
    }
}

#[inline(always)]
fn find_dst_connection_range<M: Mode>(
    element: &View<Element, M>,
    prop: ConnectionPropKey<'_>,
) -> (usize, usize) {
    let conns = element.connections_dst_view();
    // C pre-initializes `begin = count` because the lower bound does not write
    // on a miss; `unwrap_or` reproduces that.
    let begin: usize = conns
        .lower_bound_eq(
            32,
            |a| c_strcmp(a.dst_prop_view().bytes(), prop.bytes) < 0,
            |a| a.dst_prop().data == prop.data && a.src_prop().length == 0,
        )
        .unwrap_or(conns.count());
    let end: usize = conns.upper_bound_eq(32, begin, |a| {
        a.dst_prop().data == prop.data && a.src_prop().length == 0
    });
    (begin, end)
}

#[inline(always)]
fn find_src_connection_range<M: Mode>(
    element: &View<Element, M>,
    prop: ConnectionPropKey<'_>,
) -> (usize, usize) {
    let conns = element.connections_src_view();
    // C pre-initializes `begin = count` because the lower bound does not write
    // on a miss; `unwrap_or` reproduces that.
    let begin: usize = conns
        .lower_bound_eq(
            32,
            |a| c_strcmp(a.src_prop_view().bytes(), prop.bytes) < 0,
            |a| a.src_prop().data == prop.data && a.dst_prop().length == 0,
        )
        .unwrap_or(conns.count());
    let end: usize = conns.upper_bound_eq(32, begin, |a| {
        a.src_prop().data == prop.data && a.dst_prop().length == 0
    });
    (begin, end)
}

// ufbx.c:19076-19093 `ufbxi_find_dst_connections`
// `prop: Option<&[u8]>` carries C's nullable `const char *prop`: `None` is C's
// `NULL`, `Some` the NUL-terminated interned name minted once by the caller.
#[inline(never)]
#[must_use]
pub(crate) fn find_dst_connections<'a, M: Mode>(
    element: &'a View<Element, M>,
    prop: Option<&[u8]>,
) -> Run<'a, Connection, M> {
    let (begin, end) = find_dst_connection_range(element, ConnectionPropKey::from_option(prop));

    // C: `ufbx_connection_list result = { element->connections_dst.data + begin, end - begin };`
    Run::from_list(element.connections_dst_view()).subrun(begin, end - begin)
}

// ufbx.c:19095-19112 `ufbxi_find_src_connections`
// `prop: Option<&[u8]>` carries C's nullable `const char *prop` (see
// `find_dst_connections`).
#[inline(never)]
#[must_use]
pub(crate) fn find_src_connections<'a, M: Mode>(
    element: &'a View<Element, M>,
    prop: Option<&[u8]>,
) -> Run<'a, Connection, M> {
    let (begin, end) = find_src_connection_range(element, ConnectionPropKey::from_option(prop));

    // C: `ufbx_connection_list result = { element->connections_src.data + begin, end - begin };`
    Run::from_list(element.connections_src_view()).subrun(begin, end - begin)
}

/// Safe specialization of `ufbxi_get_element_node()` for fetches rooted at a
/// typed non-node element. Explicit advancement keeps each call site's C
/// bottom-condition traversal visible after its current scan, early return, or
/// early-break check.
enum ElementNodeWalkState<'a> {
    Root(&'a View<Element>),
    Node(&'a View<Node>),
}

struct ElementNodeWalk<'a> {
    current: Option<ElementNodeWalkState<'a>>,
}

impl<'a> ElementNodeWalkState<'a> {
    #[inline(always)]
    fn element(&self) -> &'a View<Element> {
        match self {
            Self::Root(element) => element,
            Self::Node(node) => node.element(),
        }
    }
}

impl<'a> ElementNodeWalk<'a> {
    #[inline(always)]
    fn from_mesh(mesh: &'a View<Mesh>) -> Self {
        Self {
            current: Some(ElementNodeWalkState::Root(mesh.element())),
        }
    }

    #[inline(always)]
    fn from_stereo_camera(stereo: &'a View<StereoCamera>) -> Self {
        Self {
            current: Some(ElementNodeWalkState::Root(stereo.element())),
        }
    }

    #[inline(always)]
    fn from_nurbs_surface(surface: &'a View<NurbsSurface>) -> Self {
        Self {
            current: Some(ElementNodeWalkState::Root(surface.element())),
        }
    }

    #[inline(always)]
    fn element(&self) -> &'a View<Element> {
        self.current
            .as_ref()
            .expect("live element-node walk")
            .element()
    }

    /// Execute the C loop's bottom-condition traversal and report whether a
    /// next element exists.
    #[inline(always)]
    fn advance(&mut self, search_node: bool) -> bool {
        if !search_node {
            return false;
        }

        let current = self.current.take().expect("live element-node walk");
        // C reads `element->type` at this post-body checkpoint. Finalized
        // typed non-Node roots and Node refs fix which safe state arm follows.
        let _type = current.element().type_();
        self.current = match current {
            ElementNodeWalkState::Root(element) => {
                let instances = element.instances_view();
                if instances.count() > 0 {
                    Some(ElementNodeWalkState::Node(instances.at(0)))
                } else {
                    None
                }
            }
            ElementNodeWalkState::Node(node) => {
                // Stored instance/parent Refs preserve whole-Node provenance;
                if node.is_geometry_transform_helper() {
                    node.parent_view().map(ElementNodeWalkState::Node)
                } else {
                    None
                }
            }
        };
        self.current.is_some()
    }
}

/// Initialized byte flag for each element in one scene-finalization pass.
#[derive(Clone, Copy)]
struct ElementFlags<'a> {
    data: *mut u8,
    count: usize,
    _context: &'a Context,
}

impl<'a> ElementFlags<'a> {
    /// Allocate and publish the zeroed flag run for one finalization pass.
    #[inline(always)]
    fn push_zero(uc: &'a Context, count: usize) -> Result<Self, Fail> {
        uc.set_tmp_element_flag(uc.tmp_view().push_zero::<u8>(count));
        ufbxi_check!(uc, !uc.tmp_element_flag().is_null(), "uc->tmp_element_flag");
        Ok(Self {
            data: uc.tmp_element_flag(),
            count,
            _context: uc,
        })
    }

    #[inline(always)]
    fn get(self, index: usize) -> u8 {
        assert!(index < self.count);
        // SAFETY: the constructor vouches for `count` initialized bytes and the
        // assertion keeps this read in bounds.
        unsafe { self.data.add(index).read() }
    }

    #[inline(always)]
    fn set(self, index: usize, value: u8) {
        assert!(index < self.count);
        // SAFETY: the constructor vouches for `count` writable bytes and the
        // assertion keeps this write in bounds.
        unsafe { self.data.add(index).write(value) };
    }
}

#[inline(always)]
fn finish_fetched_elements(
    uc: &Context,
    element_flags: ElementFlags<'_>,
    p_dst_list: &RefListView<Element>,
    num_elements: usize,
    ignore_duplicates: bool,
) -> Result<(), Fail> {
    // C: `ufbx_element_list *list = (ufbx_element_list*)p_dst_list;` — the
    // cast is the parameter type here.
    // SAFETY: the scan(s) before this call pushed exactly `num_elements`
    // non-null live scene element pointers onto `tmp_stack`; `push_pop` copies
    // those into a fresh `num_elements`-slot run on uc's result buffer (scene
    // lifetime). A null result is rejected by the check below before the list
    // is read.
    unsafe {
        p_dst_list.set_data(
            uc.result_view()
                .push_pop::<*mut Element>(uc.tmp_stack_view(), num_elements)
                as *const Ref<Element>,
        );
        p_dst_list.set_count(num_elements);
    }
    ufbxi_check!(uc, !p_dst_list.data().is_null(), "list->data");

    if ignore_duplicates {
        // C: `ufbxi_for_ptr_list(ufbx_element, p_elem, *list)` — indexed over
        // the same run of element refs the fetch just wrote.
        for elem_ix in 0..p_dst_list.count() {
            let p_elem: &ElementView = p_dst_list.at(elem_ix);
            element_flags.set(p_elem.element_id() as usize, 0);
        }
    }

    Ok(())
}

#[inline(always)]
fn scan_dst_elements<M: Mode>(
    uc: &Context,
    element_flags: ElementFlags<'_>,
    element: &View<Element, M>,
    ignore_duplicates: bool,
    prop: Option<&[u8]>,
    src_type: ElementType,
    num_elements: &mut usize,
) -> Result<(), Fail> {
    let conns = find_dst_connections(element, prop);
    // C: `ufbxi_for_list(ufbx_connection, conn, conns)` — Run iteration
    // preserves the C `for` increment when the body continues.
    for conn in conns.iter() {
        let src_view = conn.src_view();
        if src_view.type_() == src_type {
            if ignore_duplicates {
                let element_id = src_view.element_id();
                if element_flags.get(element_id as usize) != 0 {
                    ufbxi_check!(
                        uc,
                        // C re-reads `element->element_id` for the warning.
                        ufbxi_warnf_tag!(
                            uc,
                            WarningType::DuplicateConnection,
                            element_id,
                            "Duplicate connection to %u",
                            element.element_id()
                        )
                        .is_ok(),
                        "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_DUPLICATE_CONNECTION, (element_id), \"Duplicate connection to %u\", element->element_id)"
                    );
                    continue;
                }
                element_flags.set(element_id as usize, 1);
            }
            let p_elem: *mut *mut Element = uc.tmp_stack_view().push(1);
            ufbxi_check!(uc, !p_elem.is_null(), "p_elem");
            // SAFETY: `p_elem` is non-null (checked) and addresses the slot
            // just pushed on `tmp_stack`; `conn.src()` names a live scene
            // element.
            unsafe { *p_elem = conn.src().ptr() };
            *num_elements += 1;
        }
    }
    Ok(())
}

// ufbx.c:19126-19162 `ufbxi_fetch_dst_elements`
//
// C's `void *p_dst_list` is typed here as the element-ref list header every
// call site passes (C: `ufbx_element_list *list = (ufbx_element_list*)p_dst_list;`),
// and the nullable `const char *prop` as `Option<&[u8]>` (see
// `find_dst_connections`). The typed walk preserves C's optional
// instance/helper traversal without recasting an Element header to Node.
#[inline(never)]
fn fetch_dst_elements(
    uc: &Context,
    element_flags: ElementFlags<'_>,
    p_dst_list: &RefListView<Element>,
    mut walk: ElementNodeWalk<'_>,
    search_node: bool,
    ignore_duplicates: bool,
    prop: Option<&[u8]>,
    src_type: ElementType,
) -> Result<(), Fail> {
    let mut num_elements: usize = 0;

    loop {
        scan_dst_elements(
            uc,
            element_flags,
            walk.element(),
            ignore_duplicates,
            prop,
            src_type,
            &mut num_elements,
        )?;

        if !walk.advance(search_node) {
            break;
        }
    }

    finish_fetched_elements(
        uc,
        element_flags,
        p_dst_list,
        num_elements,
        ignore_duplicates,
    )
}

/// Header-only `ufbxi_fetch_dst_elements` entry for call sites with
/// `search_node == false`.
#[inline(never)]
fn fetch_dst_elements_header<M: Mode>(
    uc: &Context,
    element_flags: ElementFlags<'_>,
    p_dst_list: &RefListView<Element>,
    element: &View<Element, M>,
    ignore_duplicates: bool,
    prop: Option<&[u8]>,
    src_type: ElementType,
) -> Result<(), Fail> {
    let mut num_elements = 0;
    scan_dst_elements(
        uc,
        element_flags,
        element,
        ignore_duplicates,
        prop,
        src_type,
        &mut num_elements,
    )?;
    finish_fetched_elements(
        uc,
        element_flags,
        p_dst_list,
        num_elements,
        ignore_duplicates,
    )
}

// ufbx.c:19164-19200 `ufbxi_fetch_src_elements`
//
// C's `void *p_dst_list` is typed here as the element-ref list header every
// call site passes (C: `ufbx_element_list *list = (ufbx_element_list*)p_dst_list;`),
// and the nullable `const char *prop` as `Option<&[u8]>` (see
// `find_src_connections`).
// The C call site passes `search_node == false`, represented by an anchored
// element-header view with no enclosing-node traversal.
#[inline(never)]
fn fetch_src_elements<M: Mode>(
    uc: &Context,
    element_flags: ElementFlags<'_>,
    p_dst_list: &RefListView<Element>,
    element: &View<Element, M>,
    ignore_duplicates: bool,
    prop: Option<&[u8]>,
    dst_type: ElementType,
) -> Result<(), Fail> {
    let mut num_elements: usize = 0;

    let conns = find_src_connections(element, prop);
    // C: `ufbxi_for_list(ufbx_connection, conn, conns)` — Run iteration
    // preserves the C `for` increment when the body continues.
    for conn in conns.iter() {
        let dst_view = conn.dst_view();
        if dst_view.type_() == dst_type {
            if ignore_duplicates {
                let element_id = dst_view.element_id();
                if element_flags.get(element_id as usize) != 0 {
                    ufbxi_check!(
                        uc,
                        // C re-reads `element->element_id` for the warning.
                        ufbxi_warnf_tag!(
                            uc,
                            WarningType::DuplicateConnection,
                            element_id,
                            "Duplicate connection to %u",
                            element.element_id()
                        )
                        .is_ok(),
                        "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_DUPLICATE_CONNECTION, (element_id), \"Duplicate connection to %u\", element->element_id)"
                    );
                    continue;
                }
                element_flags.set(element_id as usize, 1);
            }
            let p_elem = uc.tmp_stack_view().push_one::<Ref<Element>>();
            ufbxi_check!(uc, p_elem.is_some(), "p_elem");
            p_elem.unwrap().write_value(conn.dst());
            num_elements += 1;
        }
    }

    finish_fetched_elements(
        uc,
        element_flags,
        p_dst_list,
        num_elements,
        ignore_duplicates,
    )
}

/// Find the first source of `src_type` connected to one element header.
///
/// This is the `search_node == false` body of `ufbxi_fetch_dst_element`:
/// connection search and traversal stay within the viewed `Element` header.
#[inline(always)]
#[must_use]
pub(crate) fn fetch_dst_element_header<M: Mode>(
    element: &View<Element, M>,
    prop: ConnectionPropKey<'_>,
    src_type: ElementType,
) -> Option<Ref<Element>> {
    let (begin, end) = find_dst_connection_range(element, prop);
    let conns = element.connections_dst_view();
    // C: `ufbxi_for_list(ufbx_connection, conn, conns)`
    let mut conn_ix = begin;
    while conn_ix < end {
        let conn = conns.at(conn_ix);
        if conn.src_view().type_() == src_type {
            return Some(conn.src());
        }
        conn_ix += 1;
    }
    None
}

/// [`fetch_dst_element_header`] typed by the element struct instead of its enum.
#[inline(always)]
#[must_use]
fn fetch_dst_ref<T: ElementKind>(
    element: &View<Element>,
    prop: ConnectionPropKey<'_>,
) -> Option<Ref<T>> {
    fetch_dst_element_header(element, prop, T::TYPE).and_then(Ref::downcast::<T>)
}

/// Find the first Node source connected to an element's default property.
#[inline(always)]
#[must_use]
fn fetch_dst_node_header(element: &View<Element>) -> Option<Ref<Node>> {
    fetch_dst_ref::<Node>(element, ConnectionPropKey::from_option(None))
}

/// Find the first Texture source connected to one element header.
#[inline(always)]
#[must_use]
fn fetch_dst_texture_header(
    element: &View<Element>,
    prop: ConnectionPropKey<'_>,
) -> Option<Ref<Texture>> {
    fetch_dst_ref::<Texture>(element, prop)
}

/// Find the first destination of `dst_type` connected to one element header.
///
/// Every C caller of `ufbxi_fetch_src_element` passes `search_node == false`,
/// represented here by accepting an anchored `Element` header directly.
#[inline(always)]
#[must_use]
pub(crate) fn fetch_src_element<M: Mode>(
    element: &View<Element, M>,
    prop: ConnectionPropKey<'_>,
    dst_type: ElementType,
) -> Option<Ref<Element>> {
    let (begin, end) = find_src_connection_range(element, prop);
    let conns = element.connections_src_view();
    // C: `ufbxi_for_list(ufbx_connection, conn, conns)`
    let mut conn_ix = begin;
    while conn_ix < end {
        let conn = conns.at(conn_ix);
        if conn.dst_view().type_() == dst_type {
            return Some(conn.dst());
        }
        conn_ix += 1;
    }
    None
}

// ufbx.c:19202-19214 `ufbxi_fetch_dst_element`
//
// C's nullable `const char *prop` is typed here as `Option<&[u8]>` (see
// `find_dst_connections`). `walk` is constructed from a typed non-node root,
// then follows stored Node refs for C's instance/helper traversal.
#[inline(never)]
#[must_use]
fn fetch_dst_element(
    mut walk: ElementNodeWalk<'_>,
    search_node: bool,
    prop: Option<&[u8]>,
    src_type: ElementType,
) -> Option<Ref<Element>> {
    let prop = ConnectionPropKey::from_option(prop);

    loop {
        let found = fetch_dst_element_header(walk.element(), prop, src_type);
        if found.is_some() {
            return found;
        }

        if !walk.advance(search_node) {
            break;
        }
    }

    None
}

/// Find one named Camera endpoint of a StereoCamera.
#[inline(always)]
#[must_use]
fn fetch_stereo_camera_endpoint(
    stereo: &View<StereoCamera>,
    search_node: bool,
    prop: &[u8],
) -> Option<Ref<Camera>> {
    let camera = fetch_dst_element(
        ElementNodeWalk::from_stereo_camera(stereo),
        search_node,
        Some(prop),
        ElementType::Camera,
    );
    camera.and_then(Ref::downcast::<Camera>)
}

// ufbx.c:19230-19252 `ufbxi_fetch_textures`
// The C call site passes `search_node == false`, represented here by an
// anchored element-header view with no enclosing-node traversal.
#[inline(never)]
pub(crate) fn fetch_textures<M: Mode>(
    uc: &Context,
    list: &ListView<MaterialTexture>,
    element: &View<Element, M>,
) -> Result<(), Fail> {
    let mut num_textures: usize = 0;

    // C: `ufbxi_for_list(ufbx_connection, conn, element->connections_dst)`
    // — Run iteration preserves the C `for` increment when the body continues.
    for conn in Run::from_list(element.connections_dst_view()).iter() {
        if conn.src_prop_view().length() > 0 {
            continue;
        }
        if conn.src_view().type_() == ElementType::Texture {
            let tex = uc.tmp_stack_view().push_one::<MaterialTexture>();
            ufbxi_check!(uc, tex.is_some(), "tex");
            let tex = tex.unwrap();
            // C: `tex->shader_prop = tex->material_prop = conn->dst_prop;`
            tex.set_material_prop(conn.dst_prop());
            tex.set_shader_prop(tex.material_prop());
            tex.set_texture(conn.src().downcast::<Texture>().unwrap());
            num_textures += 1;
        }
    }

    ufbxi_check!(
        uc,
        list.push_pop(uc.result_view(), uc.tmp_stack_view(), num_textures),
        "list->data"
    );

    Ok(())
}

// ufbx.c:19254-19276 `ufbxi_fetch_mesh_materials`
#[inline(never)]
pub(crate) fn fetch_mesh_materials(
    uc: &Context,
    list: &RefListView<Material>,
    mesh: &View<Mesh>,
    search_node: bool,
) -> Result<(), Fail> {
    let mut walk = ElementNodeWalk::from_mesh(mesh);
    let mut num_materials: usize = 0;

    loop {
        let conns = find_dst_connections(walk.element(), None);
        // C: `ufbxi_for_list(ufbx_connection, conn, conns)`
        for conn in conns.iter() {
            if conn.src_view().type_() == ElementType::Material {
                // `type_ == Material` pins the source ref to a live
                // `ufbx_material`.
                let mat: *mut Material = conn.src().ptr() as *mut Material;
                ufbxi_check!(
                    uc,
                    !uc.tmp_stack_view().push_copy_ref(&mat).is_null(),
                    "((ufbx_material**)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbx_material*), (1), (&mat)))"
                );
                num_materials += 1;
            }
        }

        if num_materials > 0 {
            break;
        }

        if !walk.advance(search_node) {
            break;
        }
    }

    ufbxi_check!(
        uc,
        list.push_pop(uc.result_view(), uc.tmp_stack_view(), num_materials),
        "list->data"
    );

    Ok(())
}

// ufbx.c:19278-19298 `ufbxi_fetch_deformers`
#[inline(never)]
pub(crate) fn fetch_deformers(
    uc: &Context,
    list: &RefListView<Element>,
    mesh: &View<Mesh>,
    search_node: bool,
) -> Result<(), Fail> {
    let mut walk = ElementNodeWalk::from_mesh(mesh);
    let mut num_deformers: usize = 0;

    loop {
        // C: `ufbxi_for_list(ufbx_connection, conn, element->connections_dst)`
        // — Run iteration preserves the C `for` increment when the body
        // continues.
        for conn in Run::from_list(walk.element().connections_dst_view()).iter() {
            if conn.src_prop_view().length() > 0 {
                continue;
            }
            let type_: ElementType = conn.src_view().type_();
            if type_ == ElementType::SkinDeformer
                || type_ == ElementType::BlendDeformer
                || type_ == ElementType::CacheDeformer
            {
                ufbxi_check!(
                    uc,
                    !uc.tmp_stack_view().push_copy_ref(&conn.src()).is_null(),
                    "((ufbx_element**)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbx_element*), (1), (&conn->src)))"
                );
                num_deformers += 1;
            }
        }

        if !walk.advance(search_node) {
            break;
        }
    }

    ufbxi_check!(
        uc,
        list.push_pop(uc.result_view(), uc.tmp_stack_view(), num_deformers),
        "list->data"
    );

    Ok(())
}

// ufbx.c:19300-19318 `ufbxi_fetch_blend_keyframes`
#[inline(never)]
pub(crate) fn fetch_blend_keyframes(
    uc: &Context,
    list: &ListView<BlendKeyframe>,
    element: &View<Element>,
) -> Result<(), Fail> {
    let mut num_keyframes: usize = 0;

    // `None` is C's null `prop` — the "no prop filter" argument.
    let conns = find_dst_connections(element, None);
    // C: `ufbxi_for_list(ufbx_connection, conn, conns)`
    for conn in conns.iter() {
        if conn.src_view().type_() == ElementType::BlendShape {
            // C: `ufbx_blend_keyframe key = { (ufbx_blend_shape*)conn->src };`
            // — the remaining fields are zero-initialized.
            let key = BlendKeyframe {
                shape: conn.src().downcast::<BlendShape>().unwrap(),
                target_weight: 0.0,
                effective_weight: 0.0,
            };
            ufbxi_check!(
                uc,
                !uc.tmp_stack_view().push_copy_ref(&key).is_null(),
                "((ufbx_blend_keyframe*)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbx_blend_keyframe), (1), (&key)))"
            );
            num_keyframes += 1;
        }
    }

    ufbxi_check!(
        uc,
        list.push_pop(uc.result_view(), uc.tmp_stack_view(), num_keyframes),
        "list->data"
    );

    Ok(())
}

// ufbx.c:19320-19341 `ufbxi_fetch_texture_layers`
#[inline(never)]
pub(crate) fn fetch_texture_layers(
    uc: &Context,
    list: &ListView<TextureLayer>,
    element: &View<Element>,
) -> Result<(), Fail> {
    let mut num_layers: usize = 0;

    // `None` is C's null `prop` — the "no prop filter" argument.
    let conns = find_dst_connections(element, None);
    // C: `ufbxi_for_list(ufbx_connection, conn, conns)`
    for conn in conns.iter() {
        if conn.src_view().type_() == ElementType::Texture {
            // The layer's source texture is an arena element reached through the
            // connection (write provenance), so its view anchors the property
            // lookups exactly like the typed element views in `finalize_scene`.
            let texture: Ref<Texture> = conn.src().downcast::<Texture>().unwrap();
            let texture_view: &TextureView = texture.view();
            // C: `ufbx_texture_layer layer = { texture };` — the remaining
            // fields are zero-initialized (`UFBX_BLEND_TRANSLUCENT` == 0).
            let mut layer = TextureLayer {
                texture,
                blend_mode: BlendMode::Translucent,
                alpha: 0.0,
            };
            layer.alpha = find_real(texture_view.props_view(), &sp::Texture_alpha, 1.0);
            // C: `(ufbx_blend_mode)ufbxi_find_enum(...)` — `ufbxi_find_enum`
            // clamps the result to `[0, UFBX_BLEND_OVERLAY]`, every value of
            // which is a valid `ufbx_blend_mode`.
            layer.blend_mode = enum_from_raw::<BlendMode>(find_enum(
                texture_view.props_view(),
                &sp::BlendMode,
                BlendMode::Replace as i64,
                BlendMode::Overlay as i64,
            ));
            ufbxi_check!(
                uc,
                !uc.tmp_stack_view().push_copy_ref(&layer).is_null(),
                "((ufbx_texture_layer*)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbx_texture_layer), (1), (&layer)))"
            );
            num_layers += 1;
        }
    }

    ufbxi_check!(
        uc,
        list.push_pop(uc.result_view(), uc.tmp_stack_view(), num_layers),
        "list->data"
    );

    Ok(())
}

// ufbx.c:19343-19348 `ufbxi_prop_connection_less`
// Probe over a view (the list-impl search mints it); `prop: &[u8]` carries C's
// NUL-terminated query string, minted once by the caller.
#[inline(always)]
pub(crate) fn prop_connection_less<M: crate::native::view::Mode>(
    a: &View<Connection, M>,
    prop: &[u8],
) -> bool {
    // C: `strcmp(a->dst_prop.data, prop)` over an interned (NUL-terminated)
    // span — `c_strcmp` stops at the first NUL like `strcmp`.
    let cmp: i32 = c_strcmp(a.dst_prop_view().bytes(), prop);
    if cmp != 0 {
        return cmp < 0;
    }
    a.src_prop_view().length() == 0
}

// ufbx.c:19350-19362 `ufbxi_find_prop_connection`
// The returned view is anchored to `element`'s destination-connection list;
// `ConnectionPropKey` preserves both the bytes used for ordering and the
// interned pointer identity used for equality.
#[inline(never)]
#[must_use]
pub(crate) fn find_prop_connection<'a>(
    element: &'a View<Element, Const>,
    prop: ConnectionPropKey<'_>,
) -> Option<&'a View<Connection, Const>> {
    let conns = element.connections_dst_view();
    let index: Option<usize> = conns.lower_bound_eq(
        32,
        |a| prop_connection_less(a, prop.bytes),
        |a| a.dst_prop_view().data() == prop.data && a.src_prop_view().length() > 0,
    );
    index.map(|index| conns.at(index))
}

// ufbx.c:19364-19371 `ufbxi_patch_index_pointer`
// `p_index: &ListView<u32>` carries C's `uint32_t **p_index`: the out-slot is
// the `data` leaf of an index list living in scene memory, so the write goes
// through the list view's own setter rather than an `&mut` over arena memory.
#[inline(always)]
pub(crate) fn patch_index_pointer(uc: &Context, p_index: &ListView<u32>) {
    if std::ptr::eq(p_index.data(), SENTINEL_INDEX_ZERO.as_ptr()) {
        p_index.set_sub_list(uc.zero_indices_view(), 0, p_index.count());
    } else if std::ptr::eq(p_index.data(), SENTINEL_INDEX_CONSECUTIVE.as_ptr()) {
        p_index.set_sub_list(uc.consecutive_indices_view(), 0, p_index.count());
    }
}

// ufbx.c:19373-19378 `ufbxi_cmp_anim_prop_less`
// Comparator over views: the sort adapter mints them (PORTING.md "Sorting").
#[must_use]
pub(crate) fn cmp_anim_prop_less<M: crate::native::view::Mode>(
    a: &View<AnimProp, M>,
    b: &View<AnimProp, M>,
) -> bool {
    // C: `if (a->element != b->element) return a->element < b->element;` —
    // element pointer identity and address order.
    let (a_element, b_element) = (a.element().ptr(), b.element().ptr());
    if a_element != b_element {
        return a_element < b_element;
    }
    if a._internal_key() != b._internal_key() {
        return a._internal_key() < b._internal_key();
    }
    str_less(a.prop_name_view().bytes(), b.prop_name_view().bytes())
}

// ufbx.c:19380-19385 `ufbxi_sort_anim_props`
#[inline(never)]
pub(crate) fn sort_anim_props(uc: &Context, aprops: Run<'_, AnimProp>) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(aprops.len().wrapping_mul(size_of::<AnimProp>())),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbx_anim_prop)))"
    );
    macro_stable_sort_run(32, aprops, uc.tmp_arr_run(), cmp_anim_prop_less);
    Ok(())
}

// ufbx.c:19387-19392 `ufbxi_material_texture_less`
#[inline(never)]
pub(crate) fn material_texture_less(
    a: &View<MaterialTexture, Const>,
    b: &View<MaterialTexture, Const>,
) -> bool {
    str_less(
        a.material_prop_view().bytes(),
        b.material_prop_view().bytes(),
    )
}

// ufbx.c:19394-19399 `ufbxi_sort_material_textures`
#[inline(never)]
pub(crate) fn sort_material_textures(
    uc: &Context,
    textures: Run<'_, MaterialTexture>,
) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(textures
                    .len()
                    .wrapping_mul(size_of::<MaterialTexture>())),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbx_material_texture)))"
    );
    stable_sort_run(32, textures, uc.tmp_arr_run(), material_texture_less);
    Ok(())
}

// ufbx.c:19401-19406 `ufbxi_bone_pose_less`
#[inline(never)]
pub(crate) fn bone_pose_less(a: &View<BonePose, Const>, b: &View<BonePose, Const>) -> bool {
    a.bone_node().view::<Mut>().element().typed_id()
        < b.bone_node().view::<Mut>().element().typed_id()
}

// ufbx.c:19408-19414 `ufbxi_find_anim_prop_start`
// `layer: &View<AnimLayer>` carries C's `ufbx_anim_layer *`; `element:
// &View<Element, M>` carries C's `const ufbx_element *`, which the search uses
// as a pointer-identity key and never dereferences.
#[inline(never)]
#[must_use]
pub(crate) fn find_anim_prop_start<M: Mode>(
    layer: &View<AnimLayer>,
    element: &View<Element, M>,
) -> *mut AnimProp {
    let element: *const Element = element.as_ptr();
    let index: Option<usize> = layer.anim_props_view().lower_bound_eq(
        16,
        |a| (a.element_target_ptr() as *const Element) < element,
        |a| std::ptr::eq(a.element_target_ptr(), element),
    );
    if let Some(index) = index {
        // `index` is a hit position within `0..anim_props.count`; the result is
        // derived from the list's own base so it keeps whole-run provenance.
        layer.anim_props_view().data().wrapping_add(index) as *mut AnimProp
    } else {
        ptr::null_mut()
    }
}

// ufbx.c:19416-19422 `ufbxi_sort_bone_poses`
#[inline(never)]
pub(crate) fn sort_bone_poses(uc: &Context, pose: &View<Pose>) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(pose.bone_poses_view()
                    .count()
                    .wrapping_mul(size_of::<BonePose>())),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (pose->bone_poses.count * sizeof(ufbx_bone_pose)))"
    );
    stable_sort_run(
        16,
        Run::from_list(pose.bone_poses_view()),
        uc.tmp_arr_run(),
        bone_pose_less,
    );
    Ok(())
}

// ufbx.c:19424-19435 `ufbxi_sort_skin_weights`
//
// # Safety
//
// Every `skin.vertices` entry must describe a run that lies inside
// `skin.weights`: `weight_begin + num_weights <= weights.count`, with
// `num_weights <= skin.max_weights_per_vertex`. The view type vouches only that
// `vertices` and `weights` are each a valid run on their own; relating one
// list's contents to the other's bounds is the caller's obligation.
#[inline(never)]
pub(crate) fn sort_skin_weights(uc: &Context, skin: &View<SkinDeformer>) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(skin.max_weights_per_vertex()
                    .wrapping_mul(size_of::<SkinWeight>())),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (skin->max_weights_per_vertex * sizeof(ufbx_skin_weight)))"
    );

    for i in 0..skin.vertices_view().count() {
        // C: `ufbx_skin_vertex v = skin->vertices.data[i];`
        let v: &View<SkinVertex> = skin.vertices_view().at(i);
        let weights = Run::from_list(skin.weights_view())
            .subrun(v.weight_begin() as usize, v.num_weights() as usize);
        macro_stable_sort_run(32, weights, uc.tmp_arr_run(), |a, b| {
            a.weight() > b.weight()
        });
    }

    Ok(())
}

// ufbx.c:19437-19442 `ufbxi_blend_keyframe_less`
#[inline(never)]
pub(crate) fn blend_keyframe_less(
    a: &View<BlendKeyframe, Const>,
    b: &View<BlendKeyframe, Const>,
) -> bool {
    a.target_weight() < b.target_weight()
}

// ufbx.c:19444-19449 `ufbxi_sort_blend_keyframes`
#[inline(never)]
pub(crate) fn sort_blend_keyframes(
    uc: &Context,
    keyframes: Run<'_, BlendKeyframe>,
) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(keyframes
                    .len()
                    .wrapping_mul(size_of::<BlendKeyframe>())),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbx_blend_keyframe)))"
    );
    stable_sort_run(32, keyframes, uc.tmp_arr_run(), blend_keyframe_less);
    Ok(())
}

// Material tables
// (ufbx.c:19451)

// ufbx.c:19453 `typedef void (*ufbxi_mat_transform_fn)(ufbx_vec4 *a);`
// Internal to the material tables, so the parameter is the viewed vector.
pub(crate) type MatTransformFn = fn(a: &View<Vec4>);

// ufbx.c:19455 `ufbxi_mat_transform_invert_x`
pub(crate) fn mat_transform_invert_x(v: &View<Vec4>) {
    v.set_x(1.0 - v.x());
}
// ufbx.c:19456 `ufbxi_mat_transform_unknown_shininess`
// C-parity: `ufbx_sqrt` takes/returns `double`, so the product and the
// subtraction are evaluated in `double` regardless of `ufbx_real`'s width; the
// `(ufbx_real)0.1` cast happens before the widening back to `double`.
pub(crate) fn mat_transform_unknown_shininess(v: &View<Vec4>) {
    if v.x() >= 0.0 {
        v.set_x((1.0f64 - math::sqrt(as_f64!(v.x())) * as_f64!(0.1f64 as Real)) as Real);
    }
    if !(v.x() >= 0.0) {
        v.set_x(0.0);
    }
}
// ufbx.c:19457 `ufbxi_mat_transform_blender_opacity`
pub(crate) fn mat_transform_blender_opacity(v: &View<Vec4>) {
    v.set_x(1.0 - v.x());
}
// ufbx.c:19458 `ufbxi_mat_transform_blender_shininess`
pub(crate) fn mat_transform_blender_shininess(v: &View<Vec4>) {
    if v.x() >= 0.0 {
        v.set_x((1.0f64 - math::sqrt(as_f64!(v.x())) * as_f64!(0.1f64 as Real)) as Real);
    }
    if !(v.x() >= 0.0) {
        v.set_x(0.0);
    }
}

// ufbx.c:19460-19468 `ufbxi_mat_transform`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MatTransform {
    // C-parity: `UFBXI_MAT_TRANSFORM_IDENTITY` (ufbx.c:19461) is never named in
    // ufbx.c either — the mapping tables spell the identity transform as the
    // literal `0` and ufbx.c:20131 tests `if (mapping->transform)`. C does not
    // warn on an unreferenced enumerator.
    #[allow(dead_code)]
    Identity,
    InvertX,
    UnknownShininess,
    BlenderOpacity,
    BlenderShininess,

    Count,
}

// ufbx.c:19470-19477 `ufbxi_shader_mapping_flag`
// C: `typedef enum { ... } ufbxi_shader_mapping_flag;` — plain bit-flag
// constants, held in the `uint8_t` field `ufbxi_shader_mapping.flags`.
// Set `value_vec4.w` (usually alpha) to 1.0 if not defined by the property
pub(crate) const SHADER_MAPPING_DEFAULT_W_1: u8 = 0x1;
// Widen values to RGB if only a single value is present.
pub(crate) const SHADER_MAPPING_WIDEN_TO_RGB: u8 = 0x2;
// Multiply the existing value.
pub(crate) const SHADER_MAPPING_MULTIPLY_VALUE: u8 = 0x4;

// ufbx.c:19479-19490 `ufbxi_shader_feature_flag`
// Invert the feature flag
pub(crate) const SHADER_FEATURE_INVERTED: u8 = 0x1;
// Enable the feature if the given property exists
pub(crate) const SHADER_FEATURE_IF_EXISTS: u8 = 0x2;
// Enable the feature if the given property has a texture
pub(crate) const SHADER_FEATURE_IF_TEXTURE: u8 = 0x4;
// Enable if the feature is in [0.5, 1.5], (ie. 2 won't enable this feature)
pub(crate) const SHADER_FEATURE_IF_AROUND_1: u8 = 0x8;

pub(crate) const SHADER_FEATURE_IF_EXISTS_OR_TEXTURE: u8 =
    SHADER_FEATURE_IF_EXISTS | SHADER_FEATURE_IF_TEXTURE;

// ufbx.c:19492-19498 `ufbxi_mat_transform_fns`
// C: the `NULL` entry for `UFBXI_MAT_TRANSFORM_IDENTITY` → `Option<fn>`.
pub(crate) static MAT_TRANSFORM_FNS: [Option<MatTransformFn>; 5] = [
    None,
    Some(mat_transform_invert_x),
    Some(mat_transform_unknown_shininess),
    Some(mat_transform_blender_opacity),
    Some(mat_transform_blender_shininess),
];

// ufbx.c:19500 `ufbx_static_assert(transform_count, ufbxi_arraycount(ufbxi_mat_transform_fns) == UFBXI_MAT_TRANSFORM_COUNT);`
const _: () = assert!(MAT_TRANSFORM_FNS.len() == MatTransform::Count as usize);

// ufbx.c:19502-19508 `ufbxi_shader_mapping`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ShaderMapping {
    pub index: u8,     // < `ufbx_material_(fbx|pbr)_map`
    pub flags: u8,     // < Combination of `ufbxi_shader_mapping_flag`
    pub transform: u8, // < `ufbxi_mat_transform`
    // C: `uint8_t prop_len; const char *prop;` — one slice, without the NUL terminator.
    pub prop: &'static [u8], // < Name of FBX material property or shader mapping
}

// ufbx.c:19510-19520 `ufbxi_shader_mapping_list`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ShaderMappingList {
    // C: `const ufbxi_shader_mapping *data; size_t count;` and the `features` pair.
    pub data: &'static [ShaderMapping],
    pub features: &'static [ShaderMapping],
    pub default_features: u32,
    pub texture_prefix: &'static [u8],
    pub texture_suffix: &'static [u8],
    pub texture_enabled_prefix: &'static [u8],
    pub texture_enabled_suffix: &'static [u8],
}

// ufbx.h:2389 `UFBX_ENUM_TYPE(ufbx_shader_type, UFBX_SHADER_TYPE, UFBX_SHADER_WAVEFRONT_MTL);`
// expanding via ufbx.h:235-236 to `enum { UFBX_SHADER_TYPE_COUNT = UFBX_SHADER_WAVEFRONT_MTL + 1 }`.
// Hand-duplicated from the generated enum's last variant so an upstream enum
// change tracks automatically through regen (precedent: `ELEMENT_TYPE_COUNT`
// in `native::parse`).
pub(crate) const SHADER_TYPE_COUNT: usize = ShaderType::WavefrontMtl as usize + 1;

// ufbx.c:19522 `#define ufbxi_mat_string(str) sizeof(str) - 1, str`
// C: expands to the trailing `prop_len, prop` initializer PAIR of an
// `ufbxi_shader_mapping`. A Rust macro cannot expand to two struct fields, so
// the pair is folded into the whole-entry macro below; the `mat_string(...)`
// spelling is kept as literal macro syntax to preserve the C line shape. The
// argument is the C string literal with its NUL made explicit, so
// the slice up to `$prop.len() - 1` is `str` and `sizeof(str) - 1`.
macro_rules! mat_mapping {
    ($index:expr, $flags:expr, $transform:expr, mat_string($prop:literal)) => {
        ShaderMapping {
            index: $index as u8,
            flags: $flags,
            transform: $transform as u8,
            prop: $prop.split_at($prop.len() - 1).0,
        }
    };
}

// The `#[rustfmt::skip]` on every table below keeps one Rust line per C
// initializer line; without it rustfmt wraps the over-long `mat_mapping!`
// invocations and the C↔Rust line correspondence is lost.

// ufbx.c:19524-19553 `ufbxi_base_fbx_mapping`
#[rustfmt::skip]
static BASE_FBX_MAPPING: [ShaderMapping; 28] = [
    mat_mapping!(MaterialFbxMap::DiffuseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Diffuse\0")),
    mat_mapping!(MaterialFbxMap::DiffuseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"DiffuseColor\0")),
    mat_mapping!(MaterialFbxMap::DiffuseFactor, 0, 0, mat_string(b"DiffuseFactor\0")),
    mat_mapping!(MaterialFbxMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Specular\0")),
    mat_mapping!(MaterialFbxMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"SpecularColor\0")),
    mat_mapping!(MaterialFbxMap::SpecularFactor, 0, 0, mat_string(b"SpecularFactor\0")),
    mat_mapping!(MaterialFbxMap::SpecularExponent, 0, 0, mat_string(b"Shininess\0")),
    mat_mapping!(MaterialFbxMap::SpecularExponent, 0, 0, mat_string(b"ShininessExponent\0")),
    mat_mapping!(MaterialFbxMap::ReflectionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Reflection\0")),
    mat_mapping!(MaterialFbxMap::ReflectionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"ReflectionColor\0")),
    mat_mapping!(MaterialFbxMap::ReflectionFactor, 0, 0, mat_string(b"ReflectionFactor\0")),
    mat_mapping!(MaterialFbxMap::TransparencyColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Transparent\0")),
    mat_mapping!(MaterialFbxMap::TransparencyColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"TransparentColor\0")),
    mat_mapping!(MaterialFbxMap::TransparencyFactor, 0, 0, mat_string(b"TransparentFactor\0")),
    mat_mapping!(MaterialFbxMap::TransparencyFactor, 0, 0, mat_string(b"TransparencyFactor\0")),
    mat_mapping!(MaterialFbxMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Emissive\0")),
    mat_mapping!(MaterialFbxMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"EmissiveColor\0")),
    mat_mapping!(MaterialFbxMap::EmissionFactor, 0, 0, mat_string(b"EmissiveFactor\0")),
    mat_mapping!(MaterialFbxMap::AmbientColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Ambient\0")),
    mat_mapping!(MaterialFbxMap::AmbientColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"AmbientColor\0")),
    mat_mapping!(MaterialFbxMap::AmbientFactor, 0, 0, mat_string(b"AmbientFactor\0")),
    mat_mapping!(MaterialFbxMap::NormalMap, 0, 0, mat_string(b"NormalMap\0")),
    mat_mapping!(MaterialFbxMap::Bump, 0, 0, mat_string(b"Bump\0")),
    mat_mapping!(MaterialFbxMap::BumpFactor, 0, 0, mat_string(b"BumpFactor\0")),
    mat_mapping!(MaterialFbxMap::Displacement, 0, 0, mat_string(b"Displacement\0")),
    mat_mapping!(MaterialFbxMap::DisplacementFactor, 0, 0, mat_string(b"DisplacementFactor\0")),
    mat_mapping!(MaterialFbxMap::VectorDisplacement, 0, 0, mat_string(b"VectorDisplacement\0")),
    mat_mapping!(MaterialFbxMap::VectorDisplacementFactor, 0, 0, mat_string(b"VectorDisplacementFactor\0")),
];

// ufbx.c:19555-19566 `ufbxi_obj_fbx_mapping`
#[rustfmt::skip]
static OBJ_FBX_MAPPING: [ShaderMapping; 10] = [
    mat_mapping!(MaterialFbxMap::AmbientColor, SHADER_MAPPING_DEFAULT_W_1 | SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"Ka\0")),
    mat_mapping!(MaterialFbxMap::DiffuseColor, SHADER_MAPPING_DEFAULT_W_1 | SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"Kd\0")),
    mat_mapping!(MaterialFbxMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1 | SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"Ks\0")),
    mat_mapping!(MaterialFbxMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1 | SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"Ke\0")),
    mat_mapping!(MaterialFbxMap::SpecularExponent, 0, 0, mat_string(b"Ns\0")),
    mat_mapping!(MaterialFbxMap::TransparencyFactor, 0, MatTransform::InvertX, mat_string(b"d\0")),
    mat_mapping!(MaterialFbxMap::NormalMap, 0, 0, mat_string(b"norm\0")),
    mat_mapping!(MaterialFbxMap::Displacement, 0, 0, mat_string(b"disp\0")),
    mat_mapping!(MaterialFbxMap::Bump, 0, 0, mat_string(b"bump\0")),
    mat_mapping!(MaterialFbxMap::Bump, 0, 0, mat_string(b"Bump\0")),
];

// ufbx.c:19568-19580 `ufbxi_fbx_lambert_shader_pbr_mapping`
#[rustfmt::skip]
static FBX_LAMBERT_SHADER_PBR_MAPPING: [ShaderMapping; 11] = [
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Diffuse\0")),
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"DiffuseColor\0")),
    mat_mapping!(MaterialPbrMap::BaseFactor, 0, 0, mat_string(b"DiffuseFactor\0")),
    mat_mapping!(MaterialPbrMap::TransmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Transparent\0")),
    mat_mapping!(MaterialPbrMap::TransmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"TransparentColor\0")),
    mat_mapping!(MaterialPbrMap::TransmissionFactor, 0, 0, mat_string(b"TransparentFactor\0")),
    mat_mapping!(MaterialPbrMap::TransmissionFactor, 0, 0, mat_string(b"TransparencyFactor\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Emissive\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"EmissiveColor\0")),
    mat_mapping!(MaterialPbrMap::EmissionFactor, 0, 0, mat_string(b"EmissiveFactor\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"NormalMap\0")),
];

// ufbx.c:19582-19599 `ufbxi_fbx_phong_shader_pbr_mapping`
#[rustfmt::skip]
static FBX_PHONG_SHADER_PBR_MAPPING: [ShaderMapping; 16] = [
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Diffuse\0")),
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"DiffuseColor\0")),
    mat_mapping!(MaterialPbrMap::BaseFactor, 0, 0, mat_string(b"DiffuseFactor\0")),
    mat_mapping!(MaterialPbrMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Specular\0")),
    mat_mapping!(MaterialPbrMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"SpecularColor\0")),
    mat_mapping!(MaterialPbrMap::SpecularFactor, 0, 0, mat_string(b"SpecularFactor\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, MatTransform::UnknownShininess, mat_string(b"Shininess\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, MatTransform::UnknownShininess, mat_string(b"ShininessExponent\0")),
    mat_mapping!(MaterialPbrMap::TransmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Transparent\0")),
    mat_mapping!(MaterialPbrMap::TransmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"TransparentColor\0")),
    mat_mapping!(MaterialPbrMap::TransmissionFactor, 0, 0, mat_string(b"TransparentFactor\0")),
    mat_mapping!(MaterialPbrMap::TransmissionFactor, 0, 0, mat_string(b"TransparencyFactor\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Emissive\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"EmissiveColor\0")),
    mat_mapping!(MaterialPbrMap::EmissionFactor, 0, 0, mat_string(b"EmissiveFactor\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"NormalMap\0")),
];

// ufbx.c:19601-19644 `ufbxi_osl_standard_shader_pbr_mapping`
#[rustfmt::skip]
static OSL_STANDARD_SHADER_PBR_MAPPING: [ShaderMapping; 42] = [
    mat_mapping!(MaterialPbrMap::BaseFactor, 0, 0, mat_string(b"base\0")),
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"base_color\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, 0, mat_string(b"specular_roughness\0")),
    mat_mapping!(MaterialPbrMap::DiffuseRoughness, 0, 0, mat_string(b"diffuse_roughness\0")),
    mat_mapping!(MaterialPbrMap::Metalness, 0, 0, mat_string(b"metalness\0")),
    mat_mapping!(MaterialPbrMap::SpecularFactor, 0, 0, mat_string(b"specular\0")),
    mat_mapping!(MaterialPbrMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"specular_color\0")),
    mat_mapping!(MaterialPbrMap::SpecularIor, 0, 0, mat_string(b"specular_IOR\0")),
    mat_mapping!(MaterialPbrMap::SpecularAnisotropy, 0, 0, mat_string(b"specular_anisotropy\0")),
    mat_mapping!(MaterialPbrMap::SpecularRotation, 0, 0, mat_string(b"specular_rotation\0")),
    mat_mapping!(MaterialPbrMap::TransmissionFactor, 0, 0, mat_string(b"transmission\0")),
    mat_mapping!(MaterialPbrMap::TransmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"transmission_color\0")),
    mat_mapping!(MaterialPbrMap::TransmissionDepth, 0, 0, mat_string(b"transmission_depth\0")),
    mat_mapping!(MaterialPbrMap::TransmissionScatter, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"transmission_scatter\0")),
    mat_mapping!(MaterialPbrMap::TransmissionScatterAnisotropy, 0, 0, mat_string(b"transmission_scatter_anisotropy\0")),
    mat_mapping!(MaterialPbrMap::TransmissionDispersion, 0, 0, mat_string(b"transmission_dispersion\0")),
    mat_mapping!(MaterialPbrMap::TransmissionExtraRoughness, 0, 0, mat_string(b"transmission_extra_roughness\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceFactor, 0, 0, mat_string(b"subsurface\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"subsurface_color\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceRadius, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"subsurface_radius\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceScale, 0, 0, mat_string(b"subsurface_scale\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceAnisotropy, 0, 0, mat_string(b"subsurface_anisotropy\0")),
    mat_mapping!(MaterialPbrMap::SheenFactor, 0, 0, mat_string(b"sheen\0")),
    mat_mapping!(MaterialPbrMap::SheenColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"sheen_color\0")),
    mat_mapping!(MaterialPbrMap::SheenRoughness, 0, 0, mat_string(b"sheen_roughness\0")),
    mat_mapping!(MaterialPbrMap::CoatFactor, 0, 0, mat_string(b"coat\0")),
    mat_mapping!(MaterialPbrMap::CoatColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"coat_color\0")),
    mat_mapping!(MaterialPbrMap::CoatRoughness, 0, 0, mat_string(b"coat_roughness\0")),
    mat_mapping!(MaterialPbrMap::CoatIor, 0, 0, mat_string(b"coat_IOR\0")),
    mat_mapping!(MaterialPbrMap::CoatAnisotropy, 0, 0, mat_string(b"coat_anisotropy\0")),
    mat_mapping!(MaterialPbrMap::CoatRotation, 0, 0, mat_string(b"coat_rotation\0")),
    mat_mapping!(MaterialPbrMap::CoatNormal, 0, 0, mat_string(b"coat_normal\0")),
    mat_mapping!(MaterialPbrMap::CoatAffectBaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"coat_affect_color\0")),
    mat_mapping!(MaterialPbrMap::CoatAffectBaseRoughness, 0, 0, mat_string(b"coat_affect_roughness\0")),
    mat_mapping!(MaterialPbrMap::ThinFilmThickness, 0, 0, mat_string(b"thin_film_thickness\0")),
    mat_mapping!(MaterialPbrMap::ThinFilmIor, 0, 0, mat_string(b"thin_film_IOR\0")),
    mat_mapping!(MaterialPbrMap::EmissionFactor, 0, 0, mat_string(b"emission\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"emission_color\0")),
    mat_mapping!(MaterialPbrMap::Opacity, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"opacity\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"NormalMap\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"normalCamera\0")),
    mat_mapping!(MaterialPbrMap::TangentMap, 0, 0, mat_string(b"tangent\0")),
];

// ufbx.c:19646-19648 `ufbxi_osl_standard_shader_features`
#[rustfmt::skip]
static OSL_STANDARD_SHADER_FEATURES: [ShaderMapping; 1] = [
    mat_mapping!(MaterialFeature::ThinWalled, 0, 0, mat_string(b"thin_walled\0")),
];

// ufbx.c:19650-19698 `ufbxi_arnold_shader_pbr_mapping`
#[rustfmt::skip]
static ARNOLD_SHADER_PBR_MAPPING: [ShaderMapping; 47] = [
    mat_mapping!(MaterialPbrMap::BaseFactor, 0, 0, mat_string(b"base\0")),
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"baseColor\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, 0, mat_string(b"specularRoughness\0")),
    mat_mapping!(MaterialPbrMap::DiffuseRoughness, 0, 0, mat_string(b"diffuseRoughness\0")),
    mat_mapping!(MaterialPbrMap::Metalness, 0, 0, mat_string(b"metalness\0")),
    mat_mapping!(MaterialPbrMap::SpecularFactor, 0, 0, mat_string(b"specular\0")),
    mat_mapping!(MaterialPbrMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"specularColor\0")),
    mat_mapping!(MaterialPbrMap::SpecularIor, 0, 0, mat_string(b"specularIOR\0")),
    mat_mapping!(MaterialPbrMap::SpecularAnisotropy, 0, 0, mat_string(b"specularAnisotropy\0")),
    mat_mapping!(MaterialPbrMap::SpecularRotation, 0, 0, mat_string(b"specularRotation\0")),
    mat_mapping!(MaterialPbrMap::TransmissionFactor, 0, 0, mat_string(b"transmission\0")),
    mat_mapping!(MaterialPbrMap::TransmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"transmissionColor\0")),
    mat_mapping!(MaterialPbrMap::TransmissionDepth, 0, 0, mat_string(b"transmissionDepth\0")),
    mat_mapping!(MaterialPbrMap::TransmissionScatter, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"transmissionScatter\0")),
    mat_mapping!(MaterialPbrMap::TransmissionScatterAnisotropy, 0, 0, mat_string(b"transmissionScatterAnisotropy\0")),
    mat_mapping!(MaterialPbrMap::TransmissionDispersion, 0, 0, mat_string(b"transmissionDispersion\0")),
    mat_mapping!(MaterialPbrMap::TransmissionExtraRoughness, 0, 0, mat_string(b"transmissionExtraRoughness\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceFactor, 0, 0, mat_string(b"subsurface\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"subsurfaceColor\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceRadius, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"subsurfaceRadius\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceScale, 0, 0, mat_string(b"subsurfaceScale\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceAnisotropy, 0, 0, mat_string(b"subsurfaceAnisotropy\0")),
    mat_mapping!(MaterialPbrMap::SheenFactor, 0, 0, mat_string(b"sheen\0")),
    mat_mapping!(MaterialPbrMap::SheenColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"sheenColor\0")),
    mat_mapping!(MaterialPbrMap::SheenRoughness, 0, 0, mat_string(b"sheenRoughness\0")),
    mat_mapping!(MaterialPbrMap::CoatFactor, 0, 0, mat_string(b"coat\0")),
    mat_mapping!(MaterialPbrMap::CoatColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"coatColor\0")),
    mat_mapping!(MaterialPbrMap::CoatRoughness, 0, 0, mat_string(b"coatRoughness\0")),
    mat_mapping!(MaterialPbrMap::CoatIor, 0, 0, mat_string(b"coatIOR\0")),
    mat_mapping!(MaterialPbrMap::CoatAnisotropy, 0, 0, mat_string(b"coatAnisotropy\0")),
    mat_mapping!(MaterialPbrMap::CoatRotation, 0, 0, mat_string(b"coatRotation\0")),
    mat_mapping!(MaterialPbrMap::CoatNormal, 0, 0, mat_string(b"coatNormal\0")),
    mat_mapping!(MaterialPbrMap::ThinFilmThickness, 0, 0, mat_string(b"thinFilmThickness\0")),
    mat_mapping!(MaterialPbrMap::ThinFilmIor, 0, 0, mat_string(b"thinFilmIOR\0")),
    mat_mapping!(MaterialPbrMap::EmissionFactor, 0, 0, mat_string(b"emission\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"emissionColor\0")),
    mat_mapping!(MaterialPbrMap::Opacity, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"opacity\0")),
    mat_mapping!(MaterialPbrMap::IndirectDiffuse, 0, 0, mat_string(b"indirectDiffuse\0")),
    mat_mapping!(MaterialPbrMap::IndirectSpecular, 0, 0, mat_string(b"indirectSpecular\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"NormalMap\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"normalCamera\0")),
    mat_mapping!(MaterialPbrMap::TangentMap, 0, 0, mat_string(b"tangent\0")),
    mat_mapping!(MaterialPbrMap::MatteColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"aiMatteColor\0")),
    mat_mapping!(MaterialPbrMap::MatteFactor, 0, 0, mat_string(b"aiMatteColorA\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceType, 0, 0, mat_string(b"subsurfaceType\0")),
    mat_mapping!(MaterialPbrMap::TransmissionPriority, 0, 0, mat_string(b"dielectricPriority\0")),
    mat_mapping!(MaterialPbrMap::TransmissionEnableInAov, 0, 0, mat_string(b"transmitAovs\0")),
];

// ufbx.c:19700-19706 `ufbxi_arnold_shader_features`
#[rustfmt::skip]
static ARNOLD_SHADER_FEATURES: [ShaderMapping; 5] = [
    mat_mapping!(MaterialFeature::Matte, 0, 0, mat_string(b"aiEnableMatte\0")),
    mat_mapping!(MaterialFeature::ThinWalled, 0, 0, mat_string(b"thinWalled\0")),
    mat_mapping!(MaterialFeature::Caustics, 0, 0, mat_string(b"caustics\0")),
    mat_mapping!(MaterialFeature::InternalReflections, 0, 0, mat_string(b"internalReflections\0")),
    mat_mapping!(MaterialFeature::ExitToBackground, 0, 0, mat_string(b"exitToBackground\0")),
];

// ufbx.c:19708-19749 `ufbxi_3ds_max_physical_material_pbr_mapping`
#[rustfmt::skip]
static E3DS_MAX_PHYSICAL_MATERIAL_PBR_MAPPING: [ShaderMapping; 40] = [
    mat_mapping!(MaterialPbrMap::BaseFactor, 0, 0, mat_string(b"base_weight\0")),
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"base_color\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, 0, mat_string(b"roughness\0")),
    mat_mapping!(MaterialPbrMap::DiffuseRoughness, 0, 0, mat_string(b"diff_rough\0")),
    mat_mapping!(MaterialPbrMap::DiffuseRoughness, 0, 0, mat_string(b"diff_roughness\0")),
    mat_mapping!(MaterialPbrMap::Metalness, 0, 0, mat_string(b"metalness\0")),
    mat_mapping!(MaterialPbrMap::SpecularFactor, 0, 0, mat_string(b"reflectivity\0")),
    mat_mapping!(MaterialPbrMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"refl_color\0")),
    mat_mapping!(MaterialPbrMap::SpecularAnisotropy, 0, 0, mat_string(b"anisotropy\0")),
    mat_mapping!(MaterialPbrMap::SpecularRotation, 0, 0, mat_string(b"aniso_angle\0")),
    mat_mapping!(MaterialPbrMap::SpecularRotation, 0, 0, mat_string(b"anisoangle\0")),
    mat_mapping!(MaterialPbrMap::SpecularIor, 0, 0, mat_string(b"trans_ior\0")), // NOTE: Not a typo, IOR is same for transparency/specular
    mat_mapping!(MaterialPbrMap::TransmissionFactor, 0, 0, mat_string(b"transparency\0")),
    mat_mapping!(MaterialPbrMap::TransmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"trans_color\0")),
    mat_mapping!(MaterialPbrMap::TransmissionDepth, 0, 0, mat_string(b"trans_depth\0")),
    mat_mapping!(MaterialPbrMap::TransmissionRoughness, 0, 0, mat_string(b"trans_rough\0")),
    mat_mapping!(MaterialPbrMap::TransmissionRoughness, 0, 0, mat_string(b"trans_roughness\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceFactor, 0, 0, mat_string(b"scattering\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceTintColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"sss_color\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"sss_scatter_color\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceRadius, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"sss_depth\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceScale, 0, 0, mat_string(b"sss_scale\0")),
    mat_mapping!(MaterialPbrMap::CoatFactor, 0, 0, mat_string(b"coat\0")),
    mat_mapping!(MaterialPbrMap::CoatFactor, 0, 0, mat_string(b"coating\0")),
    mat_mapping!(MaterialPbrMap::CoatColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"coat_color\0")),
    mat_mapping!(MaterialPbrMap::CoatRoughness, 0, 0, mat_string(b"coat_rough\0")),
    mat_mapping!(MaterialPbrMap::CoatRoughness, 0, 0, mat_string(b"coat_roughness\0")),
    mat_mapping!(MaterialPbrMap::CoatIor, 0, 0, mat_string(b"coat_ior\0")),
    mat_mapping!(MaterialPbrMap::CoatNormal, 0, 0, mat_string(b"coat_bump\0")),
    mat_mapping!(MaterialPbrMap::CoatNormal, 0, 0, mat_string(b"clearcoat_bump_map_amt\0")),
    mat_mapping!(MaterialPbrMap::CoatAffectBaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"coat_affect_color\0")),
    mat_mapping!(MaterialPbrMap::CoatAffectBaseRoughness, 0, 0, mat_string(b"coat_affect_roughness\0")),
    mat_mapping!(MaterialPbrMap::EmissionFactor, 0, 0, mat_string(b"emission\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"emit_color\0")),
    mat_mapping!(MaterialPbrMap::Opacity, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"cutout\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"bump\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"bump_map_amt\0")),
    mat_mapping!(MaterialPbrMap::DisplacementMap, 0, 0, mat_string(b"displacement\0")),
    mat_mapping!(MaterialPbrMap::DisplacementMap, 0, 0, mat_string(b"displacement_map_amt\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceType, 0, 0, mat_string(b"subsurfaceType\0")),
];

// ufbx.c:19751-19759 `ufbxi_3ds_max_physical_material_features`
#[rustfmt::skip]
static E3DS_MAX_PHYSICAL_MATERIAL_FEATURES: [ShaderMapping; 7] = [
    mat_mapping!(MaterialFeature::ThinWalled, 0, 0, mat_string(b"thin_walled\0")),
    mat_mapping!(MaterialFeature::Specular, 0, 0, mat_string(b"material_mode\0")),
    mat_mapping!(MaterialFeature::DiffuseRoughness, 0, 0, mat_string(b"material_mode\0")),
    mat_mapping!(MaterialFeature::TransmissionRoughness, SHADER_FEATURE_INVERTED, 0, mat_string(b"trans_roughness_lock\0")),
    mat_mapping!(MaterialFeature::RoughnessAsGlossiness, 0, 0, mat_string(b"roughness_inv\0")),
    mat_mapping!(MaterialFeature::TransmissionRoughnessAsGlossiness, 0, 0, mat_string(b"trans_roughness_inv\0")),
    mat_mapping!(MaterialFeature::CoatRoughnessAsGlossiness, 0, 0, mat_string(b"coat_roughness_inv\0")),
];

// ufbx.c:19761-19781 `ufbxi_gltf_material_pbr_mapping`
#[rustfmt::skip]
static GLTF_MATERIAL_PBR_MAPPING: [ShaderMapping; 19] = [
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"main|baseColor\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, 0, mat_string(b"main|roughness\0")),
    mat_mapping!(MaterialPbrMap::Metalness, 0, 0, mat_string(b"main|metalness\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"main|normal\0")),
    mat_mapping!(MaterialPbrMap::AmbientOcclusion, 0, 0, mat_string(b"main|ambientOcclusion\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"main|emission\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"main|emissionColor\0")),
    mat_mapping!(MaterialPbrMap::Opacity, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"main|Alpha\0")),
    mat_mapping!(MaterialPbrMap::CoatFactor, 0, 0, mat_string(b"extension|clearcoat\0")),
    mat_mapping!(MaterialPbrMap::CoatRoughness, 0, 0, mat_string(b"extension|clearcoatRoughness\0")),
    mat_mapping!(MaterialPbrMap::CoatNormal, 0, 0, mat_string(b"extension|clearcoatNormal\0")),
    mat_mapping!(MaterialPbrMap::SheenColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"extension|sheenColor\0")),
    mat_mapping!(MaterialPbrMap::SheenRoughness, 0, 0, mat_string(b"extension|sheenRoughness\0")),
    mat_mapping!(MaterialPbrMap::SpecularFactor, 0, 0, mat_string(b"extension|specular\0")),
    mat_mapping!(MaterialPbrMap::SpecularFactor, 0, 0, mat_string(b"extension|Specular\0")),
    mat_mapping!(MaterialPbrMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"extension|specularcolor\0")),
    mat_mapping!(MaterialPbrMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"extension|specularColor\0")),
    mat_mapping!(MaterialPbrMap::TransmissionFactor, 0, 0, mat_string(b"extension|transmission\0")),
    mat_mapping!(MaterialPbrMap::SpecularIor, 0, 0, mat_string(b"extension|indexOfRefraction\0")),
];

// ufbx.c:19783-19827 `ufbxi_openpbr_material_pbr_mapping`
#[rustfmt::skip]
static OPENPBR_MATERIAL_PBR_MAPPING: [ShaderMapping; 43] = [
    mat_mapping!(MaterialPbrMap::BaseFactor, 0, 0, mat_string(b"base_weight\0")),
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"base_color\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, 0, mat_string(b"specular_roughness\0")),
    mat_mapping!(MaterialPbrMap::DiffuseRoughness, 0, 0, mat_string(b"base_diffuse_roughness\0")),
    mat_mapping!(MaterialPbrMap::Metalness, 0, 0, mat_string(b"base_metalness\0")),
    mat_mapping!(MaterialPbrMap::SpecularFactor, 0, 0, mat_string(b"specular_weight\0")),
    mat_mapping!(MaterialPbrMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"specular_color\0")),
    mat_mapping!(MaterialPbrMap::SpecularAnisotropy, 0, 0, mat_string(b"specular_roughness_anisotropy\0")),
    mat_mapping!(MaterialPbrMap::SpecularIor, 0, 0, mat_string(b"specular_ior\0")),
    mat_mapping!(MaterialPbrMap::TransmissionFactor, 0, 0, mat_string(b"transmission_weight\0")),
    mat_mapping!(MaterialPbrMap::TransmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"transmission_color\0")),
    mat_mapping!(MaterialPbrMap::TransmissionDepth, 0, 0, mat_string(b"transmission_depth\0")),
    mat_mapping!(MaterialPbrMap::TransmissionScatter, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"transmission_scatter\0")),
    mat_mapping!(MaterialPbrMap::TransmissionScatterAnisotropy, 0, 0, mat_string(b"transmission_scatter_anisotropy\0")),
    mat_mapping!(MaterialPbrMap::TransmissionDispersion, 0, 0, mat_string(b"transmission_dispersion_scale\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceFactor, 0, 0, mat_string(b"subsurface_weight\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"subsurface_color\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceRadius, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"subsurface_radius_scale\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceScale, 0, 0, mat_string(b"subsurface_radius\0")),
    mat_mapping!(MaterialPbrMap::SubsurfaceAnisotropy, 0, 0, mat_string(b"subsurface_scatter_anisotropy\0")),
    mat_mapping!(MaterialPbrMap::CoatFactor, 0, 0, mat_string(b"coat_weight\0")),
    mat_mapping!(MaterialPbrMap::CoatColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"coat_color\0")),
    mat_mapping!(MaterialPbrMap::CoatRoughness, 0, 0, mat_string(b"coat_roughness\0")),
    mat_mapping!(MaterialPbrMap::CoatAnisotropy, 0, 0, mat_string(b"coat_roughness_anisotropy\0")),
    mat_mapping!(MaterialPbrMap::CoatIor, 0, 0, mat_string(b"coat_ior\0")),
    mat_mapping!(MaterialPbrMap::CoatNormal, 0, 0, mat_string(b"coat_normal_map\0")),
    mat_mapping!(MaterialPbrMap::SheenFactor, 0, 0, mat_string(b"fuzz_weight\0")),
    mat_mapping!(MaterialPbrMap::SheenColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"fuzz_color\0")),
    mat_mapping!(MaterialPbrMap::SheenRoughness, 0, 0, mat_string(b"fuzz_roughness\0")),
    mat_mapping!(MaterialPbrMap::EmissionFactor, 0, 0, mat_string(b"emission_weight\0")),
    mat_mapping!(MaterialPbrMap::EmissionFactor, SHADER_MAPPING_MULTIPLY_VALUE, 0, mat_string(b"emission_luminance\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"emission_color\0")),
    mat_mapping!(MaterialPbrMap::ThinFilmFactor, 0, 0, mat_string(b"thin_film_weight\0")),
    mat_mapping!(MaterialPbrMap::ThinFilmThickness, 0, 0, mat_string(b"thin_film_thickness\0")),
    mat_mapping!(MaterialPbrMap::ThinFilmIor, 0, 0, mat_string(b"thin_film_ior\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"bump\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"bump_map_amt\0")),
    mat_mapping!(MaterialPbrMap::DisplacementMap, 0, 0, mat_string(b"displacement\0")),
    mat_mapping!(MaterialPbrMap::DisplacementMap, 0, 0, mat_string(b"displacement_map_amt\0")),
    mat_mapping!(MaterialPbrMap::CoatNormal, 0, 0, mat_string(b"coat_bump\0")),
    mat_mapping!(MaterialPbrMap::CoatNormal, 0, 0, mat_string(b"coat_bump_map_amt\0")),
    mat_mapping!(MaterialPbrMap::TangentMap, 0, 0, mat_string(b"geometry_tangent_map\0")),
    mat_mapping!(MaterialPbrMap::Opacity, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"geometry_opacity\0")),
];

// ufbx.c:19829-19831 `ufbxi_openpbr_material_features`
#[rustfmt::skip]
static OPENPBR_MATERIAL_FEATURES: [ShaderMapping; 1] = [
    mat_mapping!(MaterialFeature::ThinWalled, 0, 0, mat_string(b"geometry_thin_walled\0")),
];

// ufbx.c:19833-19845 `ufbxi_3ds_max_pbr_metal_rough_pbr_mapping`
#[rustfmt::skip]
static E3DS_MAX_PBR_METAL_ROUGH_PBR_MAPPING: [ShaderMapping; 11] = [
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"base_color\0")),
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"baseColor\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, 0, mat_string(b"roughness\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, 0, mat_string(b"Roughness_Map\0")),
    mat_mapping!(MaterialPbrMap::Metalness, 0, 0, mat_string(b"metalness\0")),
    mat_mapping!(MaterialPbrMap::AmbientOcclusion, 0, 0, mat_string(b"ao\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"norm\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"emit_color\0")),
    mat_mapping!(MaterialPbrMap::DisplacementMap, 0, 0, mat_string(b"displacement\0")),
    mat_mapping!(MaterialPbrMap::DisplacementMap, 0, 0, mat_string(b"displacement_amt\0")),
    mat_mapping!(MaterialPbrMap::Opacity, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"opacity\0")),
];

// ufbx.c:19847-19859 `ufbxi_3ds_max_pbr_spec_gloss_pbr_mapping`
#[rustfmt::skip]
static E3DS_MAX_PBR_SPEC_GLOSS_PBR_MAPPING: [ShaderMapping; 11] = [
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"base_color\0")),
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"baseColor\0")),
    mat_mapping!(MaterialPbrMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"Specular\0")),
    mat_mapping!(MaterialPbrMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"specular\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, 0, mat_string(b"glossiness\0")),
    mat_mapping!(MaterialPbrMap::AmbientOcclusion, 0, 0, mat_string(b"ao\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"norm\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"emit_color\0")),
    mat_mapping!(MaterialPbrMap::DisplacementMap, 0, 0, mat_string(b"displacement\0")),
    mat_mapping!(MaterialPbrMap::DisplacementMap, 0, 0, mat_string(b"displacement_amt\0")),
    mat_mapping!(MaterialPbrMap::Opacity, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"opacity\0")),
];

// ufbx.c:19861-19863 `ufbxi_3ds_max_pbr_features`
#[rustfmt::skip]
static E3DS_MAX_PBR_FEATURES: [ShaderMapping; 1] = [
    mat_mapping!(MaterialFeature::RoughnessAsGlossiness, SHADER_FEATURE_IF_AROUND_1, 0, mat_string(b"useGlossiness\0")),
];

// ufbx.c:19865-19873 `ufbxi_gltf_material_features`
#[rustfmt::skip]
static GLTF_MATERIAL_FEATURES: [ShaderMapping; 7] = [
    mat_mapping!(MaterialFeature::DoubleSided, 0, 0, mat_string(b"main|DoubleSided\0")),
    mat_mapping!(MaterialFeature::Sheen, 0, 0, mat_string(b"extension|enableSheen\0")),
    mat_mapping!(MaterialFeature::Coat, 0, 0, mat_string(b"extension|enableClearCoat\0")),
    mat_mapping!(MaterialFeature::Transmission, 0, 0, mat_string(b"extension|enableTransmission\0")),
    mat_mapping!(MaterialFeature::Ior, 0, 0, mat_string(b"extension|enableIndexOfRefraction\0")),
    mat_mapping!(MaterialFeature::Specular, 0, 0, mat_string(b"extension|enableSpecular\0")),
    mat_mapping!(MaterialFeature::Unlit, 0, 0, mat_string(b"extension|unlit\0")),
];

// ufbx.c:19877-19886 `ufbxi_shaderfx_graph_pbr_mapping`
// NOTE: These are just the names used by the standard PBS "preset".
// In _theory_ we could walk ShaderGraph but that's a bit out of scope for ufbx.
#[rustfmt::skip]
static SHADERFX_GRAPH_PBR_MAPPING: [ShaderMapping; 8] = [
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"color\0")),
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"base_color\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, 0, mat_string(b"roughness\0")),
    mat_mapping!(MaterialPbrMap::Metalness, 0, 0, mat_string(b"metallic\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"normal\0")),
    mat_mapping!(MaterialPbrMap::EmissionFactor, 0, 0, mat_string(b"emissive_intensity\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"emissive\0")),
    mat_mapping!(MaterialPbrMap::AmbientOcclusion, 0, 0, mat_string(b"ao\0")),
];

// ufbx.c:19888-19897 `ufbxi_blender_phong_shader_pbr_mapping`
#[rustfmt::skip]
static BLENDER_PHONG_SHADER_PBR_MAPPING: [ShaderMapping; 8] = [
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"DiffuseColor\0")),
    mat_mapping!(MaterialPbrMap::Opacity, SHADER_MAPPING_WIDEN_TO_RGB, MatTransform::BlenderOpacity, mat_string(b"TransparencyFactor\0")),
    mat_mapping!(MaterialPbrMap::EmissionFactor, 0, 0, mat_string(b"EmissiveFactor\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1, 0, mat_string(b"EmissiveColor\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, MatTransform::BlenderShininess, mat_string(b"Shininess\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, MatTransform::BlenderShininess, mat_string(b"ShininessExponent\0")),
    mat_mapping!(MaterialPbrMap::Metalness, 0, 0, mat_string(b"ReflectionFactor\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"NormalMap\0")),
];

// ufbx.c:19899-19918 `ufbxi_obj_pbr_mapping`
#[rustfmt::skip]
static OBJ_PBR_MAPPING: [ShaderMapping; 18] = [
    mat_mapping!(MaterialPbrMap::BaseColor, SHADER_MAPPING_DEFAULT_W_1 | SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"Kd\0")),
    mat_mapping!(MaterialPbrMap::SpecularColor, SHADER_MAPPING_DEFAULT_W_1 | SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"Ks\0")),
    mat_mapping!(MaterialPbrMap::EmissionColor, SHADER_MAPPING_DEFAULT_W_1 | SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"Ke\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, MatTransform::UnknownShininess, mat_string(b"Ns\0")),
    mat_mapping!(MaterialPbrMap::Roughness, 0, 0, mat_string(b"Pr\0")),
    mat_mapping!(MaterialPbrMap::SpecularIor, 0, 0, mat_string(b"Ni\0")),
    mat_mapping!(MaterialPbrMap::Metalness, 0, 0, mat_string(b"Pm\0")),
    mat_mapping!(MaterialPbrMap::Opacity, SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"d\0")),
    mat_mapping!(MaterialPbrMap::TransmissionColor, SHADER_MAPPING_DEFAULT_W_1 | SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"Tf\0")),
    mat_mapping!(MaterialPbrMap::DisplacementMap, 0, 0, mat_string(b"disp\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"bump\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"Bump\0")),
    mat_mapping!(MaterialPbrMap::NormalMap, 0, 0, mat_string(b"norm\0")),
    mat_mapping!(MaterialPbrMap::SheenColor, SHADER_MAPPING_DEFAULT_W_1 | SHADER_MAPPING_WIDEN_TO_RGB, 0, mat_string(b"Ps\0")),
    mat_mapping!(MaterialPbrMap::CoatFactor, 0, 0, mat_string(b"Pc\0")),
    mat_mapping!(MaterialPbrMap::CoatRoughness, 0, 0, mat_string(b"Pcr\0")),
    mat_mapping!(MaterialPbrMap::SpecularAnisotropy, 0, 0, mat_string(b"aniso\0")),
    mat_mapping!(MaterialPbrMap::SpecularRotation, 0, 0, mat_string(b"anisor\0")),
];

// ufbx.c:19920-19930 `ufbxi_obj_features`
#[rustfmt::skip]
static OBJ_FEATURES: [ShaderMapping; 9] = [
    mat_mapping!(MaterialFeature::Pbr, SHADER_FEATURE_IF_EXISTS_OR_TEXTURE, 0, mat_string(b"Pr\0")),
    mat_mapping!(MaterialFeature::Pbr, SHADER_FEATURE_IF_EXISTS_OR_TEXTURE, 0, mat_string(b"Pm\0")),
    mat_mapping!(MaterialFeature::Sheen, SHADER_FEATURE_IF_EXISTS_OR_TEXTURE, 0, mat_string(b"Ps\0")),
    mat_mapping!(MaterialFeature::Coat, SHADER_FEATURE_IF_EXISTS_OR_TEXTURE, 0, mat_string(b"Pc\0")),
    mat_mapping!(MaterialFeature::Metalness, SHADER_FEATURE_IF_EXISTS_OR_TEXTURE, 0, mat_string(b"Pm\0")),
    mat_mapping!(MaterialFeature::Ior, SHADER_FEATURE_IF_EXISTS_OR_TEXTURE, 0, mat_string(b"Ni\0")),
    mat_mapping!(MaterialFeature::Opacity, SHADER_FEATURE_IF_EXISTS_OR_TEXTURE, 0, mat_string(b"d\0")),
    mat_mapping!(MaterialFeature::Transmission, SHADER_FEATURE_IF_EXISTS_OR_TEXTURE, 0, mat_string(b"Tf\0")),
    mat_mapping!(MaterialFeature::Emission, SHADER_FEATURE_IF_EXISTS_OR_TEXTURE, 0, mat_string(b"Ke\0")),
];

// ufbx.c:19932-19953 (anonymous `enum { UFBXI_MAT_* }`)
// C: `int` enumerators; every use site is `(uint32_t)(... | ...)` in
// `ufbxi_shader_pbr_mappings`, so they are declared `u32` here and the cast
// collapses. `ufbx_material_feature_flags` bit positions.
pub(crate) const MAT_PBR: u32 = 1 << MaterialFeature::Pbr as u32;
pub(crate) const MAT_METALNESS: u32 = 1 << MaterialFeature::Metalness as u32;
pub(crate) const MAT_DIFFUSE: u32 = 1 << MaterialFeature::Diffuse as u32;
pub(crate) const MAT_SPECULAR: u32 = 1 << MaterialFeature::Specular as u32;
pub(crate) const MAT_EMISSION: u32 = 1 << MaterialFeature::Emission as u32;
pub(crate) const MAT_COAT: u32 = 1 << MaterialFeature::Coat as u32;
pub(crate) const MAT_SHEEN: u32 = 1 << MaterialFeature::Sheen as u32;
pub(crate) const MAT_TRANSMISSION: u32 = 1 << MaterialFeature::Transmission as u32;
pub(crate) const MAT_OPACITY: u32 = 1 << MaterialFeature::Opacity as u32;
pub(crate) const MAT_AMBIENT_OCCLUSION: u32 = 1 << MaterialFeature::AmbientOcclusion as u32;
// C-parity: the following `UFBXI_MAT_*` enumerators (ufbx.c:19943-19952) mirror
// the full `ufbx_material_feature_flags` bit set but are never referenced in
// ufbx.c — no shader mapping table sets them. C does not warn on unreferenced
// enumerators; they are kept so the bit set stays 1:1 with the public enum.
#[allow(dead_code)]
pub(crate) const MAT_MATTE: u32 = 1 << MaterialFeature::Matte as u32;
#[allow(dead_code)]
pub(crate) const MAT_UNLIT: u32 = 1 << MaterialFeature::Unlit as u32;
pub(crate) const MAT_IOR: u32 = 1 << MaterialFeature::Ior as u32;
pub(crate) const MAT_DIFFUSE_ROUGHNESS: u32 = 1 << MaterialFeature::DiffuseRoughness as u32;
#[allow(dead_code)]
pub(crate) const MAT_TRANSMISSION_ROUGHNESS: u32 =
    1 << MaterialFeature::TransmissionRoughness as u32;
#[allow(dead_code)]
pub(crate) const MAT_THIN_WALLED: u32 = 1 << MaterialFeature::ThinWalled as u32;
#[allow(dead_code)]
pub(crate) const MAT_CAUSTICS: u32 = 1 << MaterialFeature::Caustics as u32;
#[allow(dead_code)]
pub(crate) const MAT_EXIT_TO_BACKGROUND: u32 = 1 << MaterialFeature::ExitToBackground as u32;
#[allow(dead_code)]
pub(crate) const MAT_INTERNAL_REFLECTIONS: u32 = 1 << MaterialFeature::InternalReflections as u32;
#[allow(dead_code)]
pub(crate) const MAT_DOUBLE_SIDED: u32 = 1 << MaterialFeature::DoubleSided as u32;

// C: `{ NULL, 0 }` — the zero-initialized `ufbx_string` the tables below use
// for absent texture prefixes/suffixes. NOT `ufbx_empty_string`, which points
// at `ufbxi_empty_char`; the consumers test `length > 0`, but the pointer is
// observable if that ever changes.
const NULL_STRING: &[u8] = b"";

// ufbx.c:19955-20037 `ufbxi_shader_pbr_mappings`
// C omits the trailing `ufbx_string` members in most entries; C aggregate
// initialization zero-fills them, which is spelled out as `NULL_STRING` here.
// `#[rustfmt::skip]`: keeps the `default_features` feature-bit lists broken
// where C breaks them instead of one bit per line.
#[rustfmt::skip]
static SHADER_PBR_MAPPINGS: [ShaderMappingList; 13] = [
    // UFBX_SHADER_UNKNOWN
    ShaderMappingList {
        data: &FBX_PHONG_SHADER_PBR_MAPPING,
        features: &[],
        default_features: MAT_DIFFUSE | MAT_SPECULAR | MAT_EMISSION | MAT_TRANSMISSION,
        texture_prefix: NULL_STRING,
        texture_suffix: NULL_STRING,
        texture_enabled_prefix: NULL_STRING,
        texture_enabled_suffix: NULL_STRING,
    },
    // UFBX_SHADER_FBX_LAMBERT
    ShaderMappingList {
        data: &FBX_LAMBERT_SHADER_PBR_MAPPING,
        features: &[],
        default_features: MAT_DIFFUSE | MAT_EMISSION | MAT_TRANSMISSION,
        texture_prefix: NULL_STRING,
        texture_suffix: NULL_STRING,
        texture_enabled_prefix: NULL_STRING,
        texture_enabled_suffix: NULL_STRING,
    },
    // UFBX_SHADER_FBX_PHONG
    ShaderMappingList {
        data: &FBX_PHONG_SHADER_PBR_MAPPING,
        features: &[],
        default_features: MAT_DIFFUSE | MAT_SPECULAR | MAT_EMISSION | MAT_TRANSMISSION,
        texture_prefix: NULL_STRING,
        texture_suffix: NULL_STRING,
        texture_enabled_prefix: NULL_STRING,
        texture_enabled_suffix: NULL_STRING,
    },
    // UFBX_SHADER_OSL_STANDARD_SURFACE
    ShaderMappingList {
        data: &OSL_STANDARD_SHADER_PBR_MAPPING,
        features: &OSL_STANDARD_SHADER_FEATURES,
        default_features: MAT_PBR | MAT_METALNESS | MAT_DIFFUSE | MAT_SPECULAR | MAT_COAT
            | MAT_SHEEN | MAT_TRANSMISSION | MAT_OPACITY | MAT_IOR | MAT_DIFFUSE_ROUGHNESS,
        texture_prefix: NULL_STRING,
        texture_suffix: NULL_STRING,
        texture_enabled_prefix: NULL_STRING,
        texture_enabled_suffix: NULL_STRING,
    },
    // UFBX_SHADER_ARNOLD_STANDARD_SURFACE
    ShaderMappingList {
        data: &ARNOLD_SHADER_PBR_MAPPING,
        features: &ARNOLD_SHADER_FEATURES,
        default_features: MAT_PBR | MAT_METALNESS | MAT_DIFFUSE | MAT_SPECULAR | MAT_COAT
            | MAT_SHEEN | MAT_TRANSMISSION | MAT_OPACITY | MAT_IOR | MAT_DIFFUSE_ROUGHNESS,
        texture_prefix: NULL_STRING,
        texture_suffix: NULL_STRING,
        texture_enabled_prefix: NULL_STRING,
        texture_enabled_suffix: NULL_STRING,
    },
    // UFBX_SHADER_3DS_MAX_PHYSICAL_MATERIAL
    ShaderMappingList {
        data: &E3DS_MAX_PHYSICAL_MATERIAL_PBR_MAPPING,
        features: &E3DS_MAX_PHYSICAL_MATERIAL_FEATURES,
        default_features: MAT_PBR | MAT_METALNESS | MAT_DIFFUSE | MAT_COAT
            | MAT_SHEEN | MAT_TRANSMISSION | MAT_OPACITY | MAT_IOR,
        texture_prefix: NULL_STRING,
        texture_suffix: b"_map", // texture_prefix/suffix
        texture_enabled_prefix: NULL_STRING,
        texture_enabled_suffix: b"_map_on", // texture_enabled_prefix/suffix
    },
    // UFBX_SHADER_3DS_MAX_PBR_METAL_ROUGH
    ShaderMappingList {
        data: &E3DS_MAX_PBR_METAL_ROUGH_PBR_MAPPING,
        features: &E3DS_MAX_PBR_FEATURES,
        default_features: MAT_PBR | MAT_METALNESS | MAT_DIFFUSE | MAT_OPACITY,
        texture_prefix: NULL_STRING,
        texture_suffix: b"_map", // texture_prefix/suffix
        texture_enabled_prefix: NULL_STRING,
        texture_enabled_suffix: NULL_STRING, // texture_enabled_prefix/suffix
    },
    // UFBX_SHADER_3DS_MAX_PBR_SPEC_GLOSS
    ShaderMappingList {
        data: &E3DS_MAX_PBR_SPEC_GLOSS_PBR_MAPPING,
        features: &E3DS_MAX_PBR_FEATURES,
        default_features: MAT_PBR | MAT_SPECULAR | MAT_DIFFUSE | MAT_OPACITY,
        texture_prefix: NULL_STRING,
        texture_suffix: b"_map", // texture_prefix/suffix
        texture_enabled_prefix: NULL_STRING,
        texture_enabled_suffix: NULL_STRING, // texture_enabled_prefix/suffix
    },
    // UFBX_SHADER_GLTF_MATERIAL
    ShaderMappingList {
        data: &GLTF_MATERIAL_PBR_MAPPING,
        features: &GLTF_MATERIAL_FEATURES,
        default_features: MAT_PBR | MAT_METALNESS | MAT_DIFFUSE | MAT_EMISSION | MAT_OPACITY | MAT_AMBIENT_OCCLUSION,
        texture_prefix: NULL_STRING,
        texture_suffix: b"Map", // texture_prefix/suffix
        texture_enabled_prefix: NULL_STRING,
        texture_enabled_suffix: NULL_STRING, // texture_enabled_prefix/suffix
    },
    // UFBX_SHADER_OPENPBR_MATERIAL
    ShaderMappingList {
        data: &OPENPBR_MATERIAL_PBR_MAPPING,
        features: &OPENPBR_MATERIAL_FEATURES,
        default_features: MAT_PBR | MAT_METALNESS | MAT_DIFFUSE | MAT_SPECULAR | MAT_COAT
            | MAT_SHEEN | MAT_TRANSMISSION | MAT_OPACITY | MAT_IOR | MAT_DIFFUSE_ROUGHNESS,
        texture_prefix: NULL_STRING,
        texture_suffix: b"_map", // texture_prefix/suffix
        texture_enabled_prefix: NULL_STRING,
        texture_enabled_suffix: b"_map_on", // texture_enabled_prefix/suffix
    },
    // UFBX_SHADER_SHADERFX_GRAPH
    ShaderMappingList {
        data: &SHADERFX_GRAPH_PBR_MAPPING,
        features: &[],
        default_features: MAT_PBR | MAT_METALNESS | MAT_DIFFUSE | MAT_EMISSION | MAT_AMBIENT_OCCLUSION,
        texture_prefix: b"TEX_",
        texture_suffix: b"_map", // texture_prefix/suffix
        texture_enabled_prefix: b"use_",
        texture_enabled_suffix: b"_map", // texture_enabled_prefix/suffix
    },
    // UFBX_SHADER_BLENDER_PHONG
    ShaderMappingList {
        data: &BLENDER_PHONG_SHADER_PBR_MAPPING,
        features: &[],
        default_features: MAT_PBR | MAT_METALNESS | MAT_DIFFUSE | MAT_EMISSION,
        texture_prefix: NULL_STRING,
        texture_suffix: NULL_STRING,
        texture_enabled_prefix: NULL_STRING,
        texture_enabled_suffix: NULL_STRING,
    },
    // UFBX_SHADER_WAVEFRONT_MTL
    ShaderMappingList {
        data: &OBJ_PBR_MAPPING,
        features: &OBJ_FEATURES,
        default_features: MAT_DIFFUSE | MAT_SPECULAR,
        texture_prefix: NULL_STRING,
        texture_suffix: NULL_STRING,
        texture_enabled_prefix: NULL_STRING,
        texture_enabled_suffix: NULL_STRING,
    },
];

// ufbx.c:20039 `ufbx_static_assert(shader_pbr_mapping_list, ufbxi_arraycount(ufbxi_shader_pbr_mappings) == UFBX_SHADER_TYPE_COUNT);`
const _: () = assert!(SHADER_PBR_MAPPINGS.len() == SHADER_TYPE_COUNT);

// ufbx.c:20041-20046 `enum { UFBXI_MAPPING_FETCH_* }`
// C: an anonymous bit-flag enum; the values are passed as the `uint32_t flags`
// argument of `ufbxi_fetch_mapping_maps()`.
pub(crate) const MAPPING_FETCH_VALUE: u32 = 0x1;
pub(crate) const MAPPING_FETCH_TEXTURE: u32 = 0x2;
pub(crate) const MAPPING_FETCH_TEXTURE_ENABLED: u32 = 0x4;
pub(crate) const MAPPING_FETCH_FEATURE: u32 = 0x8;

// ufbx.c:20048-20173 `ufbxi_fetch_mapping_maps`
#[inline(never)]
pub(crate) fn fetch_mapping_maps(
    material: &MaterialView,
    maps: Run<'_, MaterialMap>,
    features: Run<'_, MaterialFeatureInfo>,
    shader: Option<&View<Shader, Const>>,
    mappings: &[ShaderMapping],
    prefix: &[u8],
    prefix2: &[u8],
    suffix: &[u8],
    flags: u32,
) {
    let mut combined_name: [u8; 512] = [0; 512]; // ufbxi_uninit

    // C: `ufbxi_for(const ufbxi_shader_mapping, mapping, mappings, count)`
    for mapping in mappings {
        let mut prop_name: &[u8] = mapping.prop;
        if !prefix.is_empty() || !prefix2.is_empty() || !suffix.is_empty() {
            if prop_name.len() + prefix.len() + prefix2.len() + suffix.len() <= combined_name.len()
            {
                let mut dst: usize = 0;

                // C: `if (part.length > 0) { memcpy(dst, part.data, part.length); dst += part.length; }`
                for part in [prefix, prefix2, prop_name, suffix] {
                    combined_name[dst..dst + part.len()].copy_from_slice(part);
                    dst += part.len();
                }

                prop_name = &combined_name[..dst];
            }
        }

        let bindings: List<ShaderPropBinding> = find_shader_prop_bindings_len(shader, prop_name);
        // C points an empty `bindings` at a local `identity_binding` whose
        // `material_prop` is `prop_name`; here that single name is selected below.
        let num_bindings: usize = max_sz(bindings.count, 1);

        let mapping_flags: u32 = mapping.flags as u32;
        // C: `ufbxi_for_list(ufbx_shader_prop_binding, binding, bindings)`
        let binding_run =
            Run::from_list(View::<List<ShaderPropBinding>, Const>::from_ref(&bindings));
        for binding_ix in 0..num_bindings {
            let name_bytes: &[u8] = if bindings.count == 0 {
                prop_name
            } else {
                binding_run.at(binding_ix).material_prop_view().bytes()
            };

            // C: `ufbx_find_prop_len(&material->props, ...)` — the material's
            // own property table, projected in place out of the element view;
            // every access through `prop` below is a read.
            let prop: Option<&View<Prop>> = find_prop_len(material.props_view(), name_bytes);
            if (flags & MAPPING_FETCH_FEATURE) != 0 {
                let feature: &View<MaterialFeatureInfo> = features.at(mapping.index as usize);
                // C: `if (prop && prop->type != UFBX_PROP_REFERENCE)`
                if let Some(prop) = prop.filter(|p| p.type_() != PropType::Reference) {
                    feature.set_enabled(prop.value_int() != 0);
                    feature.set_is_explicit(true);
                    if (mapping_flags & SHADER_FEATURE_IF_AROUND_1 as u32) != 0 {
                        // C-parity: `prop->value_real` is the `ufbx_prop` value
                        // union's first real (`value_vec4.x` here).
                        feature.set_enabled(
                            prop.value_vec4().x >= 0.5f32 as Real
                                && prop.value_vec4().x <= 1.5f32 as Real,
                        );
                    }
                    if (mapping_flags & SHADER_FEATURE_INVERTED as u32) != 0 {
                        feature.set_enabled(!feature.enabled());
                    }
                    if (mapping_flags & SHADER_FEATURE_IF_EXISTS as u32) != 0 {
                        feature.set_enabled(true);
                    }
                }
                if (mapping_flags & SHADER_FEATURE_IF_TEXTURE as u32) != 0 {
                    if find_prop_texture_entry(Some(material), name_bytes).is_some() {
                        feature.set_enabled(true);
                    }
                }
                continue;
            }

            // C: `ufbx_material_map *map = &maps[mapping->index];`
            let map: &MaterialMapView = maps.at(mapping.index as usize);

            if (flags & MAPPING_FETCH_VALUE) != 0 {
                // C: `if (prop && prop->type != UFBX_PROP_REFERENCE)`
                if let Some(prop) = prop.filter(|p| p.type_() != PropType::Reference) {
                    if (mapping.flags & SHADER_MAPPING_MULTIPLY_VALUE) != 0 {
                        // C: `ufbxi_f64_to_i64(map->value_vec4.x)` — the real
                        // argument promotes to double at the call.
                        let value_vec4 = map.value_vec4_view();
                        value_vec4.set_x(value_vec4.x() * prop.value_vec4_view().x());
                        map.set_value_int(f64_to_i64(as_f64!(map.value_vec4().x)));
                    } else {
                        map.set_value_vec4(prop.value_vec4());
                        map.set_value_int(prop.value_int());
                    }
                    map.set_has_value(true);
                    if mapping.transform != 0 {
                        // `mapping->transform` is a `MatTransform` discriminant
                        // below `MatTransform::Count`, and `MAT_TRANSFORM_FNS`
                        // holds a `Some` at every index above the identity
                        // slot 0, which the `!= 0` test excludes.
                        let transform_fn: MatTransformFn = MAT_TRANSFORM_FNS
                            [mapping.transform as usize]
                            .expect("material transform fn");
                        transform_fn(map.value_vec4_view());
                    }

                    let prop_flags: u32 = prop.flags().raw();
                    if (mapping.flags & SHADER_MAPPING_DEFAULT_W_1) != 0
                        && (prop_flags & PropFlags::VALUE_VEC4.raw()) == 0
                    {
                        map.value_vec4_view().set_w(1.0f32 as Real);
                    }
                    if (mapping.flags & SHADER_MAPPING_WIDEN_TO_RGB) != 0
                        && (prop_flags & PropFlags::VALUE_REAL.raw()) != 0
                    {
                        // C-parity: `map->value_vec3` is the `ufbx_material_map`
                        // value union's 3-real view; the generated struct keeps
                        // only `value_vec4`, whose x/y/z overlay it exactly.
                        let value_vec4 = map.value_vec4_view();
                        value_vec4.set_y(value_vec4.x());
                        value_vec4.set_z(value_vec4.x());
                    }
                    if (prop_flags & PropFlags::VALUE_REAL.raw()) != 0 {
                        map.set_value_components(1);
                    } else if (prop_flags & PropFlags::VALUE_VEC2.raw()) != 0 {
                        map.set_value_components(2);
                    } else if (prop_flags & PropFlags::VALUE_VEC3.raw()) != 0 {
                        map.set_value_components(3);
                    } else if (prop_flags & PropFlags::VALUE_VEC4.raw()) != 0 {
                        map.set_value_components(4);
                    } else {
                        map.set_value_components(0);
                    }
                }
            }

            if (flags & MAPPING_FETCH_TEXTURE) != 0 {
                if let Some(entry) = find_prop_texture_entry(Some(material), name_bytes) {
                    map.set_texture(Some(entry.texture()));
                    map.set_texture_enabled(true);
                }
            }

            if (flags & MAPPING_FETCH_TEXTURE_ENABLED) != 0 {
                if let Some(prop) = prop {
                    map.set_texture_enabled(prop.value_int() != 0);
                }
            }
        }
    }
}

// ufbx.c:20175-20186 `ufbxi_update_factor`
#[inline(never)]
pub(crate) fn update_factor(factor_map: &MaterialMapView, color_map: &MaterialMapView) {
    if !factor_map.has_value() {
        if color_map.has_value() && !is_vec4_zero(color_map.value_vec4()) {
            // C-parity: `factor_map->value_real` is the value union's first
            // real (`value_vec4.x` in the generated struct).
            factor_map.value_vec4_view().set_x(1.0f32 as Real);
            factor_map.set_value_int(1);
        } else {
            factor_map.value_vec4_view().set_x(0.0f32 as Real);
            factor_map.set_value_int(0);
        }
    }
}

// Some material modes have toggleable roughness/glossiness mode, we read it initially
// always as roughness and if a matching feature such as `roughness_as_glossiness` is set
// we transfer the data into the glossiness and invert the roughness.
// (ufbx.c:20188-20195 `ufbxi_glossiness_remap`)
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct GlossinessRemap {
    pub feature: u8,
    pub roughness_map: u8,
    pub glossiness_map: u8,
}

// ufbx.c:20197-20201 `ufbxi_glossiness_remaps`
#[rustfmt::skip]
static GLOSSINESS_REMAPS: [GlossinessRemap; 3] = [
    GlossinessRemap { feature: MaterialFeature::RoughnessAsGlossiness as u8, roughness_map: MaterialPbrMap::Roughness as u8, glossiness_map: MaterialPbrMap::Glossiness as u8 },
    GlossinessRemap { feature: MaterialFeature::CoatRoughnessAsGlossiness as u8, roughness_map: MaterialPbrMap::CoatRoughness as u8, glossiness_map: MaterialPbrMap::CoatGlossiness as u8 },
    GlossinessRemap { feature: MaterialFeature::TransmissionRoughnessAsGlossiness as u8, roughness_map: MaterialPbrMap::TransmissionRoughness as u8, glossiness_map: MaterialPbrMap::TransmissionGlossiness as u8 },
];

// ufbx.h:2512 `UFBX_ENUM_TYPE(ufbx_material_feature, UFBX_MATERIAL_FEATURE, UFBX_MATERIAL_FEATURE_TRANSMISSION_ROUGHNESS_AS_GLOSSINESS);`
// expanding via ufbx.h:235-236 to
// `enum { UFBX_MATERIAL_FEATURE_COUNT = UFBX_MATERIAL_FEATURE_TRANSMISSION_ROUGHNESS_AS_GLOSSINESS + 1 }`
// (same hand-duplication as `SHADER_TYPE_COUNT` above).
pub(crate) const MATERIAL_FEATURE_COUNT: u32 =
    MaterialFeature::TransmissionRoughnessAsGlossiness as u32 + 1;

// ufbx.h:2417 `UFBX_ENUM_TYPE(ufbx_material_fbx_map, UFBX_MATERIAL_FBX_MAP, UFBX_MATERIAL_FBX_VECTOR_DISPLACEMENT);`
pub(crate) const MATERIAL_FBX_MAP_COUNT: usize = MaterialFbxMap::VectorDisplacement as usize + 1;
// ufbx.h:2481 `UFBX_ENUM_TYPE(ufbx_material_pbr_map, UFBX_MATERIAL_PBR_MAP, UFBX_MATERIAL_PBR_TRANSMISSION_GLOSSINESS);`
pub(crate) const MATERIAL_PBR_MAP_COUNT: usize =
    MaterialPbrMap::TransmissionGlossiness as usize + 1;

// Layout pin for the flat `maps[]` / `features[]` union members of
// `ufbx_material_fbx_maps` (ufbx.h:2514-2540), `ufbx_material_pbr_maps`
// (2541-2603) and `ufbx_material_features` (2605-2634): the generator emits
// only the named-member struct arm, so `ufbxi_fetch_maps` recovers the array
// view by casting the whole aggregate (PORTING.md "Unions and flexible array
// members" — overlays stay overlays, pinned by a const assert).
const _: () =
    assert!(size_of::<MaterialFbxMaps>() == size_of::<MaterialMap>() * MATERIAL_FBX_MAP_COUNT);
const _: () =
    assert!(size_of::<MaterialPbrMaps>() == size_of::<MaterialMap>() * MATERIAL_PBR_MAP_COUNT);
const _: () = assert!(
    size_of::<MaterialFeatures>()
        == size_of::<MaterialFeatureInfo>() * MATERIAL_FEATURE_COUNT as usize
);

// The named `ufbx_material_map` members of the two aggregates that
// `ufbxi_fetch_maps` (ufbx.c:20260-20277) touches by name: the
// `ufbxi_update_factor` pairs and the three maps of the transmission-roughness
// patch. Each projects one member of the aggregate in place.
impl crate::native::view::View<MaterialFbxMaps> {
    #[inline(always)]
    pub(crate) fn diffuse_factor_view(&self) -> &MaterialMapView {
        view_project!(self, diffuse_factor)
    }
    #[inline(always)]
    pub(crate) fn diffuse_color_view(&self) -> &MaterialMapView {
        view_project!(self, diffuse_color)
    }
    #[inline(always)]
    pub(crate) fn specular_factor_view(&self) -> &MaterialMapView {
        view_project!(self, specular_factor)
    }
    #[inline(always)]
    pub(crate) fn specular_color_view(&self) -> &MaterialMapView {
        view_project!(self, specular_color)
    }
    #[inline(always)]
    pub(crate) fn reflection_factor_view(&self) -> &MaterialMapView {
        view_project!(self, reflection_factor)
    }
    #[inline(always)]
    pub(crate) fn reflection_color_view(&self) -> &MaterialMapView {
        view_project!(self, reflection_color)
    }
    #[inline(always)]
    pub(crate) fn transparency_factor_view(&self) -> &MaterialMapView {
        view_project!(self, transparency_factor)
    }
    #[inline(always)]
    pub(crate) fn transparency_color_view(&self) -> &MaterialMapView {
        view_project!(self, transparency_color)
    }
    #[inline(always)]
    pub(crate) fn emission_factor_view(&self) -> &MaterialMapView {
        view_project!(self, emission_factor)
    }
    #[inline(always)]
    pub(crate) fn emission_color_view(&self) -> &MaterialMapView {
        view_project!(self, emission_color)
    }
    #[inline(always)]
    pub(crate) fn ambient_factor_view(&self) -> &MaterialMapView {
        view_project!(self, ambient_factor)
    }
    #[inline(always)]
    pub(crate) fn ambient_color_view(&self) -> &MaterialMapView {
        view_project!(self, ambient_color)
    }
}

// As above, for the PBR aggregate.
impl crate::native::view::View<MaterialPbrMaps> {
    #[inline(always)]
    pub(crate) fn base_factor_view(&self) -> &MaterialMapView {
        view_project!(self, base_factor)
    }
    #[inline(always)]
    pub(crate) fn base_color_view(&self) -> &MaterialMapView {
        view_project!(self, base_color)
    }
    #[inline(always)]
    pub(crate) fn roughness_view(&self) -> &MaterialMapView {
        view_project!(self, roughness)
    }
    #[inline(always)]
    pub(crate) fn specular_factor_view(&self) -> &MaterialMapView {
        view_project!(self, specular_factor)
    }
    #[inline(always)]
    pub(crate) fn specular_color_view(&self) -> &MaterialMapView {
        view_project!(self, specular_color)
    }
    #[inline(always)]
    pub(crate) fn transmission_factor_view(&self) -> &MaterialMapView {
        view_project!(self, transmission_factor)
    }
    #[inline(always)]
    pub(crate) fn transmission_color_view(&self) -> &MaterialMapView {
        view_project!(self, transmission_color)
    }
    #[inline(always)]
    pub(crate) fn transmission_roughness_view(&self) -> &MaterialMapView {
        view_project!(self, transmission_roughness)
    }
    #[inline(always)]
    pub(crate) fn transmission_extra_roughness_view(&self) -> &MaterialMapView {
        view_project!(self, transmission_extra_roughness)
    }
    #[inline(always)]
    pub(crate) fn sheen_factor_view(&self) -> &MaterialMapView {
        view_project!(self, sheen_factor)
    }
    #[inline(always)]
    pub(crate) fn sheen_color_view(&self) -> &MaterialMapView {
        view_project!(self, sheen_color)
    }
    #[inline(always)]
    pub(crate) fn thin_film_factor_view(&self) -> &MaterialMapView {
        view_project!(self, thin_film_factor)
    }
    #[inline(always)]
    pub(crate) fn thin_film_thickness_view(&self) -> &MaterialMapView {
        view_project!(self, thin_film_thickness)
    }
    #[inline(always)]
    pub(crate) fn emission_factor_view(&self) -> &MaterialMapView {
        view_project!(self, emission_factor)
    }
    #[inline(always)]
    pub(crate) fn emission_color_view(&self) -> &MaterialMapView {
        view_project!(self, emission_color)
    }
}

// `ufbxi_fetch_maps` (ufbx.c:20203) reaches the material's three map/feature
// aggregates two ways: as the flat arrays the `ufbxi_fetch_mapping_maps` calls
// take (the union arm pinned by the const asserts above, recovered from the
// generated `*_raw()` projections) and as the named members
// `ufbxi_update_factor` and the glossiness remap touch. The named members
// project in place; the two indexed entries are bounds-checked against the
// pinned array length.
impl crate::native::view::View<Material> {
    #[inline(always)]
    pub(crate) fn fbx_view(&self) -> &View<MaterialFbxMaps> {
        view_project!(self, fbx)
    }
    #[inline(always)]
    pub(crate) fn features_view(&self) -> &View<MaterialFeatures> {
        view_project!(self, features)
    }
    #[inline(always)]
    pub(crate) fn pbr_view(&self) -> &View<MaterialPbrMaps> {
        view_project!(self, pbr)
    }
    // C: `material->fbx.maps` — the union's array arm.
    #[inline(always)]
    pub(crate) fn fbx_maps_run(&self) -> Run<'_, MaterialMap> {
        // SAFETY: the material's own `fbx` member, whose array arm is a flat run of
        // `MATERIAL_FBX_MAP_COUNT` maps (const assert above).
        unsafe { Run::from_raw_parts(self.fbx_raw() as *mut MaterialMap, MATERIAL_FBX_MAP_COUNT) }
    }
    // C: `material->pbr.maps`.
    #[inline(always)]
    pub(crate) fn pbr_maps_run(&self) -> Run<'_, MaterialMap> {
        // SAFETY: as `fbx_maps_run`, for `pbr`.
        unsafe { Run::from_raw_parts(self.pbr_raw() as *mut MaterialMap, MATERIAL_PBR_MAP_COUNT) }
    }
    // C: `material->features.features`.
    #[inline(always)]
    pub(crate) fn features_run(&self) -> Run<'_, MaterialFeatureInfo> {
        // SAFETY: as `fbx_maps_run`, for `features`.
        unsafe {
            Run::from_raw_parts(
                self.features_raw() as *mut MaterialFeatureInfo,
                MATERIAL_FEATURE_COUNT as usize,
            )
        }
    }
    #[inline(always)]
    pub(crate) fn pbr_map_at(&self, index: usize) -> &MaterialMapView {
        self.pbr_maps_run().at(index)
    }
    #[inline(always)]
    pub(crate) fn feature_at(&self, index: usize) -> &View<MaterialFeatureInfo> {
        self.features_run().at(index)
    }
}

// C-parity: `ufbx_material_map`'s value union (ufbx.h:2294-2299) overlays the
// scalar `value_real` on the first component of `value_vec4`; the generator
// keeps only the vec4 arm (PORTING.md "Unions and flexible array members"), so
// the scalar member is reached as its `.x`.
impl MaterialMapView {
    #[inline(always)]
    pub(crate) fn value_real(&self) -> Real {
        self.value_vec4_view().x()
    }
    #[inline(always)]
    pub(crate) fn set_value_real(&self, value: Real) {
        self.value_vec4_view().set_x(value);
    }
}

// ufbx.c:20203-20295 `ufbxi_fetch_maps`
#[inline(never)]
pub(crate) fn fetch_maps(scene_view: &SceneView, material_view: &MaterialView) {
    ufbxi_ignore!(scene_view);

    // C: `ufbx_shader *shader = material->shader;` — retain the nullable
    // reference as the const view `ufbxi_fetch_mapping_maps` takes.
    let shader: Option<&View<Shader, Const>> =
        material_view.shader().map(|shader| shader.view::<Const>());
    ufbx_assert!((material_view.shader_type() as u32) < SHADER_TYPE_COUNT as u32);

    material_view.fbx_view().set_zero();
    material_view.pbr_view().set_zero();
    material_view.features_view().set_zero();

    // C-parity: `ufbx_material_fbx_maps` / `_pbr_maps` / `ufbx_material_features`
    // are unions of a named-member struct and a flat array; the generator keeps
    // only the named struct, so the array is recovered by casting the whole
    // aggregate (identical layout, PORTING.md "Unions"). These bases are what
    // the `ufbxi_fetch_mapping_maps` calls below take as C arrays.
    let fbx_maps: Run<'_, MaterialMap> = material_view.fbx_maps_run();
    let pbr_maps: Run<'_, MaterialMap> = material_view.pbr_maps_run();
    let feature_infos: Run<'_, MaterialFeatureInfo> = material_view.features_run();

    let mut base_mapping: &[ShaderMapping] = &BASE_FBX_MAPPING;

    if scene_view.metadata_view().file_format() == FileFormat::Obj
        || scene_view.metadata_view().file_format() == FileFormat::Mtl
    {
        base_mapping = &OBJ_FBX_MAPPING;
    }

    fetch_mapping_maps(
        material_view,
        fbx_maps,
        Run::empty(),
        None,
        base_mapping,
        b"",
        b"",
        b"",
        MAPPING_FETCH_VALUE | MAPPING_FETCH_TEXTURE,
    );

    // The assert above bounds `shader_type` by `SHADER_TYPE_COUNT`, the length
    // of `SHADER_PBR_MAPPINGS`.
    let list: ShaderMappingList = SHADER_PBR_MAPPINGS[material_view.shader_type() as usize];

    for i in 0..MATERIAL_FEATURE_COUNT {
        if (list.default_features & (1u32 << i)) != 0 {
            material_view.feature_at(i as usize).set_enabled(true);
        }
    }

    let mut prefix: &[u8] = b"";
    if shader.is_none() {
        prefix = material_view.shader_prop_prefix_view().bytes();
    }

    if !list.texture_prefix.is_empty() || !list.texture_suffix.is_empty() {
        fetch_mapping_maps(
            material_view,
            pbr_maps,
            Run::empty(),
            shader,
            list.data,
            prefix,
            list.texture_prefix,
            list.texture_suffix,
            MAPPING_FETCH_TEXTURE,
        );
    }

    fetch_mapping_maps(
        material_view,
        pbr_maps,
        Run::empty(),
        shader,
        list.data,
        prefix,
        b"",
        b"",
        MAPPING_FETCH_VALUE | MAPPING_FETCH_TEXTURE,
    );

    if !list.texture_enabled_prefix.is_empty() || !list.texture_enabled_suffix.is_empty() {
        fetch_mapping_maps(
            material_view,
            pbr_maps,
            Run::empty(),
            shader,
            list.data,
            prefix,
            list.texture_enabled_prefix,
            list.texture_enabled_suffix,
            MAPPING_FETCH_TEXTURE_ENABLED,
        );
    }

    fetch_mapping_maps(
        material_view,
        Run::empty(),
        feature_infos,
        shader,
        list.features,
        prefix,
        b"",
        b"",
        MAPPING_FETCH_FEATURE,
    );

    // The `ufbxi_update_factor` pairs are named members of the two aggregates,
    // each projected in place out of the material.
    let fbx: &View<MaterialFbxMaps> = material_view.fbx_view();
    update_factor(fbx.diffuse_factor_view(), fbx.diffuse_color_view());
    update_factor(fbx.specular_factor_view(), fbx.specular_color_view());
    update_factor(fbx.reflection_factor_view(), fbx.reflection_color_view());
    update_factor(
        fbx.transparency_factor_view(),
        fbx.transparency_color_view(),
    );
    update_factor(fbx.emission_factor_view(), fbx.emission_color_view());
    update_factor(fbx.ambient_factor_view(), fbx.ambient_color_view());

    let pbr: &View<MaterialPbrMaps> = material_view.pbr_view();
    update_factor(pbr.base_factor_view(), pbr.base_color_view());
    update_factor(pbr.specular_factor_view(), pbr.specular_color_view());
    update_factor(pbr.emission_factor_view(), pbr.emission_color_view());
    update_factor(pbr.sheen_factor_view(), pbr.sheen_color_view());
    update_factor(pbr.thin_film_factor_view(), pbr.thin_film_thickness_view());
    update_factor(
        pbr.transmission_factor_view(),
        pbr.transmission_color_view(),
    );

    // Patch transmission roughness if only extra roughness is defined
    if !pbr.transmission_roughness_view().has_value()
        && pbr.roughness_view().has_value()
        && pbr.transmission_extra_roughness_view().has_value()
    {
        pbr.transmission_roughness_view().set_value_real(
            pbr.roughness_view().value_real()
                + pbr.transmission_extra_roughness_view().value_real(),
        );
    }

    // Map roughness to glossiness and vice versa
    // C: `ufbxi_for(const ufbxi_glossiness_remap, remap, ufbxi_glossiness_remaps, ufbxi_arraycount(ufbxi_glossiness_remaps))`
    for remap in &GLOSSINESS_REMAPS {
        // `roughness_map`/`glossiness_map` are `ufbx_material_pbr_map`
        // discriminants and `feature` is a `ufbx_material_feature` one, so each
        // bounds check inside the indexed accessors holds by construction.
        let roughness: &MaterialMapView = material_view.pbr_map_at(remap.roughness_map as usize);
        let glossiness: &MaterialMapView = material_view.pbr_map_at(remap.glossiness_map as usize);
        if material_view.feature_at(remap.feature as usize).enabled() {
            // C: `*glossiness = *roughness;` — struct assignment is a memcpy
            // (PORTING.md checklist #15); `ufbx_material_map` is not `Copy` in
            // the generated bindings, so the copy is spelled out.
            glossiness.write_value(roughness.copied());
            roughness.set_zero();
            if glossiness.has_value() {
                roughness.set_value_real(1.0f32 as Real - glossiness.value_real());
            }
        } else if roughness.has_value() {
            glossiness.set_value_real(1.0f32 as Real - roughness.value_real());
        }
    }
}

// ufbx.c:20297-20303 `ufbxi_constraint_prop_type`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ConstraintPropType {
    Node,
    IkEffector,
    IkEndNode,
    AimUp,
    Target,
}

// ufbx.c:20305-20308 `ufbxi_constraint_prop`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ConstraintProp {
    pub type_: ConstraintPropType,
    pub name: &'static [u8],
}

// ufbx.c:20310-20321 `ufbxi_constraint_props`
#[rustfmt::skip]
static CONSTRAINT_PROPS: [ConstraintProp; 10] = [
    ConstraintProp { type_: ConstraintPropType::Node, name: b"Constrained Object" },
    ConstraintProp { type_: ConstraintPropType::Node, name: b"Constrained object (Child)" },
    ConstraintProp { type_: ConstraintPropType::Node, name: b"First Joint" },
    ConstraintProp { type_: ConstraintPropType::Target, name: b"Source" },
    ConstraintProp { type_: ConstraintPropType::Target, name: b"Source (Parent)" },
    ConstraintProp { type_: ConstraintPropType::Target, name: b"Aim At Object" },
    ConstraintProp { type_: ConstraintPropType::Target, name: b"Pole Vector Object" },
    ConstraintProp { type_: ConstraintPropType::IkEffector, name: b"Effector" },
    ConstraintProp { type_: ConstraintPropType::IkEndNode, name: b"End Joint" },
    ConstraintProp { type_: ConstraintPropType::AimUp, name: b"World Up Object" },
];

// ufbx.c:20323-20345 `ufbxi_add_constraint_prop`
// `prop: &[u8]` carries C's `const char *prop` — the interned, NUL-terminated
// property name the caller minted (see `find_dst_connections`). C's `ufbx_node
// *node` is non-NULL at both call sites (each resolves a connection endpoint it
// already checked is a `UFBX_ELEMENT_NODE`), so it maps to a plain view.
#[inline(never)]
pub(crate) fn add_constraint_prop(
    uc: &Context,
    constraint: &ConstraintView,
    node: &NodeView,
    prop: &[u8],
) -> Result<(), Fail> {
    // C: `ufbxi_for(const ufbxi_constraint_prop, cprop, ufbxi_constraint_props, ufbxi_arraycount(ufbxi_constraint_props))`
    // The table is a Rust `static` array, so the walk over its entries is safe.
    for cprop in CONSTRAINT_PROPS.iter() {
        // C: `strcmp(cprop->name, prop)` over two NUL-terminated strings; the
        // table name is taken as the span up to its NUL and `prop` is
        // NUL-terminated at its length, so `c_strcmp` walks the same bytes.
        let name: &[u8] = cprop.name;
        if c_strcmp(name, prop) != 0 {
            continue;
        }
        // SAFETY: `node` views a scene-arena `ufbx_node` (the caller's resolved
        // connection endpoint), which outlives the constraint the ref is stored
        // into (`to_ref` contract).
        let node_ref = unsafe { node.to_ref() };
        match cprop.type_ {
            ConstraintPropType::Node => constraint.set_node(Some(node_ref)),
            ConstraintPropType::IkEffector => constraint.set_ik_effector(Some(node_ref)),
            ConstraintPropType::IkEndNode => constraint.set_ik_end_node(Some(node_ref)),
            ConstraintPropType::AimUp => constraint.set_aim_up_node(Some(node_ref)),
            ConstraintPropType::Target => {
                let target = uc.tmp_stack_view().push_zero_one::<ConstraintTarget>();
                ufbxi_check!(uc, target.is_some(), "target");
                let target = target.unwrap();
                // `ufbx_constraint_target.node` is a non-nullable
                // `ufbx_node*`; the sole caller (ufbx.c:22659/22580) passes a
                // connection endpoint it already checked is a
                // `UFBX_ELEMENT_NODE`, so `node` is never NULL here.
                target.set_node(node_ref);
                target.set_weight(1.0f32 as Real);
                target.set_transform(IDENTITY_TRANSFORM);
            }
            // C `default:` (ufbx.c:20339-20340) — unreachable in Rust because
            // the match above is exhaustive over the enum, but kept for diff
            // parity (PORTING.md "Asserts": `ufbxi_unreachable` is never
            // collapsed away).
            #[allow(unreachable_patterns)]
            _ => {
                ufbxi_unreachable!("Unexpected constraint prop");
            }
        }
    }

    Ok(())
}

// ufbx.c:20347-20394 `ufbxi_finalize_nurbs_basis`
#[inline(never)]
pub(crate) fn finalize_nurbs_basis(uc: &Context, basis: &View<NurbsBasis>) -> Result<(), Fail> {
    // Check that the basis is reasonable, and so we don't overflow in later code.
    ufbxi_check!(
        uc,
        basis.order() < u32::MAX / 4,
        "basis->order < UINT32_MAX / 4"
    );

    if basis.topology() == NurbsTopology::Closed {
        basis.set_num_wrap_control_points(1);
    } else if basis.topology() == NurbsTopology::Periodic {
        basis.set_num_wrap_control_points(basis.order().wrapping_sub(1) as usize);
    } else {
        basis.set_num_wrap_control_points(0);
    }

    if basis.order() > 1 {
        // `order > 1`, so the subtraction does not underflow.
        let degree: usize = (basis.order() - 1) as usize;
        // C: `ufbx_real_list knots = basis->knot_vector;` — the by-value header
        // copy supplies the basis' initialized, stable knot-data pair.
        let knots_list: List<Real> = basis.knot_vector();
        let twice_degree = degree.wrapping_mul(2);
        if knots_list.count >= twice_degree.wrapping_add(1) {
            let knots = Run::from_list(View::<List<Real>, Const>::from_ref(&knots_list));
            basis.set_t_min(knots.copy_at(degree));
            basis.set_t_max(knots.copy_at(knots.len().wrapping_sub(degree).wrapping_sub(1)));

            let max_spans: usize = knots.len().wrapping_sub(twice_degree);
            let spans_data = uc.result_view().push_run::<Real>(max_spans);
            ufbxi_check!(uc, spans_data.is_some(), "spans");
            let spans_data = spans_data.unwrap();
            let spans = spans_data;
            let mut prev: Real = 0.0;
            let mut num_spans: usize = 0;
            for i in 0..max_spans {
                let t: Real = knots.copy_at(degree.wrapping_add(i));
                if i == 0 || t != prev {
                    spans.write_at(num_spans, t);
                    num_spans += 1;
                    prev = t;
                }
            }

            basis.spans_view().set_run(spans.subrun(0, num_spans));
            basis.set_valid(true);
            for i in 1..knots.len() {
                if knots.copy_at(i - 1) > knots.copy_at(i) {
                    basis.set_valid(false);
                    break;
                }
            }
        }
    }

    Ok(())
}

// ufbx.c:20396-20444 `ufbxi_finalize_lod_group`
#[inline(never)]
pub(crate) fn finalize_lod_group(uc: &Context, lod_view: &LodGroupView) -> Result<(), Fail> {
    let mut num_levels: usize = 0;
    let instances = lod_view.element().instances_view();
    for _ in 0..instances.count() {
        // ufbx.c:20400 repeatedly reads entry zero rather than the loop index.
        num_levels = max_sz(num_levels, instances.at(0).children_view().count());
    }

    // C: `char prop_name[64];` — uninitialized local (no upstream
    // `// ufbxi_uninit` marker at ufbx.c:20403), written by `ufbxi_snprintf`
    // before every read; the zero-fill is unobservable.
    let mut prop_name = [0u8; 64];
    let mut i: usize = 0;
    loop {
        let len: i32 = ufbxi_snprintf!(&mut prop_name, "Thresholds|Level%zu", i);
        if find_prop_len(lod_view.props_view(), &prop_name[..len as usize]).is_none() {
            break;
        }
        num_levels = max_sz(num_levels, i.wrapping_add(1));
        i = i.wrapping_add(1);
    }

    let levels_data = uc.result_view().push_zero_run::<LodLevel>(num_levels);
    ufbxi_check!(uc, levels_data.is_some(), "levels");
    let levels_data = levels_data.unwrap();
    let levels = levels_data;

    lod_view.set_relative_distances(api_find_bool_len(
        lod_view.props_view(),
        b"ThresholdsUsedAsPercentage",
        false,
    ));
    lod_view.set_ignore_parent_transform(!api_find_bool_len(
        lod_view.props_view(),
        b"WorldSpace",
        true,
    ));

    lod_view.set_use_distance_limit(api_find_bool_len(
        lod_view.props_view(),
        b"MinMaxDistance",
        false,
    ));
    lod_view.set_distance_limit_min(api_find_real_len(
        lod_view.props_view(),
        b"MinDistance",
        -100.0 as Real,
    ));
    lod_view.set_distance_limit_max(api_find_real_len(
        lod_view.props_view(),
        b"MaxDistance",
        100.0 as Real,
    ));

    for i in 0..num_levels {
        let level = levels.at(i);

        if i > 0 {
            let len: i32 = ufbxi_snprintf!(&mut prop_name, "Thresholds|Level%zu", i - 1);
            level.set_distance(api_find_real_len(
                lod_view.props_view(),
                &prop_name[..len as usize],
                0.0f32 as Real,
            ));
        } else if lod_view.relative_distances() {
            level.set_distance(100.0 as Real);
        }

        {
            let len: i32 = ufbxi_snprintf!(&mut prop_name, "DisplayLevels|Level%zu", i);
            let display: i64 =
                api_find_int_len(lod_view.props_view(), &prop_name[..len as usize], 0);
            if let Some(display) = match display {
                0 => Some(LodDisplay::UseLod),
                1 => Some(LodDisplay::Show),
                2 => Some(LodDisplay::Hide),
                _ => None,
            } {
                level.set_display(display);
            }
        }
    }
    lod_view.lod_levels_view().set_run(levels);

    Ok(())
}

// ufbx.c:20445-20485 `ufbxi_generate_normals`
#[inline(never)]
pub(crate) fn generate_normals(
    uc: &Context,
    mesh: &View<Mesh>,
    weighting: crate::generated::NormalWeighting,
) -> Result<(), Fail> {
    let num_indices: usize = mesh.num_indices();

    mesh.set_generated_normals(true);

    let topo = uc.tmp_stack_view().push_run::<TopoEdge>(num_indices);
    ufbxi_check!(uc, topo.is_some(), "topo");
    let topo = topo.unwrap();

    let normal_indices = uc.result_view().push_run::<u32>(num_indices);
    ufbxi_check!(uc, normal_indices.is_some(), "normal_indices");
    let normal_indices = normal_indices.unwrap();

    crate::native::topology::compute_topology(mesh, topo);
    let num_normals: usize =
        generate_normal_mapping_run(mesh, topo.as_const(), normal_indices, false);

    if num_normals == mesh.num_vertices() {
        mesh.vertex_normal().set_unique_per_vertex(true);
    }

    let normal_data = uc.result_view().push_run::<Vec3>(num_normals + 1);
    ufbxi_check!(uc, normal_data.is_some(), "normal_data");
    let normal_data = normal_data.unwrap();

    // C: `normal_data[0] = ufbx_zero_vec3; normal_data++;`
    normal_data.write_at(0, ZERO_VEC3);
    let normal_data = normal_data.subrun(1, num_normals);

    compute_normals_run(
        None,
        mesh,
        mesh.vertex_position(),
        normal_indices.as_const(),
        normal_data,
        weighting,
    );

    let vertex_normal = mesh.vertex_normal();
    vertex_normal.set_exists(true);
    vertex_normal.values_view().set_run(normal_data);
    vertex_normal.indices_view().set_run(normal_indices);
    vertex_normal.set_value_reals(3);

    // C: `mesh->skinned_normal = mesh->vertex_normal;` — struct assignment
    // (memcpy); `VertexVec3` is not `Copy` in the generated bindings, so the
    // copy is spelled as a byte-identical `copy_nonoverlapping`.
    mesh.set_skinned_normal(mesh.vertex_normal().copied());

    uc.tmp_stack_view().pop_discard::<TopoEdge>(num_indices);

    Ok(())
}

// ufbx.c:20487-20509 `ufbxi_push_prop_prefix`
#[inline(never)]
pub(crate) fn push_prop_prefix<M: Mode>(
    uc: &Context,
    dst: &StringView,
    prefix_view: &View<String, M>,
) -> Result<(), Fail> {
    // C receives `ufbx_string prefix` by value. The borrowed byte run supplies
    // the same local `(data, length)` pair while keeping its read contract in
    // the parameter type.
    let prefix_bytes = prefix_view.bytes();
    let mut prefix = prefix_view.value();
    let mut stack_size: usize = 0;
    if prefix.length > 0 && prefix_bytes[prefix.length - 1] != b'|' {
        stack_size = prefix.length.wrapping_add(1);
        let copy_data = uc.tmp_stack_view().push_run::<u8>(stack_size);
        ufbxi_check!(uc, copy_data.is_some(), "copy");
        let copy_data = copy_data.unwrap();
        let copy = copy_data;
        copy.subrun(0, prefix.length).copy_from_slice(prefix_bytes);
        copy.write_at(prefix.length, b'|');

        prefix.data = copy.as_ptr();
        prefix.length = prefix.length.wrapping_add(1);
    }

    // `prefix` is a local whose `data`/`length` span is either the caller's or
    // the `tmp_stack` copy above — both readable for `length` bytes.
    sp::push_string_place_str(
        uc.string_pool_view(),
        StringView::from_mut(&mut prefix),
        false,
    )?;
    // C: `*dst = prefix;` — publish the complete POD descriptor by value.
    dst.set(prefix);

    if stack_size > 0 {
        uc.tmp_stack_view().pop_discard::<u8>(stack_size);
    }

    Ok(())
}

// ufbx.c:20511-20560 `ufbxi_shader_texture_find_prefix`
#[inline(never)]
pub(crate) fn shader_texture_find_prefix(
    uc: &Context,
    texture: &TextureView,
    shader: &ShaderTextureView,
) -> Result<(), Fail> {
    // C: `ufbx_string suffixes[3];` — uninitialized local (no upstream
    // `// ufbxi_uninit` marker at ufbx.c:20513); only the first
    // `num_suffixes` entries are ever written, and only those are read.
    let mut suffixes_storage: [MaybeUninit<&[u8]>; 3] = [MaybeUninit::uninit(); 3];
    let mut num_suffixes: usize = 0;

    suffixes_storage[num_suffixes].write(b" Parameters/Connections");
    num_suffixes += 1;
    let shader_name = shader.shader_name_view().bytes();
    if !shader_name.is_empty() {
        suffixes_storage[num_suffixes].write(shader_name);
        num_suffixes += 1;
    }
    suffixes_storage[num_suffixes].write(b"3dsMax|parameters");
    num_suffixes += 1;

    // C: `ufbx_assert(num_suffixes <= ufbxi_arraycount(suffixes));`
    ufbx_assert!(num_suffixes <= 3);
    // SAFETY: exactly the first `num_suffixes` slots were initialized above.
    let suffixes = unsafe {
        core::slice::from_raw_parts(suffixes_storage.as_ptr() as *const &[u8], num_suffixes)
    };

    // C: `ufbxi_for(ufbx_string, p_suffix, suffixes, num_suffixes)`
    for &suffix in suffixes {
        // C: `ufbxi_for_list(ufbx_prop, prop, texture->props.props)`
        let texture_props: &PropsView = texture.props_view();
        for prop in Run::from_list(texture_props.props_view()).iter() {
            if prop.type_() != PropType::Compound {
                continue;
            }
            if sp::ends_with(prop.name_view().bytes(), suffix) {
                push_prop_prefix(uc, shader.prop_prefix_view(), prop.name_view())?;
                return Ok(());
            }
        }
    }

    // Pre-7000 files don't have explicit Compound properties, so let's look for
    // any property that has the suffix before the last `|` ...
    for &suffix in suffixes {
        // C: `ufbxi_for_list(ufbx_prop, prop, texture->props.props)`
        let texture_props: &PropsView = texture.props_view();
        for prop in Run::from_list(texture_props.props_view()).iter() {
            let mut name = prop.name_view().bytes();
            while !name.is_empty() {
                if name[name.len() - 1] == b'|' {
                    break;
                }
                name = &name[..name.len() - 1];
            }
            if name.len() <= 1 {
                continue;
            }
            name = &name[..name.len() - 1];

            if sp::ends_with(name, suffix) {
                // SAFETY: `name` is a sub-slice of the property's interned
                // name; `push_prop_prefix` copies what it keeps before
                // returning.
                let prefix = unsafe { String::new_c(name.as_ptr(), name.len()) };
                push_prop_prefix(
                    uc,
                    shader.prop_prefix_view(),
                    View::<String, Const>::from_ref(&prefix),
                )?;
                return Ok(());
            }
        }
    }

    Ok(())
}

// ufbx.c:20562-20566 `ufbxi_file_shader`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FileShader {
    pub shader_id: u64,
    pub shader_name: &'static [u8],
    pub input_name: &'static [u8],
}

// ufbx.c:20568-20576 `ufbxi_file_shaders`
// Known shaders that represent sampled images.
#[rustfmt::skip]
static FILE_SHADERS: [FileShader; 6] = [
    FileShader { shader_id: 0x7e73161fad53b12a, shader_name: b"ai_image", input_name: b"filename" },
    FileShader { shader_id: 0, shader_name: b"OSLBitmap", input_name: sp::Filename.split_at(sp::Filename.len() - 1).0 },
    FileShader { shader_id: 0, shader_name: b"OSLBitmap2", input_name: sp::Filename.split_at(sp::Filename.len() - 1).0 },
    FileShader { shader_id: 0, shader_name: b"OSLBitmap3", input_name: sp::Filename.split_at(sp::Filename.len() - 1).0 },
    FileShader { shader_id: 0, shader_name: b"UberBitmap", input_name: sp::Filename.split_at(sp::Filename.len() - 1).0 },
    FileShader { shader_id: 0, shader_name: b"UberBitmap2", input_name: sp::Filename.split_at(sp::Filename.len() - 1).0 },
];

// ufbx.c:20578-20617 `ufbxi_update_shader_texture`
#[inline(never)]
pub(crate) fn update_shader_texture(texture_view: &TextureView, shader_view: &ShaderTextureView) {
    // C: `ufbxi_for_list(ufbx_shader_texture_input, input, shader->inputs)`
    for input in Run::from_list(shader_view.inputs_view()).iter() {
        // C: `ufbx_prop *prop = input->prop;`
        if let Some(prop) = input.prop() {
            let prop: &View<Prop, Const> = prop.view::<Const>();
            let found: Option<&PropView> =
                find_prop_len(texture_view.props_view(), prop.name_view().bytes());
            // SAFETY: `found` is an entry of the texture's scene-arena prop table,
            // which outlives the input the ref is stored into (`to_ref` contract).
            input.set_prop(found.map(|p| unsafe { p.to_ref() }));
            // C-parity: the re-lookup keys on the name of a prop that came from
            // this same prop list, so it always resolves (ufbx.c:20584-20588
            // dereferences it unconditionally).
            let prop: &PropView = found.expect("shader input value property remains present");
            input.set_value_vec4(prop.value_vec4());
            input.set_value_int(prop.value_int());
            input.set_value_str(prop.value_str());
            input.set_value_blob(prop.value_blob());
            // C re-reads `input->prop`; a missing value produces null without
            // searching, while a present prop preserves its interned name
            // pointer as the connection key.
            let tex: Option<Ref<Texture>> = input.prop().and_then(|prop| {
                fetch_dst_texture_header(
                    texture_view.element(),
                    ConnectionPropKey::from_string(prop.view::<Const>().name_view()),
                )
            });
            input.set_texture(tex);
        }

        // C: `prop = input->texture_prop;`
        if let Some(prop) = input.texture_prop() {
            let prop: &View<Prop, Const> = prop.view::<Const>();
            let found: Option<&PropView> =
                find_prop_len(texture_view.props_view(), prop.name_view().bytes());
            // SAFETY: `found` is an entry of the texture's scene-arena prop table,
            // which outlives the input the ref is stored into (`to_ref` contract).
            input.set_texture_prop(found.map(|p| unsafe { p.to_ref() }));
            // A missing prop yields null before any connection lookup; a hit
            // carries both the name bytes and its stored interned pointer.
            let tex: Option<Ref<Texture>> = found.and_then(|prop| {
                fetch_dst_texture_header(
                    texture_view.element(),
                    ConnectionPropKey::from_string(prop.name_view()),
                )
            });
            if let Some(tex) = tex {
                input.set_texture(Some(tex));
            }
        }

        input.set_texture_enabled(input.texture().is_some());
        // C: `prop = input->texture_enabled_prop;`
        if let Some(prop) = input.texture_enabled_prop() {
            let prop: &View<Prop, Const> = prop.view::<Const>();
            let found: Option<&PropView> =
                find_prop_len(texture_view.props_view(), prop.name_view().bytes());
            // SAFETY: `found` is an entry of the texture's scene-arena prop table,
            // which outlives the input the ref is stored into (`to_ref` contract).
            input.set_texture_enabled_prop(found.map(|p| unsafe { p.to_ref() }));
            // C-parity: the re-lookup keys on the name of a prop from this same
            // list, so it always resolves (ufbx.c:20601-20602 dereferences it
            // unconditionally).
            let prop: &PropView = found.expect("shader input enabled property remains present");
            input.set_texture_enabled(prop.value_int() != 0);
        }
    }

    if shader_view.type_() == ShaderTextureType::SelectOutput {
        let map: Option<&View<ShaderTextureInput>> =
            find_shader_texture_input_len(shader_view, b"sourceMap");
        let index: Option<&View<ShaderTextureInput>> =
            find_shader_texture_input_len(shader_view, b"outputChannelIndex");
        if let Some(index) = index {
            shader_view.set_main_texture_output_index(index.value_int());
        }
        if let Some(map) = map {
            shader_view.set_main_texture(map.texture());
            map.set_texture_output_index(shader_view.main_texture_output_index());
        }
    }
}

// ufbx.h:2773 `UFBX_ENUM_TYPE(ufbx_shader_texture_type, UFBX_SHADER_TEXTURE_TYPE, UFBX_SHADER_TEXTURE_OSL);`
// expanding via ufbx.h:235-236 to `enum { UFBX_SHADER_TEXTURE_TYPE_COUNT = UFBX_SHADER_TEXTURE_OSL + 1 }`.
pub(crate) const SHADER_TEXTURE_TYPE_COUNT: u32 = ShaderTextureType::Osl as u32 + 1;

// ufbx.c:20619-20772 `ufbxi_finalize_shader_texture`
#[inline(never)]
pub(crate) fn finalize_shader_texture<'a>(
    uc: &'a Context,
    texture_view: &'a TextureView,
) -> Result<(), Fail> {
    let (classid_a, classid_b): (u32, u32) = (
        api_find_int_len(texture_view.props_view(), b"3dsMax|ClassIDa", 0) as u64 as u32,
        api_find_int_len(texture_view.props_view(), b"3dsMax|ClassIDb", 0) as u64 as u32,
    );
    let classid: u64 = (classid_a as u64) << 32 | classid_b as u64;

    let max_texture: String = find_string_len(
        texture_view.props_view(),
        b"3dsMax|MaxTexture",
        EMPTY_STRING.0,
    );

    // Check first if the texture looks like it could be a shader.
    // C: `ufbx_shader_texture_type type = (ufbx_shader_texture_type)UFBX_SHADER_TEXTURE_TYPE_COUNT;`
    // — the sentinel is out of the enum's range, so it is carried as the raw
    // `uint32_t` C stores and only transmuted once the range check passed.
    let mut type_: u32 = SHADER_TEXTURE_TYPE_COUNT;

    if c_strcmp(
        View::<String, Const>::from_ref(&max_texture).bytes(),
        b"MULTIOUTPUT_TO_OSLMap",
    ) == 0
        || classid == 0x896ef2fc44bd743f
    {
        type_ = ShaderTextureType::SelectOutput as u32;
    } else if c_strcmp(
        View::<String, Const>::from_ref(&max_texture).bytes(),
        b"OSLMap",
    ) == 0
        || classid == 0x7f9a7b9d6fcdf00d
    {
        type_ = ShaderTextureType::Osl as u32;
    } else if texture_view.type_() == TextureType::File
        && texture_view.relative_filename_view().length() == 0
        && texture_view.absolute_filename_view().length() == 0
        && texture_view.video().is_none()
    {
        type_ = ShaderTextureType::Unknown as u32;
    }

    if type_ == SHADER_TEXTURE_TYPE_COUNT {
        return Ok(());
    }

    let shader = uc.result_view().push_zero_one::<ShaderTexture>();
    ufbxi_check!(uc, shader.is_some(), "shader");
    let shader = shader.unwrap();

    shader.set_type(enum_from_raw::<ShaderTextureType>(type_ as i64));

    // C: `static const char *const name_props[] = { "3dsMax|params|OSLShaderName" };`
    static NAME_PROPS: [&[u8]; 1] = [b"3dsMax|params|OSLShaderName"];

    // C: `static const char *const source_props[] = { "3dsMax|params|OSLCode" };`
    static SOURCE_PROPS: [&[u8]; 1] = [b"3dsMax|params|OSLCode"];

    // C writes only the `data` half of each string; the slot is zeroed, so
    // publishing the whole descriptor with the zero length it already has
    // stores the same bytes.
    shader.set_shader_source(String::empty());
    shader.set_shader_name(String::empty());

    // C: `ufbxi_nounroll for (size_t i = 0; i < ufbxi_arraycount(name_props); i++)`
    for i in 0..NAME_PROPS.len() {
        if let Some(prop) = find_prop_len(texture_view.props_view(), NAME_PROPS[i]) {
            shader.set_shader_name(prop.value_str());
            break;
        }
    }

    // C: `ufbxi_nounroll for (size_t i = 0; i < ufbxi_arraycount(source_props); i++)`
    for i in 0..SOURCE_PROPS.len() {
        if let Some(prop) = find_prop_len(texture_view.props_view(), SOURCE_PROPS[i]) {
            shader.set_shader_source(prop.value_str());
            shader.set_raw_shader_source(prop.value_blob());
            break;
        }
    }

    shader_texture_find_prefix(uc, texture_view, shader)?;

    if shader.shader_name_view().length() == 0 {
        let mut name: String = shader.prop_prefix();
        if sp::remove_suffix_c(
            StringView::from_mut(&mut name),
            b" Parameters/Connections|\0",
        ) {
            let name_view: &View<String, Const> = View::<String, Const>::from_ref(&name);
            let bytes: &[u8] = name_view.bytes();
            let mut begin: usize = bytes.len();
            while begin > 0 && bytes[begin - 1] != b'|' {
                begin -= 1;
            }
            shader.set_shader_name(name_view.substr(begin, bytes.len() - begin));
            sp::push_string_place_str(uc.string_pool_view(), shader.shader_name_view(), false)?;
        }
    }

    if shader.shader_name_view().length() == 0 {
        if max_texture.length > 0 {
            shader.set_shader_name(max_texture);
        }
    }

    if classid != 0 {
        shader.set_shader_type_id(classid);
    }

    if shader.prop_prefix_view().length() == 0 {
        // If we not find any shader properties so we might have guessed wrong.
        // We "leak" (freed with scene) the shader in this case but it's negligible.
        return Ok(());
    }

    let mut num_inputs: usize = 0;
    unsafe {
        // C: `ufbxi_for_list(ufbx_prop, prop, texture->props.props)`
        for prop in Run::from_list(texture_view.props_view().props_view()).iter() {
            let mut name: String = prop.name();
            if !sp::remove_prefix_str(StringView::from_mut(&mut name), shader.prop_prefix_view()) {
                continue;
            }

            // Check if this property is a modifier to an existing input.
            let mut base_name: String = name;
            if sp::remove_suffix_c(StringView::from_mut(&mut base_name), b"_map\0")
                || sp::remove_suffix_c(StringView::from_mut(&mut base_name), b".shader\0")
            {
                let base = find_shader_texture_input_len(
                    shader,
                    StringView::from_mut(&mut base_name).bytes(),
                );
                if let Some(base) = base {
                    base.set_texture_prop(Some(prop.to_ref()));
                    continue;
                }
            } else if sp::remove_suffix_c(StringView::from_mut(&mut base_name), b".connected\0")
                || sp::remove_suffix_c(StringView::from_mut(&mut base_name), b"Enabled\0")
            {
                let base = find_shader_texture_input_len(
                    shader,
                    StringView::from_mut(&mut base_name).bytes(),
                );
                if let Some(base) = base {
                    base.set_texture_enabled_prop(Some(prop.to_ref()));
                    continue;
                }
            }

            // Use `uc->tmp_arr` to store the texture inputs so we can search them while we insert new ones.
            ufbxi_check!(
                uc,
                uc.grow_tmp_arr(
                    num_inputs.wrapping_add(1)
                        .wrapping_mul(size_of::<ShaderTextureInput>()),
                ),
                "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), ((shader->inputs.count + 1) * sizeof(ufbx_shader_texture_input)))"
            );
            // `inputs.data`/`inputs.count` are a run/count pair the readers trust
            // together and the `count++` idiom below advances the count alone, so
            // the pair stays a raw write.
            shader
                .inputs_view()
                .set_run(uc.tmp_arr_run_of::<ShaderTextureInput>(num_inputs + 1));

            // C: `ufbx_shader_texture_input *input = &shader->inputs.data[shader->inputs.count++];`
            let input: &View<ShaderTextureInput> = shader.inputs_view().at(num_inputs);
            num_inputs += 1;

            input.set_zero();
            input.set_name(name);
            input.set_prop(Some(prop.to_ref()));
        }
    }

    // Retain the shader inputs
    let inputs = uc
        .result_view()
        .push_copy_run(Run::from_list(shader.inputs_view()));
    ufbxi_check!(uc, inputs.is_some(), "shader->inputs.data");
    shader.inputs_view().set_run(inputs.unwrap());

    // SAFETY: `shader` views the arena-owned `ufbx_shader_texture` pushed above,
    // which stays alive and unmoved for as long as the scene it is stored into
    // (the `opt_ref` retention contract).
    texture_view.set_shader(unsafe { opt_ref(shader.get()) });
    texture_view.set_type(TextureType::Shader);
    uc.scene_view()
        .metadata_view()
        .set_num_shader_textures(uc.scene_view().metadata_view().num_shader_textures() + 1);

    if !uc.opts_view().disable_quirks() {
        // C: `ufbxi_nounroll for (size_t i = 0; i < ufbxi_arraycount(ufbxi_file_shaders); i++)`
        for i in 0..FILE_SHADERS.len() {
            let fs: &FileShader = &FILE_SHADERS[i];

            if (fs.shader_id != 0 && shader.shader_type_id() == fs.shader_id)
                || c_strcmp(shader.shader_name_view().bytes(), fs.shader_name) == 0
            {
                let input: Option<&View<ShaderTextureInput>> =
                    find_shader_texture_input_len(shader, fs.input_name);
                if let Some(input) = input {
                    // TODO: Support for specifying relative filename here if ever needed
                    // C-parity: `prop` is dereferenced unconditionally
                    // (ufbx.c:20759-20761) — every input the loop above
                    // creates carries the prop it was made from.
                    let prop: &PropView = input.prop().expect("shader texture input prop").view();
                    texture_view.set_absolute_filename(prop.value_str());
                    texture_view.set_raw_absolute_filename(prop.value_blob());
                    texture_view.set_type(TextureType::File);
                    break;
                }
            }
        }
    }

    update_shader_texture(texture_view, shader);

    Ok(())
}

// ufbx.c:20774-20834 `ufbxi_propagate_main_textures`
#[inline(never)]
pub(crate) fn propagate_main_textures(scene_view: &SceneView) {
    let textures: &RefListView<Texture> = scene_view.textures_view();
    // We need to do at least 2^(N-1) passes for N shader textures
    let mut mask: usize = scene_view.metadata_view().num_shader_textures();
    while mask != 0 {
        mask >>= 1;

        // C: `ufbxi_for_ptr_list(ufbx_texture, p_texture, scene->textures)`
        for texture_ix in 0..textures.count() {
            let texture: &TextureView = textures.at(texture_ix);
            let Some(shader) = texture.shader() else {
                continue;
            };
            let shader: &ShaderTextureView = shader.view();

            let Some(main_tex) = shader.main_texture() else {
                continue;
            };
            if shader.main_texture_output_index() != 0 {
                continue;
            }

            let main_tex: &TextureView = main_tex.view();
            let Some(main_shader) = main_tex.shader() else {
                continue;
            };
            let main_shader: &ShaderTextureView = main_shader.view();
            if main_shader.main_texture().is_none() {
                continue;
            }

            shader.set_main_texture(main_shader.main_texture());
            shader.set_main_texture_output_index(main_shader.main_texture_output_index());
        }
    }

    // Remove cyclic main textures
    // C: `ufbxi_for_ptr_list(ufbx_texture, p_texture, scene->textures)`
    for texture_ix in 0..textures.count() {
        let texture: &TextureView = textures.at(texture_ix);
        let Some(shader) = texture.shader() else {
            continue;
        };
        let shader: &ShaderTextureView = shader.view();
        if shader.main_texture().is_none() || shader.main_texture_output_index() != 0 {
            continue;
        }
        // C: `ufbx_texture *main_tex = shader->main_texture;` — the guard above
        // proved it non-NULL, so C's following `main_tex &&` is the same test.
        let Some(main_tex) = shader.main_texture() else {
            continue;
        };
        let main_tex: &TextureView = main_tex.view();
        if let Some(main_shader) = main_tex.shader() {
            let main_shader: &ShaderTextureView = main_shader.view();
            if main_shader.main_texture().is_some() {
                // Should have been propagated to `texture`
                shader.set_main_texture(None);
            }
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_texture, p_texture, scene->textures)`
    for texture_ix in 0..textures.count() {
        let texture: &TextureView = textures.at(texture_ix);
        let Some(shader) = texture.shader() else {
            continue;
        };
        let shader: &ShaderTextureView = shader.view();

        // C: `ufbxi_for_list(ufbx_shader_texture_input, input, shader->inputs)`
        let inputs = shader.inputs_view();
        for input_ix in 0..inputs.count() {
            let input = inputs.at(input_ix);
            let Some(input_texture) = input.texture() else {
                continue;
            };
            let input_texture: &TextureView = input_texture.view();
            // C: `if (... || !input->texture->shader) continue;` and the
            // following `input_shader` binding read the same field.
            let Some(input_shader) = input_texture.shader() else {
                continue;
            };
            let input_shader: &ShaderTextureView = input_shader.view();
            if input_shader.main_texture().is_some() {
                input.set_texture(input_shader.main_texture());
                input.set_texture_output_index(input_shader.main_texture_output_index());
            }
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_material, p_material, scene->materials)`
    let materials: &RefListView<Material> = scene_view.materials_view();
    for material_ix in 0..materials.count() {
        let material: &MaterialView = materials.at(material_ix);

        // C: `ufbxi_for_list(ufbx_material_texture, tex, material->textures)`
        let material_textures = material.textures_view();
        for tex_ix in 0..material_textures.count() {
            let tex = material_textures.at(tex_ix);
            let tex_texture: &TextureView = tex.texture().view();
            let shader = tex_texture.shader();
            if let Some(shader) = shader {
                let shader: &ShaderTextureView = shader.view();
                if let Some(main_texture) = shader.main_texture() {
                    if shader.main_texture_output_index() == 0 {
                        // C: `tex->texture = shader->main_texture;` —
                        // `main_texture` is checked non-NULL just above, so the
                        // non-nullable `ufbx_material_texture.texture` stays valid.
                        tex.set_texture(main_texture);
                    }
                }
            }
        }
    }
}

// Rust-port infrastructure (not a ufbx.c section): the texture-file records
// `ufbxi_insert_texture_file` patches live in uc's `tmp` arena, reached through
// a view over the fresh push.
pub(crate) type TextureFileView = crate::native::view::View<TextureFile>;

// ufbx.c:20836-20837 `#define ufbxi_patch_empty(m_dst, m_len, m_src)`
// The `m_dst` place becomes a view plus its accessor pair (the whole-descriptor
// read and the whole-descriptor publication).
macro_rules! patch_empty {
    ($dst:expr, $get:ident, $set:ident, $len:ident, $src:expr) => {{
        if $dst.$get().$len == 0 {
            $dst.$set($src);
        }
    }};
}

// ufbx.c:20839-20882 `ufbxi_insert_texture_file`
#[inline(never)]
pub(crate) fn insert_texture_file(uc: &Context, texture: &TextureView) -> Result<(), Fail> {
    texture.set_file_index(NO_INDEX);

    let mut key: *const u8 = ptr::null();

    // HACK: Even the raw entries have a null terminator so we can offset the
    // pointer by one for relative filenames. This guarantees that an overlapping
    // absolute and relative filenames will get separate textures.
    if texture.raw_absolute_filename().size > 0 {
        key = texture.raw_absolute_filename().data;
    } else if texture.raw_relative_filename().size > 0 {
        // SAFETY: the raw relative blob spans `size` bytes plus the NUL the
        // string pool appends, so offsetting by one stays inside its allocation.
        key = unsafe { texture.raw_relative_filename().data.add(1) };
    }

    if key.is_null() {
        return Ok(());
    }
    let hash: u32 = hash_ptr!(key);
    let mut entry = uc.texture_file_map().find(hash, &key);
    if entry.is_none() {
        let new_entry = uc.texture_file_map().insert(hash, &key);
        ufbxi_check!(uc, new_entry.is_some(), "entry");
        let new_entry = new_entry.unwrap();

        let file_view = uc.tmp_view().push_zero_one::<TextureFile>();
        ufbxi_check!(uc, file_view.is_some(), "file");
        let file_view = file_view.unwrap();
        // The insert grew the map, so its size is at least one.
        file_view.set_index(uc.texture_file_map_view().size() - 1);

        entry = Some(new_entry.set(TextureFileEntry {
            key,
            file: file_view.get(),
        }));
    }
    let entry = entry.unwrap();

    // SAFETY: the entry's `file` link is a `ufbx_texture_file` pushed on uc's
    // `tmp` arena, live and unmoved for the rest of the read.
    let file: &TextureFileView = unsafe { TextureFileView::from_ptr(entry.get().file) };
    texture.set_file_index(file.index());
    texture.set_has_file(true);
    patch_empty!(file, filename, set_filename, length, texture.filename());
    patch_empty!(
        file,
        relative_filename,
        set_relative_filename,
        length,
        texture.relative_filename()
    );
    patch_empty!(
        file,
        absolute_filename,
        set_absolute_filename,
        length,
        texture.absolute_filename()
    );
    patch_empty!(
        file,
        raw_filename,
        set_raw_filename,
        size,
        texture.raw_filename()
    );
    patch_empty!(
        file,
        raw_relative_filename,
        set_raw_relative_filename,
        size,
        texture.raw_relative_filename()
    );
    patch_empty!(
        file,
        raw_absolute_filename,
        set_raw_absolute_filename,
        size,
        texture.raw_absolute_filename()
    );
    patch_empty!(file, content, set_content, size, texture.content());

    Ok(())
}

// ufbx.c:20884-20899 `ufbxi_pop_texture_files`
#[inline(never)]
pub(crate) fn pop_texture_files(uc: &Context) -> Result<(), Fail> {
    let num_files: u32 = uc.texture_file_map_view().size();
    let files: *mut TextureFile = uc.result_view().push(num_files as usize);
    ufbxi_check!(uc, !files.is_null(), "files");

    let entries: *mut TextureFileEntry =
        uc.texture_file_map_view().items() as *mut TextureFileEntry;
    // SAFETY: `entries` is uc's own texture-file map storage, which holds
    // `num_files` live entries; `files` is the fresh non-null `num_files`-entry
    // push above, so both sides of every copy are in bounds and disjoint. The
    // loop initializes the full destination run before its result-arena
    // descriptor is published, preserving the allocator's empty sentinel.
    let files_list = unsafe {
        for i in 0..num_files as usize {
            ptr::copy_nonoverlapping((*entries.add(i)).file, files.add(i), 1);
        }
        List::from_raw_parts(files, num_files as usize)
    };
    uc.scene_view().texture_files_view().set(files_list);

    Ok(())
}

// ufbx.c:20901-20904 `ufbxi_ordered_texture`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct OrderedTexture {
    pub texture: Ref<Texture>,
    pub order: usize,
}

// ufbx.c:20906-20911 `ufbxi_ordered_texture_less_texture`
#[inline(never)]
pub(crate) fn ordered_texture_less_texture(
    a: &View<OrderedTexture, Const>,
    b: &View<OrderedTexture, Const>,
) -> bool {
    a.copied().texture.ptr() < b.copied().texture.ptr()
}

// ufbx.c:20913-20918 `ufbxi_ordered_texture_less_order`
#[inline(never)]
pub(crate) fn ordered_texture_less_order(
    a: &View<OrderedTexture, Const>,
    b: &View<OrderedTexture, Const>,
) -> bool {
    a.copied().order < b.copied().order
}

// ufbx.c:20920-20949 `ufbxi_deduplicate_textures`
//
// C returns the array and its length through `p_dst`/`p_dst_count`; here they
// are one run.
#[inline(never)]
fn deduplicate_textures<'a>(
    uc: &Context,
    dst_buf: &'a BufView,
    count: usize,
) -> Result<Run<'a, OrderedTexture>, Fail> {
    let textures = dst_buf.push_pop_run::<OrderedTexture>(uc.tmp_stack_view(), count);
    ufbxi_check!(uc, textures.is_some(), "textures");
    let textures = textures.unwrap();

    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(count.wrapping_mul(size_of::<OrderedTexture>())),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbxi_ordered_texture)))"
    );

    stable_sort_run(16, textures, uc.tmp_arr_run(), ordered_texture_less_texture);

    // Remove adjacent duplicates
    let mut dst_ix: usize = 0;
    for src_ix in 0..count {
        if src_ix > 0
            && textures.at(src_ix - 1).copied().texture.ptr()
                == textures.at(src_ix).copied().texture.ptr()
        {
            continue;
        } else {
            if src_ix != dst_ix {
                textures.write_at(dst_ix, textures.at(src_ix).copied());
            }
            dst_ix += 1;
        }
    }

    let textures = textures.subrun(0, dst_ix);
    stable_sort_run(16, textures, uc.tmp_arr_run(), ordered_texture_less_order);

    Ok(textures)
}

// ufbx.c:20951-20955 `ufbxi_file_texture_fetch_state`
// C-parity: the states are stored "compressed" into a `uint8_t` array and read
// back through an explicit `(ufbxi_file_texture_fetch_state)` cast, so the port
// keeps plain integer constants and compares the widened byte rather than
// introducing a Rust `enum` (which would need a fallible transmute the C never
// performs).
// C-parity: `UFBXI_FILE_TEXTURE_FETCH_INITIAL` (ufbx.c:20952) is the implicit
// zero state of the `states` byte array and is never named in ufbx.c either.
#[allow(dead_code)]
pub(crate) const FILE_TEXTURE_FETCH_INITIAL: u32 = 0;
pub(crate) const FILE_TEXTURE_FETCH_STARTED: u32 = 1;
pub(crate) const FILE_TEXTURE_FETCH_FINISHED: u32 = 2;

// Populate `ufbx_texture.file_textures[]` arrays.
// ufbx.c:20957-21089 `ufbxi_fetch_file_textures`
#[inline(never)]
pub(crate) fn fetch_file_textures(uc: &Context) -> Result<(), Fail> {
    // We keep pointers to `ufbx_texture` in `tmp_stack` as a working set, since we don't know
    // how deep the shader graphs might be.

    // Start by pushing all the textures into the stack
    let mut num_stack_textures: usize = uc.scene_view().textures_view().count();

    ufbxi_check!(
            uc,
            uc.tmp_stack_view().push_copy_run(uc.scene_view().textures_view().as_run()).is_some(),
            "((ufbx_texture**)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbx_texture*), (num_stack_textures), (uc->scene.textures.data)))"
        );

    // Compressed `ufbxi_file_texture_fetch_state`
    let states = uc
        .tmp_view()
        .push_zero_run::<u8>(uc.scene_view().textures_view().count());
    ufbxi_check!(uc, states.is_some(), "states");
    let states = states.unwrap();

    // C: `while (num_stack_textures-- > 0)` — the post-decrement runs on every
    // evaluation of the condition, including the final failing one, so the
    // counter wraps to `SIZE_MAX` on the way out (dead after the loop).
    loop {
        let loop_cond: bool = num_stack_textures > 0;
        num_stack_textures = num_stack_textures.wrapping_sub(1);
        if !loop_cond {
            break;
        }

        let texture: Ref<Texture> = uc.tmp_stack_view().pop_one::<Ref<Texture>>();
        let texture_view: &TextureView = texture.view();
        // Every raw write below travels through the view's own storage pointer,
        // so it stays a sibling of the reads routed through `texture_view`.

        let state: u32 = states.copy_at(texture_view.element().typed_id() as usize) as u32;
        if state == FILE_TEXTURE_FETCH_FINISHED {
            continue;
        }
        // C: `ufbx_shader_texture *shader = texture->shader;` — the result is
        // null-checked before every use.
        let shader: Option<Ref<ShaderTexture>> = texture_view.shader();

        if state == FILE_TEXTURE_FETCH_STARTED {
            states.write_at(
                texture_view.element().typed_id() as usize,
                FILE_TEXTURE_FETCH_FINISHED as u8,
            );

            // HACK: Reuse `tmp_parse` for storing intermediate information as we can clear it.
            buf_clear(uc.tmp_parse_view());

            // Now all non-cyclical dependents should be processed.
            let mut num_deps: usize = 0;

            if texture_view.type_() == TextureType::File {
                let dst = uc.tmp_stack_view().push_one::<OrderedTexture>();
                ufbxi_check!(uc, dst.is_some(), "dst");
                dst.unwrap().write_value(OrderedTexture {
                    texture,
                    order: num_deps,
                });
                num_deps += 1;
            }

            // C: `ufbxi_for_list(ufbx_texture_layer, layer, texture->layers)`
            for layer in Run::from_list(texture_view.layers_view()).iter() {
                let dep_tex: Ref<Texture> = layer.texture();
                if dep_tex.view::<Mut>().file_textures_view().count() > 0 {
                    let dst = uc.tmp_stack_view().push_one::<OrderedTexture>();
                    ufbxi_check!(uc, dst.is_some(), "dst");
                    dst.unwrap().write_value(OrderedTexture {
                        texture: dep_tex,
                        order: num_deps,
                    });
                    num_deps += 1;
                }
            }

            if let Some(shader) = shader {
                // C: `ufbxi_for_list(ufbx_shader_texture_input, input, shader->inputs)`
                for input in Run::from_list(shader.view::<Mut>().inputs_view()).iter() {
                    if let Some(dep_tex) = input.texture() {
                        if dep_tex.view::<Mut>().file_textures_view().count() > 0 {
                            let dst = uc.tmp_stack_view().push_one::<OrderedTexture>();
                            ufbxi_check!(uc, dst.is_some(), "dst");
                            dst.unwrap().write_value(OrderedTexture {
                                texture: dep_tex,
                                order: num_deps,
                            });
                            num_deps += 1;
                        }
                    }
                }
            }

            // Deduplicate the direct dependencies first
            let deps = deduplicate_textures(uc, uc.tmp_parse_view(), num_deps)?;
            let num_deps = deps.len();

            if num_deps == 1 {
                // If we have only a single dependency (that is not the same one) we can just copy the pointer
                // C: struct assignment is a memcpy; `RefList<T>` is not `Copy`,
                // so the two ABI fields are copied individually (and the source
                // may alias the destination when a texture depends on itself,
                // which rules out `copy_nonoverlapping`).
                let src: Ref<Texture> = deps.copy_at(0).texture;
                texture_view
                    .file_textures_view()
                    .write_value(src.view::<Mut>().file_textures());
            } else {
                // Now collect all the file textures and deduplicate them
                let mut num_files: usize = 0;
                // C: `ufbxi_for(ufbxi_ordered_texture, dep, deps, num_deps)`
                for dep in deps.iter() {
                    // C: `ufbxi_for_ptr_list(ufbx_texture, p_tex, dep->texture->file_textures)`
                    for tex in dep
                        .copied()
                        .texture
                        .view::<Mut>()
                        .file_textures_view()
                        .as_run()
                        .iter()
                    {
                        let tex: Ref<Texture> = tex.copied();
                        let dst = uc.tmp_stack_view().push_one::<OrderedTexture>();
                        ufbxi_check!(uc, dst.is_some(), "dst");
                        dst.unwrap().write_value(OrderedTexture {
                            texture: tex,
                            order: num_files,
                        });
                        num_files += 1;
                    }
                }

                // Deduplicate the file textures
                let files = deduplicate_textures(uc, uc.tmp_parse_view(), num_files)?;
                let num_files = files.len();

                let file_textures = uc.result_view().push_run::<Ref<Texture>>(num_files);
                ufbxi_check!(uc, file_textures.is_some(), "texture->file_textures.data");
                let file_textures = file_textures.unwrap();
                for i in 0..num_files {
                    file_textures.write_at(i, files.copy_at(i).texture);
                }
                texture_view.file_textures_view().set_run(file_textures);
            }
        } else {
            if texture_view.type_() == TextureType::File {
                // Simple case: Just point to self
                ufbxi_check!(
                    uc,
                    texture_view
                        .file_textures_view()
                        .push_copy(uc.result_view(), &[texture]),
                    "texture->file_textures.data"
                );

                // In simple cases we can quit here, for more complex file textures queue
                // the texture in case there are other file textures as inputs.
                if texture_view.shader().is_none() {
                    states.write_at(
                        texture_view.element().typed_id() as usize,
                        FILE_TEXTURE_FETCH_FINISHED as u8,
                    );
                    continue;
                }
            }

            // Complex: Process all dependencies first
            states.write_at(
                texture_view.element().typed_id() as usize,
                FILE_TEXTURE_FETCH_STARTED as u8,
            );

            // Push self first so we can return after processing dependencies
            ufbxi_check!(
                    uc,
                    !uc.tmp_stack_view().push_copy_ref(&texture).is_null(),
                    "((ufbx_texture**)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbx_texture*), (1), (&texture)))"
                );
            num_stack_textures += 1;

            // C: `ufbxi_for_list(ufbx_texture_layer, layer, texture->layers)`
            for layer in Run::from_list(texture_view.layers_view()).iter() {
                ufbxi_check!(
                        uc,
                        !uc.tmp_stack_view().push_copy_ref(&layer.texture()).is_null(),
                        "((ufbx_texture**)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbx_texture*), (1), (&layer->texture)))"
                    );
                num_stack_textures += 1;
            }

            if let Some(shader) = shader {
                // C: `ufbxi_for_list(ufbx_shader_texture_input, input, shader->inputs)`
                for input in Run::from_list(shader.view::<Mut>().inputs_view()).iter() {
                    if let Some(input_texture) = input.texture() {
                        ufbxi_check!(
                                uc,
                                !uc.tmp_stack_view().push_copy_ref(&input_texture).is_null(),
                                "((ufbx_texture**)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbx_texture*), (1), (&input->texture)))"
                            );
                        num_stack_textures += 1;
                    }
                }
            }
        }
    }

    Ok(())
}

// ufbx.c:21091-21098 `ufbxi_get_geometry_transform_node`
#[inline(never)]
#[must_use]
pub(crate) fn get_geometry_transform_node(element: &ElementView) -> Option<&NodeView> {
    if element.instances().count == 1 {
        let node: &View<Node> = element.instances_view().at(0);
        if node.has_geometry_transform() {
            return Some(node);
        }
    }
    None
}

// The three walks below take C's `void *p_list, size_t stride` as a typed list
// view: the callers pass `ufbx_vec3_list`s with stride `0` (meaning
// `sizeof(ufbx_vec3)`) and `ufbx_vec4_list`s with stride `sizeof(ufbx_vec4)`, so
// the stride is always the element size.

// ufbx.c:21100-21113 `ufbxi_mirror_vec3_list`
#[inline(never)]
pub(crate) fn mirror_vec3_list<T: Reals>(list: &ListView<T>, axis: MirrorAxis) {
    if axis == MirrorAxis::None || list.count() == 0 {
        return;
    }

    for v in Run::from_list(list).iter() {
        let v = v.xyz_view().reals().at((axis as i32 - 1) as usize);
        v.write_value(-v.copied());
    }
}

// ufbx.c:21115-21129 `ufbxi_scale_vec3_list`
#[inline(never)]
pub(crate) fn scale_vec3_list<T: Reals>(list: &ListView<T>, scale: Real) {
    if list.count() == 0 {
        return;
    }

    for v in Run::from_list(list).iter() {
        v.xyz_view().scale_by(scale);
    }
}

// ufbx.c:21131-21143 `ufbxi_transform_vec3_list`
#[inline(never)]
pub(crate) fn transform_vec3_list<T: Reals, M: Mode>(
    v_list: Option<&ListView<T>>,
    matrix: &View<Matrix, M>,
) {
    let Some(list) = v_list else {
        return;
    };
    if list.count() == 0 {
        return;
    }

    for v in Run::from_list(list).iter() {
        let v = v.xyz_view();
        v.set_vec3(transform_position(matrix, v.vec3()));
    }
}

// ufbx.c:21145-21150 `ufbxi_normalize_vec3_list`
#[inline(never)]
pub(crate) fn normalize_vec3_list(list: &ListView<Vec3>) {
    // C: `ufbxi_nounroll ufbxi_for_list(ufbx_vec3, normal, *list)` — the
    // no-unroll pragma is optimizer-only and has no Rust analogue.
    for normal in Run::from_list(list).iter() {
        normal.write_value(normalize3(normal.copied()));
    }
}

// ufbx.c:21152-21153 forward declaration of `ufbxi_get_geometry_transform`
// (defined at ufbx.c:22841-22867, in the `// -- Updating state from
// properties` banner that this same module owns; ported below at its C-order
// slot). The declaration exists in C only so that `ufbxi_modify_geometry`
// (ufbx.c:21247-21414, ported below) can call it; Rust needs no forward
// declaration, so this comment is the whole port of it.
// C comment: `// Forward declare as we're kind of preprocessing ata here that
// would usually happen later.`

// ufbx.c:21155-21189 `ufbxi_flip_attrib_winding`
#[inline(never)]
pub(crate) fn flip_attrib_winding(
    uc: &Context,
    mesh: &View<Mesh>,
    indices: &ListView<u32>,
    is_position: bool,
) -> Result<(), Fail> {
    // All zero, no flipping needed
    if indices.data() == uc.zero_indices_view().data() || indices.count() == 0 {
        return Ok(());
    }

    if indices.data() == mesh.vertex_position().indices().data && !is_position {
        // Sharing indices with vertex position, already flipped.
        return Ok(());
    } else if indices.data() == uc.consecutive_indices_view().data() {
        // Need to duplicate consecutive indices, but we can cache the per mesh.
        if !uc.tmp_mesh_consecutive_indices_view().data().is_null() {
            // The cached run is `uc`'s own result-arena copy of the consecutive
            // indices for this mesh.
            indices.set_sub_list(uc.tmp_mesh_consecutive_indices_view(), 0, indices.count());
            return Ok(());
        }
        ufbxi_check!(uc, indices.push_dup(uc.result_view()), "indices->data");
        // The push above is the fresh non-null result-arena run.
        uc.tmp_mesh_consecutive_indices_view().set(indices.copied());
    }

    // C: `ufbxi_for_list(ufbx_face, face, mesh->faces)`
    for face in Run::from_list(mesh.faces_view()).iter() {
        if face.num_indices() == 0 {
            continue;
        }
        // C: both sums are `unsigned int` arithmetic (wrapping) before the
        // widening to `size_t`.
        let mut begin: usize = face.index_begin().wrapping_add(1) as usize;
        let mut end: usize = face
            .index_begin()
            .wrapping_add(face.num_indices())
            .wrapping_sub(1) as usize;
        while begin < end {
            // `begin`/`end` lie in the face's span of the mesh's `num_indices`.
            let tmp: u32 = indices.copy_at(begin);
            indices.at(begin).write_value(indices.copy_at(end));
            indices.at(end).write_value(tmp);
            begin += 1;
            end -= 1;
        }
    }

    Ok(())
}

// ufbx.c:21191-21245 `ufbxi_flip_winding`
#[inline(never)]
pub(crate) fn flip_winding(uc: &Context, mesh: &View<Mesh>) -> Result<(), Fail> {
    uc.tmp_mesh_consecutive_indices_view().set_zero();

    flip_attrib_winding(uc, mesh, mesh.vertex_position().indices_view(), true)?;
    flip_attrib_winding(uc, mesh, mesh.vertex_normal().indices_view(), false)?;
    flip_attrib_winding(uc, mesh, mesh.vertex_crease().indices_view(), false)?;

    if mesh.uv_sets().count > 0 {
        // C: `ufbxi_for_list(ufbx_uv_set, set, mesh->uv_sets)`
        for set in Run::from_list(mesh.uv_sets_view()).iter() {
            flip_attrib_winding(uc, mesh, set.vertex_uv().indices_view(), false)?;
            flip_attrib_winding(uc, mesh, set.vertex_tangent().indices_view(), false)?;
            flip_attrib_winding(uc, mesh, set.vertex_bitangent().indices_view(), false)?;
        }
        // C: struct assignment (memcpy) of the vertex-attribute headers; the
        // `Vertex*` structs are not `Copy` in the generated bindings, so the
        // copy is spelled as a byte-identical `copy_nonoverlapping`.
        let set0 = mesh.uv_sets_view().at(0);
        mesh.set_vertex_uv(set0.vertex_uv().copied());
        mesh.set_vertex_bitangent(set0.vertex_bitangent().copied());
        mesh.set_vertex_tangent(set0.vertex_tangent().copied());
    }
    if mesh.color_sets().count > 0 {
        // C: `ufbxi_for_list(ufbx_color_set, set, mesh->color_sets)`
        for set in Run::from_list(mesh.color_sets_view()).iter() {
            flip_attrib_winding(uc, mesh, set.vertex_color().indices_view(), false)?;
        }
        let set0 = mesh.color_sets_view().at(0);
        mesh.set_vertex_color(set0.vertex_color().copied());
    }
    flip_attrib_winding(uc, mesh, mesh.skinned_position().indices_view(), false)?;
    if mesh.skinned_normal().indices().data != mesh.vertex_normal().indices().data {
        flip_attrib_winding(uc, mesh, mesh.skinned_normal().indices_view(), false)?;
    }

    update_vertex_first_index(mesh);

    // Mapping from old index values to flipped ones, reserve index -1
    // (aka `UFBX_NO_INDEX`) for itself.
    if mesh.edges().count > 0 {
        ufbxi_check!(
            uc,
            uc.grow_tmp_arr(mesh.num_indices().wrapping_add(1).wrapping_mul(size_of::<u32>())),
            "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), ((mesh->num_indices + 1) * sizeof(uint32_t)))"
        );
        // C: `uint32_t *index_mapping = (uint32_t*)uc->tmp_arr + 1;` — the
        // reserved `index_mapping[-1]` slot is the tmp array's first element, so
        // the C's `index_mapping[k]` is slot `k + 1` of the run below.
        let index_mapping: Run<'_, u32, Mut> =
            uc.tmp_arr_run_of::<u32>(mesh.num_indices().wrapping_add(1));
        // C: `index_mapping[-1] = UFBX_NO_INDEX;`
        index_mapping.write_at(0, NO_INDEX);
        // C: `ufbxi_for_list(ufbx_face, face, mesh->faces)`
        for face in Run::from_list(mesh.faces_view()).iter() {
            if face.num_indices() == 0 {
                continue;
            }
            let begin: u32 = face.index_begin();
            let count: u32 = face.num_indices().wrapping_sub(1);
            // C: `index_mapping[begin] = begin;` — every face's `[index_begin,
            // index_begin + num_indices)` span lies inside the mesh's
            // `num_indices` indices, so `begin + 1` is inside the run.
            index_mapping.write_at(begin as usize + 1, begin);
            let mut i: u32 = 0;
            while i < count {
                // C: `index_mapping[begin + 1 + i] = begin + count - i;` — as
                // above; `i < count = num_indices - 1` keeps `begin + 1 + i`
                // inside the face's own index span.
                index_mapping.write_at(
                    begin.wrapping_add(1).wrapping_add(i) as usize + 1,
                    begin.wrapping_add(count).wrapping_sub(i),
                );
                i += 1;
            }
        }

        // C: `ufbxi_for_list(ufbx_edge, p_edge, mesh->edges)`
        for p_edge in Run::from_list(mesh.edges_view()).iter() {
            // C-parity: the `(int32_t)` casts are load-bearing — a
            // `UFBX_NO_INDEX` endpoint indexes `index_mapping[-1]`, the slot
            // reserved above, which is slot `0` of the run.
            let (a, b) = (
                index_mapping.copy_at((p_edge.a() as i32 as isize + 1) as usize),
                index_mapping.copy_at((p_edge.b() as i32 as isize + 1) as usize),
            );
            p_edge.set_a(b);
            p_edge.set_b(a);
        }
    }

    Ok(())
}

// ufbx.c:21247-21414 `ufbxi_modify_geometry`
#[inline(never)]
pub(crate) fn modify_geometry(uc: &Context) -> Result<(), Fail> {
    let mut do_mirror: bool = false;
    let do_winding: bool = uc.opts_view().reverse_winding();
    let mut do_scale: bool = false;
    let mut do_geometry_transforms: bool = false;
    if uc.opts_view().geometry_transform_handling() == GeometryTransformHandling::ModifyGeometry
        || uc.opts_view().geometry_transform_handling()
            == GeometryTransformHandling::ModifyGeometryNoFallback
    {
        // Prefetch geometry transforms for processing, they will later be overwritten in `ufbxi_update_node()`.
        // C: `ufbxi_for_ptr_list(ufbx_node, p_node, uc->scene.nodes)`
        for node_view in uc.scene_view().nodes_view().iter() {
            if node_view.is_root() {
                continue;
            }

            node_view
                .set_geometry_transform(get_geometry_transform(node_view.props_view(), node_view));
            if !is_transform_identity(node_view.geometry_transform_view()) {
                node_view
                    .set_geometry_to_node(transform_to_matrix(node_view.geometry_transform_view()));
                node_view.set_has_geometry_transform(true);
            } else {
                node_view.set_geometry_to_node(IDENTITY_MATRIX);
                node_view.set_has_geometry_transform(false);
            }
        }
        do_geometry_transforms = true;
    }
    if uc.mirror_axis() != MirrorAxis::None {
        do_mirror = true;
    }
    if uc.scene_view().metadata_view().geometry_scale() != 1.0 {
        do_scale = true;
    }

    let geometry_scale: Real = uc.scene_view().metadata_view().geometry_scale();
    let mirror_axis: MirrorAxis = uc.mirror_axis();

    // C: `ufbxi_for_ptr_list(ufbx_blend_shape, p_shape, uc->scene.blend_shapes)`
    for shape in uc.scene_view().blend_shapes_view().iter() {
        if do_scale {
            scale_vec3_list(shape.position_offsets_view(), geometry_scale);
        }

        if do_mirror {
            mirror_vec3_list(shape.position_offsets_view(), mirror_axis);
            mirror_vec3_list(shape.normal_offsets_view(), mirror_axis);
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_mesh, p_mesh, uc->scene.meshes)`
    for mesh in uc.scene_view().meshes_view().iter() {
        // The stored entry is a context-owned mesh element, so its
        // provenance is write-capable: `Mut` is the right mode.

        if do_scale {
            scale_vec3_list(mesh.vertex_position().values_view(), geometry_scale);
        }

        let mut do_flip_winding: bool = do_winding;
        if do_mirror {
            mirror_vec3_list(mesh.vertex_position().values_view(), mirror_axis);
            mirror_vec3_list(mesh.vertex_normal().values_view(), mirror_axis);
            // C: `ufbxi_for_list(ufbx_uv_set, set, mesh->uv_sets)`
            let sets = Run::from_list(mesh.uv_sets_view()).iter();
            for set in sets {
                mirror_vec3_list(set.vertex_tangent().values_view(), mirror_axis);
                mirror_vec3_list(set.vertex_bitangent().values_view(), mirror_axis);
            }
            if !uc.opts_view().handedness_conversion_retain_winding() {
                do_flip_winding = !do_flip_winding;
            }
        }

        // Flip face winding retaining the first vertex
        if do_flip_winding {
            mesh.set_reversed_winding(true);
            flip_winding(uc, mesh)?;
        }

        let geo_node: Option<&NodeView> = get_geometry_transform_node(mesh.element());
        if let Some(geo_node) = geo_node.filter(|_| do_geometry_transforms) {
            let mut tangent_matrix: Matrix = geo_node.geometry_to_node();
            tangent_matrix.m03 = 0.0;
            tangent_matrix.m13 = 0.0;
            tangent_matrix.m23 = 0.0;
            let normal_matrix: Matrix = matrix_for_normals(geo_node.geometry_to_node_view());

            transform_vec3_list(
                Some(mesh.vertex_position().values_view()),
                geo_node.geometry_to_node_view(),
            );
            transform_vec3_list(
                Some(mesh.vertex_normal().values_view()),
                View::<Matrix, Const>::from_ref(&normal_matrix),
            );
            normalize_vec3_list(mesh.vertex_normal().values_view());

            // C: `ufbxi_for_list(ufbx_uv_set, set, mesh->uv_sets)`
            let sets = Run::from_list(mesh.uv_sets_view()).iter();
            for set in sets {
                transform_vec3_list(
                    Some(set.vertex_tangent().values_view()),
                    View::<Matrix, Const>::from_ref(&tangent_matrix),
                );
                transform_vec3_list(
                    Some(set.vertex_bitangent().values_view()),
                    View::<Matrix, Const>::from_ref(&tangent_matrix),
                );
                normalize_vec3_list(set.vertex_tangent().values_view());
                normalize_vec3_list(set.vertex_bitangent().values_view());
            }
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_line_curve, p_curve, uc->scene.line_curves)`
    for curve in uc.scene_view().line_curves_view().iter() {
        if do_scale {
            scale_vec3_list(curve.control_points_view(), geometry_scale);
        }

        if do_mirror {
            mirror_vec3_list(curve.control_points_view(), mirror_axis);
        }

        let geo_node: Option<&NodeView> = get_geometry_transform_node(curve.element());
        if let Some(geo_node) = geo_node.filter(|_| do_geometry_transforms) {
            transform_vec3_list(
                Some(curve.control_points_view()),
                geo_node.geometry_to_node_view(),
            );
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_nurbs_curve, p_curve, uc->scene.nurbs_curves)`
    for curve in uc.scene_view().nurbs_curves_view().iter() {
        if do_scale {
            scale_vec3_list(curve.control_points_view(), geometry_scale);
        }

        if do_mirror {
            mirror_vec3_list(curve.control_points_view(), mirror_axis);
        }

        let geo_node: Option<&NodeView> = get_geometry_transform_node(curve.element());
        if let Some(geo_node) = geo_node.filter(|_| do_geometry_transforms) {
            transform_vec3_list(
                Some(curve.control_points_view()),
                geo_node.geometry_to_node_view(),
            );
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_nurbs_surface, p_surface, uc->scene.nurbs_surfaces)`
    for surface in uc.scene_view().nurbs_surfaces_view().iter() {
        if do_scale {
            scale_vec3_list(surface.control_points_view(), geometry_scale);
        }

        if do_mirror {
            mirror_vec3_list(surface.control_points_view(), mirror_axis);
        }

        let geo_node: Option<&NodeView> = get_geometry_transform_node(surface.element());
        if let Some(geo_node) = geo_node.filter(|_| do_geometry_transforms) {
            transform_vec3_list(
                Some(surface.control_points_view()),
                geo_node.geometry_to_node_view(),
            );
        }
    }

    if uc.opts_view().geometry_transform_handling() != GeometryTransformHandling::Preserve {
        // Reset all geometry transforms if we're not preserving them
        let mut defaults: Option<&PropsView> = None;
        // C: `ufbxi_for_ptr_list(ufbx_node, p_node, uc->scene.nodes)`
        for node in uc.scene_view().nodes_view().iter() {
            if defaults.is_none() {
                defaults = node.props_view().defaults_view();
            }

            if node.has_geometry_transform() {
                let node_props: &PropsView = node.props_view();
                set_own_prop_vec3_uniform(node_props, &sp::GeometricTranslation, 0.0);
                set_own_prop_vec3_uniform(node_props, &sp::GeometricRotation, 0.0);
                set_own_prop_vec3_uniform(node_props, &sp::GeometricScaling, 1.0);
            }
        }

        if let Some(defaults) = defaults {
            set_own_prop_vec3_uniform(defaults, &sp::GeometricTranslation, 0.0);
            set_own_prop_vec3_uniform(defaults, &sp::GeometricRotation, 0.0);
            set_own_prop_vec3_uniform(defaults, &sp::GeometricScaling, 1.0);
        }
    }

    Ok(())
}

// ufbx.c:21416-21438 `ufbxi_postprocess_scene`
#[inline(never)]
pub(crate) fn postprocess_scene(uc: &Context) {
    if uc.opts_view().normalize_normals() || uc.opts_view().normalize_tangents() {
        // C: `ufbxi_for_ptr_list(ufbx_mesh, p_mesh, uc->scene.meshes)`
        for mesh in uc.scene_view().meshes_view().iter() {
            // The stored entry is a context-owned mesh element, so its
            // provenance is write-capable: `Mut` is the right mode.

            if uc.opts_view().normalize_normals() {
                normalize_vec3_list(mesh.vertex_normal().values_view());
            }
            if uc.opts_view().normalize_tangents() {
                // C-parity: the loop body normalizes the MESH-level tangent and
                // bitangent lists (not `set->...`), so it repeats the same work
                // once per UV set. Ported verbatim.
                for _ in 0..mesh.uv_sets().count {
                    normalize_vec3_list(mesh.vertex_tangent().values_view());
                    normalize_vec3_list(mesh.vertex_bitangent().values_view());
                }
            }
        }
    }

    if uc.exporter() == Exporter::BlenderBinary {
        uc.scene_view()
            .metadata_view()
            .set_ortho_size_unit(1.0 / uc.scene_view().metadata_view().geometry_scale());
    } else {
        uc.scene_view().metadata_view().set_ortho_size_unit(30.0);
    }
}

// ufbx.c:21440-21448 `ufbxi_next_path_segment`
#[inline(never)]
pub(crate) fn next_path_segment(data: &[u8], begin: usize) -> usize {
    let mut i: usize = begin;
    while i < data.len() {
        if data[i] == b'/' || data[i] == b'\\' {
            return i;
        }
        i += 1;
    }
    data.len()
}

// ufbx.c:21450-21518 `ufbxi_absolute_to_relative_path`
#[inline(never)]
// Safe `fn`: the three strblobs arrive as views over live places (the
// relative path is written last, through `p_dst`'s own setter); the scratch
// path is assembled through a bounds-checked slice over `uc`'s tmp array, so
// the C sizing hazard noted below trips an index assertion instead of an
// overrun.
pub(crate) fn absolute_to_relative_path(
    uc: &Context,
    p_dst: &View<Strblob>,
    p_rel: &View<Strblob>,
    p_src: &View<Strblob>,
    raw: bool,
) -> Result<(), Fail> {
    // C: `const char *rel = ufbxi_strblob_data(p_rel, raw);` etc. — the four
    // header reads, carried as the two selected byte runs.
    let rel_bytes: &[u8] = strblob_bytes(p_rel, raw);
    let src_bytes: &[u8] = strblob_bytes(p_src, raw);
    let mut rel_length: usize = rel_bytes.len();
    let src_length: usize = src_bytes.len();

    if rel_length == 0 || src_length == 0 {
        return Ok(());
    }

    // Absolute paths must start with the same character (either drive or '/')
    if rel_bytes[0] != src_bytes[0] {
        return Ok(());
    }

    // Find the last directory of the path we want to be relative to
    while rel_length > 0 && rel_bytes[rel_length - 1] != b'/' && rel_bytes[rel_length - 1] != b'\\'
    {
        rel_length -= 1;
    }

    if rel_length == 0 {
        return Ok(());
    }
    let separator: u8 = rel_bytes[rel_length - 1];

    ufbxi_check!(
        uc,
        rel_length <= (usize::MAX - src_length) / 3,
        "rel_length <= (SIZE_MAX - src_length) / 3"
    );
    let max_length: usize = rel_length * 3 + src_length;

    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(max_length),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (max_length))"
    );
    // SAFETY: the grow above sized `uc`'s own tmp array to at least
    // `max_length` bytes, one contiguous write-capable allocation that nothing
    // else touches until the intern below reads it back; the bytes may still
    // be uninitialized, which a `u8` slice written before it is read
    // tolerates. The exclusive borrow ends at that read.
    let tmp: &mut [u8] = unsafe { core::slice::from_raw_parts_mut(uc.tmp_arr(), max_length) };
    let mut tmp_length: usize = 0;

    let mut rel_begin: usize = 0;
    let mut src_begin: usize = 0;
    while rel_begin < rel_length && src_begin < src_length {
        let rel_end: usize = next_path_segment(&rel_bytes[..rel_length], rel_begin);
        let src_end: usize = next_path_segment(src_bytes, src_begin);
        let cmp_len = src_end - src_begin;
        if rel_end != src_end
            || memcmp(
                &rel_bytes[rel_begin..rel_begin + cmp_len],
                &src_bytes[src_begin..src_end],
            ) != 0
        {
            break;
        }
        rel_begin = rel_end + 1;
        src_begin = src_end + 1;
    }

    while rel_begin < rel_length {
        let rel_end: usize = next_path_segment(&rel_bytes[..rel_length], rel_begin);
        // `tmp` holds `max_length == 3 * rel_length + src_length` bytes. Each
        // iteration writes three bytes and advances `rel_begin` by at least
        // one (past a possibly empty `rel` segment and its separator), so
        // this loop emits at most `3 * (rel_length - rel_begin)` bytes. The
        // slice indexing bounds every write, here and in the copy loop below.
        tmp[tmp_length] = b'.';
        tmp_length += 1;
        tmp[tmp_length] = b'.';
        tmp_length += 1;
        tmp[tmp_length] = separator;
        tmp_length += 1;
        rel_begin = rel_end + 1;
    }

    while src_begin < src_length {
        let src_end: usize = next_path_segment(src_bytes, src_begin);
        let len: usize = src_end - src_begin;

        // The copied segments plus their separators total exactly
        // `src_length - src_begin` bytes on top of the `..`-prefix written
        // above, so the same accounting as that loop applies.
        tmp[tmp_length..tmp_length + len].copy_from_slice(&src_bytes[src_begin..src_end]);
        tmp_length += len;

        if src_end < src_length {
            tmp[tmp_length] = separator;
            tmp_length += 1;
        }

        src_begin = src_end + 1;
    }

    ufbx_assert!(tmp_length <= max_length);

    // C-parity: `raw` is hardcoded `true` here, independent of the `raw`
    // parameter that selected the source/destination strblob members.
    // SAFETY: `tmp[..tmp_length]` are the initialized bytes just written into
    // the tmp array; the pool copies them.
    let dst: *const u8 = unsafe {
        sp::push_string(
            uc.string_pool_view(),
            tmp.as_ptr(),
            tmp_length,
            ptr::null_mut(),
            true,
        )
    };
    ufbxi_check!(uc, !dst.is_null(), "dst");

    // `dst`/`tmp_length` describe the string just interned in `uc`'s pool. The
    // discriminator visibly selects the matching union member for publication.
    // SAFETY: `dst` is the checked-non-null `tmp_length`-byte string just
    // interned in uc's pool, which outlives the scene.
    let dst = unsafe { String::new_c(dst, tmp_length) };
    if raw {
        strblob_set_blob(p_dst, Blob::from_string(dst));
    } else {
        strblob_set_string(p_dst, dst);
    }

    Ok(())
}

// ufbx.c:21520-21533 `ufbxi_resolve_filenames`
#[inline(never)]
pub(crate) fn resolve_filenames(
    uc: &Context,
    filename: &View<Strblob>,
    absolute_filename: &View<Strblob>,
    relative_filename: &View<Strblob>,
    raw: bool,
) -> Result<(), Fail> {
    if strblob_length(relative_filename, raw) == 0 {
        // C: `(const ufbxi_strblob*)&uc->scene.metadata.raw_original_file_path`
        // / `.original_file_path` — the metadata path field of matching
        // `raw`-ness, viewed in place.
        let original_file_path: &View<Strblob> = if raw {
            uc.scene_view()
                .metadata_view()
                .raw_original_file_path_view()
                .strblob_view()
        } else {
            uc.scene_view()
                .metadata_view()
                .original_file_path_view()
                .strblob_view()
        };

        absolute_to_relative_path(
            uc,
            relative_filename,
            original_file_path,
            absolute_filename,
            raw,
        )?;
    }

    resolve_relative_filename(uc, filename, relative_filename, raw)?;

    Ok(())
}

// ufbx.c:21535-21540 `ufbxi_file_content_less`
#[inline(never)]
pub(crate) fn file_content_less(
    a: &View<FileContent, Const>,
    b: &View<FileContent, Const>,
) -> bool {
    str_less(
        a.absolute_filename_view().bytes(),
        b.absolute_filename_view().bytes(),
    )
}

// ufbx.c:21542-21547 `ufbxi_sort_file_contents`
#[inline(never)]
pub(crate) fn sort_file_contents(uc: &Context, content: Run<'_, FileContent>) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(content.len().wrapping_mul(size_of::<FileContent>())),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbxi_file_content)))"
    );
    stable_sort_run(32, content, uc.tmp_arr_run(), file_content_less);
    Ok(())
}

// ufbx.c:21549-21558 `ufbxi_push_file_content`
#[inline(never)]
pub(crate) fn push_file_content(
    uc: &Context,
    p_filename: &View<String>,
    p_data: &View<Blob>,
) -> Result<(), Fail> {
    if p_data.size() == 0 || p_filename.length() == 0 {
        return Ok(());
    }
    let content = uc.tmp_stack_view().push_one::<FileContent>();
    ufbxi_check!(uc, content.is_some(), "content");

    content.unwrap().write_value(FileContent {
        absolute_filename: p_filename.copied(),
        content: p_data.copied(),
    });
    Ok(())
}

// ufbx.c:21560-21571 `ufbxi_fetch_file_content`
impl<M: Mode> View<FileContent, M> {
    #[inline(always)]
    pub(crate) fn absolute_filename_view(&self) -> &View<String, M> {
        view_project!(self, absolute_filename)
    }

    #[inline(always)]
    pub(crate) fn content(&self) -> Blob {
        view_read_shared!(self, content)
    }
}

#[inline(never)]
pub(crate) fn fetch_file_content(
    file_content: Run<'_, FileContent>,
    p_filename: &View<String>,
    p_data: &View<Blob>,
) {
    if p_data.size() > 0 {
        return;
    }
    let filename: String = p_filename.value();
    let mut index: usize = usize::MAX;
    // C: `ufbxi_macro_lower_bound_eq(ufbxi_file_content, 8, &index,
    // uc->file_content, 0, uc->num_file_content, ...)` — does NOT write
    // `index` on a miss, hence the `SIZE_MAX` pre-initialization above.
    let cmp_lambda = |content_ix: usize| {
        str_less(
            file_content.at(content_ix).absolute_filename_view().bytes(),
            View::<String, Const>::from_ref(&filename).bytes(),
        )
    };
    // C-parity: the equality lambda compares interned string POINTERS, not the
    // bytes.
    let eq_lambda = |content_ix: usize| {
        file_content.at(content_ix).absolute_filename_view().data() == filename.data
    };
    macro_lower_bound_eq(8, &mut index, 0, file_content.len(), cmp_lambda, eq_lambda);
    if index != usize::MAX {
        // SAFETY: a hit is in bounds of `file_content`; `p_data` is the live
        // writable destination Blob field supplied by the caller. Preserve
        // C's whole-struct assignment as one publication.
        unsafe { core::ptr::write(p_data.get(), file_content.at(index).content()) };
    }
}

// ufbx.c:21573-21611 `ufbxi_resolve_file_content`
#[inline(never)]
pub(crate) fn resolve_file_content(uc: &Context) -> Result<(), Fail> {
    let initial_stack: usize = uc.tmp_stack_view().num_items();

    // C: `ufbxi_for_ptr_list(ufbx_video, p_video, uc->scene.videos)`
    let videos: &RefListView<Video> = uc.scene_view().videos_view();
    for video_ix in 0..videos.count() {
        let video: &View<Video> = videos.at(video_ix);
        resolve_filenames(
            uc,
            video.filename_view().strblob_view(),
            video.absolute_filename_view().strblob_view(),
            video.relative_filename_view().strblob_view(),
            false,
        )?;
        resolve_filenames(
            uc,
            video.raw_filename_view().strblob_view(),
            video.raw_absolute_filename_view().strblob_view(),
            video.raw_relative_filename_view().strblob_view(),
            true,
        )?;
        push_file_content(uc, video.absolute_filename_view(), video.content_view())?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_audio_clip, p_clip, uc->scene.audio_clips)`
    let audio_clips: &RefListView<AudioClip> = uc.scene_view().audio_clips_view();
    for clip_ix in 0..audio_clips.count() {
        let clip: &AudioClipView = audio_clips.at(clip_ix);
        clip.set_absolute_filename(find_string_len(clip.props_view(), b"Path", EMPTY_STRING.0));
        clip.set_relative_filename(find_string_len(
            clip.props_view(),
            b"RelPath",
            EMPTY_STRING.0,
        ));
        clip.set_raw_absolute_filename(find_blob_len(clip.props_view(), b"Path", EMPTY_BLOB.0));
        clip.set_raw_relative_filename(find_blob_len(clip.props_view(), b"RelPath", EMPTY_BLOB.0));
        resolve_filenames(
            uc,
            clip.filename_view().strblob_view(),
            clip.absolute_filename_view().strblob_view(),
            clip.relative_filename_view().strblob_view(),
            false,
        )?;
        resolve_filenames(
            uc,
            clip.raw_filename_view().strblob_view(),
            clip.raw_absolute_filename_view().strblob_view(),
            clip.raw_relative_filename_view().strblob_view(),
            true,
        )?;
        push_file_content(uc, clip.absolute_filename_view(), clip.content_view())?;
    }

    uc.set_num_file_content(uc.tmp_stack_view().num_items() - initial_stack);
    // Pops the `num_file_content` entries pushed by the loops above from uc's
    // tmp stack into uc's tmp buffer.
    let file_content = uc
        .tmp_view()
        .push_pop_run::<FileContent>(uc.tmp_stack_view(), uc.num_file_content());
    ufbxi_check!(uc, file_content.is_some(), "uc->file_content");
    let file_content = file_content.unwrap();
    uc.set_file_content(file_content.as_mut_ptr());
    sort_file_contents(uc, file_content)?;

    // C: `ufbxi_for_ptr_list(ufbx_video, p_video, uc->scene.videos)`
    let videos: &RefListView<Video> = uc.scene_view().videos_view();
    for video_ix in 0..videos.count() {
        let video: &View<Video> = videos.at(video_ix);
        fetch_file_content(
            file_content,
            video.absolute_filename_view(),
            video.content_view(),
        );
    }

    // C: `ufbxi_for_ptr_list(ufbx_audio_clip, p_clip, uc->scene.audio_clips)`
    let audio_clips: &RefListView<AudioClip> = uc.scene_view().audio_clips_view();
    for clip_ix in 0..audio_clips.count() {
        let clip: &AudioClipView = audio_clips.at(clip_ix);
        fetch_file_content(
            file_content,
            clip.absolute_filename_view(),
            clip.content_view(),
        );
    }

    Ok(())
}

// ufbx.c:21613-21629 `ufbxi_validate_indices`
#[inline(never)]
pub(crate) fn validate_indices(
    uc: &Context,
    indices_view: &ListView<u32>,
    max_index: usize,
) -> Result<(), Fail> {
    if max_index == 0 && uc.opts_view().index_error_handling() == IndexErrorHandling::Clamp {
        let indices = indices_view.get();
        // SAFETY: `indices` is this view's own live list header. C clears the
        // pointer before the count; no list operation observes the intermediate
        // header state.
        unsafe {
            (*indices).data = ptr::null();
            (*indices).count = 0;
        }
        return Ok(());
    }

    // C: `ufbxi_nounroll ufbxi_for_list(uint32_t, p_ix, *indices)` — the
    // no-unroll pragma is optimizer-only and has no Rust analogue.
    let num_indices = indices_view.count();
    for i in 0..num_indices {
        let ix = indices_view.copy_at(i);
        // C: `ix >= max_index` — `ix` is promoted to `size_t` for the compare.
        if ix as usize >= max_index {
            fix_index(uc, indices_view.at(i), ix, max_index)?;
        }
    }

    Ok(())
}

// ufbx.c:21631-21642 `ufbxi_material_part_usage_less`
pub(crate) fn material_part_usage_less(
    parts: Run<'_, MeshPart>,
    a: &View<u32, Const>,
    b: &View<u32, Const>,
) -> bool {
    let (a, b) = (a.copied(), b.copied());
    let (pa, pb) = (parts.at(a as usize), parts.at(b as usize));
    if pa.face_indices_view().count() == 0 || pb.face_indices_view().count() == 0 {
        if pa.face_indices_view().count() == pb.face_indices_view().count() {
            return a < b;
        }
        return pa.face_indices_view().count() > pb.face_indices_view().count();
    }
    pa.face_indices_view().copy_at(0) < pb.face_indices_view().copy_at(0)
}

// ufbx.c:21644-21704 `ufbxi_finalize_mesh_material`
#[inline(never)]
pub(crate) fn finalize_mesh_material(
    buf: &BufView,
    error: &crate::native::error::ErrorView,
    mesh: &View<Mesh>,
) -> Result<(), Fail> {
    let num_materials: usize = mesh.materials().count;
    let num_parts: usize = mesh.material_parts().count;
    let num_faces: usize = mesh.faces().count;

    let parts: &ListView<MeshPart> = mesh.material_parts_view();
    ufbx_assert!(
        parts.data().is_null()
            || (mesh.material_parts().count == num_materials)
            || (mesh.material_parts().count == 1 && num_materials == 0)
    );

    let face_material: Option<Run<'_, u32>> = if mesh.face_material_view().data().is_null() {
        None
    } else {
        // C-parity: `ufbx_tessellate_nurbs_surface()` leaves `face_material.count` at 0
        // (ufbx.c:28284), so the run is sized by `num_faces` rather than by the list.
        // SAFETY: every caller provides a writable `num_faces`-item run when `data` is
        // non-null.
        Some(unsafe {
            Run::from_raw_parts(mesh.face_material_view().data() as *mut u32, num_faces)
        })
    };

    // Count the number of faces and triangles per material
    // C: `ufbxi_nounroll for (size_t i = 0; i < num_faces; i++)`
    for i in 0..num_faces {
        let face: Face = mesh.faces_view().copy_at(i);
        let mut mat_ix: u32 = 0;

        if let Some(face_material) = face_material {
            mat_ix = face_material.copy_at(i);
            if mat_ix as usize >= num_materials {
                face_material.write_at(i, 0);
                mat_ix = 0;
            }
        }

        if !parts.data().is_null() {
            let part: &View<MeshPart> = mesh.material_parts_view().at(mat_ix as usize);
            mesh_part_add_face(part, face.num_indices);
        }
    }

    if !parts.data().is_null() {
        // Allocate per-material buffers (clear `num_faces` to 0 to re-use it as
        // an index when fetching the face indices).
        let mut part_index: u32 = 0;
        // C: `ufbxi_for(ufbx_mesh_part, part, parts, num_parts)`
        let part_views = Run::from_list(mesh.material_parts_view()).iter();
        for part in part_views {
            // C: `part->index = part_index++;` — assigns the pre-increment value.
            part.set_index(part_index);
            part_index = part_index.wrapping_add(1);
            // `buf` is the result buffer the finalized lists are pushed into.
            let face_indices = buf.push_run::<u32>(part.num_faces());
            ufbxi_check_err!(error, face_indices.is_some(), "part->face_indices.data");
            part.face_indices_view().set_run(face_indices.unwrap());
            part.set_num_faces(0);
        }

        // Fetch the per-material face indices
        // C: `ufbxi_nounroll for (size_t i = 0; i < num_faces; i++)`
        for i in 0..num_faces {
            let mat_ix: u32 = if let Some(face_material) = face_material {
                face_material.copy_at(i)
            } else {
                0
            };
            if (mat_ix as usize) < num_parts {
                let part: &View<MeshPart> = mesh.material_parts_view().at(mat_ix as usize);
                // C: `part->face_indices.data[part->num_faces++] = (uint32_t)i;`
                part.face_indices_view()
                    .at(part.num_faces())
                    .write_value(i as u32);
                part.set_num_faces(part.num_faces().wrapping_add(1));
            }
        }

        let usage_order = mesh.material_part_usage_order_view();
        // `buf` is the result buffer the finalized lists are pushed into.
        let usage_order_run = buf.push_run::<u32>(num_parts);
        ufbxi_check_err!(
            error,
            usage_order_run.is_some(),
            "mesh->material_part_usage_order.data"
        );
        usage_order.set_run(usage_order_run.unwrap());
        for i in 0..num_parts {
            usage_order.at(i).write_value(i as u32);
        }
        unstable_sort_run(Run::from_list(usage_order), |a, b| {
            material_part_usage_less(Run::from_list(mesh.material_parts_view()), a, b)
        });
    }

    Ok(())
}

// ufbx.c:21706-21710 `ufbxi_anim_imp`
// C declares no `ufbx_static_assert` for this one (contrast `ufbxi_scene_imp` /
// `ufbxi_mesh_imp`), but `ufbxi_get_imp(ufbxi_anim_imp, anim)` (ufbx.c:31334)
// depends on the same header-then-payload layout, so the offset is pinned here.
#[repr(C)]
pub(crate) struct AnimImp {
    pub refcount: Refcount,
    pub anim: Anim,
    pub magic: u32,
}

const _: () = assert!(core::mem::offset_of!(AnimImp, anim) == size_of::<Refcount>());

// SAFETY: `#[repr(C)]` with `refcount` leading, `ANIM_IMP_MAGIC` is the magic
// `ufbxi_get_imp(ufbxi_anim_imp, ...)` users check, `Payload` is the public
// struct at the pinned offset, and `header_parts` projects the two named
// fields of the passed `imp`.
unsafe impl crate::native::parse::ImpRecover for AnimImp {
    type Payload = Anim;
    const MAGIC: u32 = crate::native::allocator::ANIM_IMP_MAGIC;

    #[inline(always)]
    unsafe fn header_parts(imp: *mut Self) -> (*mut Refcount, *mut u32) {
        // SAFETY: the caller vouches `imp` addresses a live `AnimImp`, so these
        // field projections stay inside that allocation.
        unsafe { (&raw mut (*imp).refcount, &raw mut (*imp).magic) }
    }
}

// SAFETY: `parts` projects the three named fields of the passed `imp` (layout
// pinned by the `offset_of` assert above).
unsafe impl crate::native::parse::ImpHeader for AnimImp {
    #[inline(always)]
    unsafe fn parts(imp: *mut Self) -> (*mut Refcount, *mut Self::Payload, *mut u32) {
        // SAFETY: the caller vouches `imp` addresses a live `AnimImp`, so these
        // field projections stay inside that allocation.
        unsafe {
            (
                &raw mut (*imp).refcount,
                &raw mut (*imp).anim,
                &raw mut (*imp).magic,
            )
        }
    }
}

// ufbx.c:21712-21722 `ufbxi_push_anim`
#[inline(never)]
pub(crate) fn push_anim(
    uc: &Context,
    layers: &RefListView<AnimLayer>,
    begin: usize,
    num_layers: usize,
) -> Result<Ref<Anim>, Fail> {
    let anim = uc.result_view().push_zero_one::<Anim>();
    ufbxi_check!(uc, anim.is_some(), "anim");
    let anim = anim.unwrap();
    anim.layers_view().set_sub_list(layers, begin, num_layers);
    // C: `*p_anim = anim;`
    // SAFETY: `anim` is the fresh result-arena push above (scene lifetime).
    Ok(unsafe { anim.to_ref() })
}

// ufbx.c:21724-22707 `ufbxi_finalize_scene`
// The single ~985-line pass that turns the parsed element/connection scratch
// into the public `ufbx_scene` graph. Split into no helpers upstream, so it is
// ported as one function.
#[inline(never)]
// Stays `unsafe fn`: ~1900 lines of raw arena work (push/pop runs, element
// pointer patching, per-element fetch/sort passes) with ~930 residual raw
// operations threaded through hundreds of escaping locals — no honest
// clustering exists, only a whole-body wrap.
pub(crate) unsafe fn finalize_scene<'a>(uc: &'a Context) -> Result<(), Fail> {
    let num_elements: usize = uc.num_elements() as usize;

    let scene_elements = uc.result_view().push_run::<Ref<Element>>(num_elements);
    ufbxi_check!(uc, scene_elements.is_some(), "uc->scene.elements.data");

    uc.scene_view()
        .metadata_view()
        .set_element_buffer_size(uc.tmp_element_byte_offset());
    let element_data = uc
        .result_view()
        .push_pop_run::<u64>(uc.tmp_elements_view(), uc.tmp_element_byte_offset() / 8);
    ufbxi_check!(uc, element_data.is_some(), "element_data");
    let element_data: Run<'_, u64> = element_data.unwrap();
    // C: `(ufbx_element*)(element_data + offset)`.
    let element_at = |offset: usize| -> Ref<Element> {
        ufbx_assert!(offset / 8 < element_data.len());
        // SAFETY: every offset below was recorded by `ufbxi_push_element_size()` for
        // the 8-aligned element it pushed into this same blob, so it is in bounds and
        // heads a live `ufbx_element` of the result arena.
        unsafe { Ref::from_ptr((element_data.as_mut_ptr() as *mut u8).add(offset) as *mut Element) }
    };

    // C reads `uc->tmp_element_offsets.num_items` as the `ufbxi_push_pop()`
    // count argument; hoisted to a local so the `&mut` borrow of the same
    // buffer does not overlap the read.
    let num_element_offsets: usize = uc.tmp_element_offsets_view().num_items();
    let element_offsets = uc
        .tmp_view()
        .push_pop_run::<usize>(uc.tmp_element_offsets_view(), num_element_offsets);
    buf_free(uc.tmp_element_offsets_view());
    ufbxi_check!(uc, element_offsets.is_some(), "element_offsets");
    // The offsets are the one `ufbxi_push_pop`-materialized block popped above,
    // one `size_t` per element: `ufbxi_push_element_size` pushes exactly one
    // offset per `uc->num_elements++` (ufbx.c:12361-12364), so the run holds
    // `num_elements` entries and every element id indexes it. Nothing writes it
    // while the walk below reads it.
    let element_offsets = element_offsets.unwrap();
    // C stores into `uc->scene.elements.data[i]`; the destination run is derived
    // from the list base, which the check above proved non-null.
    let scene_elements = scene_elements.unwrap();
    for i in 0..num_elements {
        let element: Ref<Element> = element_at(element_offsets.copy_at(i));

        if let Some(node) = element.downcast::<Node>() {
            let node: &NodeView = node.view();
            if node.scale_helper().is_some() {
                let extra: Option<&View<NodeExtra>> = element_extra(uc, node);
                ufbx_assert!(extra.is_some());
                let extra_view: &View<NodeExtra> = extra.unwrap();
                node.set_scale_helper(
                    element_at(element_offsets.copy_at(extra_view.scale_helper_id() as usize))
                        .downcast::<Node>(),
                );
            }
        }

        scene_elements.write_at(i, element);
    }

    uc.scene_view().elements_view().set_run(scene_elements);
    buf_free(uc.tmp_element_offsets_view());
    buf_free(uc.tmp_elements_view());

    let element_flags = ElementFlags::push_zero(uc, num_elements)?;

    uc.scene_view()
        .metadata_view()
        .set_original_file_path(find_string_len(
            uc.scene_view().metadata_view().scene_props_view(),
            b"DocumentUrl",
            EMPTY_STRING.0,
        ));
    uc.scene_view()
        .metadata_view()
        .set_raw_original_file_path(find_blob_len(
            uc.scene_view().metadata_view().scene_props_view(),
            b"DocumentUrl",
            EMPTY_BLOB.0,
        ));

    // Resolve and add the connections to elements
    resolve_connections(uc)?;
    add_connections_to_elements(uc)?;
    linearize_nodes(uc)?;

    for type_ in 0..ELEMENT_TYPE_COUNT {
        let num_typed: usize = uc.tmp_typed_element_offsets_at(type_).num_items();
        let typed_offsets = uc
            .tmp_view()
            .push_pop_run::<usize>(uc.tmp_typed_element_offsets_at(type_), num_typed);
        buf_free(uc.tmp_typed_element_offsets_at(type_));
        ufbxi_check!(uc, typed_offsets.is_some(), "typed_offsets");
        let typed_offsets = typed_offsets.unwrap();

        let typed_elems: &RefListView<Element> = uc.scene_view().elements_by_type_at(type_);
        let typed_data = uc.result_view().push_run::<Ref<Element>>(num_typed);
        ufbxi_check!(uc, typed_data.is_some(), "typed_elems->data");

        // C stores into `typed_elems->data[i]`; the destination run is derived
        // from the list base, which the check above proved non-null.
        let typed_data = typed_data.unwrap();
        for i in 0..num_typed {
            typed_data.write_at(i, element_at(typed_offsets.copy_at(i)));
        }
        typed_elems.set_run(typed_data);

        // C repeats the free of the same, already emptied buffer here;
        // `buf_free` nulls `chunks`, so this second call is the no-op C's is.
        buf_free(uc.tmp_typed_element_offsets_at(type_));
    }

    // Create named elements
    let name_elems = uc.result_view().push_run::<NameElement>(num_elements);
    ufbxi_check!(uc, name_elems.is_some(), "uc->scene.elements_by_name.data");

    let elements: &RefListView<Element> = uc.scene_view().elements_view();
    // C writes `&uc->scene.elements_by_name.data[i]`; the destination run is
    // the viewed list allocated and checked above.
    let name_elems = name_elems.unwrap();

    for i in 0..num_elements {
        let elem: Ref<Element> = elements.ref_at(i);
        let elem_view: &ElementView = elem.view();
        let name_elem: &View<NameElement> = name_elems.at(i);

        name_elem.set_name(elem_view.name());
        name_elem.set_type(elem_view.type_());
        name_elem.set_internal_key(get_name_key(elem_view.name_view().bytes()));
        name_elem.set_element(elem);
    }
    uc.scene_view().elements_by_name_view().set_run(name_elems);

    sort_name_elements(uc, name_elems)?;

    // Setup node children arrays and attribute pointers/lists
    // C: `ufbxi_for_ptr_list(ufbx_node, p_node, uc->scene.nodes)`
    let scene_nodes: &RefListView<Node> = uc.scene_view().nodes_view();
    for node_ix in 0..scene_nodes.count() {
        let node: &NodeView = scene_nodes.at(node_ix);
        // C keeps the ITERATOR itself as `parent->children.data`, so the slot
        // pointer is derived from the list base rather than from `node`.
        let p_node: *const Ref<Node> = scene_nodes.data().wrapping_add(node_ix);
        let node_ref: Ref<Node> = scene_nodes.ref_at(node_ix);
        if let Some(parent_ref) = node.parent() {
            let parent: &NodeView = parent_ref.view();
            // SAFETY (this count bump and the `set_data` below):
            // `linearize_nodes` ordered the scene's node-pointer run so each
            // parent's children are contiguous; the first child seen sets
            // `data` to its own slot in that run, and each later child is the
            // next slot, so the count never exceeds the children present in
            // the run. The slots are non-null `Ref<ufbx_node>`s in uc's result
            // buffer (scene lifetime). Between the bump and the first `data`
            // store only `data` is read.
            unsafe {
                parent
                    .children_view()
                    .set_count(parent.children_view().count() + 1)
            };
            if parent.children_view().data().is_null() {
                // `linearize_nodes` ordered the node-pointer run so each parent's
                // children are contiguous, and `p_node` is the first of them.
                // SAFETY: see the count bump above.
                unsafe { parent.children_view().set_data(p_node) };
            }

            if node.is_geometry_transform_helper() {
                parent.set_geometry_transform_helper(Some(node_ref));
            }

            // Force top-level nodes to have `UFBX_INHERIT_MODE_NORMAL` to make unit scaling work.
            if parent.is_root()
                && uc.opts_view().space_conversion() == SpaceConversion::TransformRoot
                && uc.opts_view().inherit_mode_handling() == InheritModeHandling::Preserve
            {
                node.set_original_inherit_mode(InheritMode::Normal);
                node.set_inherit_mode(InheritMode::Normal);
            }

            // RrSs nodes inherit scale from their parent, Rrs ignore the scale of
            // their _immediate_ parent, potentially multiple if chained.
            if node.original_inherit_mode() == InheritMode::ComponentwiseScale {
                node.set_inherit_scale_node(Some(parent_ref));
            } else if node.original_inherit_mode() == InheritMode::IgnoreParentScale {
                node.set_inherit_scale_node(parent.inherit_scale_node());
            }
        }

        let conns = find_dst_connections(node.element(), None);

        // C: `ufbxi_for_list(ufbx_connection, conn, conns)`
        for conn in conns.iter() {
            let elem_ref: Ref<Element> = conn.src();

            let elem_view: &ElementView = elem_ref.view();
            let type_: ElementType = elem_view.type_();
            if !(type_ as u32 >= ELEMENT_TYPE_FIRST_ATTRIB
                && type_ as u32 <= ELEMENT_TYPE_LAST_ATTRIB)
            {
                continue;
            }

            // C: `size_t index = node->all_attribs.count++;` — the
            // pre-increment value.
            let index: usize = node.all_attribs_view().count();
            // SAFETY: the count runs ahead of `data` while attributes are
            // collected (only `count` is read meanwhile); after the loop the
            // list is retargeted either at a fresh run of exactly `count`
            // pointers or, for one attribute, at the node's own `attrib` slot.
            unsafe { node.all_attribs_view().set_count(index + 1) };
            if index == 0 {
                node.set_attrib(Some(elem_ref));
                node.set_attrib_type(type_);
            } else {
                if index == 1 {
                    ufbxi_check!(
                        uc,
                        // `Option<Ref<ufbx_element>>` is niche-packed to the bare
                        // `ufbx_element*`.
                        !uc.tmp_stack_view().push_copy_ref(&node.attrib()).is_null(),
                        "((ufbx_element**)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbx_element*), (1), (&node->attrib)))"
                    );
                }
                ufbxi_check!(
                    uc,
                    !uc.tmp_stack_view().push_copy_ref(&elem_ref).is_null(),
                    "((ufbx_element**)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbx_element*), (1), (&elem)))"
                );
            }

            match elem_view.type_() {
                ElementType::Mesh => node.set_mesh(elem_ref.downcast::<Mesh>()),
                ElementType::Light => node.set_light(elem_ref.downcast::<Light>()),
                ElementType::Camera => node.set_camera(elem_ref.downcast::<Camera>()),
                ElementType::Bone => node.set_bone(elem_ref.downcast::<Bone>()),
                _ => { /* No shorthand */ }
            }
        }

        if node.all_attribs_view().count() > 1 {
            ufbxi_check!(
                uc,
                node.all_attribs_view().push_pop(
                    uc.result_view(),
                    uc.tmp_stack_view(),
                    node.all_attribs_view().count()
                ),
                "node->all_attribs.data"
            );
        } else if node.all_attribs_view().count() == 1 {
            // The node's own single element-pointer field IS the one-entry list.
            // SAFETY: with `count == 1` the loop set `attrib` to the one
            // non-null attribute at `index == 0`; its slot lives inside the
            // node in the result-buffer element blob (scene lifetime).
            unsafe {
                node.all_attribs_view()
                    .set_data(node.attrib_ptr() as *const Ref<Element>)
            };
        }

        fetch_dst_elements_header(
            uc,
            element_flags,
            node.materials_view().as_element_list(),
            node.element(),
            false,
            None,
            ElementType::Material,
        )?;
    }

    // Resolve bind pose bones that don't use the normal connection system
    // C: `ufbxi_for_ptr_list(ufbx_pose, p_pose, uc->scene.poses)`
    let scene_poses: &RefListView<Pose> = uc.scene_view().poses_view();
    for pose_ix in 0..scene_poses.count() {
        let pose: &View<Pose> = scene_poses.at(pose_ix);
        let pose_ref: Ref<Pose> = scene_poses.ref_at(pose_ix);

        // HACK: Transport `ufbxi_tmp_bone_pose` array through the `ufbx_bone_pose` pointer
        let num_bones: usize = pose.bone_poses_view().count();
        // SAFETY: the pose parse left its `num_bones` stashed `ufbxi_tmp_bone_pose`
        // records in this field (ufbx.c:14766), live for the walk below.
        let tmp_poses: Run<'_, TmpBonePose> = unsafe {
            Run::from_raw_parts(pose.bone_poses_view().data() as *mut TmpBonePose, num_bones)
        };
        let bone_poses = uc.result_view().push_run::<BonePose>(num_bones);
        ufbxi_check!(uc, bone_poses.is_some(), "pose->bone_poses.data");
        pose.bone_poses_view().set_run(bone_poses.unwrap());

        // Filter only found bones
        let mut num_bones: usize = 0;
        for tmp_pose in tmp_poses.iter() {
            let Some(elem) = find_element_by_fbx_id(uc, tmp_pose.bone_fbx_id()) else {
                continue;
            };
            let elem_view: &ElementView = elem.view();
            let Some(node_ref) = elem.downcast::<Node>() else {
                continue;
            };

            let node: &NodeView = node_ref.view();
            // C: `&pose->bone_poses.data[pose->bone_poses.count++]`
            let bone: &View<BonePose> = pose.bone_poses_view().at(num_bones);
            num_bones += 1;
            bone.set_bone_node(node_ref);
            bone.set_bone_to_world(tmp_pose.bone_to_world());

            if pose.is_bind_pose() {
                if node.bind_pose().is_none() {
                    node.set_bind_pose(Some(pose_ref));
                }

                let node_conns = find_src_connections(elem_view, None);
                // C: `ufbxi_for_list(ufbx_connection, conn, node_conns)`
                for conn in node_conns.iter() {
                    let dst_ref: Ref<Element> = conn.dst();
                    let dst_view: &ElementView = dst_ref.view();
                    if dst_view.type_() != ElementType::SkinCluster {
                        continue;
                    }
                    let cluster: &View<SkinCluster> =
                        dst_ref.downcast::<SkinCluster>().unwrap().view();
                    if matrix_all_zero(cluster.bind_to_world_view()) {
                        cluster.set_bind_to_world(bone.bone_to_world());
                    }
                }
            }
        }
        pose.bone_poses_view().truncate(num_bones);
        sort_bone_poses(uc, pose)?;
    }

    // Fetch pointers that may break elements

    // Setup node attribute instances
    // C: `for (int type = UFBX_ELEMENT_TYPE_FIRST_ATTRIB; type <= UFBX_ELEMENT_TYPE_LAST_ATTRIB; type++)`
    let mut attrib_type: u32 = ELEMENT_TYPE_FIRST_ATTRIB;
    while attrib_type <= ELEMENT_TYPE_LAST_ATTRIB {
        let typed_elems: &RefListView<Element> =
            uc.scene_view().elements_by_type_at(attrib_type as usize);
        // C: `ufbxi_for_ptr_list(ufbx_element, p_elem, uc->scene.elements_by_type[type])`
        for elem_ix in 0..typed_elems.count() {
            let elem: &ElementView = typed_elems.at(elem_ix);
            fetch_src_elements(
                uc,
                element_flags,
                elem.instances_view().as_element_list(),
                elem,
                true,
                None,
                ElementType::Node,
            )?;
        }
        attrib_type += 1;
    }

    let search_node: bool = uc.version() < 7000;

    // C: `ufbxi_for_ptr_list(ufbx_skin_cluster, p_cluster, uc->scene.skin_clusters)`
    let scene_skin_clusters: &RefListView<SkinCluster> = uc.scene_view().skin_clusters_view();
    for cluster_ix in 0..scene_skin_clusters.count() {
        let cluster: &View<SkinCluster> = scene_skin_clusters.at(cluster_ix);
        cluster.set_bone_node(fetch_dst_node_header(cluster.element()));
    }

    // C: `ufbxi_for_ptr_list(ufbx_skin_deformer, p_skin, uc->scene.skin_deformers)`
    let scene_skin_deformers: &RefListView<SkinDeformer> = uc.scene_view().skin_deformers_view();
    for skin_ix in 0..scene_skin_deformers.count() {
        let skin_view: &View<SkinDeformer> = scene_skin_deformers.at(skin_ix);
        fetch_dst_elements_header(
            uc,
            element_flags,
            skin_view.clusters_view().as_element_list(),
            skin_view.element(),
            true,
            None,
            ElementType::SkinCluster,
        )?;

        // Remove clusters without a valid `bone`
        if !uc.opts_view().connect_broken_elements() {
            let clusters: &RefListView<SkinCluster> = skin_view.clusters_view();
            let num_clusters: usize = clusters.count();
            // C compacts `skin->clusters.data[i - num_broken] = ...[i]`; both ends
            // are derived from the list base.
            let mut num_broken: usize = 0;
            for i in 0..num_clusters {
                if clusters.at(i).bone_node().is_none() {
                    num_broken += 1;
                } else if num_broken > 0 {
                    clusters.set_ref_at(i - num_broken, clusters.ref_at(i));
                }
            }
            clusters.truncate(num_clusters - num_broken);
        }

        let mut total_weights: usize = 0;
        // C: `ufbxi_for_ptr_list(ufbx_skin_cluster, p_cluster, skin->clusters)`
        let clusters: &RefListView<SkinCluster> = skin_view.clusters_view();
        for cluster_ix in 0..clusters.count() {
            let num_weights: usize = clusters.at(cluster_ix).num_weights();
            ufbxi_check!(
                uc,
                usize::MAX - total_weights > num_weights,
                "SIZE_MAX - total_weights > cluster->num_weights"
            );
            total_weights += num_weights;
        }

        let mut num_vertices: usize = 0;

        // Iterate through meshes so we can pad the vertices to the largest one
        {
            let conns = find_src_connections(skin_view.element(), None);
            // C: `ufbxi_for_list(ufbx_connection, conn, conns)`
            for conn in conns.iter() {
                let mut mesh: Option<Ref<Mesh>> = None;
                if conn.dst_prop_view().length() > 0 {
                    continue;
                }
                let dst_ref: Ref<Element> = conn.dst();
                let dst_view: &ElementView = dst_ref.view();
                if dst_view.type_() == ElementType::Mesh {
                    mesh = Some(dst_ref.downcast::<Mesh>().unwrap());
                } else if dst_view.type_() == ElementType::Node {
                    let mut node: &NodeView = dst_ref.downcast::<Node>().unwrap().view();
                    if let Some(helper) = node.geometry_transform_helper() {
                        node = helper.view();
                    }
                    mesh = node.mesh();
                }
                let Some(mesh) = mesh else {
                    continue;
                };
                let mesh_view: &View<Mesh> = mesh.view();
                num_vertices = max_sz(num_vertices, mesh_view.num_vertices());
            }
        }

        if !uc.opts_view().skip_skin_vertices() {
            ufbxi_check!(
                uc,
                skin_view
                    .vertices_view()
                    .push_zero(uc.result_view(), num_vertices),
                "skin->vertices.data"
            );

            ufbxi_check!(
                uc,
                skin_view
                    .weights_view()
                    .push_zero(uc.result_view(), total_weights),
                "skin->weights.data"
            );

            let retain_all: bool = !uc.opts_view().clean_skin_weights();

            // The two runs pushed above, reached as lists: `at()` bounds every
            // element access against the count each was given.
            let skin_vertices: &ListView<SkinVertex> = skin_view.vertices_view();
            let skin_weights: &ListView<SkinWeight> = skin_view.weights_view();

            // Count the number of weights per vertex
            // C: `ufbxi_for_ptr_list(ufbx_skin_cluster, p_cluster, skin->clusters)`
            let clusters: &RefListView<SkinCluster> = skin_view.clusters_view();
            for cluster_ix in 0..clusters.count() {
                let cluster: &View<SkinCluster> = clusters.at(cluster_ix);
                for i in 0..cluster.num_weights() {
                    // The cluster's `vertices`/`weights` runs both hold
                    // `num_weights` entries (ufbx.c:14117, 16103), so the list
                    // index is in bounds.
                    let vertex: u32 = cluster.vertices()[i];
                    if (vertex as usize) < num_vertices
                        && (retain_all || cluster.weights()[i] > 0.0)
                    {
                        let skin_vertex: &View<SkinVertex> = skin_vertices.at(vertex as usize);
                        skin_vertex.set_num_weights(skin_vertex.num_weights().wrapping_add(1));
                    }
                }
            }

            let default_dq: Real = if skin_view.skinning_method() == SkinningMethod::DualQuaternion
            {
                1.0f32 as Real
            } else {
                0.0f32 as Real
            };

            // Prefix sum to assign the vertex weight offsets and set up default DQ values
            let mut offset: u32 = 0;
            let mut max_weights: u32 = 0;
            for i in 0..num_vertices {
                let skin_vertex: &View<SkinVertex> = skin_vertices.at(i);
                skin_vertex.set_weight_begin(offset);
                skin_vertex.set_dq_weight(default_dq);
                let num_weights: u32 = skin_vertex.num_weights();
                offset = offset.wrapping_add(num_weights);
                skin_vertex.set_num_weights(0);

                if num_weights > max_weights {
                    max_weights = num_weights;
                }
            }
            ufbx_assert!(offset as usize <= total_weights);
            skin_view.set_max_weights_per_vertex(max_weights as usize);

            // Copy the DQ weights to vertices
            for i in 0..skin_view.num_dq_weights() {
                // The skin's `dq_vertices`/`dq_weights` runs both hold
                // `num_dq_weights` entries (ufbx.c:14097-14101), so the list
                // index is in bounds.
                let vertex: u32 = skin_view.dq_vertices()[i];
                if (vertex as usize) < num_vertices {
                    skin_vertices
                        .at(vertex as usize)
                        .set_dq_weight(skin_view.dq_weights()[i]);
                }
            }

            // Copy the weights to vertices
            let mut cluster_index: u32 = 0;
            // C: `ufbxi_for_ptr_list(ufbx_skin_cluster, p_cluster, skin->clusters)`
            let clusters: &RefListView<SkinCluster> = skin_view.clusters_view();
            for cluster_ix in 0..clusters.count() {
                let cluster: &View<SkinCluster> = clusters.at(cluster_ix);
                for i in 0..cluster.num_weights() {
                    // The cluster's `vertices`/`weights` runs both hold
                    // `num_weights` entries (see the counting pass above).
                    let vertex: u32 = cluster.vertices()[i];
                    if (vertex as usize) < num_vertices
                        && (retain_all || cluster.weights()[i] > 0.0)
                    {
                        // C: `skin->vertices.data[vertex].num_weights++` — the
                        // pre-increment value.
                        let skin_vertex: &View<SkinVertex> = skin_vertices.at(vertex as usize);
                        let local_index: u32 = skin_vertex.num_weights();
                        skin_vertex.set_num_weights(local_index.wrapping_add(1));
                        let index: u32 = skin_vertex.weight_begin().wrapping_add(local_index);
                        // The counting pass gave each vertex exactly
                        // `num_weights` slots starting at its `weight_begin` and
                        // `local_index` counts the weights written for this
                        // vertex so far, so `index` stays inside the
                        // `total_weights`-long `skin_weights` run.
                        let skin_weight: &View<SkinWeight> = skin_weights.at(index as usize);
                        skin_weight.set_cluster_index(cluster_index);
                        skin_weight.set_weight(cluster.weights()[i]);
                    }
                }
                cluster_index = cluster_index.wrapping_add(1);
            }

            // Sort the vertex weights by descending weight value
            sort_skin_weights(uc, skin_view)?;
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_blend_deformer, p_blend, uc->scene.blend_deformers)`
    let scene_blend_deformers: &RefListView<BlendDeformer> = uc.scene_view().blend_deformers_view();
    for blend_ix in 0..scene_blend_deformers.count() {
        let blend: &View<BlendDeformer> = scene_blend_deformers.at(blend_ix);
        fetch_dst_elements_header(
            uc,
            element_flags,
            blend.channels_view().as_element_list(),
            blend.element(),
            true,
            None,
            ElementType::BlendChannel,
        )?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_cache_deformer, p_deformer, uc->scene.cache_deformers)`
    let scene_cache_deformers: &RefListView<CacheDeformer> = uc.scene_view().cache_deformers_view();
    for deformer_ix in 0..scene_cache_deformers.count() {
        let deformer_view: &CacheDeformerView = scene_cache_deformers.at(deformer_ix);
        deformer_view.set_channel(find_string_len(
            deformer_view.props_view(),
            b"ChannelName",
            EMPTY_STRING.0,
        ));
        deformer_view.set_file(fetch_dst_ref::<CacheFile>(
            deformer_view.element(),
            ConnectionPropKey::from_option(None),
        ));
    }

    // C: `ufbxi_for_ptr_list(ufbx_cache_file, p_cache, uc->scene.cache_files)`
    let scene_cache_files: &RefListView<CacheFile> = uc.scene_view().cache_files_view();
    for cache_ix in 0..scene_cache_files.count() {
        let cache_view: &CacheFileView = scene_cache_files.at(cache_ix);

        cache_view.set_absolute_filename(find_string_len(
            cache_view.props_view(),
            b"CacheAbsoluteFileName",
            EMPTY_STRING.0,
        ));
        cache_view.set_relative_filename(find_string_len(
            cache_view.props_view(),
            b"CacheFileName",
            EMPTY_STRING.0,
        ));

        cache_view.set_raw_absolute_filename(find_blob_len(
            cache_view.props_view(),
            b"CacheAbsoluteFileName",
            EMPTY_BLOB.0,
        ));
        cache_view.set_raw_relative_filename(find_blob_len(
            cache_view.props_view(),
            b"CacheFileName",
            EMPTY_BLOB.0,
        ));

        let type_: i64 = api_find_int_len(cache_view.props_view(), b"CacheFileType", 0);
        let format = match type_ {
            0 => Some(CacheFileFormat::Unknown),
            1 => Some(CacheFileFormat::Pc2),
            2 => Some(CacheFileFormat::Mc),
            _ => None,
        };
        if let Some(format) = format {
            cache_view.set_format(format);
        }

        resolve_filenames(
            uc,
            cache_view.filename_view().strblob_view(),
            cache_view.absolute_filename_view().strblob_view(),
            cache_view.relative_filename_view().strblob_view(),
            false,
        )?;
        resolve_filenames(
            uc,
            cache_view.raw_filename_view().strblob_view(),
            cache_view.raw_absolute_filename_view().strblob_view(),
            cache_view.raw_relative_filename_view().strblob_view(),
            true,
        )?;
    }

    ufbx_assert!(
        uc.tmp_full_weights_view().num_items() == uc.scene_view().blend_channels_view().count()
    );
    // C reads `uc->tmp_full_weights.num_items` as the `ufbxi_push_pop()` count
    // argument; hoisted so the `&mut` borrow does not overlap the read.
    let num_full_weights: usize = uc.tmp_full_weights_view().num_items();
    let full_weights_base: *mut List<Real> = uc
        .tmp_view()
        .push_pop::<List<Real>>(uc.tmp_full_weights_view(), num_full_weights);
    buf_free(uc.tmp_full_weights_view());
    ufbxi_check!(uc, !full_weights_base.is_null(), "full_weights");

    // C: `ufbxi_for_ptr_list(ufbx_blend_channel, p_channel, uc->scene.blend_channels)`
    let scene_blend_channels: &RefListView<BlendChannel> = uc.scene_view().blend_channels_view();
    for channel_ix in 0..scene_blend_channels.count() {
        let channel: &View<BlendChannel> = scene_blend_channels.at(channel_ix);

        fetch_blend_keyframes(uc, channel.keyframes_view(), channel.element())?;

        // C carries `full_weights` as a cursor advanced once per channel; the
        // popped run holds one list header per blend channel, so the per-channel
        // header is derived from the run's base.
        // SAFETY: `channel_ix` is below the blend-channel count, which the assert
        // above pins to the popped run's length, so the offset addresses a live
        // header of that `uc`-owned run — write-capable provenance for the view.
        let full_weights: &ListView<Real> =
            unsafe { ListView::<Real>::from_ptr(full_weights_base.wrapping_add(channel_ix)) };

        let keyframes: &ListView<BlendKeyframe> = channel.keyframes_view();
        for i in 0..keyframes.count() {
            let key: &View<BlendKeyframe> = keyframes.at(i);
            key.set_target_weight(1.0f32 as Real);
            if i < full_weights.count() {
                if !uc.blender_full_weights() {
                    key.set_target_weight(full_weights.copy_at(i) / 100.0);
                } else if full_weights.count() == key.shape().view::<Mut>().num_offsets() {
                    if i == 0 {
                        // Duplicate `index_data` for modification if we retain DOM
                        if uc.opts_view().retain_dom() {
                            ufbxi_check!(
                                uc,
                                full_weights.push_dup(uc.result_view()),
                                "full_weights->data"
                            );
                        }
                        // C: `ufbxi_for_list(ufbx_real, p_weight, *full_weights)`
                        for weight_ix in 0..full_weights.count() {
                            let weight = full_weights.copy_at(weight_ix) / 100.0;
                            full_weights.at(weight_ix).write_value(weight);
                        }
                    }
                    // C: struct assignment (memcpy) of the `ufbx_real_list`
                    // header; `List<T>` is not `Copy` in the generated
                    // bindings, so the copy is a byte-identical
                    // `copy_nonoverlapping`.
                    key.shape()
                        .view::<Mut>()
                        .offset_weights_view()
                        .write_value(full_weights.copied());
                }
            }
        }

        sort_blend_keyframes(uc, Run::from_list(keyframes))?;

        if keyframes.count() > 0 {
            // C: `channel->target_shape = ...[count - 1].shape` — the run is
            // non-empty here and every keyframe's `shape` is non-null (see above).
            channel.set_target_shape(Some(keyframes.at(keyframes.count() - 1).shape()));
        }
    }

    {
        // Generate and patch procedural index buffers
        let num_zero_indices = uc.max_zero_indices();
        let num_consecutive_indices = uc.max_consecutive_indices();
        let zero_indices = uc.result_view().push_run::<u32>(num_zero_indices);
        let consecutive_indices = uc.result_view().push_run::<u32>(num_consecutive_indices);
        ufbxi_check!(
            uc,
            zero_indices.is_some() && consecutive_indices.is_some(),
            "zero_indices && consecutive_indices"
        );

        // The zero fill retains C's `memset` operation before the consecutive fill.
        let zero_indices = zero_indices.unwrap();
        let consecutive_indices = consecutive_indices.unwrap();
        for zero_index in zero_indices.iter() {
            zero_index.set_zero();
        }
        for i in 0..consecutive_indices.len() {
            consecutive_indices.write_at(i, i as u32);
        }

        uc.zero_indices_view().set_run(zero_indices);
        uc.consecutive_indices_view().set_run(consecutive_indices);

        // C: `ufbxi_for_ptr_list(ufbx_mesh, p_mesh, uc->scene.meshes)`
        let scene_meshes: &RefListView<Mesh> = uc.scene_view().meshes_view();
        for mesh_ix in 0..scene_meshes.count() {
            let mesh: &View<Mesh> = scene_meshes.at(mesh_ix);

            patch_index_pointer(uc, mesh.vertex_position().indices_view());
            patch_index_pointer(uc, mesh.vertex_normal().indices_view());
            patch_index_pointer(uc, mesh.vertex_color().indices_view());
            patch_index_pointer(uc, mesh.vertex_crease().indices_view());
            patch_index_pointer(uc, mesh.face_material_view());
            patch_index_pointer(uc, mesh.face_group_view());

            patch_index_pointer(uc, mesh.skinned_position().indices_view());
            patch_index_pointer(uc, mesh.skinned_normal().indices_view());

            // C: `ufbxi_for_list(ufbx_uv_set, set, mesh->uv_sets)`
            for set in Run::from_list(mesh.uv_sets_view()).iter() {
                patch_index_pointer(uc, set.vertex_uv().indices_view());
                patch_index_pointer(uc, set.vertex_bitangent().indices_view());
                patch_index_pointer(uc, set.vertex_tangent().indices_view());
            }

            // C: `ufbxi_for_list(ufbx_color_set, set, mesh->color_sets)`
            for cset in Run::from_list(mesh.color_sets_view()).iter() {
                patch_index_pointer(uc, cset.vertex_color().indices_view())
            }

            // Generate normals if necessary
            if !mesh.vertex_normal().exists() && uc.opts_view().generate_missing_normals() {
                generate_normals(uc, mesh, uc.opts_view().normal_weighting())?;
            }

            // Assign first UV and color sets as the "canonical" ones
            if mesh.uv_sets().count > 0 {
                let uv_set: &View<UvSet> = mesh.uv_sets_view().at(0);
                // C: struct assignment (memcpy) of the vertex-attribute
                // headers; the `Vertex*` structs are not `Copy` in the
                // generated bindings, so each initialized, no-Drop header is
                // read by value and published through its whole-value setter.
                mesh.set_vertex_uv(uv_set.vertex_uv().copied());
                mesh.set_vertex_bitangent(uv_set.vertex_bitangent().copied());
                mesh.set_vertex_tangent(uv_set.vertex_tangent().copied());
            }
            if mesh.color_sets().count > 0 {
                let color_set: &View<ColorSet> = mesh.color_sets_view().at(0);
                // SAFETY: source and destination are the color set's own
                // `vertex_color` header and the mesh's own `vertex_color`
                // header, distinct places of the same type.
                unsafe {
                    ptr::copy_nonoverlapping(
                        color_set.vertex_color_ptr(),
                        mesh.vertex_color_raw(),
                        1,
                    )
                };
            }

            if mesh.face_group_parts().count == 1 {
                let part: &View<MeshPart> = mesh.face_group_parts_view().at(0);
                patch_index_pointer(uc, part.face_indices_view())
            }

            fetch_mesh_materials(uc, mesh.materials_view(), mesh, true)?;

            // Patch materials to instances if necessary
            if mesh.materials().count > 0 {
                // C: `ufbxi_for_ptr_list(ufbx_node, p_node, mesh->instances)`
                // The instance list was fetched by the pass above.
                let instances: &RefListView<Node> = mesh.element().instances_view();
                for node_ix in 0..instances.count() {
                    let node: &View<Node> = instances.at(node_ix);
                    let node_materials: &RefListView<Material> = node.materials_view();
                    // C-parity: `mesh->materials.data[0]` may be NULL (broken
                    // element connections), so the entry is read as the bare
                    // `ufbx_material*` the `Ref` field is at the ABI level.
                    let mesh_materials: *mut *mut Material =
                        mesh.materials_view().data() as *mut *mut Material;
                    // SAFETY: `materials.count > 0` makes element `0` of the
                    // mesh's own material run live.
                    if node_materials.count() < mesh.materials_view().count()
                        && !unsafe { *mesh_materials.add(0) }.is_null()
                    {
                        // `result_view()` is `uc`'s own result buffer.
                        let materials: *mut *mut Material = uc
                            .result_view()
                            .push::<*mut Material>(mesh.materials_view().count());
                        ufbxi_check!(uc, !materials.is_null(), "materials");
                        // C: `ufbxi_nounroll for (...)` — the no-unroll pragma
                        // is optimizer-only and has no Rust analogue.
                        for i in 0..node_materials.count() {
                            // SAFETY: `materials` is the non-null run just pushed
                            // with `mesh->materials.count` slots, and the loop bound
                            // `node->materials.count` is below it (checked above);
                            // the node's own material run holds that many entries,
                            // whose slots are read as bare pointer bits.
                            unsafe {
                                *materials.add(i) =
                                    *(node_materials.data() as *mut *mut Material).add(i)
                            };
                        }
                        for i in node_materials.count()..mesh.materials_view().count() {
                            // SAFETY: `i < mesh->materials.count`, the length of both
                            // the pushed `materials` run and the mesh's own material
                            // run.
                            unsafe { *materials.add(i) = *mesh_materials.add(i) };
                        }
                        // `materials` is the run just filled in.
                        // SAFETY: `materials` is the non-null result-buffer push
                        // (scene lifetime) of `mesh->materials.count` slots, all
                        // written by the two loops above with refs taken from the
                        // node's and the mesh's own material lists, which
                        // `fetch_mesh_materials` built from connection sources
                        // (non-null live materials).
                        unsafe {
                            node_materials.set_data(materials as *const Ref<Material>);
                            node_materials.set_count(mesh.materials_view().count());
                        }
                    }
                }
            }

            if uc.retain_mesh_parts() {
                let num_parts: usize = max_sz(mesh.materials().count, 1);
                let material_parts = mesh.material_parts_view();
                // `result_view()` is `uc`'s own result buffer.
                ufbxi_check!(
                    uc,
                    material_parts.push_zero(uc.result_view(), num_parts),
                    "mesh->material_parts.data"
                );
            }

            if mesh.materials().count <= 1 {
                // Use the shared consecutive index buffer for mesh faces if there's only one material
                // See HACK(consecutive-faces) in `ufbxi_read_mesh()`.
                if mesh.material_parts().count > 0 {
                    let part: &View<MeshPart> = mesh.material_parts_view().at(0);
                    part.set_num_faces(mesh.num_faces());
                    part.set_num_triangles(mesh.num_triangles());
                    part.set_num_empty_faces(mesh.num_empty_faces());
                    part.set_num_point_faces(mesh.num_point_faces());
                    part.set_num_line_faces(mesh.num_line_faces());
                    // The shared consecutive-index run is `uc`'s own, sized to cover
                    // every mesh's face count.
                    part.face_indices_view().set_sub_list(
                        uc.consecutive_indices_view(),
                        0,
                        mesh.num_faces(),
                    );
                    // The shared zero-index run is `uc`'s own and holds at least one
                    // entry here.
                    // SAFETY: the zero run is either a `max_zero_indices`-element
                    // zero-filled result-buffer push (scene lifetime) or, when
                    // that maximum is 0, the static all-zero `ZERO_SIZE_BUFFER`
                    // (at least 64 bytes); either way one zero `u32` is readable.
                    unsafe {
                        mesh.material_part_usage_order_view()
                            .set_data(uc.zero_indices_view().data());
                        mesh.material_part_usage_order_view().set_count(1);
                    }
                }

                if mesh.materials().count == 1 {
                    // The shared zero-index run is `uc`'s own, sized to cover every
                    // mesh's face count.
                    mesh.face_material_view().set_sub_list(
                        uc.zero_indices_view(),
                        0,
                        mesh.num_faces(),
                    );
                } else {
                    mesh.face_material_view().set_zero();
                }
            } else if mesh.materials().count > 0 {
                finalize_mesh_material(uc.result_view(), uc.error_view(), mesh)?;
            }

            // Fetch deformers
            fetch_dst_elements(
                uc,
                element_flags,
                mesh.skin_deformers_view().as_element_list(),
                ElementNodeWalk::from_mesh(mesh),
                search_node,
                true,
                None,
                ElementType::SkinDeformer,
            )?;
            fetch_dst_elements(
                uc,
                element_flags,
                mesh.blend_deformers_view().as_element_list(),
                ElementNodeWalk::from_mesh(mesh),
                search_node,
                true,
                None,
                ElementType::BlendDeformer,
            )?;
            fetch_dst_elements(
                uc,
                element_flags,
                mesh.cache_deformers_view().as_element_list(),
                ElementNodeWalk::from_mesh(mesh),
                search_node,
                true,
                None,
                ElementType::CacheDeformer,
            )?;
            fetch_deformers(uc, mesh.all_deformers_view(), mesh, search_node)?;

            // Vertex position must always exist if not explicitly allowed to be missing
            if !mesh.vertex_position().exists() && !uc.opts_view().allow_missing_vertex_position() {
                ufbxi_check!(uc, mesh.num_indices() == 0, "mesh->num_indices == 0");
                mesh.vertex_position().set_exists(true);
                mesh.vertex_position().set_unique_per_vertex(true);
                mesh.skinned_position().set_exists(true);
                mesh.skinned_position().set_unique_per_vertex(true);
            }

            // Update metadata
            if mesh.max_face_triangles() > uc.scene_view().metadata_view().max_face_triangles() {
                uc.scene_view()
                    .metadata_view()
                    .set_max_face_triangles(mesh.max_face_triangles());
            }
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_stereo_camera, p_stereo, uc->scene.stereo_cameras)`
    let stereo_cameras: &RefListView<StereoCamera> = uc.scene_view().stereo_cameras_view();
    for stereo_ix in 0..stereo_cameras.count() {
        let stereo: &View<StereoCamera> = stereo_cameras.at(stereo_ix);
        stereo.set_left(fetch_stereo_camera_endpoint(
            stereo,
            search_node,
            &sp::LeftCamera[..],
        ));
        stereo.set_right(fetch_stereo_camera_endpoint(
            stereo,
            search_node,
            &sp::RightCamera[..],
        ));
    }

    // C: `ufbxi_for_ptr_list(ufbx_nurbs_curve, p_curve, uc->scene.nurbs_curves)`
    let nurbs_curves: &RefListView<NurbsCurve> = uc.scene_view().nurbs_curves_view();
    for curve_ix in 0..nurbs_curves.count() {
        let curve: &View<NurbsCurve> = nurbs_curves.at(curve_ix);
        finalize_nurbs_basis(uc, curve.basis())?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_nurbs_surface, p_surface, uc->scene.nurbs_surfaces)`
    let nurbs_surfaces: &RefListView<NurbsSurface> = uc.scene_view().nurbs_surfaces_view();
    for surface_ix in 0..nurbs_surfaces.count() {
        let surface: &View<NurbsSurface> = nurbs_surfaces.at(surface_ix);
        finalize_nurbs_basis(uc, surface.basis_u())?;
        finalize_nurbs_basis(uc, surface.basis_v())?;

        surface.set_material(
            fetch_dst_element(
                ElementNodeWalk::from_nurbs_surface(surface),
                true,
                None,
                ElementType::Material,
            )
            .and_then(Ref::downcast::<Material>),
        );
    }

    // C: `ufbxi_for_ptr_list(ufbx_anim_stack, p_stack, uc->scene.anim_stacks)`
    let anim_stacks: &RefListView<AnimStack> = uc.scene_view().anim_stacks_view();
    for stack_ix in 0..anim_stacks.count() {
        let stack: &AnimStackView = anim_stacks.at(stack_ix);
        fetch_dst_elements_header(
            uc,
            element_flags,
            stack.layers_view().as_element_list(),
            stack.element(),
            true,
            None,
            ElementType::AnimLayer,
        )?;

        stack.set_anim(push_anim(
            uc,
            stack.layers_view(),
            0,
            stack.layers_view().count(),
        )?);
    }

    // C: `ufbxi_for_ptr_list(ufbx_anim_layer, p_layer, uc->scene.anim_layers)`
    let anim_layers: &RefListView<AnimLayer> = uc.scene_view().anim_layers_view();
    for layer_ix in 0..anim_layers.count() {
        let layer: &AnimLayerView = anim_layers.at(layer_ix);
        // C: `p_layer` — this layer's own slot of the scene's layer-pointer
        // run, derived from the LIST BASE (the one-element layer list
        // `ufbxi_push_anim` copies from), never from the element view.

        fetch_dst_elements_header(
            uc,
            element_flags,
            layer.anim_values_view().as_element_list(),
            layer.element(),
            true,
            None,
            ElementType::AnimValue,
        )?;

        layer.set_anim(push_anim(uc, anim_layers, layer_ix, 1)?);

        let mut min_id: u32 = u32::MAX;
        let mut max_id: u32 = 0;

        // Combine the animated properties with elements (potentially duplicates!)
        let mut num_anim_props: usize = 0;
        // C: `ufbxi_for_ptr_list(ufbx_anim_value, p_value, layer->anim_values)`
        let anim_values: &RefListView<AnimValue> = layer.anim_values_view();
        for value_ix in 0..anim_values.count() {
            let value: &AnimValueView = anim_values.at(value_ix);
            // C: `ufbxi_for_list(ufbx_connection, ac, value->element.connections_src)`
            let connections_src: &ListView<Connection> = value.element().connections_src_view();
            for ac_ix in 0..connections_src.count() {
                let ac: &View<Connection> = connections_src.at(ac_ix);
                if ac.src_prop_view().length() == 0 && ac.dst_prop_view().length() > 0 {
                    let aprop: *mut AnimProp = uc.tmp_stack_view().push::<AnimProp>(1);
                    let id: u32 = ac.dst().view::<Mut>().element_id();
                    min_id = min32(min_id, id);
                    max_id = max32(max_id, id);
                    // C: `ufbxi_arraycount(layer->_element_id_bitmask) - 1`.
                    // The masked word is updated through the layer's own
                    // bitmask accessors (read, set the bit, write back).
                    let mut element_id_bitmask: [u32; 4] = layer._element_id_bitmask();
                    let id_mask: u32 = element_id_bitmask.len() as u32 - 1;
                    element_id_bitmask[((id >> 5) & id_mask) as usize] |= 1u32 << (id & 31);
                    layer.set_element_id_bitmask(element_id_bitmask);
                    ufbxi_check!(uc, !aprop.is_null(), "aprop");
                    // SAFETY: `aprop` is the non-null one-element push just
                    // made into `uc`'s tmp stack, so it addresses a live
                    // `ufbx_anim_prop` of that arena run.
                    let aprop: &View<AnimProp> = unsafe { View::<AnimProp>::from_ptr(aprop) };
                    // SAFETY: `value` views a live anim value of this layer's
                    // own list, so `get()` yields its non-null address.
                    aprop.set_anim_value(unsafe { Ref::from_ptr(value.get()) });
                    aprop.set_element(ac.dst());
                    aprop.set_internal_key(get_name_key(ac.dst_prop_view().bytes()));
                    aprop.set_prop_name(ac.dst_prop());
                    num_anim_props += 1;
                }
            }
        }

        if min_id != u32::MAX {
            layer.set_min_element_id(min_id);
            layer.set_max_element_id(max_id);
        }

        match find_int(layer.props_view(), &sp::BlendMode, 0) {
            0 => {
                // Additive
                layer.set_blended(true);
                layer.set_additive(true);
            }
            1 => {
                // Override
                layer.set_blended(false);
                layer.set_additive(false);
            }
            2 => {
                // Override Passthrough
                layer.set_blended(true);
                layer.set_additive(false);
            }
            _ => {
                // Unknown
                layer.set_blended(false);
                layer.set_additive(false);
            }
        }

        let weight_prop: Option<&PropView> = find_prop(layer.props_view(), &sp::Weight);
        if let Some(weight_prop) = weight_prop {
            // C-parity: `prop->value_real` is the `ufbx_prop` value union's
            // first real; the generated struct keeps only `value_vec4`.
            // C: `0.99999f` — a `float` literal promoted to `ufbx_real`, NOT
            // the double 0.99999.
            layer.set_weight(weight_prop.value_vec4().x / 100.0);
            if layer.weight() < 0.0f32 as Real {
                layer.set_weight(0.0f32 as Real);
            }
            if layer.weight() > 0.99999f32 as Real {
                layer.set_weight(1.0f32 as Real);
            }
            layer.set_weight_is_animated(
                (weight_prop.flags().raw() & PropFlags::ANIMATED.raw()) != 0,
            );
        } else {
            layer.set_weight(1.0f32 as Real);
            layer.set_weight_is_animated(false);
        }
        layer.set_compose_rotation(
            find_int(layer.props_view(), &sp::RotationAccumulationMode, 0) == 0,
        );
        layer.set_compose_scale(find_int(layer.props_view(), &sp::ScaleAccumulationMode, 0) == 0);

        // Add a dummy NULL element animated prop at the end so we can iterate
        // animated props without worrying about boundary conditions..
        {
            let aprop: *mut AnimProp = uc.tmp_stack_view().push_zero::<AnimProp>(1);
            ufbxi_check!(uc, !aprop.is_null(), "aprop");
        }

        // The loop above pushed `num_anim_props` anim props onto `uc`'s tmp
        // stack plus the terminator, and they are popped into `uc`'s own result
        // buffer here.
        // SAFETY (this `set_data` and the `set_count` below): the loop above
        // pushed `num_anim_props` fully written anim props plus the zeroed
        // terminator; `push_pop` copies all `num_anim_props + 1` into a fresh
        // result-buffer run (scene lifetime), of which the count publishes the
        // first `num_anim_props`. A null result is rejected by the check
        // before the count is written, and nothing reads the list between.
        unsafe {
            layer.anim_props_view().set_data(
                uc.result_view()
                    .push_pop::<AnimProp>(uc.tmp_stack_view(), num_anim_props + 1),
            )
        };
        ufbxi_check!(
            uc,
            !layer.anim_props_view().data().is_null(),
            "layer->anim_props.data"
        );
        // SAFETY: see the `set_data` above.
        unsafe { layer.anim_props_view().set_count(num_anim_props) };
        sort_anim_props(uc, Run::from_list(layer.anim_props_view()))?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_anim_value, p_value, uc->scene.anim_values)`
    let anim_values: &RefListView<AnimValue> = uc.scene_view().anim_values_view();
    for value_ix in 0..anim_values.count() {
        let value: &AnimValueView = anim_values.at(value_ix);

        // TODO: Search for things like d|Visibility with a constructed name
        // C: `value->default_value.x = ufbxi_find_real(...)` x6 — read-modify
        // through the view accessors, written back once below.
        let mut dv: Vec3 = value.default_value();
        dv.x = find_real(value.props_view(), &sp::X, dv.x);
        dv.x = find_real(value.props_view(), &sp::d_X, dv.x);
        dv.y = find_real(value.props_view(), &sp::Y, dv.y);
        dv.y = find_real(value.props_view(), &sp::d_Y, dv.y);
        dv.z = find_real(value.props_view(), &sp::Z, dv.z);
        dv.z = find_real(value.props_view(), &sp::d_Z, dv.z);
        value.set_default_value(dv);

        // C: `ufbxi_for_list(ufbx_connection, conn, value->element.connections_dst)`
        let connections_dst: &ListView<Connection> = value.element().connections_dst_view();
        for conn_ix in 0..connections_dst.count() {
            let conn: &View<Connection> = connections_dst.at(conn_ix);
            let src: &ElementView = conn.src().view();
            if src.type_() == ElementType::AnimCurve && conn.src_prop_view().length() == 0 {
                // The check above pins the source's type, so it heads a live
                // `ufbx_anim_curve`.
                let curve: *mut AnimCurve = conn.src().ptr() as *mut AnimCurve;

                let mut index: u32 = 0;
                let name: *const u8 = conn.dst_prop_view().data();
                if name == sp::Y.as_ptr() || name == sp::d_Y.as_ptr() {
                    index = 1;
                }
                if name == sp::Z.as_ptr() || name == sp::d_Z.as_ptr() {
                    index = 2;
                }

                let prop: Option<&PropView> =
                    find_prop_len(value.props_view(), conn.dst_prop_view().bytes());
                if let Some(prop) = prop {
                    // C indexes the `ufbx_vec3` value union's `ufbx_real v[3]`
                    // view; the generated struct keeps only `x`/`y`/`z`, so the
                    // index is pointer arithmetic from the field base.
                    value
                        .default_value_view()
                        .reals()
                        .write_at(index as usize, prop.value_vec4_view().x());
                }
                // SAFETY: `curves_raw()` addresses the anim value's own
                // three-entry curve array, which `index <= 2` bounds; `curve`
                // is the non-null source element above.
                unsafe { (*value.curves_raw())[index as usize] = opt_ref(curve) };
            }
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_anim_curve, p_curve, uc->scene.anim_curves)`
    let anim_curves: &RefListView<AnimCurve> = uc.scene_view().anim_curves_view();
    for curve_ix in 0..anim_curves.count() {
        let curve: &View<AnimCurve> = anim_curves.at(curve_ix);
        if curve.keyframes_view().count() > 0 {
            curve.set_min_time(curve.keyframes_view().at(0).time());
            curve.set_max_time(
                curve
                    .keyframes_view()
                    .at(curve.keyframes_view().count() - 1)
                    .time(),
            );
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_shader, p_shader, uc->scene.shaders)`
    let shaders: &RefListView<Shader> = uc.scene_view().shaders_view();
    for shader_ix in 0..shaders.count() {
        let shader: &ShaderView = shaders.at(shader_ix);
        fetch_dst_elements_header(
            uc,
            element_flags,
            shader.bindings_view().as_element_list(),
            shader.element(),
            false,
            None,
            ElementType::ShaderBinding,
        )?;

        let api: Option<&PropView> = find_prop_len(shader.props_view(), b"RenderAPI");
        if let Some(api) = api {
            // C `strcmp` over the prop's interned `value_str`, whose bytes are
            // NUL-terminated at `length` — `c_strcmp` stops at the same first
            // NUL as C does.
            if c_strcmp(api.value_str_view().bytes(), b"ARNOLD_SHADER_ID") == 0 {
                shader.set_type(ShaderType::ArnoldStandardSurface);
            } else if c_strcmp(api.value_str_view().bytes(), b"OSL") == 0 {
                shader.set_type(ShaderType::OslStandardSurface);
            } else if c_strcmp(api.value_str_view().bytes(), b"SFX_PBS_SHADER") == 0 {
                shader.set_type(ShaderType::ShaderfxGraph);
            }
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_material, p_material, uc->scene.materials)`
    let materials: &RefListView<Material> = uc.scene_view().materials_view();
    for material_ix in 0..materials.count() {
        let material: &MaterialView = materials.at(material_ix);
        material.set_shader(
            fetch_src_element(
                material.element(),
                ConnectionPropKey::from_option(None),
                ElementType::Shader,
            )
            .and_then(Ref::downcast::<Shader>),
        );

        // C `strcmp` over the material's interned `shading_model_name`, whose
        // bytes are NUL-terminated at `length` (see the shader loop above).
        if c_strcmp(material.shading_model_name_view().bytes(), b"lambert") == 0
            || c_strcmp(material.shading_model_name_view().bytes(), b"Lambert") == 0
        {
            material.set_shader_type(ShaderType::FbxLambert);
        } else if c_strcmp(material.shading_model_name_view().bytes(), b"phong") == 0
            || c_strcmp(material.shading_model_name_view().bytes(), b"Phong") == 0
        {
            material.set_shader_type(ShaderType::FbxPhong);
        }

        if let Some(material_shader) = material.shader() {
            let material_shader: &ShaderView = material_shader.view();
            material.set_shader_type(material_shader.type_());
        } else {
            if uc.opts_view().use_blender_pbr_material()
                && uc.exporter() == Exporter::BlenderBinary
                && uc.exporter_version() >= pack_version(4, 12, 0)
            {
                material.set_shader_type(ShaderType::BlenderPhong);
            }

            // TODO: Is this too strict?
            if material.shader_type() == ShaderType::Unknown {
                let (classid_a, classid_b): (u32, u32) = (
                    api_find_int_len(material.props_view(), b"3dsMax|ClassIDa", 0) as u64 as u32,
                    api_find_int_len(material.props_view(), b"3dsMax|ClassIDb", 0) as u64 as u32,
                );
                if classid_a == 0x3d6b1cecu32 && classid_b == 0xdeadc001u32 {
                    material.set_shader_type(ShaderType::E3DsMaxPhysicalMaterial);
                    material.set_shader_prop_prefix(ufbxi_string_literal!(b"3dsMax|Parameters|\0"));
                } else if classid_a == 0xf1551e33u32 && classid_b == 0x37fb1337u32 {
                    material.set_shader_type(ShaderType::OpenpbrMaterial);
                    material.set_shader_prop_prefix(ufbxi_string_literal!(b"3dsMax|Parameters|\0"));
                } else if classid_a == 0x38420192u32 && classid_b == 0x45fe4e1bu32 {
                    material.set_shader_type(ShaderType::GltfMaterial);
                    material.set_shader_prop_prefix(ufbxi_string_literal!(b"3dsMax|\0"));
                } else if classid_a == 0xd00f1e00u32 && classid_b == 0xbe77e500u32 {
                    material.set_shader_type(ShaderType::E3DsMaxPbrMetalRough);
                    material.set_shader_prop_prefix(ufbxi_string_literal!(b"3dsMax|main|\0"));
                } else if classid_a == 0xd00f1e00u32 && classid_b == 0x01dbad33u32 {
                    material.set_shader_type(ShaderType::E3DsMaxPbrSpecGloss);
                    material.set_shader_prop_prefix(ufbxi_string_literal!(b"3dsMax|main|\0"));
                }
            }
        }

        fetch_textures(uc, material.textures_view(), material.element())?;
    }

    // Ugh.. Patch the textures from meshes for legacy LayerElement-style textures
    {
        // C: `ufbxi_for_ptr_list(ufbx_mesh, p_mesh, uc->scene.meshes)` — the
        // scene's own viewed mesh-pointer list vouches for the run, so the walk
        // over it is safe.
        let scene_meshes: &RefListView<Mesh> = uc.scene_view().meshes_view();
        for mesh_ix in 0..scene_meshes.count() {
            // C: `ufbx_mesh *mesh = *p_mesh;`
            let mesh: &View<Mesh> = scene_meshes.at(mesh_ix);
            let num_materials: usize = mesh.materials().count;

            let Some(extra) = element_extra(uc, mesh) else {
                continue;
            };
            if num_materials == 0 {
                continue;
            }

            // TODO: This leaks currently to result, probably doesn't matter..
            // C: `ufbx_texture_list textures;` — uninitialized local (no
            // upstream `// ufbxi_uninit` marker); `ufbxi_fetch_dst_elements`
            // writes both fields before the first read.
            let mut textures_storage = MaybeUninit::<RefList<Texture>>::uninit();
            // SAFETY: the MaybeUninit slot is live, aligned, stable for this
            // scope, and write-capable. A Mut View may carry its uninitialized
            // bytes; the fetch writes data then count before any getter below.
            let textures_view: &RefListView<Texture> =
                unsafe { RefListView::<Texture>::from_ptr(textures_storage.as_mut_ptr()) };
            fetch_dst_elements(
                uc,
                element_flags,
                textures_view.as_element_list(),
                ElementNodeWalk::from_mesh(mesh),
                true,
                false,
                None,
                ElementType::Texture,
            )?;

            let mut num_material_textures: usize = 0;
            // C: `ufbxi_for(ufbxi_tmp_mesh_texture, tex, extra->texture_arr, extra->texture_count)`
            for tex in Run::from_list(extra.textures_view()).iter() {
                let face_texture = tex.face_texture_view();
                if tex.all_same() {
                    let texture_id: i32 = {
                        if face_texture.count() > 0 {
                            face_texture.copy_at(0) as i32
                        } else {
                            0
                        }
                    };
                    if texture_id >= 0 && (texture_id as usize) < textures_view.count() {
                        let mat_texs = uc
                            .tmp_stack_view()
                            .push_run::<TmpMaterialTexture>(num_materials);
                        ufbxi_check!(uc, mat_texs.is_some(), "mat_texs");
                        let mat_texs = mat_texs.unwrap();
                        num_material_textures += num_materials;
                        for i in 0..num_materials {
                            mat_texs.at(i).write_value(TmpMaterialTexture {
                                material_id: i as i32,
                                texture_id,
                                prop_name: tex.prop_name(),
                            });
                        }
                    }
                } else if mesh.face_material().count != 0 {
                    let num_faces: usize = min_sz(face_texture.count(), mesh.num_faces());
                    let mut prev_material: i32 = -1;
                    let mut prev_texture: i32 = -1;
                    for i in 0..num_faces {
                        let texture_id: i32 = face_texture.copy_at(i) as i32;
                        let material_id: i32 = mesh.face_material_view().copy_at(i) as i32;
                        if texture_id < 0 || (texture_id as usize) >= textures_view.count() {
                            continue;
                        }
                        if material_id < 0 || (material_id as usize) >= num_materials {
                            continue;
                        }
                        if material_id == prev_material && texture_id == prev_texture {
                            continue;
                        }
                        prev_material = material_id;
                        prev_texture = texture_id;

                        let mat_tex = uc.tmp_stack_view().push_one::<TmpMaterialTexture>();
                        ufbxi_check!(uc, mat_tex.is_some(), "mat_tex");
                        let mat_tex = mat_tex.unwrap();
                        mat_tex.set_material_id(material_id);
                        mat_tex.set_texture_id(texture_id);
                        mat_tex.set_prop_name(tex.prop_name());
                        num_material_textures += 1;
                    }
                }
            }

            // Push a sentinel material texture to the end so we don't need to
            // duplicate the material texture flushing code twice.
            {
                let mat_tex = uc.tmp_stack_view().push_one::<TmpMaterialTexture>();
                ufbxi_check!(uc, mat_tex.is_some(), "mat_tex");
                let mat_tex = mat_tex.unwrap();
                mat_tex.set_material_id(-1);
                mat_tex.set_texture_id(-1);
                mat_tex.set_prop_name(EMPTY_STRING.0);
            }

            let mat_texs = uc
                .tmp_view()
                .push_pop_run::<TmpMaterialTexture>(uc.tmp_stack_view(), num_material_textures + 1);
            ufbxi_check!(uc, mat_texs.is_some(), "mat_texs");
            let mat_texs = mat_texs.unwrap();
            sort_tmp_material_textures(uc, mat_texs.subrun(0, num_material_textures))?;

            // C: `ufbxi_tmp_material_texture mat_tex = mat_texs[i];` over the
            // sorted run.
            let mat_tex_iter = mat_texs.iter();
            let mut prev_material: i32 = -2;
            let mut prev_texture: i32 = -2;
            let mut prev_prop: *const u8 = ptr::null();
            let mut num_textures_in_material: usize = 0;
            for mat_tex in mat_tex_iter {
                // C copies the entry by value before reading its fields; the
                // three reads are hoisted here because nothing writes the run
                // inside the loop body.
                let mat_tex_material_id: i32 = mat_tex.material_id();
                let mat_tex_texture_id: i32 = mat_tex.texture_id();
                let mat_tex_prop_name: String = mat_tex.prop_name();
                if mat_tex_material_id != prev_material {
                    if prev_material >= 0 && num_textures_in_material > 0 {
                        // C admits a NULL slot here, so the entry is read as
                        // bare pointer bits off the list base rather than as a
                        // `Ref`.
                        // SAFETY: `prev_material` came from an entry bounded by
                        // the mesh material-run length. A non-null slot points
                        // at a live uc-owned material. The tmp stack holds the
                        // `num_textures_in_material` initialized entries just
                        // built for this material; `push_pop` moves them into
                        // stable result storage and is checked before the List
                        // is published, while the other branch discards exactly
                        // that same top run.
                        unsafe {
                            let mat = *(mesh.materials_view().data() as *const *mut Material)
                                .add(prev_material as usize);
                            let mat = if mat.is_null() {
                                None
                            } else {
                                Some(MaterialView::from_ptr(mat))
                            };
                            // C: `if (mat && mat->textures.count == 0)`
                            if let Some(mat) = mat.filter(|mat| mat.textures_view().count() == 0) {
                                let texs: *mut MaterialTexture =
                                    uc.result_view().push_pop::<MaterialTexture>(
                                        uc.tmp_stack_view(),
                                        num_textures_in_material,
                                    );
                                ufbxi_check!(uc, !texs.is_null(), "texs");
                                mat.textures_view()
                                    .set(List::from_raw_parts(texs, num_textures_in_material));
                            } else {
                                pop::<MaterialTexture>(
                                    uc.tmp_stack_view(),
                                    num_textures_in_material,
                                    ptr::null_mut(),
                                );
                            }
                        }
                    }

                    if mat_tex_material_id < 0 {
                        break;
                    }
                    prev_material = mat_tex_material_id;
                    prev_texture = -1;
                    prev_prop = ptr::null();
                    num_textures_in_material = 0;
                }
                if mat_tex_texture_id == prev_texture && mat_tex_prop_name.data == prev_prop {
                    continue;
                }
                prev_texture = mat_tex_texture_id;
                prev_prop = mat_tex_prop_name.data;

                let tex: *mut MaterialTexture = uc.tmp_stack_view().push::<MaterialTexture>(1);
                ufbxi_check!(uc, !tex.is_null(), "tex");
                ufbx_assert!(prev_texture >= 0 && (prev_texture as usize) < textures_view.count());
                // SAFETY: `tex` is the non-null one-element push just made into
                // `uc`'s tmp stack, so it heads a live `ufbx_material_texture` with
                // write-capable arena provenance.
                let tex: &View<MaterialTexture> = unsafe { View::<MaterialTexture>::from_ptr(tex) };
                // C indexes the fetched run from its list base; the assert above
                // bounds `prev_texture` by that run's length.
                // SAFETY: the index is within the fetched texture run, whose slots
                // hold live `ufbx_texture` references.
                tex.set_texture(unsafe { *textures_view.data().add(prev_texture as usize) });
                // C: `tex->shader_prop = tex->material_prop = mat_tex.prop_name;`
                tex.set_material_prop(mat_tex_prop_name);
                tex.set_shader_prop(tex.material_prop());
                num_textures_in_material += 1;
            }
        }
    }

    resolve_file_content(uc)?;

    // C: `ufbxi_for_ptr_list(ufbx_texture, p_texture, uc->scene.textures)`
    let scene_textures: &RefListView<Texture> = uc.scene_view().textures_view();
    for texture_ix in 0..scene_textures.count() {
        let texture: &'a TextureView = scene_textures.at(texture_ix);
        let extra: Option<&View<TextureExtra>> = element_extra(uc, texture);

        let uv_set: Option<&PropView> = find_prop(texture.props_view(), &sp::UVSet);
        if let Some(uv_set) = uv_set {
            texture.set_uv_set(uv_set.value_str());
        } else {
            texture.set_uv_set(EMPTY_STRING.0);
        }

        texture.set_video(fetch_dst_ref::<Video>(
            texture.element(),
            ConnectionPropKey::from_option(None),
        ));
        if let Some(texture_video) = texture.video() {
            let texture_video: &View<Video> = texture_video.view();
            texture.set_content(texture_video.content());
        }

        finalize_shader_texture(uc, texture)?;

        resolve_filenames(
            uc,
            texture.filename_view().strblob_view(),
            texture.absolute_filename_view().strblob_view(),
            texture.relative_filename_view().strblob_view(),
            false,
        )?;
        resolve_filenames(
            uc,
            texture.raw_filename_view().strblob_view(),
            texture.raw_absolute_filename_view().strblob_view(),
            texture.raw_relative_filename_view().strblob_view(),
            true,
        )?;

        // Fetch layered texture layers and patch alphas/blend modes
        if texture.type_() == TextureType::Layered {
            fetch_texture_layers(uc, texture.layers_view(), texture.element())?;
            if let Some(extra) = extra {
                let alphas = extra.alphas_view();
                let num: usize = min_sz(alphas.count(), texture.layers_view().count());
                for i in 0..num {
                    texture.layers_view().at(i).set_alpha(alphas.copy_at(i));
                }
                let blend_modes = extra.blend_modes_view();
                let num: usize = min_sz(blend_modes.count(), texture.layers_view().count());
                for i in 0..num {
                    let mode: i32 = blend_modes.copy_at(i);
                    if mode >= 0 && mode < BlendMode::Overlay as i32 {
                        // C: `(ufbx_blend_mode)mode` — the guard above pins
                        // `mode` into the enum's range.
                        let mode: BlendMode = enum_from_raw::<BlendMode>(mode as i64);
                        texture.layers_view().at(i).set_blend_mode(mode);
                    }
                }
            }
        }

        insert_texture_file(uc, texture)?;
    }

    propagate_main_textures(uc.scene_view());
    pop_texture_files(uc)?;

    // Second pass to fetch material maps
    // C: `ufbxi_for_ptr_list(ufbx_material, p_material, uc->scene.materials)`
    let scene_materials: &RefListView<Material> = uc.scene_view().materials_view();
    for material_ix in 0..scene_materials.count() {
        let material: &MaterialView = scene_materials.at(material_ix);

        sort_material_textures(uc, Run::from_list(material.textures_view()))?;
        fetch_maps(uc.scene_view(), material);

        // Fetch `ufbx_material_texture.shader_prop` names
        // C: `if (material->shader)`
        if let Some(material_shader) = material.shader() {
            let material_shader: &View<Shader> = material_shader.view();
            // C: `ufbxi_for_ptr_list(ufbx_shader_binding, p_binding, material->shader->bindings)`
            let bindings: &RefListView<ShaderBinding> = material_shader.bindings_view();
            for binding_ix in 0..bindings.count() {
                let binding: &View<ShaderBinding> = bindings.at(binding_ix);

                // C: `ufbxi_for_list(ufbx_shader_prop_binding, prop, binding->prop_bindings)`
                for prop in Run::from_list(binding.prop_bindings_view()).iter() {
                    let name: String = prop.material_prop();

                    // C: `size_t index = SIZE_MAX;` — `ufbxi_macro_lower_bound_eq`
                    // leaves it untouched on a miss, which the loop below drops.
                    // The query key's bytes are minted ONCE for the whole
                    // search, out of the viewed binding's own `material_prop`
                    // field — the same string `name` copies.
                    let name_bytes: &[u8] = prop.material_prop_view().bytes();
                    let index: Option<usize> = material.textures_view().lower_bound_eq(
                        4,
                        |a| str_less(a.material_prop_view().bytes(), name_bytes),
                        |a| a.material_prop().data == name.data,
                    );
                    let mut index: usize = index.unwrap_or(usize::MAX);
                    while index < material.textures_view().count()
                        && material.textures_view().at(index).shader_prop().data == name.data
                    {
                        material
                            .textures_view()
                            .at(index)
                            .set_shader_prop(prop.shader_prop());
                        index += 1;
                    }
                }
            }
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_display_layer, p_layer, uc->scene.display_layers)`
    let scene_display_layers: &RefListView<DisplayLayer> = uc.scene_view().display_layers_view();
    for layer_ix in 0..scene_display_layers.count() {
        let layer: &DisplayLayerView = scene_display_layers.at(layer_ix);
        fetch_dst_elements_header(
            uc,
            element_flags,
            layer.nodes_view().as_element_list(),
            layer.element(),
            true,
            None,
            ElementType::Node,
        )?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_selection_set, p_set, uc->scene.selection_sets)`
    let scene_selection_sets: &RefListView<SelectionSet> = uc.scene_view().selection_sets_view();
    for set_ix in 0..scene_selection_sets.count() {
        let set: &View<SelectionSet> = scene_selection_sets.at(set_ix);
        fetch_dst_elements_header(
            uc,
            element_flags,
            set.nodes_view().as_element_list(),
            set.element(),
            true,
            None,
            ElementType::SelectionNode,
        )?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_selection_node, p_node, uc->scene.selection_nodes)`
    let scene_selection_nodes: &RefListView<SelectionNode> = uc.scene_view().selection_nodes_view();
    for node_ix in 0..scene_selection_nodes.count() {
        let node: &View<SelectionNode> = scene_selection_nodes.at(node_ix);
        node.set_target_node(fetch_dst_node_header(node.element()));
        node.set_target_mesh(fetch_dst_ref::<Mesh>(
            node.element(),
            ConnectionPropKey::from_option(None),
        ));
        // C: `if (!node->target_mesh && node->target_node) ... else if
        // (!node->target_node && node->target_mesh && node->target_mesh->instances.count > 0)`
        match (node.target_mesh(), node.target_node()) {
            (None, Some(target_node)) => {
                let target_node: &NodeView = target_node.view();
                node.set_target_mesh(target_node.mesh());
            }
            (Some(target_mesh), None) => {
                let target_mesh: &View<Mesh> = target_mesh.view();
                let instances: &RefListView<Node> = target_mesh.element().instances_view();
                if instances.count() > 0 {
                    // C: `node->target_mesh->instances.data[0]` — indexed from
                    // the list base.
                    // SAFETY: the instance list is non-empty, so its element `0`
                    // is a live, initialized node reference.
                    node.set_target_node(Some(unsafe { *instances.data() }));
                }
            }
            _ => {}
        }

        // C: `ufbx_mesh *mesh = node->target_mesh;`
        if let Some(mesh) = node.target_mesh() {
            let mesh: &View<Mesh> = mesh.view();
            validate_indices(uc, node.vertices_view(), mesh.num_vertices())?;
            validate_indices(uc, node.edges_view(), mesh.num_edges())?;
            validate_indices(uc, node.faces_view(), mesh.num_faces())?;
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_constraint, p_constraint, uc->scene.constraints)`
    let scene_constraints: &RefListView<Constraint> = uc.scene_view().constraints_view();
    for constraint_ix in 0..scene_constraints.count() {
        let constraint: &ConstraintView = scene_constraints.at(constraint_ix);

        let tmp_base: usize = uc.tmp_stack_view().num_items();

        // Find property connections in _both_ src and dst connections as they are inconsistent
        // in pre-7000 files. For example "Constrained Object" is a "PO" connection in 6100.
        // C: `ufbxi_for_list(ufbx_connection, conn, constraint->element.connections_src)`
        for conn in Run::from_list(constraint.element().connections_src_view()).iter() {
            if conn.src_prop_view().length() == 0 {
                continue;
            }
            let conn_dst: Ref<Element> = conn.dst();
            let dst: &ElementView = conn_dst.view();
            if dst.type_() != ElementType::Node {
                continue;
            }
            let node: &NodeView = conn_dst.downcast::<Node>().unwrap().view();
            add_constraint_prop(uc, constraint, node, conn.src_prop_view().bytes())?;
        }
        // C: `ufbxi_for_list(ufbx_connection, conn, constraint->element.connections_dst)`
        for conn in Run::from_list(constraint.element().connections_dst_view()).iter() {
            if conn.dst_prop_view().length() == 0 {
                continue;
            }
            let conn_src: Ref<Element> = conn.src();
            let src: &ElementView = conn_src.view();
            if src.type_() != ElementType::Node {
                continue;
            }
            let node: &NodeView = conn_src.downcast::<Node>().unwrap().view();
            add_constraint_prop(uc, constraint, node, conn.dst_prop_view().bytes())?;
        }

        let num_targets: usize = uc.tmp_stack_view().num_items() - tmp_base;
        // SAFETY: since `tmp_base` the only `tmp_stack` pushes are
        // `add_constraint_prop`'s one-element `ConstraintTarget`s (node,
        // weight and transform written), so the top `num_targets` items are
        // those targets; `push_pop` copies them into a fresh `num_targets`-
        // element result-buffer run (scene lifetime). A null result is rejected
        // by the check below.
        unsafe {
            constraint.targets_view().set_count(num_targets);
            constraint.targets_view().set_data(
                uc.result_view()
                    .push_pop::<ConstraintTarget>(uc.tmp_stack_view(), num_targets),
            );
        }
        ufbxi_check!(
            uc,
            !constraint.targets_view().data().is_null(),
            "constraint->targets.data"
        );
    }

    // C: `ufbxi_for_ptr_list(ufbx_audio_layer, p_layer, uc->scene.audio_layers)`
    let scene_audio_layers: &RefListView<AudioLayer> = uc.scene_view().audio_layers_view();
    for layer_ix in 0..scene_audio_layers.count() {
        let layer: &View<AudioLayer> = scene_audio_layers.at(layer_ix);
        fetch_dst_elements_header(
            uc,
            element_flags,
            layer.clips_view().as_element_list(),
            layer.element(),
            true,
            None,
            ElementType::AudioClip,
        )?;
    }

    // C: `ufbxi_for_ptr_list(ufbx_lod_group, p_lod, uc->scene.lod_groups)`
    let scene_lod_groups: &RefListView<LodGroup> = uc.scene_view().lod_groups_view();
    for lod_ix in 0..scene_lod_groups.count() {
        let lod: &'a LodGroupView = scene_lod_groups.at(lod_ix);
        finalize_lod_group(uc, lod)?;
    }

    fetch_file_textures(uc)?;

    // NOTE: This will be patched over in `ufbxi_update_scene()` if there are `anim_layers`
    if uc.scene_view().anim_layers_view().count() == 0 {
        uc.scene_view()
            .set_anim(push_anim(uc, uc.scene_view().anim_layers_view(), 0, 0)?);
    }

    uc.scene_view()
        .metadata_view()
        .set_ktime_second(uc.ktime_sec());

    // Maya seems to use scale of 100/3, Blender binary uses exactly 33, ASCII has always value of 1.0
    if uc.version() < 6000 {
        uc.scene_view()
            .metadata_view()
            .set_bone_prop_size_unit(1.0f32 as Real);
    } else if uc.exporter() == Exporter::BlenderBinary {
        uc.scene_view()
            .metadata_view()
            .set_bone_prop_size_unit(33.0f32 as Real);
    } else if uc.exporter() == Exporter::BlenderAscii {
        uc.scene_view()
            .metadata_view()
            .set_bone_prop_size_unit(1.0f32 as Real);
    } else {
        uc.scene_view()
            .metadata_view()
            .set_bone_prop_size_unit((100.0 / 3.0) as Real);
    }
    if uc.exporter() == Exporter::BlenderAscii {
        uc.scene_view()
            .metadata_view()
            .set_bone_prop_limb_length_relative(false);
    } else {
        uc.scene_view()
            .metadata_view()
            .set_bone_prop_limb_length_relative(true);
    }

    Ok(())
}

// -- Interpret the read scene (ufbx.c:22709-22824)
//
// `ufbxi_modify_geometry` (ufbx.c:21247) needs
// `ufbxi_get_geometry_transform`, which C forward-declares at
// ufbx.c:21152-21153.

// ufbx.c:22711-22716 `ufbxi_add_translate`
#[inline(always)]
pub(crate) fn add_translate(t: &mut Transform, v: Vec3) {
    t.translation.x += v.x;
    t.translation.y += v.y;
    t.translation.z += v.z;
}

// ufbx.c:22718-22723 `ufbxi_sub_translate`
#[inline(always)]
pub(crate) fn sub_translate(t: &mut Transform, v: Vec3) {
    t.translation.x -= v.x;
    t.translation.y -= v.y;
    t.translation.z -= v.z;
}

// ufbx.c:22725-22733 `ufbxi_mul_scale`
#[inline(always)]
pub(crate) fn mul_scale(t: &mut Transform, v: Vec3) {
    t.translation.x *= v.x;
    t.translation.y *= v.y;
    t.translation.z *= v.z;
    t.scale.x *= v.x;
    t.scale.y *= v.y;
    t.scale.z *= v.z;
}

// ufbx.c:22735-22743 `ufbxi_mul_scale_real`
#[inline(always)]
pub(crate) fn mul_scale_real(t: &mut Transform, v: Real) {
    t.translation.x *= v;
    t.translation.y *= v;
    t.translation.z *= v;
    t.scale.x *= v;
    t.scale.y *= v;
    t.scale.z *= v;
}

// ufbx.c:22745-22753 `ufbxi_mul_quat`
#[inline(never)]
pub(crate) fn mul_quat(a: Quat, b: Quat) -> Quat {
    // C's four assignments initialize the complete quaternion value.
    Quat {
        x: a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
        y: a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
        z: a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
        w: a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
    }
}

// ufbx.c:22755-22760 `ufbxi_add_weighted_vec3`
// The target stays a view: C's `&vertices[index]` at
// `ufbx_add_blend_shape_vertex_offsets` (ufbx.c:32187) addresses caller- or
// arena-owned memory that other raw pointers also reach, so a `&mut` retag
// there would mint an exclusivity claim C never made.
#[inline(always)]
pub(crate) fn add_weighted_vec3(r: &View<Vec3>, b: Vec3, w: Real) {
    r.set_x(r.x() + b.x * w);
    r.set_y(r.y() + b.y * w);
    r.set_z(r.z() + b.z * w);
}

// ufbx.c:22762-22768 `ufbxi_add_weighted_quat`
#[inline(always)]
pub(crate) fn add_weighted_quat(r: &mut Quat, b: Quat, w: Real) {
    r.x += b.x * w;
    r.y += b.y * w;
    r.z += b.z * w;
    r.w += b.w * w;
}

// ufbx.c:22770-22776 `ufbxi_add_weighted_mat`
// C indexes the `ufbx_matrix` value union's `ufbx_vec3 cols[4]` view; the
// generated struct keeps only the named `m00`..`m23` fields, which are laid out
// exactly as four consecutive `ufbx_vec3` columns.
#[inline(never)]
pub(crate) fn add_weighted_mat(r: &mut Matrix, b: &Matrix, w: Real) {
    let r: &View<Matrix> = View::<Matrix>::from_mut(r);
    let b: &View<Matrix, Const> = View::<Matrix, Const>::from_ref(b);
    add_weighted_vec3(r.col(0), b.col(0).vec3(), w);
    add_weighted_vec3(r.col(1), b.col(1).vec3(), w);
    add_weighted_vec3(r.col(2), b.col(2).vec3(), w);
    add_weighted_vec3(r.col(3), b.col(3).vec3(), w);
}

// ufbx.c:22778-22792 `ufbxi_mul_rotate`
pub(crate) fn mul_rotate(t: &mut Transform, v: Vec3, order: RotationOrder) {
    if is_vec3_zero(v) {
        return;
    }

    let q: Quat = euler_to_quat(v, order);
    if t.rotation.w != 1.0 {
        t.rotation = mul_quat(q, t.rotation);
    } else {
        t.rotation = q;
    }

    if !is_vec3_zero(t.translation) {
        t.translation = quat_rotate_vec3(q, t.translation);
    }
}

// ufbx.c:22794-22807 `ufbxi_mul_rotate_quat`
pub(crate) fn mul_rotate_quat(t: &mut Transform, q: Quat) {
    if is_quat_identity(q) {
        return;
    }

    if t.rotation.w != 1.0 {
        t.rotation = mul_quat(q, t.rotation);
    } else {
        t.rotation = q;
    }

    if !is_vec3_zero(t.translation) {
        t.translation = quat_rotate_vec3(q, t.translation);
    }
}

// ufbx.c:22809-22824 `ufbxi_mul_inv_rotate`
pub(crate) fn mul_inv_rotate(t: &mut Transform, v: Vec3, order: RotationOrder) {
    if is_vec3_zero(v) {
        return;
    }

    let mut q: Quat = euler_to_quat(v, order);
    q.x = -q.x;
    q.y = -q.y;
    q.z = -q.z;
    if t.rotation.w != 1.0 {
        t.rotation = mul_quat(q, t.rotation);
    } else {
        t.rotation = q;
    }

    if !is_vec3_zero(t.translation) {
        t.translation = quat_rotate_vec3(q, t.translation);
    }
}

// -- Updating state from properties (ufbx.c:22826-…)
//
// The head of this banner section (ufbx.c:22828-22867) contains the three
// helpers `ufbxi_modify_geometry` (ufbx.c:21247) depends on, followed by
// `ufbxi_get_rotation` through `ufbxi_update_light` (22786-23062).

// ufbx.c:22828-22832 `ufbxi_mirror_translation`
// C indexes the `ufbx_vec3` value union's `ufbx_real v[3]` view; the generated
// struct keeps only `x`/`y`/`z`, so the index is pointer arithmetic from the
// struct base (same device as `ufbxi_mirror_vec3_list` above).
#[inline(always)]
pub(crate) fn mirror_translation(p_vec: &mut Vec3, axis: MirrorAxis) {
    ufbx_assert!(axis != MirrorAxis::None);
    // C: `ufbxi_dev_assert(axis);` — enum truthiness.
    ufbxi_dev_assert!(axis != MirrorAxis::None);
    let v: Run<'_, Real> = View::<Vec3>::from_mut(p_vec).reals();
    // C: `axis - 1` — the enum is promoted to `int` before the subtraction.
    let i: usize = (axis as i32 - 1) as usize;
    v.write_at(i, -v.at(i).copied());
}

// ufbx.c:22834-22839 `ufbxi_mirror_rotation`
// Same `ufbx_quat.v[4]` union view as `ufbxi_mirror_translation` above. Every
// `ufbx_mirror_axis` value keeps `axis % 3` and `(axis + 1) % 3` inside the
// quaternion's four reals, so the axis carries no safety obligation here.
#[inline(always)]
pub(crate) fn mirror_rotation(p_quat: &mut Quat, axis: MirrorAxis) {
    // C: `ufbxi_dev_assert(axis);` — enum truthiness.
    ufbxi_dev_assert!(axis != MirrorAxis::None);
    let v: Run<'_, Real> = View::<Quat>::from_mut(p_quat).reals();
    // C: `axis % 3` / `(axis + 1) % 3` — the enum is promoted to `int` first.
    let i0: usize = (axis as i32 % 3) as usize;
    v.write_at(i0, -v.at(i0).copied());
    let i1: usize = ((axis as i32 + 1) % 3) as usize;
    v.write_at(i1, -v.at(i1).copied());
}

// ufbx.c:22841-22867 `ufbxi_get_geometry_transform`
// (forward-declared at ufbx.c:21152-21153 for `ufbxi_modify_geometry`)
#[inline(never)]
pub(crate) fn get_geometry_transform(props: &PropsView, node: &NodeView) -> Transform {
    let translation: Vec3 = find_vec3(props, &sp::GeometricTranslation, 0.0, 0.0, 0.0);
    let rotation: Vec3 = find_vec3(props, &sp::GeometricRotation, 0.0, 0.0, 0.0);
    let scaling: Vec3 = find_vec3(props, &sp::GeometricScaling, 1.0, 1.0, 1.0);

    // C: `ufbx_transform t = { { 0,0,0 }, { 0,0,0,1 }, { 1,1,1 }};`
    let mut t: Transform = Transform {
        translation: Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        rotation: Quat {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        },
        scale: Vec3 {
            x: 1.0,
            y: 1.0,
            z: 1.0,
        },
    };

    // WorldTransform = ParentWorldTransform * T * R * S * (OT * OR * OS)

    mul_scale(&mut t, scaling);
    mul_rotate(&mut t, rotation, RotationOrder::Xyz);
    add_translate(&mut t, translation);

    if node.has_adjust_transform() {
        t.translation.x *= node.adjust_translation_scale();
        t.translation.y *= node.adjust_translation_scale();
        t.translation.z *= node.adjust_translation_scale();
    }

    if node.adjust_mirror_axis() != MirrorAxis::None {
        mirror_translation(&mut t.translation, node.adjust_mirror_axis());
        mirror_rotation(&mut t.rotation, node.adjust_mirror_axis());
    }

    t
}

// ufbx.c:22869-22898 `ufbxi_get_rotation`
// Fast path for `ufbxi_get_transform` below: the rotation-only subset of that
// function's composition chain. The two are pinned together by the
// `ufbxi_regression_assert` at ufbx.c:22984.
#[inline(never)]
pub(crate) fn get_rotation<M: Mode>(
    props: &View<Props, M>,
    order: RotationOrder,
    node: &View<Node, Const>,
) -> Quat {
    let rotation: Vec3 = find_vec3(props, &sp::Lcl_Rotation, 0.0, 0.0, 0.0);
    let pre_rotation: Vec3 = find_vec3(props, &sp::PreRotation, 0.0, 0.0, 0.0);
    let post_rotation: Vec3 = find_vec3(props, &sp::PostRotation, 0.0, 0.0, 0.0);

    // C: `ufbx_transform t = { { 0,0,0 }, { 0,0,0,1 }, { 1,1,1 }};`
    let mut t: Transform = Transform {
        translation: Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        rotation: Quat {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        },
        scale: Vec3 {
            x: 1.0,
            y: 1.0,
            z: 1.0,
        },
    };

    if node.has_adjust_transform() {
        mul_rotate_quat(&mut t, node.adjust_post_rotation());
    }

    if node.use_rotation_space() {
        mul_inv_rotate(&mut t, post_rotation, RotationOrder::Xyz);
        mul_rotate(&mut t, rotation, order);
        mul_rotate(&mut t, pre_rotation, RotationOrder::Xyz);
    } else {
        mul_rotate(&mut t, rotation, RotationOrder::Xyz);
    }

    if node.has_adjust_transform() {
        mul_rotate_quat(&mut t, node.adjust_pre_rotation());
    }

    // C: `if (node->adjust_mirror_axis)` — enum truthiness.
    if node.adjust_mirror_axis() != MirrorAxis::None {
        mirror_rotation(&mut t.rotation, node.adjust_mirror_axis());
    }

    t.rotation
}

// ufbx.c:22900-22917 `ufbxi_get_scale`
// Scale-only fast path, pinned to `ufbxi_get_transform` by the
// `ufbxi_regression_assert` at ufbx.c:22985.
#[inline(never)]
pub(crate) fn get_scale<M: Mode>(props: &View<Props, M>, node: &View<Node, Const>) -> Vec3 {
    let scaling: Vec3 = find_vec3(props, &sp::Lcl_Scaling, 1.0, 1.0, 1.0);

    // C: `ufbx_transform t = { { 0,0,0 }, { 0,0,0,1 }, { 1,1,1 }};`
    let mut t: Transform = Transform {
        translation: Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        rotation: Quat {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        },
        scale: Vec3 {
            x: 1.0,
            y: 1.0,
            z: 1.0,
        },
    };

    if node.has_adjust_transform() {
        mul_scale_real(&mut t, node.adjust_post_scale());
    }

    mul_scale(&mut t, scaling);

    if node.has_adjust_transform() {
        mul_scale_real(&mut t, node.adjust_pre_scale());
    }

    t.scale
}

// ufbx.c:22919-22988 `ufbxi_get_transform`
// `node` is C's non-nullable `const ufbx_node *` as a read-only view (the same
// shape the `ufbxi_get_rotation`/`ufbxi_get_scale` fast paths take);
// `translation_scale` carries C's nullable `const ufbx_vec3 *`.
#[inline(never)]
pub(crate) fn get_transform<M: Mode>(
    props: &View<Props, M>,
    order: RotationOrder,
    node: &View<Node, Const>,
    translation_scale: Option<&Vec3>,
) -> Transform {
    let scale_pivot: Vec3 = find_vec3(props, &sp::ScalingPivot, 0.0, 0.0, 0.0);
    let rot_pivot: Vec3 = find_vec3(props, &sp::RotationPivot, 0.0, 0.0, 0.0);
    let scale_offset: Vec3 = find_vec3(props, &sp::ScalingOffset, 0.0, 0.0, 0.0);
    let rot_offset: Vec3 = find_vec3(props, &sp::RotationOffset, 0.0, 0.0, 0.0);

    let mut translation: Vec3 = find_vec3(props, &sp::Lcl_Translation, 0.0, 0.0, 0.0);
    let rotation: Vec3 = find_vec3(props, &sp::Lcl_Rotation, 0.0, 0.0, 0.0);
    let scaling: Vec3 = find_vec3(props, &sp::Lcl_Scaling, 1.0, 1.0, 1.0);

    let pre_rotation: Vec3 = find_vec3(props, &sp::PreRotation, 0.0, 0.0, 0.0);
    let post_rotation: Vec3 = find_vec3(props, &sp::PostRotation, 0.0, 0.0, 0.0);

    // C: `ufbx_transform t = { { 0,0,0 }, { 0,0,0,1 }, { 1,1,1 }};`
    let mut t: Transform = Transform {
        translation: Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        rotation: Quat {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        },
        scale: Vec3 {
            x: 1.0,
            y: 1.0,
            z: 1.0,
        },
    };

    // WorldTransform = ParentWorldTransform * T * Roff * Rp * Rpre * R * Rpost * Rp-1 * Soff * Sp * S * Sp-1
    // NOTE: Rpost is inverted (!) after converting from PostRotation Euler angles

    if let Some(translation_scale) = translation_scale {
        translation.x *= translation_scale.x;
        translation.y *= translation_scale.y;
        translation.z *= translation_scale.z;
    }

    if node.has_adjust_transform() {
        mul_rotate_quat(&mut t, node.adjust_post_rotation());
        mul_scale_real(&mut t, node.adjust_post_scale());
    }

    sub_translate(&mut t, scale_pivot);
    mul_scale(&mut t, scaling);
    add_translate(&mut t, scale_pivot);

    add_translate(&mut t, scale_offset);

    sub_translate(&mut t, rot_pivot);
    if node.use_rotation_space() {
        mul_inv_rotate(&mut t, post_rotation, RotationOrder::Xyz);
        mul_rotate(&mut t, rotation, order);
        mul_rotate(&mut t, pre_rotation, RotationOrder::Xyz);
    } else {
        mul_rotate(&mut t, rotation, RotationOrder::Xyz);
    }
    add_translate(&mut t, rot_pivot);

    add_translate(&mut t, rot_offset);

    add_translate(&mut t, translation);

    if node.has_adjust_transform() {
        add_translate(&mut t, node.adjust_pre_translation());
        mul_rotate_quat(&mut t, node.adjust_pre_rotation());
        mul_scale_real(&mut t, node.adjust_pre_scale());
        t.translation.x *= node.adjust_translation_scale();
        t.translation.y *= node.adjust_translation_scale();
        t.translation.z *= node.adjust_translation_scale();
    }

    // C: `if (node->adjust_mirror_axis)` — enum truthiness.
    if node.adjust_mirror_axis() != MirrorAxis::None {
        mirror_translation(&mut t.translation, node.adjust_mirror_axis());
        mirror_rotation(&mut t.rotation, node.adjust_mirror_axis());
    }

    // Make sure the fast paths are identical to this function.
    ufbxi_regression_assert!(is_quat_equal(t.rotation, get_rotation(props, order, node)));
    ufbxi_regression_assert!(is_vec3_equal(t.scale, get_scale(props, node)));

    t
}

// ufbx.c:22990-23019 `ufbxi_get_texture_transform`
#[inline(never)]
pub(crate) fn get_texture_transform(props: &PropsView) -> Transform {
    let (scale_pivot, rot_pivot, translation, rotation, scaling) = (
        find_vec3(props, &sp::TextureScalingPivot, 0.0, 0.0, 0.0),
        find_vec3(props, &sp::TextureRotationPivot, 0.0, 0.0, 0.0),
        find_vec3(props, &sp::Translation, 0.0, 0.0, 0.0),
        find_vec3(props, &sp::Rotation, 0.0, 0.0, 0.0),
        find_vec3(props, &sp::Scaling, 1.0, 1.0, 1.0),
    );

    // C: `ufbx_transform t = { { 0,0,0 }, { 0,0,0,1 }, { 1,1,1 }};`
    let mut t: Transform = Transform {
        translation: Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        rotation: Quat {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        },
        scale: Vec3 {
            x: 1.0,
            y: 1.0,
            z: 1.0,
        },
    };

    sub_translate(&mut t, scale_pivot);
    mul_scale(&mut t, scaling);
    add_translate(&mut t, scale_pivot);

    sub_translate(&mut t, rot_pivot);
    mul_rotate(&mut t, rotation, RotationOrder::Xyz);
    add_translate(&mut t, rot_pivot);

    add_translate(&mut t, translation);

    if find_int(props, &sp::UVSwap, 0) != 0 {
        let swap_scale: Vec3 = Vec3 {
            x: -1.0,
            y: 0.0,
            z: 0.0,
        };
        let swap_rotate: Vec3 = Vec3 {
            x: 0.0,
            y: 0.0,
            z: -90.0,
        };
        mul_scale(&mut t, swap_scale);
        mul_rotate(&mut t, swap_rotate, RotationOrder::Xyz);
    }

    t
}

// ufbx.c:23021-23036 `ufbxi_get_constraint_transform`
#[inline(never)]
pub(crate) fn get_constraint_transform(props: &PropsView) -> Transform {
    let (translation, rotation, rotation_offset, scaling) = (
        find_vec3(props, &sp::Translation, 0.0, 0.0, 0.0),
        find_vec3(props, &sp::Rotation, 0.0, 0.0, 0.0),
        find_vec3(props, &sp::RotationOffset, 0.0, 0.0, 0.0),
        find_vec3(props, &sp::Scaling, 1.0, 1.0, 1.0),
    );

    // C: `ufbx_transform t = { { 0,0,0 }, { 0,0,0,1 }, { 1,1,1 }};`
    let mut t: Transform = Transform {
        translation: Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        rotation: Quat {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        },
        scale: Vec3 {
            x: 1.0,
            y: 1.0,
            z: 1.0,
        },
    };

    mul_scale(&mut t, scaling);
    mul_rotate(&mut t, rotation, RotationOrder::Xyz);
    mul_rotate(&mut t, rotation_offset, RotationOrder::Xyz);
    add_translate(&mut t, translation);

    t
}

// ufbx.c:23038-23125 `ufbxi_update_node`
// C threads the overrides as a raw (`const ufbx_transform_override *overrides`,
// `size_t num_overrides`) pair; here they arrive as one slice, formed exactly
// once from that pair at the `ufbxi_update_scene` boundary where it enters
// from the public evaluate ABI.
#[inline(never)]
pub(crate) fn update_node(node_view: &NodeView, overrides: &[TransformOverride]) {
    // C: `(ufbx_rotation_order)ufbxi_find_enum(...)` — `ufbxi_find_enum` clamps
    // the result to `[0, UFBX_ROTATION_ORDER_SPHERIC]`, every value of which is
    // a valid `ufbx_rotation_order`.
    let rotation_order: RotationOrder = enum_from_raw::<RotationOrder>(find_enum(
        node_view.props_view(),
        &sp::RotationOrder,
        RotationOrder::Xyz as i64,
        RotationOrder::Spheric as i64,
    ));
    node_view.set_rotation_order(rotation_order);
    node_view.set_euler_rotation(find_vec3(
        node_view.props_view(),
        &sp::Lcl_Rotation,
        0.0,
        0.0,
        0.0,
    ));

    if !node_view.is_root() {
        let rotation_active: bool = find_int(node_view.props_view(), &sp::RotationActive, 1) != 0;
        let rotation_limit_only: bool =
            find_int(node_view.props_view(), &sp::RotationSpaceForLimitOnly, 0) != 0;
        node_view.set_use_rotation_space(rotation_active && !rotation_limit_only);

        let mut transform_scale: Option<&Vec3> = None;
        // C: `if (node->parent && node->parent->scale_helper)` — the helper link
        // is reached through the parent, as in C.
        if let Some(parent) = node_view.parent() {
            let parent_view: &NodeView = parent.view();
            if let Some(scale_helper) = parent_view.scale_helper() {
                let scale_helper_view: &NodeView = scale_helper.view();
                // SAFETY: `local_transform_ptr()` is the helper's own live
                // transform field, so the nested `scale` member lies inside it;
                // the borrow asserts nothing beyond that (no `View<Transform>`
                // impl exists to reach the member safely), and it is read-only
                // and dead before anything writes the helper's transform.
                transform_scale =
                    Some(unsafe { &(*scale_helper_view.local_transform_ptr()).scale });
            }
        }
        // SAFETY: `node_view.get()` is the view's own live, initialized storage,
        // read-only for the composition; nothing writes through the node while
        // the read-only view is held.
        let local_transform: Transform = get_transform(
            node_view.props_view(),
            node_view.rotation_order(),
            unsafe { View::<Node, Const>::from_ptr(node_view.get()) },
            transform_scale,
        );
        node_view.set_local_transform(local_transform);
        // C: `if (node->is_scale_helper && node->parent && node->parent->inherit_scale_node)`
        if node_view.is_scale_helper() {
            if let Some(parent) = node_view.parent() {
                let parent_view: &NodeView = parent.view();
                if let Some(inherit_scale_node) = parent_view.inherit_scale_node() {
                    let scale_parent: &NodeView = inherit_scale_node.view();
                    if let Some(scale_helper) = scale_parent.scale_helper() {
                        let scale_helper_view: &NodeView = scale_helper.view();
                        let inherit_scale: Vec3 = scale_helper_view.local_transform().scale;
                        let mut local_transform = node_view.local_transform();
                        local_transform.scale.x *= inherit_scale.x;
                        local_transform.scale.y *= inherit_scale.y;
                        local_transform.scale.z *= inherit_scale.z;
                        node_view.set_local_transform(local_transform);
                    }
                }
            }
        }

        if !overrides.is_empty() {
            let typed_id: u32 = node_view.element().typed_id();
            let mut override_ix: usize = usize::MAX;
            // C: `ufbxi_macro_lower_bound_eq(ufbx_transform_override, 16,
            // &override_ix, overrides, 0, num_overrides,
            // ( a->node_id < typed_id ), ( a->node_id == typed_id ));`
            macro_lower_bound_eq(
                16,
                &mut override_ix,
                0,
                overrides.len(),
                |ix| overrides[ix].node_id < typed_id,
                |ix| overrides[ix].node_id == typed_id,
            );
            if override_ix != usize::MAX {
                node_view.set_local_transform(overrides[override_ix].transform);
            }
        }
        let node_to_parent: Matrix = transform_to_matrix(node_view.local_transform_view());
        node_view.set_node_to_parent(node_to_parent);
        let geometry_transform: Transform =
            get_geometry_transform(node_view.props_view(), node_view);
        node_view.set_geometry_transform(geometry_transform);
    } else {
        node_view.set_geometry_transform(IDENTITY_TRANSFORM);
    }

    let unscaled_node_to_parent: Matrix =
        unscaled_transform_to_matrix(node_view.local_transform_view());

    node_view.set_inherit_scale(node_view.local_transform().scale);

    if let Some(parent) = node_view.parent() {
        let parent_view: &NodeView = parent.view();
        if node_view.inherit_mode() == InheritMode::Normal {
            let node_to_world: Matrix = matrix_mul(
                parent_view.node_to_world_view(),
                node_view.node_to_parent_view(),
            );
            node_view.set_node_to_world(node_to_world);
            let unscaled_node_to_world: Matrix = matrix_mul(
                parent_view.node_to_world_view(),
                View::<Matrix, Const>::from_ref(&unscaled_node_to_parent),
            );
            node_view.set_unscaled_node_to_world(unscaled_node_to_world);
        } else {
            let mut transform: Transform = node_view.local_transform();

            let mut parent_scale: Vec3 = ONE_VEC3;
            if let Some(inherit_scale_node) = node_view.inherit_scale_node() {
                let inherit_scale_node_view: &NodeView = inherit_scale_node.view();
                parent_scale = inherit_scale_node_view.inherit_scale();
            }

            transform.scale.x *= parent_scale.x;
            transform.scale.y *= parent_scale.y;
            transform.scale.z *= parent_scale.z;
            transform.translation.x *= parent_view.inherit_scale().x;
            transform.translation.y *= parent_view.inherit_scale().y;
            transform.translation.z *= parent_view.inherit_scale().z;

            let node_to_unscaled_parent: Matrix =
                transform_to_matrix(View::<Transform, Const>::from_ref(&transform));
            let unscaled_node_to_unscaled_parent: Matrix =
                unscaled_transform_to_matrix(View::<Transform, Const>::from_ref(&transform));

            node_view.set_inherit_scale(transform.scale);
            let node_to_world: Matrix = matrix_mul(
                parent_view.unscaled_node_to_world_view(),
                View::<Matrix, Const>::from_ref(&node_to_unscaled_parent),
            );
            node_view.set_node_to_world(node_to_world);
            let unscaled_node_to_world: Matrix = matrix_mul(
                parent_view.unscaled_node_to_world_view(),
                View::<Matrix, Const>::from_ref(&unscaled_node_to_unscaled_parent),
            );
            node_view.set_unscaled_node_to_world(unscaled_node_to_world);
        }
    } else {
        node_view.set_node_to_world(node_view.node_to_parent());
        node_view.set_unscaled_node_to_world(unscaled_node_to_parent);
    }

    if !is_transform_identity(node_view.geometry_transform_view()) {
        let geometry_to_node: Matrix = transform_to_matrix(node_view.geometry_transform_view());
        node_view.set_geometry_to_node(geometry_to_node);
        let geometry_to_world: Matrix = matrix_mul(
            node_view.node_to_world_view(),
            node_view.geometry_to_node_view(),
        );
        node_view.set_geometry_to_world(geometry_to_world);
        node_view.set_has_geometry_transform(true);
    } else {
        node_view.set_geometry_to_node(IDENTITY_MATRIX);
        node_view.set_geometry_to_world(node_view.node_to_world());
        node_view.set_has_geometry_transform(false);
    }

    node_view.set_visible(find_int(node_view.props_view(), &sp::Visibility, 1) != 0);
}

// ufbx.c:23127-23145 `ufbxi_update_light`
#[inline(never)]
pub(crate) fn update_light(light_view: &LightView) {
    // NOTE: FBX seems to store intensities 100x of what's specified in at least
    // Maya and Blender, should there be a quirks mode to not do this for specific
    // exporters. Does the FBX SDK do this transparently as well?
    light_view.set_intensity(
        find_real(light_view.props_view(), &sp::Intensity, 100.0 as Real) / (100.0 as Real),
    );

    light_view.set_color(find_vec3(
        light_view.props_view(),
        &sp::Color,
        1.0,
        1.0,
        1.0,
    ));
    // C: `(ufbx_light_type)ufbxi_find_enum(...)` etc — `ufbxi_find_enum` clamps
    // each result to its enum's `[0, LAST]` range.
    light_view.set_type(enum_from_raw::<LightType>(find_enum(
        light_view.props_view(),
        &sp::LightType,
        0,
        LightType::Volume as i64,
    )));
    light_view.set_decay(enum_from_raw::<LightDecay>(find_enum(
        light_view.props_view(),
        &sp::DecayType,
        LightDecay::None as i64,
        LightDecay::Cubic as i64,
    )));
    light_view.set_area_shape(enum_from_raw::<LightAreaShape>(find_enum(
        light_view.props_view(),
        &sp::AreaLightShape,
        0,
        LightAreaShape::Sphere as i64,
    )));
    light_view.set_inner_angle(find_real(light_view.props_view(), &sp::HotSpot, 0.0));
    light_view.set_inner_angle(find_real(
        light_view.props_view(),
        &sp::InnerAngle,
        light_view.inner_angle(),
    ));
    light_view.set_outer_angle(find_real(light_view.props_view(), &sp::Cone_angle, 0.0));
    light_view.set_outer_angle(find_real(
        light_view.props_view(),
        &sp::ConeAngle,
        light_view.outer_angle(),
    ));
    light_view.set_outer_angle(find_real(
        light_view.props_view(),
        &sp::OuterAngle,
        light_view.outer_angle(),
    ));
    light_view.set_cast_light(find_int(light_view.props_view(), &sp::CastLight, 1) != 0);
    light_view.set_cast_shadows(find_int(light_view.props_view(), &sp::CastShadows, 0) != 0);
}

// ufbx.c:23147-23150 `ufbxi_aperture_format`
// NAMING DEVIATION: the PORTING.md rule would spell this `ApertureFormat`,
// which is already taken by the generated public enum `ufbx_aperture_format`
// (the very enum this record is indexed by). Suffixed `Info` to resolve the
// collision; the table below keeps the C name.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ApertureFormatInfo {
    // 1/1000 decimal fixed point for size
    pub film_size_x: u16,
    pub film_size_y: u16,
}

// ufbx.c:23152-23165 `ufbxi_aperture_formats`
static APERTURE_FORMATS: [ApertureFormatInfo; 12] = [
    // UFBX_APERTURE_FORMAT_CUSTOM
    ApertureFormatInfo {
        film_size_x: 1000,
        film_size_y: 1000,
    },
    // UFBX_APERTURE_FORMAT_16MM_THEATRICAL
    ApertureFormatInfo {
        film_size_x: 404,
        film_size_y: 295,
    },
    // UFBX_APERTURE_FORMAT_SUPER_16MM
    ApertureFormatInfo {
        film_size_x: 493,
        film_size_y: 292,
    },
    // UFBX_APERTURE_FORMAT_35MM_ACADEMY
    ApertureFormatInfo {
        film_size_x: 864,
        film_size_y: 630,
    },
    // UFBX_APERTURE_FORMAT_35MM_TV_PROJECTION
    ApertureFormatInfo {
        film_size_x: 816,
        film_size_y: 612,
    },
    // UFBX_APERTURE_FORMAT_35MM_FULL_APERTURE
    ApertureFormatInfo {
        film_size_x: 980,
        film_size_y: 735,
    },
    // UFBX_APERTURE_FORMAT_35MM_185_PROJECTION
    ApertureFormatInfo {
        film_size_x: 825,
        film_size_y: 446,
    },
    // UFBX_APERTURE_FORMAT_35MM_ANAMORPHIC
    ApertureFormatInfo {
        film_size_x: 864,
        film_size_y: 732,
    },
    // UFBX_APERTURE_FORMAT_70MM_PROJECTION
    ApertureFormatInfo {
        film_size_x: 2066,
        film_size_y: 906,
    },
    // UFBX_APERTURE_FORMAT_VISTAVISION
    ApertureFormatInfo {
        film_size_x: 1485,
        film_size_y: 991,
    },
    // UFBX_APERTURE_FORMAT_DYNAVISION
    ApertureFormatInfo {
        film_size_x: 2080,
        film_size_y: 1480,
    },
    // UFBX_APERTURE_FORMAT_IMAX
    ApertureFormatInfo {
        film_size_x: 2772,
        film_size_y: 2072,
    },
];

// ufbx.c:23167-23335 `ufbxi_update_camera`
#[inline(never)]
pub(crate) fn update_camera<'a>(scene: &'a SceneView, camera_view: &'a CameraView) {
    // C: `(ufbx_projection_mode)ufbxi_find_enum(...)` etc — `ufbxi_find_enum`
    // clamps each result to its enum's `[0, LAST]` range (same device as
    // `ufbxi_update_light` above).
    camera_view.set_projection_mode(enum_from_raw::<ProjectionMode>(find_enum(
        camera_view.props_view(),
        &sp::CameraProjectionType,
        0,
        ProjectionMode::Orthographic as i64,
    )));
    camera_view.set_aspect_mode(enum_from_raw::<AspectMode>(find_enum(
        camera_view.props_view(),
        &sp::AspectRatioMode,
        0,
        AspectMode::FixedHeight as i64,
    )));
    camera_view.set_aperture_mode(enum_from_raw::<ApertureMode>(find_enum(
        camera_view.props_view(),
        &sp::ApertureMode,
        ApertureMode::Vertical as i64,
        ApertureMode::FocalLength as i64,
    )));
    camera_view.set_aperture_format(enum_from_raw::<ApertureFormat>(find_enum(
        camera_view.props_view(),
        &sp::ApertureFormat,
        ApertureFormat::Custom as i64,
        ApertureFormat::Imax as i64,
    )));
    camera_view.set_gate_fit(enum_from_raw::<GateFit>(find_enum(
        camera_view.props_view(),
        &sp::GateFit,
        0,
        GateFit::Stretch as i64,
    )));

    camera_view.set_near_plane(find_real(camera_view.props_view(), &sp::NearPlane, 0.0));
    camera_view.set_far_plane(find_real(camera_view.props_view(), &sp::FarPlane, 0.0));

    // Search both W/H and Width/Height but prefer the latter
    let mut aspect_x: Real = find_real(camera_view.props_view(), &sp::AspectW, 0.0);
    let mut aspect_y: Real = find_real(camera_view.props_view(), &sp::AspectH, 0.0);
    aspect_x = find_real(camera_view.props_view(), &sp::AspectWidth, aspect_x);
    aspect_y = find_real(camera_view.props_view(), &sp::AspectHeight, aspect_y);

    let fov: Real = find_real(camera_view.props_view(), &sp::FieldOfView, 0.0);
    let fov_x: Real = find_real(camera_view.props_view(), &sp::FieldOfViewX, 0.0);
    let fov_y: Real = find_real(camera_view.props_view(), &sp::FieldOfViewY, 0.0);

    let focal_length: Real = find_real(camera_view.props_view(), &sp::FocalLength, 0.0);
    let mut ortho_extent: Real = scene.metadata_view().ortho_size_unit()
        * find_real(camera_view.props_view(), &sp::OrthoZoom, 1.0);

    // `aperture_format` was assigned above from a clamped `ufbxi_find_enum`, so
    // it indexes `APERTURE_FORMATS`.
    let format: ApertureFormatInfo = APERTURE_FORMATS[camera_view.aperture_format() as usize];
    let mut film_size: Vec2 = Vec2 {
        x: format.film_size_x as Real * (0.001 as Real),
        y: format.film_size_y as Real * (0.001 as Real),
    };
    let mut squeeze_ratio: Real =
        if camera_view.aperture_format() == ApertureFormat::E35MmAnamorphic {
            2.0
        } else {
            1.0
        };

    film_size.x = find_real(camera_view.props_view(), &sp::FilmWidth, film_size.x);
    film_size.y = find_real(camera_view.props_view(), &sp::FilmHeight, film_size.y);
    squeeze_ratio = find_real(
        camera_view.props_view(),
        &sp::FilmSqueezeRatio,
        squeeze_ratio,
    );

    if aspect_x <= 0.0 && aspect_y <= 0.0 {
        aspect_x = if film_size.x > 0.0 { film_size.x } else { 1.0 };
        aspect_y = if film_size.y > 0.0 { film_size.y } else { 1.0 };
    } else if aspect_x <= 0.0 {
        if film_size.x > 0.0 && film_size.y > 0.0 {
            aspect_x = aspect_y / film_size.y * film_size.x;
        } else {
            aspect_x = aspect_y;
        }
    } else if aspect_y <= 0.0 {
        if film_size.x > 0.0 && film_size.y > 0.0 {
            aspect_y = aspect_x / film_size.x * film_size.y;
        } else {
            aspect_y = aspect_x;
        }
    }

    film_size.y *= squeeze_ratio;

    // TODO: Should this be done always?
    ortho_extent *= scene.metadata_view().geometry_scale();
    camera_view.set_near_plane(camera_view.near_plane() * scene.metadata_view().geometry_scale());
    camera_view.set_far_plane(camera_view.far_plane() * scene.metadata_view().geometry_scale());

    camera_view.set_focal_length_mm(focal_length);
    camera_view.set_film_size_inch(film_size);
    camera_view.set_squeeze_ratio(squeeze_ratio);
    camera_view.set_orthographic_extent(ortho_extent);

    // C assigns `resolution.x` and `resolution.y` as separate statements; the
    // view's leaf field is the whole `ufbx_vec2`, so each arm computes the two
    // components in C's order and stores the pair in one write. The same holds
    // for the `ufbx_vec2` leaves of the two matches below.
    match camera_view.aspect_mode() {
        AspectMode::WindowSize | AspectMode::FixedRatio => {
            camera_view.set_resolution_is_pixels(false);
            camera_view.set_resolution(Vec2 {
                x: aspect_x,
                y: aspect_y,
            });
        }
        AspectMode::FixedResolution => {
            camera_view.set_resolution_is_pixels(true);
            camera_view.set_resolution(Vec2 {
                x: aspect_x,
                y: aspect_y,
            });
        }
        AspectMode::FixedWidth => {
            camera_view.set_resolution_is_pixels(true);
            camera_view.set_resolution(Vec2 {
                x: aspect_x,
                y: aspect_x * aspect_y,
            });
        }
        AspectMode::FixedHeight => {
            camera_view.set_resolution_is_pixels(true);
            camera_view.set_resolution(Vec2 {
                x: aspect_y * aspect_x,
                y: aspect_y,
            });
        }
        // C `default:` (ufbx.c:23250-23251) — unreachable in Rust because the
        // match above is exhaustive over the enum, but kept for diff parity.
        #[allow(unreachable_patterns)]
        _ => {
            ufbxi_unreachable!("Unexpected aspect mode");
        }
    }

    // `resolution` was assigned on every arm of the match above.
    let aspect_ratio: Real = camera_view.resolution().x / camera_view.resolution().y;
    let film_ratio: Real = film_size.x / film_size.y;

    camera_view.set_aspect_ratio(aspect_ratio);

    let mut effective_fit: GateFit = camera_view.gate_fit();
    if effective_fit == GateFit::Fill {
        effective_fit = if aspect_ratio > film_ratio {
            GateFit::Horizontal
        } else {
            GateFit::Vertical
        };
    } else if effective_fit == GateFit::Overscan {
        effective_fit = if aspect_ratio < film_ratio {
            GateFit::Horizontal
        } else {
            GateFit::Vertical
        };
    }

    match effective_fit {
        GateFit::None => {
            camera_view.set_aperture_size_inch(camera_view.film_size_inch());
            camera_view.set_orthographic_size(Vec2 {
                x: ortho_extent,
                y: ortho_extent,
            });
        }
        GateFit::Vertical => {
            camera_view.set_aperture_size_inch(Vec2 {
                x: camera_view.film_size_inch().y * aspect_ratio,
                y: camera_view.film_size_inch().y,
            });
            camera_view.set_orthographic_size(Vec2 {
                x: ortho_extent * aspect_ratio,
                y: ortho_extent,
            });
        }
        GateFit::Horizontal => {
            camera_view.set_aperture_size_inch(Vec2 {
                x: camera_view.film_size_inch().x,
                y: camera_view.film_size_inch().x / aspect_ratio,
            });
            camera_view.set_orthographic_size(Vec2 {
                x: ortho_extent,
                y: ortho_extent / aspect_ratio,
            });
        }
        GateFit::Fill | GateFit::Overscan => {
            camera_view.set_aperture_size_inch(camera_view.film_size_inch());
            camera_view.set_orthographic_size(Vec2 {
                x: ortho_extent,
                y: ortho_extent,
            });
            // C: `ufbxi_unreachable(...)` mid-arm — it is NOT a return, the
            // arm's assignments above it already ran (PORTING.md "Asserts").
            ufbxi_unreachable!("Unreachable, set to vertical/horizontal above");
        }
        GateFit::Stretch => {
            camera_view.set_aperture_size_inch(camera_view.film_size_inch());
            camera_view.set_orthographic_size(Vec2 {
                x: ortho_extent,
                y: ortho_extent,
            });
            // TODO: Not sure what to do here...
        }
        // C `default:` (ufbx.c:23297-23298).
        #[allow(unreachable_patterns)]
        _ => {
            ufbxi_unreachable!("Unexpected gate fit");
        }
    }

    match camera_view.aperture_mode() {
        ApertureMode::HorizontalAndVertical => {
            camera_view.set_field_of_view_deg(Vec2 { x: fov_x, y: fov_y });
            // C: `(ufbx_real)ufbx_tan((double)(...))` — the inner product is
            // real arithmetic, promoted to double only at the `tan` call.
            camera_view.set_field_of_view_tan(Vec2 {
                x: math::tan((fov_x * (sp::DEG_TO_RAD * 0.5)) as f64) as Real,
                y: math::tan((fov_y * (sp::DEG_TO_RAD * 0.5)) as f64) as Real,
            });
        }
        ApertureMode::Horizontal => {
            // C assigns one `ufbx_vec2` component per statement and reads back
            // the component it wrote on the line before, so each assignment is
            // a read-modify-write of the pair through the leaf accessor.
            let mut fov_deg: Vec2 = camera_view.field_of_view_deg();
            fov_deg.x = fov;
            camera_view.set_field_of_view_deg(fov_deg);
            let mut fov_tan: Vec2 = camera_view.field_of_view_tan();
            fov_tan.x = math::tan((fov * (sp::DEG_TO_RAD * 0.5)) as f64) as Real;
            camera_view.set_field_of_view_tan(fov_tan);
            fov_tan.y = camera_view.field_of_view_tan().x / aspect_ratio;
            camera_view.set_field_of_view_tan(fov_tan);
            fov_deg.y = math::atan(as_f64!(camera_view.field_of_view_tan().y)) as Real
                * sp::RAD_TO_DEG
                * 2.0;
            camera_view.set_field_of_view_deg(fov_deg);
        }
        ApertureMode::Vertical => {
            // As the horizontal arm above: one component per C statement, each
            // read taking the component assigned on the line before it.
            let mut fov_deg: Vec2 = camera_view.field_of_view_deg();
            fov_deg.y = fov;
            camera_view.set_field_of_view_deg(fov_deg);
            let mut fov_tan: Vec2 = camera_view.field_of_view_tan();
            fov_tan.y = math::tan((fov * (sp::DEG_TO_RAD * 0.5)) as f64) as Real;
            camera_view.set_field_of_view_tan(fov_tan);
            fov_tan.x = camera_view.field_of_view_tan().y * aspect_ratio;
            camera_view.set_field_of_view_tan(fov_tan);
            fov_deg.x = math::atan(as_f64!(camera_view.field_of_view_tan().x)) as Real
                * sp::RAD_TO_DEG
                * 2.0;
            camera_view.set_field_of_view_deg(fov_deg);
        }
        ApertureMode::FocalLength => {
            // `aperture_size_inch` and `focal_length_mm` were assigned above.
            camera_view.set_field_of_view_tan(Vec2 {
                x: camera_view.aperture_size_inch().x
                    / (camera_view.focal_length_mm() * sp::MM_TO_INCH)
                    * 0.5,
                y: camera_view.aperture_size_inch().y
                    / (camera_view.focal_length_mm() * sp::MM_TO_INCH)
                    * 0.5,
            });
            // Reading the `field_of_view_tan` components assigned above.
            camera_view.set_field_of_view_deg(Vec2 {
                x: math::atan(as_f64!(camera_view.field_of_view_tan().x)) as Real
                    * sp::RAD_TO_DEG
                    * 2.0,
                y: math::atan(as_f64!(camera_view.field_of_view_tan().y)) as Real
                    * sp::RAD_TO_DEG
                    * 2.0,
            });
        }
        // C `default:` (ufbx.c:23326-23327).
        #[allow(unreachable_patterns)]
        _ => {
            ufbxi_unreachable!("Unexpected aperture mode");
        }
    }

    if camera_view.projection_mode() == ProjectionMode::Perspective {
        // `field_of_view_tan` was assigned on every arm of the match above.
        camera_view.set_projection_plane(camera_view.field_of_view_tan());
    } else {
        // `orthographic_size` was assigned on every arm of the gate-fit match
        // above.
        camera_view.set_projection_plane(camera_view.orthographic_size());
    }
}

// ufbx.c:23337-23347 `ufbxi_update_bone`
#[inline(never)]
pub(crate) fn update_bone<'a>(scene: &'a SceneView, bone_view: &'a BoneView) {
    let metadata = scene.metadata_view();
    let unit: Real = metadata.bone_prop_size_unit();

    bone_view.set_radius(find_real(bone_view.props_view(), &sp::Size, unit) / unit);
    if metadata.bone_prop_limb_length_relative() {
        bone_view.set_relative_length(find_real(bone_view.props_view(), &sp::LimbLength, 1.0));
    } else {
        bone_view.set_relative_length(1.0);
    }
}

// ufbx.c:23349-23352 `ufbxi_update_line_curve`
#[inline(never)]
pub(crate) fn update_line_curve(line_view: &LineCurveView) {
    line_view.set_color(find_vec3(line_view.props_view(), &sp::Color, 1.0, 1.0, 1.0));
}

// ufbx.c:23354-23370 `ufbxi_update_pose`
#[inline(never)]
pub(crate) fn update_pose(pose_view: &PoseView) {
    // C: `ufbxi_for_list(ufbx_bone_pose, bone, pose->bone_poses)` — the pose's
    // own viewed `bone_poses` field vouches for the `data`/`count` run, so the
    // walk over it is safe.
    for bone in Run::from_list(pose_view.bone_poses_view()).iter() {
        // C: `ufbx_node *node = bone->bone_node;` — a non-optional link.
        let node: &NodeView = bone.bone_node_view();

        let mut parent_to_world: *const Matrix = &raw const IDENTITY_MATRIX;
        if let Some(bone_pose) = get_bone_pose_entry(Some(pose_view), node.parent_view()) {
            parent_to_world = bone_pose.bone_to_world_ptr();
        } else if let Some(parent) = node.parent_view() {
            // The parent view projects a live scene node's own matrix, which
            // outlives this loop.
            parent_to_world = parent.node_to_world_ptr();
        }

        // SAFETY: `parent_to_world` is either the static identity matrix or a
        // live scene matrix borrowed above and stays frozen for this value
        // computation.
        let world_to_parent: Matrix =
            unsafe { matrix_invert(View::<Matrix, Const>::from_ptr(parent_to_world)) };
        // C: `bone->bone_to_parent = ufbxi_mul_matrix(&world_to_parent, &bone->bone_to_world);`
        // — the input is read through the entry's own projected view before the
        // distinct output field is written.
        let bone_to_parent = matrix_mul(
            View::<Matrix, Const>::from_ref(&world_to_parent),
            bone.bone_to_world_view(),
        );
        bone.set_bone_to_parent(bone_to_parent);
    }
}

// ufbx.c:23372-23380 `ufbxi_update_skin_cluster`
#[inline(never)]
pub(crate) fn update_skin_cluster(cluster_view: &SkinClusterView) {
    // C: `if (cluster->bone_node)` — pointer truthiness.
    if let Some(bone_node) = cluster_view.bone_node_view() {
        let geometry_to_world = matrix_mul(
            bone_node.node_to_world_view(),
            cluster_view.geometry_to_bone_view(),
        );
        cluster_view.set_geometry_to_world(geometry_to_world);
    } else {
        let geometry_to_world = matrix_mul(
            cluster_view.bind_to_world_view(),
            cluster_view.geometry_to_bone_view(),
        );
        cluster_view.set_geometry_to_world(geometry_to_world);
    }
    let geometry_to_world_transform = matrix_to_transform(cluster_view.geometry_to_world_view());
    cluster_view.set_geometry_to_world_transform(geometry_to_world_transform);
}

// ufbx.c:23382-23425 `ufbxi_update_blend_channel`
#[inline(never)]
pub(crate) fn update_blend_channel(channel_view: &BlendChannelView) {
    let weight: Real =
        find_real(channel_view.props_view(), &sp::DeformPercent, 0.0) * (0.01 as Real);
    channel_view.set_weight(weight);

    let num_keys: isize = channel_view.keyframes_view().count() as isize;
    if num_keys > 0 {
        let keys: Run<'_, BlendKeyframe> = Run::from_list(channel_view.keyframes_view());

        // Reset the effective weights to zero and find the split around zero
        let mut last_negative: isize = -1;
        let mut i: isize = 0;
        while i < num_keys {
            keys.at(i as usize).set_effective_weight(0.0 as Real);
            if keys.at(i as usize).target_weight() < 0.0 {
                last_negative = i;
            }
            i += 1;
        }

        // C: `ufbx_blend_keyframe zero_key = { NULL };` — a zeroed keyframe used
        // only as a `{ target_weight = 0, effective_weight = 0 }` sentinel.
        // `ufbx_blend_keyframe.shape` is a non-nullable `Ref<BlendShape>`
        // (`NonNull`), so the zeroed storage stays in `MaybeUninit` and is only
        // ever reached through a raw `*mut BlendKeyframe` — the `shape` member
        // is never read (C-parity: C reads it just as little).
        // `None` stands for the zero key: its weight reads 0 and its writes are dropped.
        let zero_key: Option<&View<BlendKeyframe>> = None;
        let target_weight = |key: Option<&View<BlendKeyframe>>| {
            key.map_or(0.0, View::<BlendKeyframe>::target_weight)
        };
        let mut prev: Option<&View<BlendKeyframe>> = zero_key;
        let mut next: Option<&View<BlendKeyframe>> = zero_key;
        if weight > 0.0 {
            if last_negative >= 0 {
                prev = Some(keys.at((last_negative) as usize));
            }
            let mut i: isize = last_negative + 1;
            while i < num_keys {
                prev = next;
                next = Some(keys.at(i as usize));
                if target_weight(next) > weight {
                    break;
                }
                i += 1;
            }
        } else {
            if last_negative + 1 < num_keys {
                prev = Some(keys.at((last_negative + 1) as usize));
            }
            let mut i: isize = last_negative;
            while i >= 0 {
                prev = next;
                next = Some(keys.at(i as usize));
                if target_weight(next) < weight {
                    break;
                }
                i -= 1;
            }
        }

        // Linearly interpolate between the endpoints with the weight
        let delta: Real = target_weight(next) - target_weight(prev);
        if delta != 0.0 {
            let t: Real = (weight - target_weight(prev)) / delta;
            if let Some(prev) = prev {
                prev.set_effective_weight(1.0 - t);
            }
            if let Some(next) = next {
                next.set_effective_weight(t);
            }
        }
    }
}

// ufbx.c:23427-23432 `ufbxi_update_material`
#[inline(never)]
pub(crate) fn update_material(scene_view: &SceneView, material_view: &MaterialView) {
    if material_view.props_view().num_animated() > 0 {
        fetch_maps(scene_view, material_view);
    }
}

// ufbx.c:23434-23452 `ufbxi_update_texture`
#[inline(never)]
pub(crate) fn update_texture(texture_view: &TextureView) {
    texture_view.set_uv_transform(get_texture_transform(texture_view.props_view()));
    if !is_transform_identity(texture_view.uv_transform_view()) {
        texture_view.set_has_uv_transform(true);
        texture_view.set_texture_to_uv(transform_to_matrix(texture_view.uv_transform_view()));
        texture_view.set_uv_to_texture(matrix_invert(View::<Matrix, Const>::from_ref(
            &texture_view.texture_to_uv(),
        )));
    } else {
        texture_view.set_has_uv_transform(false);
        texture_view.set_texture_to_uv(IDENTITY_MATRIX);
        texture_view.set_uv_to_texture(IDENTITY_MATRIX);
    }
    // C: `(ufbx_wrap_mode)ufbxi_find_enum(...)` — clamped to `[0, LAST]`.
    texture_view.set_wrap_u(enum_from_raw::<WrapMode>(find_enum(
        texture_view.props_view(),
        &sp::WrapModeU,
        0,
        WrapMode::Clamp as i64,
    )));
    texture_view.set_wrap_v(enum_from_raw::<WrapMode>(find_enum(
        texture_view.props_view(),
        &sp::WrapModeV,
        0,
        WrapMode::Clamp as i64,
    )));

    // C: `if (texture->shader)` — pointer truthiness.
    if let Some(shader) = texture_view.shader_view() {
        update_shader_texture(texture_view, shader);
    }
}

// ufbx.c:23454-23471 `ufbxi_update_anim_stack`
#[inline(never)]
pub(crate) fn update_anim_stack<'a>(scene: &'a SceneView, stack_view: &'a AnimStackView) {
    let mut begin: Option<&PropView> = find_prop(stack_view.props_view(), &sp::LocalStart);
    let mut end: Option<&PropView> = find_prop(stack_view.props_view(), &sp::LocalStop);
    if begin.is_none() || end.is_none() {
        begin = find_prop(stack_view.props_view(), &sp::ReferenceStart);
        end = find_prop(stack_view.props_view(), &sp::ReferenceStop);
    }

    if let (Some(begin), Some(end)) = (begin, end) {
        stack_view
            .set_time_begin(begin.value_int() as f64 / scene.metadata_view().ktime_second() as f64);
        stack_view
            .set_time_end(end.value_int() as f64 / scene.metadata_view().ktime_second() as f64);
    }

    let anim: &View<Anim> = stack_view.anim_view();
    anim.set_time_begin(stack_view.time_begin());
    anim.set_time_end(stack_view.time_end());
}

// ufbx.c:23473-23478 `ufbxi_update_display_layer`
#[inline(never)]
pub(crate) fn update_display_layer(layer_view: &DisplayLayerView) {
    layer_view.set_visible(find_int(layer_view.props_view(), &sp::Show, 1) != 0);
    layer_view.set_frozen(find_int(layer_view.props_view(), &sp::Freeze, 1) != 0);
    // C-parity: `0.8f` is a `float` literal widened to `ufbx_real` (double) —
    // NOT the decimal value 0.8 (PORTING.md "Floats").
    layer_view.set_ui_color(find_vec3(
        layer_view.props_view(),
        &sp::Color,
        0.8f32 as Real,
        0.8f32 as Real,
        0.8f32 as Real,
    ));
}

// Rust-port infrastructure (not a ufbx.c section): the three `bool[3]` axis
// flags `ufbxi_find_bool3` fills, projected in place so the `bool *dst`
// out-parameter travels as a view over constraint (scene-arena) memory.
impl View<Constraint> {
    #[inline(always)]
    pub(crate) fn constrain_translation_view(&self) -> &View<[bool; 3]> {
        view_project!(self, constrain_translation)
    }

    #[inline(always)]
    pub(crate) fn constrain_rotation_view(&self) -> &View<[bool; 3]> {
        view_project!(self, constrain_rotation)
    }

    #[inline(always)]
    pub(crate) fn constrain_scale_view(&self) -> &View<[bool; 3]> {
        view_project!(self, constrain_scale)
    }
}

// ufbx.c:23480-23497 `ufbxi_find_bool3`
#[inline(never)]
pub(crate) fn find_bool3(
    dst: &View<[bool; 3]>,
    props: &PropsView,
    name: &[u8],
    default_value: bool,
) {
    // C: `size_t name_len = strlen(name);` — the name-slice convention carries
    // the length the C recomputes from the NUL terminator.
    let name_len: usize = name.len();
    // C: `char local[64];` — an uninitialized local; only `local[0..name_len]`
    // is ever read back (`local_len == name_len + 1` bytes are written first).
    let mut local: [u8; 64] = [0; 64];
    // C: `ufbx_assert(name_len < sizeof(local) - 2);`
    ufbx_assert!(name_len < size_of::<[u8; 64]>() - 2);
    local[..name_len].copy_from_slice(&name[..name_len]);

    let local_len: usize = name_len + 1;
    // The assert above established `name_len < 62`, so `local_len` and
    // `name_len` both index inside the 64-slot run.
    local[local_len] = b'\0';

    let def: i64 = if default_value { 1 } else { 0 };
    local[name_len] = b'X';
    dst.elems()
        .write_at(0, api_find_int_len(props, &local[..local_len], def) != 0);
    local[name_len] = b'Y';
    dst.elems()
        .write_at(1, api_find_int_len(props, &local[..local_len], def) != 0);
    local[name_len] = b'Z';
    dst.elems()
        .write_at(2, api_find_int_len(props, &local[..local_len], def) != 0);
}

// ufbx.c:23499-23571 `ufbxi_update_constraint`
#[inline(never)]
pub(crate) fn update_constraint(constraint_view: &ConstraintView) {
    // C: `ufbx_props *props = &constraint->props;` — kept live across writes
    // through the constraint view, so this must be a projection and never a
    // `&mut` (which would retag and be invalidated by those writes). Correlated
    // to the element view (<= uc) via `props_view`.
    let props: &PropsView = constraint_view.props_view();
    let constraint_type: ConstraintType = constraint_view.type_();

    constraint_view.set_transform_offset(get_constraint_transform(props));

    // C: `ufbxi_find_real` — the internal 4-byte-key lookup, NOT `ufbx_find_real`.
    constraint_view.set_weight(find_real(props, &sp::Weight, 100.0 as Real) / (100.0 as Real));

    // C: `ufbxi_for_list(ufbx_constraint_target, target, constraint->targets)`
    for target in Run::from_list(constraint_view.targets_view()).iter() {
        let node: &NodeView = target.node().view();

        let mut weight_scale: Real = 100.0 as Real;
        if constraint_type == ConstraintType::SingleChainIk {
            // IK weights seem to be not scaled 100x?
            weight_scale = 1.0 as Real;
        }

        let mut prop: Option<&PropView>; // ufbxi_uninit
                                         // C: `ufbx_string parts[2];` (ufbxi_uninit) — both entries are
                                         // written before every lookup.
        let mut parts: [&[u8]; 2] = [node.element().name_view().bytes(), b".Weight"];
        prop = find_prop_concat(props, ConcatParts::borrowed(&parts));
        // C: `prop->value_real` — the `ufbx_prop` value union's first real.
        target.set_weight(prop.map_or(weight_scale, |p| p.value_vec4().x) / weight_scale);

        if constraint_type == ConstraintType::Parent {
            parts[1] = b".Offset T";
            prop = find_prop_concat(props, ConcatParts::borrowed(&parts));
            let t: Vec3 = prop.map_or(ZERO_VEC3, PropView::value_vec3);
            parts[1] = b".Offset R";
            prop = find_prop_concat(props, ConcatParts::borrowed(&parts));
            let r: Vec3 = prop.map_or(ZERO_VEC3, PropView::value_vec3);
            parts[1] = b".Offset S";
            prop = find_prop_concat(props, ConcatParts::borrowed(&parts));
            let s: Vec3 = prop.map_or(ONE_VEC3, PropView::value_vec3);

            target.set_transform(Transform {
                translation: t,
                rotation: euler_to_quat(r, RotationOrder::Xyz),
                scale: s,
            });
        }
    }

    constraint_view.set_active(api_find_int_len(props, b"Active", 1) != 0);
    if constraint_type == ConstraintType::Aim {
        find_bool3(
            constraint_view.constrain_rotation_view(),
            props,
            b"Affect",
            true,
        );

        let default_aim: Vec3 = Vec3 {
            x: 1.0,
            y: 0.0,
            z: 0.0,
        };
        let default_up: Vec3 = Vec3 {
            x: 0.0,
            y: 1.0,
            z: 0.0,
        };

        let up_type: i64 = api_find_int_len(props, b"WorldUpType", 0);
        if up_type >= 0 && up_type < ConstraintAimUpType::None as i64 {
            // C: `(ufbx_constraint_aim_up_type)up_type` — the range check above
            // admits only valid enum values.
            constraint_view.set_aim_up_type(enum_from_raw::<ConstraintAimUpType>(up_type));
        }
        constraint_view.set_aim_vector(api_find_vec3_len(props, b"AimVector", default_aim));
        constraint_view.set_aim_up_vector(api_find_vec3_len(props, b"UpVector", default_up));
    } else if constraint_type == ConstraintType::Parent {
        find_bool3(
            constraint_view.constrain_translation_view(),
            props,
            b"AffectTranslation",
            true,
        );
        find_bool3(
            constraint_view.constrain_rotation_view(),
            props,
            b"AffectRotation",
            true,
        );
        find_bool3(
            constraint_view.constrain_scale_view(),
            props,
            b"AffectScale",
            false,
        );
    } else if constraint_type == ConstraintType::Position {
        find_bool3(
            constraint_view.constrain_translation_view(),
            props,
            b"Affect",
            true,
        );
    } else if constraint_type == ConstraintType::Rotation {
        find_bool3(
            constraint_view.constrain_rotation_view(),
            props,
            b"Affect",
            true,
        );
    } else if constraint_type == ConstraintType::Scale {
        find_bool3(
            constraint_view.constrain_scale_view(),
            props,
            b"Affect",
            true,
        );
    } else if constraint_type == ConstraintType::SingleChainIk {
        // C writes the three `constrain_rotation` components one by one;
        // publishing the whole array stores the same bytes.
        constraint_view.set_constrain_rotation([true, true, true]);
        constraint_view.set_ik_pole_vector(api_find_vec3_len(props, b"PoleVectorType", ZERO_VEC3));
    }
}

// ufbx.c:23573-23578 `ufbxi_update_anim`
#[inline(never)]
pub(crate) fn update_anim(scene_view: &SceneView) {
    let anim_stacks = scene_view.anim_stacks_view();
    if anim_stacks.count() > 0 {
        // C: `scene->anim = scene->anim_stacks.data[0]->anim;`
        let stack: &AnimStackView = anim_stacks.at(0);
        scene_view.set_anim(stack.anim());
    }
}

// Rust-port infrastructure (not a ufbx.c section): the world matrices
// `ufbxi_mirror_matrix` flips in place, projected so the `ufbx_matrix *`
// parameter travels as a view over scene-arena memory.
impl View<SkinCluster> {
    #[inline(always)]
    pub(crate) fn bind_to_world_view(&self) -> &View<Matrix> {
        view_project!(self, bind_to_world)
    }

    #[inline(always)]
    pub(crate) fn mesh_node_to_bone_view(&self) -> &View<Matrix> {
        view_project!(self, mesh_node_to_bone)
    }

    #[inline(always)]
    pub(crate) fn geometry_to_bone_view(&self) -> &View<Matrix> {
        view_project!(self, geometry_to_bone)
    }

    #[inline(always)]
    pub(crate) fn geometry_to_world_view(&self) -> &View<Matrix> {
        view_project!(self, geometry_to_world)
    }
}

impl View<BonePose> {
    #[inline(always)]
    pub(crate) fn bone_to_world_view(&self) -> &View<Matrix> {
        view_project!(self, bone_to_world)
    }
}

// Rust-port infrastructure (not a ufbx.c section): the transforms
// `ufbxi_is_transform_identity` tests, projected so the `ufbx_transform *`
// parameter travels as a view over scene-arena memory.
impl<M: Mode> View<Node, M> {
    #[inline(always)]
    pub(crate) fn local_transform_view(&self) -> &View<Transform, M> {
        view_project!(self, local_transform)
    }

    #[inline(always)]
    pub(crate) fn geometry_transform_view(&self) -> &View<Transform, M> {
        view_project!(self, geometry_transform)
    }

    #[inline(always)]
    pub(crate) fn node_to_world_view(&self) -> &View<Matrix, M> {
        view_project!(self, node_to_world)
    }

    #[inline(always)]
    pub(crate) fn node_to_parent_view(&self) -> &View<Matrix, M> {
        view_project!(self, node_to_parent)
    }

    #[inline(always)]
    pub(crate) fn unscaled_node_to_world_view(&self) -> &View<Matrix, M> {
        view_project!(self, unscaled_node_to_world)
    }

    #[inline(always)]
    pub(crate) fn geometry_to_node_view(&self) -> &View<Matrix, M> {
        view_project!(self, geometry_to_node)
    }
}

impl<M: Mode> View<Texture, M> {
    #[inline(always)]
    pub(crate) fn uv_transform_view(&self) -> &View<Transform, M> {
        view_project!(self, uv_transform)
    }
}

// ufbx.c:23580-23588 `ufbxi_mirror_matrix_dst`
// C indexes the `ufbx_matrix` value union's `ufbx_vec3 cols[4]` view and then
// each column's `ufbx_real v[3]`; the generated struct keeps only the named
// `m00`..`m23` scalars, which are laid out as exactly four consecutive
// `ufbx_vec3` columns (same device as `ufbxi_add_weighted_mat`).
#[inline(always)]
pub(crate) fn mirror_matrix_dst(m: &View<Matrix>, axis: MirrorAxis) {
    // C: `if (axis == 0) return;`
    if axis as u32 == 0 {
        return;
    }
    let ax: i32 = axis as i32 - 1;
    // The four `ufbx_vec3` columns are twelve consecutive `ufbx_real`s, so
    // `m->cols[col].v[ax]` is flat slot `col * 3 + ax` of the run below.
    let reals: Run<'_, Real, Mut> = m.reals();
    // The early return above established `axis != None`, so `ax = axis - 1` is
    // in `0..3` and every `col * 3 + ax` is inside the twelve-slot run.
    let negate = |col: usize| {
        let slot: &View<Real> = reals.at(col * 3 + ax as usize);
        slot.write_value(-slot.copied());
    };
    negate(0);
    negate(1);
    negate(2);
    negate(3);
}

// ufbx.c:23590-23597 `ufbxi_mirror_matrix_src`
// Same `cols[4]` overlay as `ufbxi_mirror_matrix_dst`, but here C names the
// column's `x`/`y`/`z` members directly.
#[inline(always)]
pub(crate) fn mirror_matrix_src(m: &View<Matrix>, axis: MirrorAxis) {
    // C: `if (axis == 0) return;`
    if axis as u32 == 0 {
        return;
    }
    let ax: i32 = axis as i32 - 1;
    let col: &View<Vec3> = m.col(ax as usize);
    col.set_x(-col.x());
    col.set_y(-col.y());
    col.set_z(-col.z());
}

// ufbx.c:23599-23604 `ufbxi_mirror_matrix`
#[inline(never)]
pub(crate) fn mirror_matrix(m: &View<Matrix>, axis: MirrorAxis) {
    // C: `if (axis == 0) return;`
    if axis as u32 == 0 {
        return;
    }
    mirror_matrix_src(m, axis);
    mirror_matrix_dst(m, axis);
}

// ufbx.c:23606-23702 `ufbxi_update_initial_clusters`
#[inline(never)]
pub(crate) fn update_initial_clusters(scene_view: &SceneView) {
    // C: `ufbxi_for_ptr_list(ufbx_skin_cluster, p_cluster, scene->skin_clusters)`
    let skin_clusters: &RefListView<SkinCluster> = scene_view.skin_clusters_view();
    for i in 0..skin_clusters.count() {
        // C: `ufbx_skin_cluster *cluster = *p_cluster;`
        let cluster: &View<SkinCluster> = skin_clusters.at(i);
        cluster.set_geometry_to_bone(cluster.mesh_node_to_bone());
    }

    let metadata: &SceneMetadataView = scene_view.metadata_view();
    let mirror_axis: MirrorAxis = metadata.mirror_axis();
    let geometry_scale: Real = metadata.geometry_scale();

    // Space conversion for bind matrices
    {
        // C: `ufbx_matrix world_to_units;` — written by both arms of the
        // `if` below (upstream carries no `// ufbxi_uninit` marker).
        let world_to_units: Matrix;
        let mut translation_scale: Real = 1.0 as Real;

        if metadata.space_conversion() == SpaceConversion::TransformRoot
            && metadata.mirror_axis() == MirrorAxis::None
        {
            // C: `world_to_units = scene->root_node->node_to_parent;`
            let root_node: &View<Node> = scene_view.root_node().view();
            world_to_units = root_node.node_to_parent();
        } else {
            // C: `ufbx_transform root_transform;` — every member is written
            // below before the first read.
            let mut root_transform: Transform = crate::native::zeroed::zeroed();
            root_transform.translation = ZERO_VEC3;
            root_transform.rotation = metadata.root_rotation();
            root_transform.scale.x = metadata.root_scale();
            root_transform.scale.y = metadata.root_scale();
            root_transform.scale.z = metadata.root_scale();
            world_to_units =
                transform_to_matrix(View::<Transform, Const>::from_ref(&root_transform));
            translation_scale = metadata.geometry_scale();
        }

        // C: `ufbxi_for_ptr_list(ufbx_skin_cluster, p_cluster, scene->skin_clusters)`
        for i in 0..skin_clusters.count() {
            // C: `ufbx_skin_cluster *cluster = *p_cluster;`
            let cluster: &View<SkinCluster> = skin_clusters.at(i);
            let bind_to_world = matrix_mul(
                View::<Matrix, Const>::from_ref(&world_to_units),
                cluster.bind_to_world_view(),
            );
            cluster.set_bind_to_world(bind_to_world);
            // C: `cluster->bind_to_world.cols[3].x` — the `cols[4]` overlay.
            cluster
                .bind_to_world_view()
                .col(3)
                .scale_by(translation_scale);
            mirror_matrix(cluster.bind_to_world_view(), mirror_axis);
        }

        // C: `ufbxi_for_ptr_list(ufbx_pose, p_pose, scene->poses)`
        let poses: &RefListView<Pose> = scene_view.poses_view();
        for pose_index in 0..poses.count() {
            // C: `ufbxi_for_list(ufbx_bone_pose, pose, (*p_pose)->bone_poses)`
            let bone_poses: &View<List<BonePose>> = poses.at(pose_index).bone_poses_view();
            for bone_index in 0..bone_poses.count() {
                let pose: &View<BonePose> = bone_poses.at(bone_index);
                let bone_to_world = matrix_mul(
                    View::<Matrix, Const>::from_ref(&world_to_units),
                    pose.bone_to_world_view(),
                );
                pose.set_bone_to_world(bone_to_world);
                // C: `pose->bone_to_world.cols[3].x` — the `cols[4]` overlay.
                pose.bone_to_world_view().col(3).scale_by(translation_scale);
                mirror_matrix(pose.bone_to_world_view(), mirror_axis);
            }
        }
    }

    // Patch initial `mesh_node_to_bone`
    // C: `ufbxi_for_ptr_list(ufbx_skin_cluster, p_cluster, scene->skin_clusters)`
    for i in 0..skin_clusters.count() {
        // C: `ufbx_skin_cluster *cluster = *p_cluster;`
        let cluster: &View<SkinCluster> = skin_clusters.at(i);

        let skin: Option<Ref<SkinDeformer>> = fetch_src_element(
            cluster.element(),
            ConnectionPropKey::from_option(None),
            ElementType::SkinDeformer,
        )
        .and_then(Ref::downcast);
        let Some(skin) = skin else {
            continue;
        };
        let skin_view: &View<SkinDeformer> = skin.view();

        let mut node: Option<&View<Node>> = fetch_src_element(
            skin_view.element(),
            ConnectionPropKey::from_option(None),
            ElementType::Node,
        )
        .and_then(Ref::downcast::<Node>)
        .map(Ref::view);
        if node.is_none() {
            let mesh: Option<Ref<Mesh>> = fetch_src_element(
                skin_view.element(),
                ConnectionPropKey::from_option(None),
                ElementType::Mesh,
            )
            .and_then(Ref::downcast);
            // C: `mesh->instances` — the `ufbx_mesh` element-header union view
            // (ufbx.h), which the generated struct keeps as `element.instances`.
            if let Some(mesh) = mesh {
                let mesh_view: &View<Mesh> = mesh.view();
                let instances: &View<RefList<Node>> = mesh_view.element().instances_view();
                if instances.count() > 0 {
                    // C: `node = mesh->instances.data[0];`
                    node = Some(instances.at(0));
                }
            }
        }

        // Normalize to the non-helper node
        // C: `if (!node) continue;`
        let Some(mut node_view) = node else {
            continue;
        };
        if node_view.is_geometry_transform_helper() {
            // C: `node = node->parent;`
            // A geometry transform helper is always created as a child of
            // the node it serves, so its parent link is set.
            node_view = node_view
                .parent_view()
                .expect("geometry transform helper parent");
        }

        if matrix_all_zero(cluster.mesh_node_to_bone_view()) {
            // If `mesh_node_to_bone` is not explicitly specified compute it from bind pose.
            let world_to_bind: Matrix = matrix_invert(cluster.bind_to_world_view());
            let node_to_world = node_view.node_to_world_view();
            let mesh_node_to_bone = matrix_mul(
                View::<Matrix, Const>::from_ref(&world_to_bind),
                node_to_world,
            );
            cluster.set_mesh_node_to_bone(mesh_node_to_bone);
        } else {
            // If `mesh_node_to_bone` is explicit, we may need to modify it for space conversion.
            mirror_matrix(cluster.mesh_node_to_bone_view(), mirror_axis);
            if geometry_scale != 1.0 {
                // C: `cluster->mesh_node_to_bone.cols[3].x` — the `cols[4]` overlay.
                cluster
                    .mesh_node_to_bone_view()
                    .col(3)
                    .scale_by(geometry_scale);
            }
        }

        // HACK: Account for geometry transforms by looking at the transform of the
        // helper node if one is present. I don't think this is exactly how the skinning
        // matrices are formed.
        // TODO: Add a test with moving the skinned mesh root around.
        // C: `if (node->geometry_transform_helper)` — pointer truthiness.
        // C: `ufbx_node *geo_node = node->geometry_transform_helper;`
        if let Some(geo_node) = node_view.geometry_transform_helper_view() {
            let node_to_parent = geo_node.node_to_parent_view();
            let geometry_to_bone = matrix_mul(cluster.mesh_node_to_bone_view(), node_to_parent);
            cluster.set_geometry_to_bone(geometry_to_bone);
        } else if node_view.has_geometry_transform() {
            let geometry_to_node = node_view.geometry_to_node_view();
            let geometry_to_bone = matrix_mul(cluster.mesh_node_to_bone_view(), geometry_to_node);
            cluster.set_geometry_to_bone(geometry_to_bone);
        } else {
            cluster.set_geometry_to_bone(cluster.mesh_node_to_bone());
        }
    }
}

// ufbx.c:23704-23715 `ufbxi_find_axis`
#[inline(never)]
pub(crate) fn find_axis(props: &PropsView, axis_name: &[u8], sign_name: &[u8]) -> CoordinateAxis {
    let axis: i64 = find_int(props, axis_name, 3);
    let sign: i64 = find_int(props, sign_name, 2);

    match axis {
        0 => {
            if sign > 0 {
                CoordinateAxis::PositiveX
            } else {
                CoordinateAxis::NegativeX
            }
        }
        1 => {
            if sign > 0 {
                CoordinateAxis::PositiveY
            } else {
                CoordinateAxis::NegativeY
            }
        }
        2 => {
            if sign > 0 {
                CoordinateAxis::PositiveZ
            } else {
                CoordinateAxis::NegativeZ
            }
        }
        _ => CoordinateAxis::Unknown,
    }
}

// ufbx.c:23717-23736 `ufbxi_time_mode_fps`
// C initializes an `ufbx_real[]` from `float` constants, so each entry is
// `(double)(float)literal` when `ufbx_real` is `double` — the non-exact
// entries (29.97, 23.976, 59.94) are NOT their `double` nearest values.
static TIME_MODE_FPS: [Real; 18] = [
    30.0f32 as Real,   // UFBX_TIME_MODE_DEFAULT
    120.0f32 as Real,  // UFBX_TIME_MODE_120_FPS
    100.0f32 as Real,  // UFBX_TIME_MODE_100_FPS
    60.0f32 as Real,   // UFBX_TIME_MODE_60_FPS
    50.0f32 as Real,   // UFBX_TIME_MODE_50_FPS
    48.0f32 as Real,   // UFBX_TIME_MODE_48_FPS
    30.0f32 as Real,   // UFBX_TIME_MODE_30_FPS
    30.0f32 as Real,   // UFBX_TIME_MODE_30_FPS_DROP
    29.97f32 as Real,  // UFBX_TIME_MODE_NTSC_DROP_FRAME
    29.97f32 as Real,  // UFBX_TIME_MODE_NTSC_FULL_FRAME
    25.0f32 as Real,   // UFBX_TIME_MODE_PAL
    24.0f32 as Real,   // UFBX_TIME_MODE_24_FPS
    1000.0f32 as Real, // UFBX_TIME_MODE_1000_FPS
    23.976f32 as Real, // UFBX_TIME_MODE_FILM_FULL_FRAME
    24.0f32 as Real,   // UFBX_TIME_MODE_CUSTOM
    96.0f32 as Real,   // UFBX_TIME_MODE_96_FPS
    72.0f32 as Real,   // UFBX_TIME_MODE_72_FPS
    59.94f32 as Real,  // UFBX_TIME_MODE_59_94_FPS
];

// ufbx.c:23738-23757 `ufbxi_axis_matrix`
// Returns whether a non-identity matrix was needed
#[inline(never)]
pub(crate) fn axis_matrix(mat: &View<Matrix>, src: CoordinateAxes, dst: CoordinateAxes) -> bool {
    ufbx_assert!(coordinate_axes_valid(src));
    ufbx_assert!(coordinate_axes_valid(dst));
    let src_x: u32 = src.right as u32;
    let dst_x: u32 = dst.right as u32;
    let src_y: u32 = src.up as u32;
    let dst_y: u32 = dst.up as u32;
    let src_z: u32 = src.front as u32;
    let dst_z: u32 = dst.front as u32;

    if src_x == dst_x && src_y == dst_y && src_z == dst_z {
        return false;
    }

    // Remap axes (axis enum divided by 2) potentially flipping if the signs (enum parity) doesn't match
    mat.set_zero();
    // C: `mat->cols[i].v[j]` — the `cols[4]` / `v[3]` union overlay, flattened
    // to the matrix's twelve consecutive `ufbx_real`s, where `cols[i].v[j]` is
    // slot `i * 3 + j`.
    let reals: Run<'_, Real, Mut> = mat.reals();
    // `src`/`dst` carry real axes (asserted above), so each `>> 1` is in `0..3`
    // and every `(src >> 1) * 3 + (dst >> 1)` is inside the twelve-slot run.
    reals.write_at(
        (src_x >> 1) as usize * 3 + (dst_x >> 1) as usize,
        if ((src_x ^ dst_x) & 1) == 0 {
            1.0 as Real
        } else {
            -1.0 as Real
        },
    );
    reals.write_at(
        (src_y >> 1) as usize * 3 + (dst_y >> 1) as usize,
        if ((src_y ^ dst_y) & 1) == 0 {
            1.0 as Real
        } else {
            -1.0 as Real
        },
    );
    reals.write_at(
        (src_z >> 1) as usize * 3 + (dst_z >> 1) as usize,
        if ((src_z ^ dst_z) & 1) == 0 {
            1.0 as Real
        } else {
            -1.0 as Real
        },
    );

    true
}

// ufbx.c:23759-23887 `ufbxi_update_adjust_transforms`
#[inline(never)]
pub(crate) fn update_adjust_transforms<'a>(uc: &'a Context, scene: &'a SceneView) {
    let mut root_transform: Transform = IDENTITY_TRANSFORM;
    let axis_matrix_view: &View<Matrix> = uc.axis_matrix_view();
    if !matrix_all_zero(axis_matrix_view) {
        root_transform = matrix_to_transform(axis_matrix_view);
    }
    root_transform.scale.x *= uc.unit_scale();
    root_transform.scale.y *= uc.unit_scale();
    root_transform.scale.z *= uc.unit_scale();

    let conversion: SpaceConversion = uc.opts_view().space_conversion();

    let mut light_post_rotation: Quat = IDENTITY_QUAT;
    let mut camera_post_rotation: Quat = IDENTITY_QUAT;
    let mut light_direction: Vec3 = Vec3 {
        x: 0.0,
        y: -1.0,
        z: 0.0,
    };
    let mut has_light_transform: bool = false;
    let mut has_camera_transform: bool = false;

    if coordinate_axes_valid(uc.opts_view().target_light_axes()) {
        let mut mat: Matrix = zeroed(); // ufbxi_uninit
        let light_axes: CoordinateAxes = CoordinateAxes {
            right: CoordinateAxis::PositiveX,
            up: CoordinateAxis::NegativeZ,
            front: CoordinateAxis::PositiveY,
        };

        let mat_view = View::<Matrix>::from_mut(&mut mat);
        if axis_matrix(mat_view, uc.opts_view().target_light_axes(), light_axes) {
            light_post_rotation = matrix_to_transform(mat_view).rotation;

            let inv: Matrix = matrix_invert(mat_view);
            light_direction =
                transform_direction(View::<Matrix, Const>::from_ref(&inv), light_direction);
            has_light_transform = true;
        }
    }

    if coordinate_axes_valid(uc.opts_view().target_camera_axes()) {
        let mut mat: Matrix = zeroed(); // ufbxi_uninit
        let camera_axes: CoordinateAxes = CoordinateAxes {
            right: CoordinateAxis::PositiveZ,
            up: CoordinateAxis::PositiveY,
            front: CoordinateAxis::NegativeX,
        };

        let mat_view = View::<Matrix>::from_mut(&mut mat);
        if axis_matrix(mat_view, uc.opts_view().target_camera_axes(), camera_axes) {
            camera_post_rotation = matrix_to_transform(mat_view).rotation;
            has_camera_transform = true;
        }
    }

    let lights = scene.lights_view();
    // C: `ufbxi_for_ptr_list(ufbx_light, p_light, scene->lights)`
    for light in lights.iter() {
        light.set_local_direction(Vec3 {
            x: 0.0,
            y: -1.0,
            z: 0.0,
        });
    }

    let metadata: &SceneMetadataView = scene.metadata_view();
    metadata.set_space_conversion(conversion);
    metadata.set_geometry_transform_handling(uc.opts_view().geometry_transform_handling());
    metadata.set_inherit_mode_handling(uc.opts_view().inherit_mode_handling());
    metadata.set_pivot_handling(uc.opts_view().pivot_handling());
    metadata.set_handedness_conversion_axis(uc.opts_view().handedness_conversion_axis());

    let root_scale: Real = min3(root_transform.scale);
    if conversion == SpaceConversion::ModifyGeometry {
        metadata.set_geometry_scale(root_scale);
        metadata.set_root_scale(1.0 as Real);
    } else {
        metadata.set_geometry_scale(1.0 as Real);
        metadata.set_root_scale(root_scale);
    }
    metadata.set_root_rotation(root_transform.rotation);

    let nodes = scene.nodes_view();
    // C: `ufbxi_for_ptr_list(ufbx_node, p_node, scene->nodes)`
    for node in nodes.iter() {
        node.set_adjust_post_rotation(IDENTITY_QUAT);
        node.set_adjust_pre_rotation(IDENTITY_QUAT);
        node.set_adjust_pre_scale(1.0 as Real);
        node.set_adjust_post_scale(1.0 as Real);
        node.set_adjust_translation_scale(1.0 as Real);

        if conversion == SpaceConversion::AdjustTransforms {
            if node.node_depth() <= 1 && !node.is_root() {
                node.set_adjust_pre_rotation(root_transform.rotation);
                node.set_adjust_pre_scale(root_scale);
                node.set_has_adjust_transform(true);
                node.set_has_root_adjust_transform(true);
            }
        } else if conversion == SpaceConversion::ModifyGeometry {
            if !node.is_root() {
                if node.node_depth() <= 1 {
                    node.set_adjust_pre_rotation(root_transform.rotation);
                }
                node.set_adjust_translation_scale(root_scale);
                node.set_has_adjust_transform(true);
            }
        }

        // C: `if (node->parent)` — pointer truthiness.
        if let Some(parent) = node.parent() {
            // We are not inheriting local scale, so propagate root scale manually and
            // apply scale compensation if necessary.
            // Anchor the traversed parent node to `'a` (= uc) via an explicit
            // annotation: `parent` lives in the same uc arena, so its props
            // table is provably `<= uc` with no free-lifetime bridge.
            let parent_view: &'a NodeView = parent.view();
            if parent_view.has_root_adjust_transform()
                && node.inherit_mode() == InheritMode::IgnoreParentScale
            {
                node.set_adjust_post_scale(node.adjust_post_scale() * root_scale);
                node.set_has_adjust_transform(true);
                node.set_has_root_adjust_transform(true);
            }
            if parent_view.is_scale_compensate_parent()
                && node.original_inherit_mode() == InheritMode::IgnoreParentScale
            {
                let scale: Vec3 =
                    find_vec3(parent_view.props_view(), &sp::Lcl_Scaling, 1.0, 1.0, 1.0);
                let mut size: Real = scale.x;
                // C: `ufbx_fabs(scale.y - 1.0f) < ufbx_fabs(size - 1.0f)` — real
                // subtractions, promoted to double at the `fabs` calls, compared
                // in double.
                if math::fabs(as_f64!(scale.y - 1.0)) < math::fabs((size - 1.0) as f64) {
                    size = scale.y;
                }
                if math::fabs(as_f64!(scale.z - 1.0)) < math::fabs((size - 1.0) as f64) {
                    size = scale.z;
                }
                node.set_adjust_post_scale(node.adjust_post_scale() * 1.0 / size);
                node.set_has_adjust_transform(true);
            }
        }

        if node.all_attribs().count == 1 {
            // C: `if (has_light_transform && node->light)` — pointer truthiness.
            if has_light_transform {
                if let Some(light) = node.light() {
                    node.set_adjust_post_rotation(light_post_rotation);
                    light.view::<Mut>().set_local_direction(light_direction);
                    node.set_has_adjust_transform(true);
                }
            }
            if has_camera_transform {
                if let Some(camera) = node.camera() {
                    node.set_adjust_post_rotation(camera_post_rotation);
                    camera
                        .view::<Mut>()
                        .set_projection_axes(uc.opts_view().target_camera_axes());
                    node.set_has_adjust_transform(true);
                }
            }
        }
    }
}

// ufbx.c:23889-23950 `ufbxi_update_scene`
#[inline(never)]
pub(crate) unsafe fn update_scene<'a>(
    scene_view: &'a SceneView,
    initial: bool,
    transform_overrides: *const TransformOverride,
    num_transform_overrides: usize,
) {
    // The scene VIEW is the uc-anchored dispatch root: `scene_view` is
    // `<= uc` (minted by the caller from `uc.scene_view()`), and every element
    // view dispatched below is projected out of it — each per-type list as a
    // `RefListView` whose `at()` yields the element view — so the property
    // tables reached through them stay provably within the `uc` arena scope.
    // Indexing a list view over its own `count()`, bound once before the loop,
    // is C's `ufbxi_for_ptr_list` walk of the `*mut *mut T` run.

    // The raw (`transform_overrides`, `num_transform_overrides`) pair crosses
    // the public evaluate ABI; make the slice exactly once at this boundary.
    // SAFETY: the fn contract is that `transform_overrides` addresses
    // `num_transform_overrides` readable, initialized `ufbx_transform_override`s
    // (sorted by `node_id`) live for this call; a zero count takes the empty
    // arm (the pointer may be null then).
    let overrides: &[TransformOverride] = if num_transform_overrides > 0 {
        unsafe { core::slice::from_raw_parts(transform_overrides, num_transform_overrides) }
    } else {
        &[]
    };

    // C: `ufbxi_for_ptr_list(ufbx_node, p_node, scene->nodes)`
    let nodes: &'a RefListView<Node> = scene_view.nodes_view();
    let num_nodes: usize = nodes.count();
    for i in 0..num_nodes {
        update_node(nodes.at(i), overrides);
    }

    // C: `ufbxi_for_ptr_list(ufbx_light, p_light, scene->lights)`
    let lights: &'a RefListView<Light> = scene_view.lights_view();
    let num_lights: usize = lights.count();
    for i in 0..num_lights {
        update_light(lights.at(i));
    }

    // C: `ufbxi_for_ptr_list(ufbx_camera, p_camera, scene->cameras)`
    let cameras: &'a RefListView<Camera> = scene_view.cameras_view();
    let num_cameras: usize = cameras.count();
    for i in 0..num_cameras {
        update_camera(scene_view, cameras.at(i));
    }

    // C: `ufbxi_for_ptr_list(ufbx_bone, p_bone, scene->bones)`
    let bones: &'a RefListView<Bone> = scene_view.bones_view();
    let num_bones: usize = bones.count();
    for i in 0..num_bones {
        update_bone(scene_view, bones.at(i));
    }

    // C: `ufbxi_for_ptr_list(ufbx_line_curve, p_line, scene->line_curves)`
    let line_curves: &'a RefListView<LineCurve> = scene_view.line_curves_view();
    let num_line_curves: usize = line_curves.count();
    for i in 0..num_line_curves {
        update_line_curve(line_curves.at(i));
    }

    if initial {
        update_initial_clusters(scene_view);

        // C: `ufbxi_for_ptr_list(ufbx_pose, p_pose, scene->poses)`
        let poses: &'a RefListView<Pose> = scene_view.poses_view();
        let num_poses: usize = poses.count();
        for i in 0..num_poses {
            update_pose(poses.at(i));
        }
    }

    // C: `ufbxi_for_ptr_list(ufbx_skin_cluster, p_cluster, scene->skin_clusters)`
    let skin_clusters: &'a RefListView<SkinCluster> = scene_view.skin_clusters_view();
    let num_skin_clusters: usize = skin_clusters.count();
    for i in 0..num_skin_clusters {
        update_skin_cluster(skin_clusters.at(i));
    }

    // C: `ufbxi_for_ptr_list(ufbx_blend_channel, p_channel, scene->blend_channels)`
    let blend_channels: &'a RefListView<BlendChannel> = scene_view.blend_channels_view();
    let num_blend_channels: usize = blend_channels.count();
    for i in 0..num_blend_channels {
        update_blend_channel(blend_channels.at(i));
    }

    // C: `ufbxi_for_ptr_list(ufbx_texture, p_texture, scene->textures)`
    let textures: &'a RefListView<Texture> = scene_view.textures_view();
    let num_textures: usize = textures.count();
    for i in 0..num_textures {
        update_texture(textures.at(i));
    }

    propagate_main_textures(scene_view);

    // C: `ufbxi_for_ptr_list(ufbx_material, p_material, scene->materials)`
    let materials: &'a RefListView<Material> = scene_view.materials_view();
    let num_materials: usize = materials.count();
    for i in 0..num_materials {
        update_material(scene_view, materials.at(i));
    }

    // C: `ufbxi_for_ptr_list(ufbx_anim_stack, p_stack, scene->anim_stacks)`
    let anim_stacks: &'a RefListView<AnimStack> = scene_view.anim_stacks_view();
    let num_anim_stacks: usize = anim_stacks.count();
    for i in 0..num_anim_stacks {
        update_anim_stack(scene_view, anim_stacks.at(i));
    }

    // C: `ufbxi_for_ptr_list(ufbx_display_layer, p_layer, scene->display_layers)`
    let display_layers: &'a RefListView<DisplayLayer> = scene_view.display_layers_view();
    let num_display_layers: usize = display_layers.count();
    for i in 0..num_display_layers {
        update_display_layer(display_layers.at(i));
    }

    // C: `ufbxi_for_ptr_list(ufbx_constraint, p_constraint, scene->constraints)`
    let constraints: &'a RefListView<Constraint> = scene_view.constraints_view();
    let num_constraints: usize = constraints.count();
    for i in 0..num_constraints {
        update_constraint(constraints.at(i));
    }

    update_anim(scene_view);
}

// ufbx.c:23952-23961 `ufbxi_update_scene_metadata`
#[inline(never)]
pub(crate) fn update_scene_metadata(metadata_view: &SceneMetadataView) {
    let props: &PropsView = metadata_view.props_view();
    metadata_view.set_original_application(Application {
        vendor: find_string_len(props, b"Original|ApplicationVendor", EMPTY_STRING.0),
        name: find_string_len(props, b"Original|ApplicationName", EMPTY_STRING.0),
        version: find_string_len(props, b"Original|ApplicationVersion", EMPTY_STRING.0),
    });
    metadata_view.set_latest_application(Application {
        vendor: find_string_len(props, b"LastSaved|ApplicationVendor", EMPTY_STRING.0),
        name: find_string_len(props, b"LastSaved|ApplicationName", EMPTY_STRING.0),
        version: find_string_len(props, b"LastSaved|ApplicationVersion", EMPTY_STRING.0),
    });
}

// ufbx.c:23963-23970 `ufbxi_pow10_targets`
// C: the first entry is a `float` constant, the rest are `double` constants
// explicitly cast to `ufbx_real` — kept verbatim (all are exactly
// representable at both widths except the negative powers, whose `double`
// values C uses directly).
pub(crate) static POW10_TARGETS: [Real; 19] = [
    0.0f32 as Real,
    1e-8 as Real,
    1e-7 as Real,
    1e-6 as Real,
    1e-5 as Real,
    1e-4 as Real,
    1e-3 as Real,
    1e-2 as Real,
    1e-1 as Real,
    1e+0 as Real,
    1e+1 as Real,
    1e+2 as Real,
    1e+3 as Real,
    1e+4 as Real,
    1e+5 as Real,
    1e+6 as Real,
    1e+7 as Real,
    1e+8 as Real,
    1e+9 as Real,
];

// ufbx.c:23972-23984 `ufbxi_round_if_near`
#[inline(never)]
pub(crate) fn round_if_near(targets: &[Real], value: Real) -> Real {
    for &target in targets {
        // C: `double target = targets[i];` — the real target promotes to
        // double, and the range test below compares `value` in double too.
        let target: f64 = as_f64!(target);
        let mut error: f64 = target * 9.5367431640625e-7;
        if error < 0.0 {
            error = -error;
        }
        if error < 7.52316384526264005e-37 {
            error = 7.52316384526264005e-37;
        }
        if as_f64!(value) >= target - error && as_f64!(value) <= target + error {
            return target as Real;
        }
    }
    value
}

// ufbx.c:23986-24014 `ufbxi_update_scene_settings`
#[inline(never)]
pub(crate) fn update_scene_settings(settings_view: &SceneSettingsView) {
    let unit_scale_factor: Real = find_real(
        settings_view.props_view(),
        &sp::UnitScaleFactor,
        1.0 as Real,
    );
    let original_unit_scale_factor: Real = find_real(
        settings_view.props_view(),
        &sp::OriginalUnitScaleFactor,
        unit_scale_factor,
    );

    // C writes `settings->axes.{up,front,right}` one component at a time, in
    // this order; publishing the whole `ufbx_coordinate_axes` after the three
    // lookups stores the same bytes.
    let mut axes: CoordinateAxes = settings_view.axes();
    axes.up = find_axis(settings_view.props_view(), &sp::UpAxis, &sp::UpAxisSign);
    axes.front = find_axis(
        settings_view.props_view(),
        &sp::FrontAxis,
        &sp::FrontAxisSign,
    );
    axes.right = find_axis(
        settings_view.props_view(),
        &sp::CoordAxis,
        &sp::CoordAxisSign,
    );
    settings_view.set_axes(axes);
    // `round_if_near` scans the static `POW10_TARGETS` with its own length.
    settings_view.set_unit_meters(round_if_near(
        &POW10_TARGETS,
        unit_scale_factor * (0.01 as Real),
    ));
    settings_view.set_original_unit_meters(round_if_near(
        &POW10_TARGETS,
        original_unit_scale_factor * (0.01 as Real),
    ));
    // C: `settings->frames_per_second` is `double` — the `ufbxi_find_real`
    // result promotes on assignment.
    settings_view.set_frames_per_second(find_real(
        settings_view.props_view(),
        &sp::CustomFrameRate,
        24.0 as Real,
    ) as f64);
    settings_view.set_ambient_color(find_vec3(
        settings_view.props_view(),
        &sp::AmbientColor,
        0.0,
        0.0,
        0.0,
    ));
    settings_view.set_original_axis_up(find_axis(
        settings_view.props_view(),
        &sp::OriginalUpAxis,
        &sp::OriginalUpAxisSign,
    ));

    let default_camera: Option<&PropView> =
        find_prop(settings_view.props_view(), &sp::DefaultCamera);
    if let Some(default_camera) = default_camera {
        settings_view.set_default_camera(default_camera.value_str());
    } else {
        settings_view.set_default_camera(EMPTY_STRING.0);
    }

    // C: `(ufbx_time_mode)ufbxi_find_enum(...)` etc — `ufbxi_find_enum` clamps
    // each result to its enum's `[0, LAST]` range (same device as
    // `ufbxi_update_camera` above).
    // SAFETY: `ufbxi_find_enum` clamps each result to the `[0, LAST]` range
    // passed for its enum, so every transmute below is of an in-range
    // discriminant.
    unsafe {
        settings_view.set_time_mode(enum_from_raw::<TimeMode>(find_enum(
            settings_view.props_view(),
            &sp::TimeMode,
            TimeMode::E24Fps as i64,
            TimeMode::E5994Fps as i64,
        )));
        settings_view.set_time_protocol(core::mem::transmute::<u32, TimeProtocol>(find_enum(
            settings_view.props_view(),
            &sp::TimeProtocol,
            TimeProtocol::Default as i64,
            TimeProtocol::Default as i64,
        )
            as u32));
        settings_view.set_snap_mode(enum_from_raw::<SnapMode>(find_enum(
            settings_view.props_view(),
            &sp::SnapOnFrameMode,
            SnapMode::None as i64,
            SnapMode::SnapAndPlay as i64,
        )));
    }

    if settings_view.time_mode() != TimeMode::Custom {
        // C: real `ufbxi_time_mode_fps[]` entry promotes to the `double` field.
        // `time_mode` indexes `TIME_MODE_FPS` within the clamped range above.
        settings_view.set_frames_per_second(as_f64!(
            TIME_MODE_FPS[settings_view.time_mode() as u32 as usize]
        ));
    }
}

// ufbx.c:24016-24027 `ufbxi_update_scene_settings_obj`
#[inline(never)]
pub(crate) fn update_scene_settings_obj(uc: &Context) {
    let settings = uc.scene_view().settings_view();
    // C: `settings->original_unit_meters = settings->unit_meters = uc->opts.obj_unit_meters;`
    settings.set_unit_meters(uc.opts_view().obj_unit_meters());
    settings.set_original_unit_meters(settings.unit_meters());
    if coordinate_axes_valid(uc.opts_view().obj_axes()) {
        settings.set_axes(uc.opts_view().obj_axes());
    } else {
        settings.set_axes(CoordinateAxes {
            right: CoordinateAxis::Unknown,
            up: CoordinateAxis::Unknown,
            front: CoordinateAxis::Unknown,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FBX_MAP_COUNT: u8 = MaterialFbxMap::VectorDisplacement as u8 + 1;
    const PBR_MAP_COUNT: u8 = MaterialPbrMap::TransmissionGlossiness as u8 + 1;
    const FEATURE_COUNT: u8 = MaterialFeature::TransmissionRoughnessAsGlossiness as u8 + 1;

    #[test]
    fn connection_prop_key_preserves_empty_pointer_identity() {
        static DISTINCT_EMPTY: [u8; 1] = [0];

        // The non-null descriptor points at immutable static storage; the null
        // descriptor has zero length and is never dereferenced.
        let distinct = String::from_static(&DISTINCT_EMPTY, 0);
        let null = String::null();

        let distinct_key =
            ConnectionPropKey::from_nullable_string(View::<String, Const>::from_ref(&distinct));
        assert!(distinct_key.bytes.is_empty());
        assert_eq!(distinct_key.data, DISTINCT_EMPTY.as_ptr());

        let null_key =
            ConnectionPropKey::from_nullable_string(View::<String, Const>::from_ref(&null));
        assert!(null_key.bytes.is_empty());
        assert_eq!(null_key.data, EMPTY_CHAR.as_ptr());
        assert_ne!(null_key.data, distinct_key.data);
    }

    #[test]
    fn element_node_walks_helpers_and_instances() {
        let path = format!(
            "{}/../../data/max_geometry_transform_instances_6100_binary.fbx",
            env!("CARGO_MANIFEST_DIR")
        );
        let data = std::fs::read(path).expect("geometry-transform fixture");
        let root = crate::load_memory(
            &data,
            crate::LoadOpts {
                geometry_transform_handling: GeometryTransformHandling::HelperNodes,
                ..Default::default()
            },
        )
        .expect("load geometry-transform fixture");

        // Stored Refs retain the scene arena's whole-allocation provenance, so
        // the cursor can keep typed Node states while following helper parents.
        let node_refs: &[Ref<Node>] = root.nodes.as_ref();
        let helper = node_refs
            .iter()
            .copied()
            .find(|node| node.view::<Mut>().is_geometry_transform_helper())
            .expect("geometry transform helper");
        let ordinary = node_refs
            .iter()
            .copied()
            .find(|node| !node.view::<Mut>().is_geometry_transform_helper())
            .expect("ordinary node");

        let helper_view: &NodeView = helper.view();
        let parent = helper_view.parent().expect("helper parent");
        let ordinary_view: &NodeView = ordinary.view();

        let mesh_refs: &[Ref<Mesh>] = root.meshes.as_ref();
        let mesh = mesh_refs
            .iter()
            .copied()
            .find(|mesh| mesh.view::<Mut>().element().instances_view().count() > 0)
            .expect("instanced mesh");
        let mesh_view: &View<Mesh> = mesh.view();
        let expected = mesh_view.element().instances_view().at(0);

        let mut mesh_walk = ElementNodeWalk::from_mesh(mesh_view);
        assert_eq!(mesh_walk.element().as_ptr(), mesh_view.element().as_ptr());
        assert!(mesh_walk.advance(true));
        assert_eq!(mesh_walk.element().as_ptr(), expected.element().as_ptr());

        let mut one_element_walk = ElementNodeWalk::from_mesh(mesh_view);
        assert_eq!(
            one_element_walk.element().as_ptr(),
            mesh_view.element().as_ptr()
        );
        assert!(!one_element_walk.advance(false));
        assert_eq!(
            one_element_walk.element().as_ptr(),
            mesh_view.element().as_ptr()
        );

        let mut helper_walk = ElementNodeWalk {
            current: Some(ElementNodeWalkState::Node(helper_view)),
        };
        assert!(helper_walk.advance(true));
        assert_eq!(
            helper_walk.element().as_ptr(),
            parent.view::<Mut>().element().as_ptr()
        );

        let mut ordinary_walk = ElementNodeWalk {
            current: Some(ElementNodeWalkState::Node(ordinary_view)),
        };
        assert!(!ordinary_walk.advance(true));
    }

    // Transcription guard for the ufbx.c:19522-20039 tables: the names carry no
    // stray NUL (`mat_string` cuts the literal's own terminator); `index` and
    // `transform` stand in for enums whose ranges C checks nowhere at runtime.
    fn check_table(table: &[ShaderMapping], index_count: u8) {
        for mapping in table {
            assert!(mapping.transform < MatTransform::Count as u8);
            assert!(mapping.index < index_count);
            check_name(mapping.prop);
        }
    }

    fn check_name(name: &[u8]) {
        assert!(!name.is_empty());
        assert!(!name.contains(&0));
    }

    #[test]
    fn shader_mapping_tables_are_consistent() {
        check_table(&BASE_FBX_MAPPING, FBX_MAP_COUNT);
        check_table(&OBJ_FBX_MAPPING, FBX_MAP_COUNT);
        for list in SHADER_PBR_MAPPINGS.iter() {
            assert!(!list.data.is_empty());
            check_table(list.data, PBR_MAP_COUNT);
            check_table(list.features, FEATURE_COUNT);
            assert!(!list.texture_prefix.contains(&0));
            assert!(!list.texture_suffix.contains(&0));
            assert!(!list.texture_enabled_prefix.contains(&0));
            assert!(!list.texture_enabled_suffix.contains(&0));
        }
    }

    // Transcription guard for the ufbx.c:20197-20201 and ufbx.c:20310-20321
    // tables: `ufbxi_fetch_maps` and `ufbxi_add_constraint_prop` index the
    // `pbr.maps[]` / `features[]` union views with these `uint8_t` fields, and
    // `strcmp` walks the constraint names, so the ranges must hold
    // and the names must be free of stray NULs.
    #[test]
    fn glossiness_and_constraint_tables_are_consistent() {
        for remap in GLOSSINESS_REMAPS.iter() {
            assert!(remap.feature < FEATURE_COUNT);
            assert!(remap.roughness_map < PBR_MAP_COUNT);
            assert!(remap.glossiness_map < PBR_MAP_COUNT);
        }
        for cprop in CONSTRAINT_PROPS.iter() {
            check_name(cprop.name);
        }
    }

    // Transcription guard for the ufbx.c:20568-20576 table:
    // `ufbxi_finalize_shader_texture` walks `shader_name` with `strcmp` and
    // hands `input_name` to `ufbx_find_shader_texture_input` (by exact
    // length, so neither may carry a stray NUL. The `0` `shader_id` entries are matched by name only, which is why the guard
    // insists the names are non-empty.
    #[test]
    fn file_shader_table_is_consistent() {
        for fs in FILE_SHADERS.iter() {
            check_name(fs.shader_name);
            check_name(fs.input_name);
        }
        // Only the first entry carries a class id (ufbx.c:20570).
        assert_eq!(FILE_SHADERS[0].shader_id, 0x7e73161fad53b12a);
        for fs in FILE_SHADERS[1..].iter() {
            assert_eq!(fs.shader_id, 0);
        }
    }

    // `ufbxi_finalize_shader_texture` carries `UFBX_SHADER_TEXTURE_TYPE_COUNT`
    // as an out-of-range `ufbx_shader_texture_type` sentinel (ufbx.c:20628) and
    // transmutes the value back once the range check at ufbx.c:20638 passed;
    // the transmute is only sound while the enum's variants are exactly
    // `0..COUNT`.
    #[test]
    fn shader_texture_type_count_matches_enum() {
        assert_eq!(SHADER_TEXTURE_TYPE_COUNT, 3);
        assert_eq!(ShaderTextureType::Unknown as u32, 0);
        assert_eq!(ShaderTextureType::SelectOutput as u32, 1);
        assert_eq!(ShaderTextureType::Osl as u32, 2);
    }

    // `ufbxi_update_scene_settings` indexes `ufbxi_time_mode_fps` with an
    // unchecked `settings->time_mode` (ufbx.c:24012), so the table must cover
    // every `ufbx_time_mode` — `ufbxi_find_enum` only clamps to
    // `UFBX_TIME_MODE_59_94_FPS`, the last variant.
    #[test]
    fn time_mode_fps_table_covers_every_time_mode() {
        assert_eq!(TIME_MODE_FPS.len(), TimeMode::E5994Fps as usize + 1);
    }

    // C initializes `ufbxi_time_mode_fps` (an `ufbx_real[]`) from `float`
    // constants, so with `ufbx_real == double` the non-exact entries are
    // `(double)(float)literal`, NOT the `double` nearest value. Writing them
    // as bare `f64` literals would shift `frames_per_second` in the low bits —
    // straight into the scene hash.
    #[test]
    fn time_mode_fps_entries_keep_float_widening() {
        assert_eq!(TIME_MODE_FPS[8], 29.97f32 as Real);
        assert_eq!(TIME_MODE_FPS[9], 29.97f32 as Real);
        assert_eq!(TIME_MODE_FPS[13], 23.976f32 as Real);
        assert_eq!(TIME_MODE_FPS[17], 59.94f32 as Real);
        // The float-widening distinction only exists with `Real == f64`; under
        // `real-is-f32` the `f32` and widened values coincide.
        #[cfg(not(feature = "real-is-f32"))]
        {
            assert_ne!(TIME_MODE_FPS[8], 29.97f64);
            assert_ne!(TIME_MODE_FPS[13], 23.976f64);
            assert_ne!(TIME_MODE_FPS[17], 59.94f64);
        }
    }

    // Conversely `ufbxi_pow10_targets` (ufbx.c:23963-23970) casts `double`
    // constants, so every entry past the leading `0.0f` IS the `double`
    // nearest value — the two tables are transcribed with different rules.
    #[test]
    fn pow10_targets_table_is_transcribed() {
        assert_eq!(POW10_TARGETS.len(), 19);
        assert_eq!(POW10_TARGETS[0], 0.0);
        assert_eq!(POW10_TARGETS[1], 1e-8f64 as Real);
        assert_eq!(POW10_TARGETS[9], 1e+0f64 as Real);
        assert_eq!(POW10_TARGETS[18], 1e+9f64 as Real);
    }

    // `ufbxi_update_adjust_transforms` builds the light/camera target axes as
    // brace initializers over `{ right, up, front }` (ufbx.c:23779-23782 and
    // 23712-23715); a reordered field list here is invisible to the compiler.
    #[test]
    fn coordinate_axes_field_order() {
        let axes = CoordinateAxes {
            right: CoordinateAxis::PositiveX,
            up: CoordinateAxis::NegativeZ,
            front: CoordinateAxis::PositiveY,
        };
        let raw: [u32; 3] = unsafe { core::mem::transmute(axes) };
        assert_eq!(raw[0], CoordinateAxis::PositiveX as u32);
        assert_eq!(raw[1], CoordinateAxis::NegativeZ as u32);
        assert_eq!(raw[2], CoordinateAxis::PositiveY as u32);
    }
}
