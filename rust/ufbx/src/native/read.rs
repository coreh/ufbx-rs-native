//! Port of the `// -- Reading the parsed data` banner section (ufbx.c:11766-15394).
//!
//! Coverage: ufbx.c:11766-12222 — embedded blobs, the property reader with
//! its sort/dedup helpers, thumbnails, `SceneInfo`, the header extension
//! (including the KTime-unit decision), exporter matching from the `Creator`
//! string, the document root ID and the `Definitions` property templates.
//!
//! Coverage: ufbx.c:12224-12657 — the name-ID categories and synthetic-ID
//! allocation, `Type::Name` splitting, the FBX-ID / FBX-attr hash maps, the
//! element push foundations (`ufbxi_push_element_size` /
//! `ufbxi_push_synthetic_element_size`), the tmp-connection builders, the
//! synthetic property initializers, the geometry-transform and scale helper
//! node setup, and the first per-type readers (`Model`, the generic element
//! reader and `Unknown`).
//!
//! Coverage: ufbx.c:12659-13178 — the index sentinels and index-error
//! handling (`ufbxi_fix_index` / `ufbxi_check_indices`), the vertex-attribute
//! reader with its mapping-mode dispatch, truncated-array reading, the
//! UV/color-set and blend-offset sorts, and the blend shape readers
//! (`ufbxi_read_shape` / `ufbxi_read_synthetic_blend_shapes`).
//!
//! Coverage: ufbx.c:13180-13473 — index processing (`ufbxi_process_indices`
//! builds the face list, vertex-first-index table and the consecutive/zero
//! index hints), `ufbxi_patch_mesh_reals`, and the face-group machinery
//! (`ufbxi_assign_face_groups` / `ufbxi_update_face_groups`) with its loose
//! hash dedup, `ufbxi_less_int32` unstable sort and mesh-part accounting.
//!
//! Coverage: ufbx.c:13475-13977 — `ufbxi_read_mesh` (the geometry node
//! reader: vertices/indices, edges, the `LayerElement*` dispatch loop with the
//! 6x00 mesh-texture layers, the `Layer` tangent/bitangent-to-UV-set binding
//! and the subdivision properties) plus the NURBS readers
//! (`ufbxi_read_nurbs_topology` / `ufbxi_read_nurbs_curve` /
//! `ufbxi_read_nurbs_surface`).
//!
//! Coverage: ufbx.c:13979-14338 — `ufbxi_read_line` (segment splitting on
//! the complemented end-point indices), `ufbxi_read_transform_matrix` and the
//! deformer readers (`ufbxi_read_bone`, `ufbxi_read_marker`,
//! `ufbxi_read_skin`, `ufbxi_read_skin_cluster`, `ufbxi_read_blend_channel`),
//! plus the animation-curve tangent foundations: the `ufbxi_key_flags` bits,
//! the three auto-tangent solvers, `ufbxi_solve_tcb` and
//! `ufbxi_read_extrapolation`.
//!
//! Coverage: ufbx.c:14340-14854 — `ufbxi_read_animation_curve` (the
//! run-length-encoded keyframe/tangent decoder), the material/texture/video
//! readers with their filename fallback ladders, `ufbxi_read_anim_stack` (name
//! map), `ufbxi_read_pose`, the shader binding table with its stable sort, and
//! the selection set/node readers.
//!
//! Coverage: ufbx.c:14856-15393 (end of section) — the remaining leaf
//! readers (`ufbxi_read_character`, `ufbxi_read_audio_clip`,
//! `ufbxi_read_constraint` with its type-name table), the 6x00
//! node-attribute splitter `ufbxi_read_synthetic_attribute`,
//! `ufbxi_read_global_settings`, the big `ufbxi_read_object` type dispatch,
//! the serial and threaded object loops (`ufbxi_read_objects` /
//! `ufbxi_read_objects_threaded` with `ufbxi_object_batch`) and
//! `ufbxi_read_connections`.
//!
//! The `// -- Reading the parsed data` section is now fully ported.
//!
//! Coverage: ufbx.c:15395-15847 — the start of the
//! `// -- Pre-7000 "Take" based animation` banner section:
//! `ufbxi_double_to_char` and the heterogenous-`double`-array keyframe decoder
//! `ufbxi_read_take_anim_channel` (slope/weight mode ladder), the recursive
//! `ufbxi_read_take_prop_channel` (`Transform` flattening and the 1-3 compound
//! channel scan), `ufbxi_read_take_object`, `ufbxi_read_take` (Take → anim
//! stack + `BaseLayer` synthesis, plus the post-7000 time-only fallback) and
//! the `ufbxi_read_takes` top-level loop.
//!
//! Coverage: ufbx.c:15849-16411 — `ufbxi_read_legacy_settings` (the pre-6000
//! `Version5/Settings` frame-rate override), the root-node setup helpers
//! (`ufbxi_unscaled_transform_to_matrix`, `ufbxi_setup_root_node`,
//! `ufbxi_supports_version`) and the pre-6000 "legacy" object readers: the
//! `ufbxi_legacy_prop` format-string tables plus `ufbxi_read_legacy_prop` /
//! `ufbxi_read_legacy_props`, then `ufbxi_read_legacy_material`,
//! `ufbxi_read_legacy_link`, `ufbxi_read_legacy_light`,
//! `ufbxi_read_legacy_camera`, `ufbxi_read_legacy_limb_node` and
//! `ufbxi_read_legacy_mesh`, and the top-level driver `ufbxi_read_root`.
//!
//! Coverage: ufbx.c:16412-16844 (end of section) — the remaining pre-6000
//! readers `ufbxi_read_legacy_media` / `ufbxi_read_legacy_model`, the filename
//! manipulation block (`ufbxi_trim_delimiters`, `ufbxi_init_file_paths`, the
//! `ufbxi_strblob` string/blob overlay with its `raw`-discriminated accessors,
//! `ufbxi_is_absolute_path` and `ufbxi_resolve_relative_filename`), the
//! `ufbxi_open_file` callback shim, and the shared mesh finalizer
//! (`ufbxi_patch_zero`, `ufbxi_update_vertex_first_index`,
//! `ufbxi_finalize_mesh`), and the legacy driver `ufbxi_read_legacy_root`.
// A full `c-abi` + `dev` build requires every ported item to be reachable;
// reduced feature sets legitimately leave gated helpers unused.
#![cfg_attr(not(all(feature = "c-abi", feature = "dev")), allow(dead_code))]
use crate::native::element::ElementExtra;
use crate::native::view::view_fields;
use core::ffi::c_void;
use core::mem::size_of;

use crate::generated::{
    AnimCurve, AnimLayer, AnimStack, AnimValue, AudioClip, AudioLayer, BlendChannel, BlendDeformer,
    BlendShape, Bone, BonePose, CacheDeformer, CacheFile, Camera, CameraSwitcher, Character,
    ColorSet, Constraint, ConstraintType, DisplayLayer, Edge, Element, ElementType, Empty,
    Exporter, Extrapolation, ExtrapolationMode, Face, FaceGroup, IndexErrorHandling, InheritMode,
    InheritModeHandling, Interpolation, Keyframe, Light, LineCurve, LineSegment, LodGroup, Marker,
    MarkerType, Material, Matrix, Mesh, MeshPart, MetadataObject, Node as UfbxNode, NurbsCurve,
    NurbsSurface, NurbsTopology, NurbsTrimBoundary, NurbsTrimSurface, OpenFileInfo, OpenFileType,
    Pose, Prop, PropFlags, PropType, Props, RawOpenFileCb, SelectionNode, SelectionSet, Shader,
    ShaderBinding, ShaderPropBinding, SkinCluster, SkinDeformer, SkinningMethod, StereoCamera,
    SubdivisionBoundary, SubdivisionDisplayMode, Tangent, Texture, TextureType, Thumbnail,
    ThumbnailFormat, TimeMode, Transform, Unknown, UvSet, Vec3, Vec4, VertexAttrib, VertexReal,
    VertexVec2, VertexVec3, VertexVec4, Video, VoidList, WarningType,
};
use crate::native::allocator::AllocatorView;
use crate::native::api::{
    find_int_len as api_find_int_len, find_prop_len, transform_to_matrix, EMPTY_BLOB, EMPTY_STRING,
    IDENTITY_MATRIX, IDENTITY_TRANSFORM,
};
use crate::native::buf::{buf_clear, BufView};
use crate::native::element::ElementKind;
use crate::native::error::{
    c_strcmp, memchr, memcmp, ufbxi_check, ufbxi_check_err, ufbxi_check_msg, ufbxi_check_return,
    ufbxi_check_some, ufbxi_fail, ufbxi_fail_msg, ufbxi_fmt_err_info, Fail, EMPTY_CHAR,
};
use crate::native::float_parse::parse_double;
use crate::native::hash::{hash64, hash_ptr_id, PtrId};
use crate::native::parse::{
    find_array, find_child, find_child_strcmp, find_int, find_prop, find_val1, find_val2,
    find_vec3, get_array, get_dom_node, get_name_key, get_prop_type, get_val1, get_val2, get_val3,
    get_val4, get_val5, get_val_at, get_val_type, init_node_prop_names, is_node_property_name,
    is_vec3_one, is_vec3_zero, parse_legacy_toplevel, parse_toplevel, parse_toplevel_child,
    push_element_extra, retain_toplevel, ArrayElem, AsReal, AsciiView, Checked, Context,
    ElementInfo, FbxAttrEntry, FbxIdEntry, Ignore, MeshExtra, Node, NodeView, PropView, PropsView,
    PtrFbxIdEntry, Template, TextureExtra, TmpAnimStack, TmpBonePose, TmpConnection,
    TmpMeshTexture, Unchecked, ValueArray, ValueType,
};
use crate::native::platform::{
    f64_to_i64, macro_stable_sort_run, math, max_real, max_sz, min32, min_real, min_sz,
    pack_version, stable_sort_run, to_size, ufbx_assert, ufbxi_ignore, ufbxi_maybe_null,
    ufbxi_unreachable, unstable_sort_run, FACE_GROUP_HASH_BITS, NO_INDEX,
};
use crate::native::string_pool as sp;
use crate::native::string_pool::{push_string_place_blob, push_string_place_str, push_string_run};
use crate::native::thread::{
    thread_pool_available_tasks, thread_pool_flush_group, thread_pool_wait_all,
    thread_pool_wait_group, THREAD_GROUP_COUNT,
};
use crate::native::view::{view_project, view_raw_mut, view_read, view_read_shared, view_write};
use crate::native::view::{Const, Mode, Mut, Run, View};
use crate::native::warnings::ufbxi_warnf;
use crate::prelude::as_f64;
use crate::prelude::{
    slice_from_ptr, Blob, BlobView, List, ListView, OpenFileContext, Real, Ref, ScalarView, String,
    StringView,
};

// ufbx.h:3619 `UFBX_ENUM_TYPE(ufbx_thumbnail_format, UFBX_THUMBNAIL_FORMAT, UFBX_THUMBNAIL_FORMAT_RGBA_32);`
// expanding to `enum { UFBX_THUMBNAIL_FORMAT_COUNT = UFBX_THUMBNAIL_FORMAT_RGBA_32 + 1 }`.
// Hand-duplicated from the generated enum's last variant so an upstream enum
// change tracks automatically through regen (precedent: `ELEMENT_TYPE_COUNT`
// in `native::parse`). `i32` because C compares it against an `int32_t`.
pub(crate) const THUMBNAIL_FORMAT_COUNT: i32 = ThumbnailFormat::Rgba32 as i32 + 1;

// ufbx.c:11768-11800 `ufbxi_read_embedded_blob`
#[inline(never)]
pub(crate) fn read_embedded_blob(
    uc: &Context,
    dst_blob: &BlobView,
    node: Option<&NodeView>,
) -> Result<(), Fail> {
    let node: &NodeView = match node {
        Some(node) => node,
        None => return Ok(()),
    };

    let content_arr: Option<&View<ValueArray>> = get_array(node, b'C');
    if let Some(content_arr) = content_arr {
        if content_arr.size() == 0 {
            return Ok(());
        }

        let content: String;
        let parts = content_arr.run::<String>();
        let num_parts = parts.len();

        if num_parts == 1 && !uc.from_ascii() {
            content = parts.copy_at(0);
        } else {
            let mut total_size: usize = 0;
            // C: `ufbxi_for(ufbx_string, part, parts, num_parts)`
            for part in parts.iter() {
                total_size = total_size.wrapping_add(part.length());
            }
            let dst_begin = uc.result_view().push_run::<u8>(total_size);
            ufbxi_check!(uc, dst_begin.is_some(), "dst");
            let dst_begin = dst_begin.unwrap();
            let mut dst: usize = 0;
            for part in parts.iter() {
                dst_begin
                    .subrun(dst, part.length())
                    .copy_from_slice(part.bytes());
                dst += part.length();
            }
            dst_blob.set_run(dst_begin);
            return Ok(());
        }

        // `content` either borrows the retained parse-tree string run or the
        // result-arena copy assembled above; the Blob interpretation preserves
        // that descriptor's storage and lifetime.
        dst_blob.set(Blob::from_string(content));
    }

    Ok(())
}

// ufbx.c:11802-11873 `ufbxi_read_property`
#[inline(never)]
pub(crate) fn read_property(
    uc: &Context,
    node: &NodeView,
    prop: &PropView,
    version: i32,
) -> Result<(), Fail> {
    let mut subtype_str: *const u8 = core::ptr::null();
    let (Checked(name), Checked(type_str)) = ufbxi_check_some!(
        uc,
        get_val2::<Checked<String>, Checked<*const u8>>(node),
        "ufbxi_get_val2(node, \"SC\", &prop->name, (char**)&type_str)"
    );
    prop.set_name(name);
    let mut val_ix: u32 = 2;
    if version == 70 {
        // C: `ufbxi_get_val_at(node, val_ix++, ...)` — the post-increment
        // happens while evaluating the (single) check condition.
        let ix = val_ix;
        val_ix = val_ix.wrapping_add(1);
        subtype_str = ufbxi_check_some!(
            uc,
            get_val_at::<Checked<*const u8>>(node, ix as usize),
            "ufbxi_get_val_at(node, val_ix++, 'C', (char**)&subtype_str)"
        )
        .0;
    }

    let mut flags: u32 = 0;
    // `name` was filled in by the `"SC"` fetch above (an interned pool string).
    prop.set_internal_key(get_name_key(prop.name_view().bytes()));

    // C leaves `flags_str` uninitialized; it is only read when the `'S'` fetch
    // below succeeds, which fully writes it.
    let ix = val_ix;
    val_ix = val_ix.wrapping_add(1);
    if let Some(Checked(flags_str)) = get_val_at::<Checked<String>>(node, ix as usize) {
        let flags_view = View::<String, Const>::from_ref(&flags_str);
        let flags_bytes: &[u8] = flags_view.bytes();
        let mut i: usize = 0;
        while i < flags_bytes.len() {
            // C-parity: `char next` reads a `const char *` — signed bytes on
            // the oracle targets (PORTING.md `char` value row).
            let next: i8 = if i + 1 < flags_bytes.len() {
                flags_bytes[i + 1] as i8
            } else {
                b'0' as i8
            };
            match flags_bytes[i] {
                b'A' => flags |= PropFlags::ANIMATABLE.raw(),
                b'U' => flags |= PropFlags::USER_DEFINED.raw(),
                b'H' => flags |= PropFlags::HIDDEN.raw(),
                // UFBX_PROP_FLAG_LOCK_*
                b'L' => flags |= (((next as i32 - b'0' as i32) as u32) & 0xf) << 4,
                // UFBX_PROP_FLAG_MUTE_*
                b'M' => flags |= (((next as i32 - b'0' as i32) as u32) & 0xf) << 8,
                _ => {} // Ignore unknown flags
            }
            i += 1;
        }
    }

    // `type_str` was written by the `"SC"` fetch above as an interned
    // parse-tree string — the address-only key `get_prop_type` looks up.
    prop.set_type(get_prop_type(uc, type_str));
    if prop.type_() == PropType::Unknown && !subtype_str.is_null() {
        // `subtype_str`: as above, from the `'C'` fetch.
        prop.set_type(get_prop_type(uc, subtype_str));
    }

    if let Some(got) = get_val_at::<i64>(node, val_ix as usize) {
        prop.set_value_int(got);
        flags |= PropFlags::VALUE_INT.raw();
    }

    // C-parity: `prop->value_real_arr[]` is the `ufbx_prop` value union's
    // 4-real view (ufbx.h); the generated struct keeps only the `value_vec4`
    // member, so the array view is `reals()`.
    let value_real_arr = prop.value_vec4_view().reals();
    let mut real_ix: usize = 0;
    while real_ix < 4 {
        if let Some(got) = get_val_at::<AsReal>(node, (val_ix as usize).wrapping_add(real_ix)) {
            value_real_arr.write_at(real_ix, got.0);
        } else {
            break;
        }
        real_ix += 1;
    }
    if real_ix > 0 {
        flags |= PropFlags::VALUE_REAL.raw() << (real_ix - 1);
    }

    // Skip one value forward in case the current value is not a string, as some properties
    // contain mixed numbers and strings. Currenltly known cases:
    //   Lod Distance:    P: "Thresholds|Level0", "Distance", "", "",64, "cm"
    //   User Enum:       P: "User_Enum", "Enum", "", "A+U",1, "ValueA~ValueB~ValueC"
    if get_val_type(node, val_ix as usize) != ValueType::String {
        val_ix = val_ix.wrapping_add(1);
    }

    if let Some(got) = get_val_at::<Checked<String>>(node, val_ix as usize) {
        prop.set_value_str(got.0);
        // `vals[val_ix]` is known to be a string, fetch non-sanitized blob directly
        // C reads `s.raw_data`/`s.raw_length` in place; the `'b'` fetch yields
        // exactly that pair for a string value.
        if let Some(got) = get_val_at::<Blob>(node, val_ix as usize) {
            prop.set_value_blob(got);
        }
        flags |= PropFlags::VALUE_STR.raw();
    } else {
        prop.set_value_str(EMPTY_STRING.0);
    }

    // Very unlikely, seems to only exist in some "non standard" FBX files
    if node.num_children() > 0 {
        let binary = find_child(node, sp::BinaryData.as_ptr());
        read_embedded_blob(uc, prop.value_blob_view(), binary)?;
        flags |= PropFlags::VALUE_BLOB.raw();
    }

    prop.set_flags(PropFlags::from_raw(flags));

    Ok(())
}

// ufbx.c:11875-11880 `ufbxi_prop_less`
// Comparator over views: the sort adapter mints them (PORTING.md "Sorting").
#[inline(always)]
pub(crate) fn prop_less<M: Mode>(a: &View<Prop, M>, b: &View<Prop, M>) -> bool {
    if a._internal_key() < b._internal_key() {
        return true;
    }
    if a._internal_key() > b._internal_key() {
        return false;
    }
    // C: `strcmp(a->name.data, b->name.data)` over interned (NUL-terminated)
    // names — `c_strcmp` stops at the first NUL like `strcmp`.
    let cmp: i32 = c_strcmp(a.name_view().bytes(), b.name_view().bytes());
    cmp < 0
}

// ufbx.c:11882-11887 `ufbxi_sort_properties`
#[inline(never)]
pub(crate) fn sort_properties(uc: &Context, props: Run<'_, Prop>) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(props.len().wrapping_mul(size_of::<Prop>())),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbx_prop)))"
    );
    macro_stable_sort_run(32, props, uc.tmp_arr_run(), prop_less);
    Ok(())
}

// ufbx.c:11889-11905 `ufbxi_deduplicate_properties`
#[inline(never)]
pub(crate) fn deduplicate_properties(list: &ListView<Prop>) {
    if list.count() >= 2 {
        // C: `ufbx_prop *ps = list->data;` — the run is reached through the
        // list view's own bounds-checked element accessor instead.
        let mut dst: usize = 0;
        let mut src: usize = 0;
        let end: usize = list.count();
        while src < end {
            if src + 1 < end
                && list.at(src).name_view().data() == list.at(src + 1).name_view().data()
            {
                src += 1;
            } else if dst != src {
                list.at(dst).write_value(list.copy_at(src));
                dst += 1;
                src += 1;
            } else {
                dst += 1;
                src += 1;
            }
        }
        list.truncate(dst);
    }
}

// ufbx.c:11907-11936 `ufbxi_read_properties`
#[inline(never)]
pub(crate) fn read_properties(
    uc: &Context,
    parent: &NodeView,
    props: &PropsView,
) -> Result<(), Fail> {
    props.set_defaults(None);

    let mut version: i32 = 70;
    let mut node: Option<&NodeView> = find_child(parent, sp::Properties70.as_ptr());
    if node.is_none() {
        node = find_child(parent, sp::Properties60.as_ptr());
        if node.is_none() {
            // No properties found, not an error
            props.props_view().set_zero();
            return Ok(());
        }
        version = 60;
    }
    let node: &NodeView = node.unwrap();

    ufbxi_check!(
        uc,
        props
            .props_view()
            .push_zero(uc.result_view(), node.num_children() as usize),
        "props->props.data"
    );
    let prop_run: Run<'_, Prop> = Run::from_list(props.props_view());

    for (child, prop) in node.children_iter().zip(prop_run.iter()) {
        read_property(uc, child, prop, version)?;
    }

    sort_properties(uc, prop_run)?;
    deduplicate_properties(props.props_view());

    Ok(())
}

// Rust-port infrastructure (not a ufbx.c section): the write surface
// `ufbxi_read_thumbnail` needs over the scene metadata's `ufbx_thumbnail` slot
// — the property table it fills (as a sub-view, which is what
// `read_properties` takes), the scalar leaves and the `data` blob.
pub(crate) type ThumbnailView = View<Thumbnail>;

impl ThumbnailView {
    #[inline(always)]
    pub(crate) fn props_view(&self) -> &PropsView {
        view_project!(self, props)
    }
    #[inline(always)]
    pub(crate) fn set_width(&self, width: u32) {
        view_write!(self, width, width)
    }
    #[inline(always)]
    pub(crate) fn set_height(&self, height: u32) {
        view_write!(self, height, height)
    }
    #[inline(always)]
    pub(crate) fn set_format(&self, format: ThumbnailFormat) {
        view_write!(self, format, format)
    }
    #[inline(always)]
    pub(crate) fn data_view(&self) -> &BlobView {
        view_project!(self, data)
    }
}

// ufbx.c:11938-11971 `ufbxi_read_thumbnail`
#[inline(never)]
pub(crate) fn read_thumbnail(
    uc: &Context,
    node: &NodeView,
    thumbnail: &ThumbnailView,
) -> Result<(), Fail> {
    read_properties(uc, node, thumbnail.props_view())?;

    let props: &PropsView = thumbnail.props_view();
    let custom_width: i64 = api_find_int_len(props, b"CustomWidth", 0);
    let custom_height: i64 = api_find_int_len(props, b"CustomHeight", 0);

    let format_node = find_child_strcmp(node, b"Format");
    // C: `format_node && ufbxi_get_val1(format_node, "I", &format)` — the
    // `&&` short-circuit becomes `and_then`.
    if let Some(format) = format_node.and_then(get_val1::<i32>) {
        // C-parity: C's guard is `format >= 0 && format + 1 < UFBX_THUMBNAIL_FORMAT_COUNT`,
        // a *signed* `int32_t` addition. At `format == INT32_MAX` that addition
        // is UB: clang's `nsw` folds the pair of comparisons to
        // `(unsigned)format < UFBX_THUMBNAIL_FORMAT_COUNT - 1`, i.e. the value
        // is rejected. Port the folded form. A `wrapping_add(1)` here would
        // instead yield `INT32_MIN`, pass `< 3`, and store a format; the
        // `-fwrapv` build's alternative (storing the raw out-of-range
        // `INT32_MIN` in `thumbnail->format`) is unrepresentable in the
        // generated `ThumbnailFormat` enum, so the optimized build is the
        // oracle here (same accepted-divergence class as the f64->i64
        // boundary, PORTING.md "Integer semantics").
        if format >= 0 && format < THUMBNAIL_FORMAT_COUNT - 1 {
            thumbnail.set_format(thumbnail_format_from_raw(format + 1));
        }
    }

    if let Some(size) = find_val1::<i32>(node, sp::Size.as_ptr()) {
        if size > 0 {
            thumbnail.set_width(size as u32);
            thumbnail.set_height(size as u32);
        } else if size < 0 && custom_width > 0 && custom_height > 0 {
            thumbnail.set_width(custom_width as u32);
            thumbnail.set_height(custom_height as u32);
        }
    }

    let data_arr: Option<&View<ValueArray>> = find_array(node, sp::ImageData.as_ptr(), b'c');
    if let Some(data_arr) = data_arr {
        thumbnail.data_view().set_run(data_arr.data_run::<u8>());
    }

    Ok(())
}

// C casts the guarded `int32_t` straight to `ufbx_thumbnail_format`; Rust needs
// an explicit mapping. The caller's guard (`format >= 0 &&
// format + 1 < UFBX_THUMBNAIL_FORMAT_COUNT`) leaves only 1 and 2.
#[inline(always)]
fn thumbnail_format_from_raw(raw: i32) -> ThumbnailFormat {
    match raw {
        1 => ThumbnailFormat::Rgb24,
        _ => ThumbnailFormat::Rgba32,
    }
}

// ufbx.c:11973-11983 `ufbxi_read_scene_info`
#[inline(never)]
pub(crate) fn read_scene_info(uc: &Context, node: &NodeView) -> Result<(), Fail> {
    read_properties(uc, node, uc.scene_view().metadata_view().props_view())?;

    let thumbnail = find_child(node, sp::Thumbnail.as_ptr());
    if let Some(thumbnail) = thumbnail {
        read_thumbnail(
            uc,
            thumbnail,
            uc.scene_view().metadata_view().thumbnail_view(),
        )?;
    }

    Ok(())
}

// ufbx.c:11985-12037 `ufbxi_read_header_extension`
#[inline(never)]
pub(crate) fn read_header_extension(uc: &Context) -> Result<(), Fail> {
    let mut has_tc_definition = false;
    let mut tc_definition: i32 = 0;
    let mut header_version: i32 = 0;

    // C: `ufbxi_node *child;` — the `None` `tmp_buf` selects uc's own temp buffer,
    // as in the C call; the C `for(;;) { ...; if (!child) break; ... }` loop reads
    // as a `while let` over the `None` end signal.
    while let Some(child) = parse_toplevel_child(uc, None)? {
        if child.name() == sp::Creator.as_ptr() {
            if let Some(got) = get_val1::<Checked<String>>(child) {
                uc.scene_view().metadata_view().creator_view().set(got.0);
            }
        }

        if uc.version() < 6000 && child.name() == sp::FBXVersion.as_ptr() {
            if let Some(version) = get_val1::<i32>(child) {
                if version > 0 && version < 6000 && (version as u32) > uc.version() {
                    uc.set_version(version as u32);
                }
            }
        }

        if child.name() == sp::FBXHeaderVersion.as_ptr() {
            if let Some(got) = get_val1::<i32>(child) {
                header_version = got;
            }
        }

        if child.name() == sp::OtherFlags.as_ptr() {
            if let Some(got) = find_val1::<i32>(child, sp::TCDefinition.as_ptr()) {
                tc_definition = got;
                has_tc_definition = true;
            }
        }

        if child.name() == sp::SceneInfo.as_ptr() {
            read_scene_info(uc, child)?;
        }
    }

    // FBX 8000 will change the KTime units and the new units are opt-in currently via `TCDefinition`.
    // `TCDefinition` seems be accounted in all versions, as long as `FBXHeaderVersion >= 1004`.
    // The old KTime units are specified as the value `127` and all other values seem to use the new definition.
    let mut use_v7_ktime = uc.version() < 8000;
    if header_version >= 1004 && has_tc_definition {
        use_v7_ktime = tc_definition == 127;
    }

    uc.set_ktime_sec(if use_v7_ktime { 46186158000 } else { 141120000 });
    uc.set_ktime_sec_double(uc.ktime_sec() as f64);

    Ok(())
}

// ufbx.c:12039-12086 `ufbxi_match_version_string`
//
// `p_version` holds one slot per `?` marker a pattern can carry (three); C
// indexes the caller's `uint32_t version[3]` the same way.
pub(crate) fn match_version_string(fmt: &[u8], str_: &[u8], p_version: &mut [u32; 3]) -> bool {
    let mut num_ix: usize = 0;
    let mut pos: usize = 0;
    // C-parity: an exhausted `fmt` slice reads as the NUL terminator, so this
    // walks the pattern exactly as C's `while (*fmt)` over a `const char *`.
    let mut fmt = fmt;
    while !fmt.is_empty() && fmt[0] != 0 {
        // C-parity: `char c = *fmt++;` / `char s = str.data[pos];` are `const
        // char *` dereferences — signed bytes on the oracle targets
        // (PORTING.md `char` value row).
        let c: i8 = fmt[0] as i8;
        fmt = &fmt[1..];
        if c >= b'a' as i8 && c <= b'z' as i8 {
            if pos >= str_.len() {
                return false;
            }
            let s: i8 = str_[pos] as i8;
            if s != c && s as i32 + (b'a' as i32 - b'A' as i32) != c as i32 {
                return false;
            }
            pos += 1;
        } else if c == b' ' as i8 {
            while pos < str_.len() {
                let s: i8 = str_[pos] as i8;
                if s != b' ' as i8 && s != b'\t' as i8 {
                    break;
                }
                pos += 1;
            }
        } else if c == b'-' as i8 {
            while pos < str_.len() {
                let s: i8 = str_[pos] as i8;
                if s == b'-' as i8 {
                    break;
                }
                pos += 1;
            }
            if pos >= str_.len() {
                return false;
            }
            pos += 1;
        } else if c == b'/' as i8
            || c == b'.' as i8
            || c == b'(' as i8
            || c == b')' as i8
            || c == b'_' as i8
        {
            if pos >= str_.len() {
                return false;
            }
            if str_[pos] as i8 != c {
                return false;
            }
            pos += 1;
        } else if c == b'?' as i8 {
            let mut num: u32 = 0;
            let mut len: usize = 0;
            while pos < str_.len() {
                let s: i8 = str_[pos] as i8;
                if !(s >= b'0' as i8 && s <= b'9' as i8) {
                    break;
                }
                num = num
                    .wrapping_mul(10)
                    .wrapping_add((s as i32 - b'0' as i32) as u32);
                pos += 1;
                len += 1;
            }
            if len == 0 {
                return false;
            }
            p_version[num_ix] = num;
            num_ix += 1;
        } else {
            ufbxi_unreachable!("Unhandled match character");
        }
    }

    true
}

// ufbx.c:12088-12132 `ufbxi_match_exporter`
#[inline(never)]
pub(crate) fn match_exporter(uc: &Context) -> Result<(), Fail> {
    let creator_bytes: &[u8] = uc.scene_view().metadata_view().creator_view().bytes();
    let mut version: [u32; 3] = [0; 3];
    if match_version_string(b"blender-- ?.?.?\0", creator_bytes, &mut version) {
        uc.set_exporter(Exporter::BlenderBinary);
        uc.set_exporter_version(pack_version(version[0], version[1], version[2]));
    } else if match_version_string(b"blender- ?.?\0", creator_bytes, &mut version) {
        uc.set_exporter(Exporter::BlenderBinary);
        uc.set_exporter_version(pack_version(version[0], version[1], 0));
    } else if match_version_string(b"blender version ?.?\0", creator_bytes, &mut version) {
        uc.set_exporter(Exporter::BlenderAscii);
        uc.set_exporter_version(pack_version(version[0], version[1], 0));
    } else if match_version_string(
        b"fbx sdk/fbx plugins version ?.?\0",
        creator_bytes,
        &mut version,
    ) {
        uc.set_exporter(Exporter::FbxSdk);
        uc.set_exporter_version(pack_version(version[0], version[1], 0));
    } else if match_version_string(
        b"fbx sdk/fbx plugins build ?\0",
        creator_bytes,
        &mut version,
    ) {
        uc.set_exporter(Exporter::FbxSdk);
        uc.set_exporter_version(pack_version(
            version[0] / 10000u32,
            version[0] / 100u32 % 100u32,
            version[0] % 100u32,
        ));
    } else if match_version_string(b"motionbuilder version ?.?\0", creator_bytes, &mut version) {
        uc.set_exporter(Exporter::MotionBuilder);
        uc.set_exporter_version(pack_version(version[0], version[1], 0));
    } else if match_version_string(
        b"motionbuilder/mocap/online version ?.?\0",
        creator_bytes,
        &mut version,
    ) {
        uc.set_exporter(Exporter::MotionBuilder);
        uc.set_exporter_version(pack_version(version[0], version[1], 0));
    } else if match_version_string(b"ufbx_write\0", creator_bytes, &mut version) {
        uc.set_exporter(Exporter::UfbxWrite);
        uc.set_exporter_version(pack_version(0, 0, 1));
    }

    uc.scene_view().metadata_view().set_exporter(uc.exporter());
    uc.scene_view()
        .metadata_view()
        .set_exporter_version(uc.exporter_version());

    // Un-detect the exporter in `ufbxi_context` to disable special cases
    if uc.opts_view().disable_quirks() {
        uc.set_exporter(Exporter::Unknown);
        uc.set_exporter_version(0);
    }

    if uc.exporter() == Exporter::BlenderBinary {
        uc.set_blender_full_weights(true);
    }

    Ok(())
}

// ufbx.c:12134-12153 `ufbxi_read_document`
#[inline(never)]
pub(crate) fn read_document(uc: &Context) -> Result<(), Fail> {
    let mut found_root_id = false;

    // C: `ufbxi_node *child;` — the `None` `tmp_buf` selects uc's own temp buffer,
    // as in the C call; the C `for(;;) { ...; if (!child) break; ... }` loop reads
    // as a `while let` over the `None` end signal.
    while let Some(child) = parse_toplevel_child(uc, None)? {
        if child.name() == sp::Document.as_ptr() && !found_root_id {
            if let Some(got) = find_val1::<i64>(child, sp::RootNode.as_ptr()) {
                uc.set_root_id(got as u64);
                found_root_id = true;
            }
        }
    }

    Ok(())
}

// C string literal assigned to `tmpl->sub_type.data` at ufbx.c:12182 — the
// pointer must outlive the load, so it is a static here too.
static LOD_GROUP: [u8; b"LodGroup\0".len()] = *b"LodGroup\0";

// ufbx.c:12155-12197 `ufbxi_read_definitions`
#[inline(never)]
pub(crate) fn read_definitions(uc: &Context) -> Result<(), Fail> {
    // C: `ufbxi_node *object;` — the `None` `tmp_buf` selects uc's own temp buffer,
    // as in the C call; the C `for(;;) { ...; if (!object) break; ... }` loop reads
    // as a `while let` over the `None` end signal.
    while let Some(object) = parse_toplevel_child(uc, None)? {
        if object.name() != sp::ObjectType.as_ptr() {
            continue;
        }

        let tmpl = uc.tmp_stack_view().push_zero_one::<Template>();
        uc.set_num_templates(uc.num_templates().wrapping_add(1));
        ufbxi_check!(uc, tmpl.is_some(), "tmpl");
        let tmpl: &View<Template> = tmpl.unwrap();

        tmpl.set_type(
            ufbxi_check_some!(
                uc,
                get_val1::<Checked<*const u8>>(object),
                "ufbxi_get_val1(object, \"C\", (char**)&tmpl->type)"
            )
            .0,
        );

        // Pre-7000 FBX versions don't have property templates, they just have
        // the object counts by themselves.
        let props = find_child(object, sp::PropertyTemplate.as_ptr());
        if let Some(props) = props {
            let sub_type: &StringView = tmpl.sub_type_view();
            sub_type.set(
                ufbxi_check_some!(
                    uc,
                    get_val1::<Checked<String>>(props),
                    "ufbxi_get_val1(props, \"S\", &tmpl->sub_type)"
                )
                .0,
            );

            // Remove the "Fbx" prefix from sub-types, remember to re-intern!
            if sub_type.length() > 3 && sub_type.bytes().starts_with(b"Fbx") {
                // C strips the prefix by advancing `data` and shortening
                // `length` in place; the pair is republished as one descriptor.
                let mut stripped: String = sub_type.substr(3, sub_type.length() - 3);

                // HACK: LOD groups use LODGroup for Template, LodGroup for Object?
                if StringView::from_mut(&mut stripped).bytes() == b"LODGroup" {
                    stripped.data = LOD_GROUP.as_ptr();
                }
                sub_type.set(stripped);

                push_string_place_str(uc.string_pool_view(), sub_type, false)?;
            }

            read_properties(uc, props, tmpl.props_view())?;
        }
    }

    // TODO: Preserve only the `props` part of the templates
    // Pops the `num_templates` entries just pushed onto uc's tmp stack into
    // uc's own result buffer.
    uc.set_templates(
        uc.result_view()
            .push_pop::<Template>(uc.tmp_stack_view(), uc.num_templates()),
    );
    ufbxi_check!(uc, !uc.templates().is_null(), "uc->templates");

    Ok(())
}

// ufbx.c:12199-12222 `ufbxi_find_template`
// C-parity: `name` and `sub_type` are matched by POINTER IDENTITY against the
// interned `tmpl->type` / `tmpl->sub_type.data` runs, so each slice borrows the
// interned run itself; their lengths are never read.
#[must_use]
pub(crate) fn find_template(uc: &Context, name: &[u8], sub_type: &[u8]) -> Option<Ref<Props>> {
    // TODO: Binary search
    // C: `ufbxi_for(ufbxi_template, tmpl, uc->templates, uc->num_templates)`
    let templates = uc.templates_run();
    for tmpl in templates.iter() {
        if tmpl.type_() == name.as_ptr() {
            // Check that sub_type matches unless the type is Material, Model, AnimationStack, AnimationLayer.
            // Those match to all sub-types.
            if tmpl.type_() != sp::Material.as_ptr()
                && tmpl.type_() != sp::Model.as_ptr()
                && tmpl.type_() != sp::AnimationStack.as_ptr()
                && tmpl.type_() != sp::AnimationLayer.as_ptr()
            {
                if tmpl.sub_type_view().data() != sub_type.as_ptr() {
                    return None;
                }
            }

            if tmpl.props_view().props_view().count() > 0 {
                // SAFETY: the templates live in the result buffer as long as the scene.
                return Some(unsafe { tmpl.props_view().to_ref() });
            } else {
                return None;
            }
        }
    }
    None
}

// Name ID categories
// ufbx.c:12224-12231
#[cfg(feature = "regression")]
pub(crate) const MAXIMUM_FAST_POINTER_ID: u64 = 0x100;
#[cfg(not(feature = "regression"))]
pub(crate) const MAXIMUM_FAST_POINTER_ID: u64 = 0x4000000000000000;
pub(crate) const POINTER_ID_START: u64 = 0x8000000000000000;
pub(crate) const SYNTHETIC_ID_START: u64 = POINTER_ID_START + MAXIMUM_FAST_POINTER_ID;

// ufbx.c:12233-12236 `ufbxi_push_synthetic_id`
#[inline(always)]
pub(crate) fn push_synthetic_id(uc: &Context) -> u64 {
    // C: `return ++uc->synthetic_id_counter;` — pre-increment yields the NEW value.
    uc.set_synthetic_id_counter(uc.synthetic_id_counter().wrapping_add(1));
    uc.synthetic_id_counter()
}

// ufbx.c:12238-12252 `ufbxi_synthetic_id_from_ptr_id`
#[inline(never)]
pub(crate) fn synthetic_id_from_ptr_id(uc: &Context, ptr: usize, id: u64) -> u64 {
    let ptr_id = PtrId { ptr, id };
    let hash = hash_ptr_id(ptr_id);
    let mut entry = uc.ptr_fbx_id_map().find(hash, &ptr_id);

    if entry.is_none() {
        let new_entry = uc.ptr_fbx_id_map().insert(hash, &ptr_id);
        ufbxi_check_return!(uc, new_entry.is_some(), 0, "entry");
        entry = Some(new_entry.unwrap().set(PtrFbxIdEntry {
            ptr_id,
            fbx_id: push_synthetic_id(uc),
        }));
    }

    entry.unwrap().get().fbx_id
}

// ufbx.c:12254-12262 `ufbxi_synthetic_id_from_string`
#[inline(always)]
// Safe fn: `str_` is used address-only (the interned pointer itself becomes the
// synthetic id, directly or via `synthetic_id_from_ptr_id`); no byte behind it
// is ever read here.
pub(crate) fn synthetic_id_from_string(uc: &Context, str_: *const u8) -> u64 {
    let uptr: usize = str_ as usize;
    // C: `UINTPTR_MAX < UFBXI_MAXIMUM_FAST_POINTER_ID ? UINTPTR_MAX : UFBXI_MAXIMUM_FAST_POINTER_ID`
    // — the ternary's common type is `uint64_t`, so the comparison happens in
    // 64 bits on every target.
    let limit: u64 = if (usize::MAX as u64) < MAXIMUM_FAST_POINTER_ID {
        usize::MAX as u64
    } else {
        MAXIMUM_FAST_POINTER_ID
    };
    if (uptr as u64) < limit {
        uptr as u64
    } else {
        synthetic_id_from_ptr_id(uc, uptr, 0)
    }
}

// ufbx.c:12264-12273 `ufbxi_validate_fbx_id`
#[inline(always)]
pub(crate) fn validate_fbx_id(uc: &Context, p_fbx_id: &mut u64) -> Result<(), Fail> {
    let mut fbx_id: u64 = *p_fbx_id;
    if fbx_id >= POINTER_ID_START {
        fbx_id = synthetic_id_from_ptr_id(uc, 0, fbx_id);
        ufbxi_check!(uc, fbx_id != 0, "fbx_id");
        *p_fbx_id = fbx_id;
    }
    Ok(())
}

// ufbx.c:12275-12309 `ufbxi_split_type_and_name`
// The input view anchors the pooled string's readable byte run while the two
// output locals receive re-interned slices of it.
#[inline(never)]
pub(crate) fn split_type_and_name<M: Mode>(
    uc: &Context,
    type_and_name: &View<String, M>,
    type_: &mut String,
    name: &mut String,
) -> Result<(), Fail> {
    // Name and type are packed in a single property as Type::Name (in ASCII)
    // or Name\x00\x01Type (in binary)
    let sep: &[u8; 2] = if uc.from_ascii() { b"::" } else { b"\x00\x01" };
    let type_and_name_bytes = type_and_name.bytes();
    let mut type_end: usize = 2;
    while type_end <= type_and_name_bytes.len() {
        let ch = &type_and_name_bytes[type_end - 2..type_end];
        if ch[0] == sep[0] && ch[1] == sep[1] {
            break;
        }
        type_end += 1;
    }

    // ???: ASCII and binary store type and name in different order
    if type_end <= type_and_name_bytes.len() {
        if uc.from_ascii() {
            name.data = type_and_name.data().wrapping_add(type_end);
            name.length = type_and_name_bytes.len() - type_end;
            type_.data = type_and_name.data();
            type_.length = type_end - 2;
        } else {
            name.data = type_and_name.data();
            name.length = type_end - 2;
            type_.data = type_and_name.data().wrapping_add(type_end);
            type_.length = type_and_name_bytes.len() - type_end;
        }
    } else {
        // Preserve the STORED pointer for empty strings: `bytes().as_ptr()` may
        // be the canonical dangling pointer for a zero-length run.
        *name = type_and_name.value();
        type_.data = EMPTY_CHAR.as_ptr();
        type_.length = 0;
    }

    // `type_`/`name` are exclusive borrows of live `ufbx_string` slots, each
    // holding a data/length pair written above.
    push_string_place_str(uc.string_pool_view(), StringView::from_mut(type_), false)?;
    push_string_place_str(uc.string_pool_view(), StringView::from_mut(name), false)?;

    Ok(())
}

// ufbx.c:12311-12327 `ufbxi_insert_fbx_id`
#[inline(never)]
pub(crate) fn insert_fbx_id(uc: &Context, fbx_id: u64, element_id: u32) -> Result<(), Fail> {
    let hash = hash64(fbx_id);
    let entry = uc.fbx_id_map().find(hash, &fbx_id);

    if entry.is_none() {
        let entry = uc.fbx_id_map().insert(hash, &fbx_id);
        ufbxi_check!(uc, entry.is_some(), "entry");
        entry.unwrap().set(FbxIdEntry {
            fbx_id,
            element_id,
            user_id: 0,
        });
    } else {
        ufbxi_check!(
            uc,
            ufbxi_warnf!(uc, WarningType::DuplicateObjectId, "Duplicate object ID").is_ok(),
            "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_DUPLICATE_OBJECT_ID, ~0u, \"Duplicate object ID\")"
        );
    }

    Ok(())
}

// ufbx.c:12329-12333 `ufbxi_find_fbx_id`
#[inline(never)]
pub(crate) fn find_fbx_id(
    uc: &Context,
    fbx_id: u64,
) -> Option<crate::native::hash::MapSlot<'_, FbxIdEntry, u64>> {
    let hash = hash64(fbx_id);
    uc.fbx_id_map().find(hash, &fbx_id)
}

// ufbx.c:12335-12338 `ufbxi_fbx_id_exists`
#[inline(always)]
pub(crate) fn fbx_id_exists(uc: &Context, fbx_id: u64) -> bool {
    find_fbx_id(uc, fbx_id).is_some()
}

// ufbx.c:12340-12354 `ufbxi_insert_fbx_attr`
#[inline(never)]
pub(crate) fn insert_fbx_attr(uc: &Context, fbx_id: u64, attrib_fbx_id: u64) -> Result<(), Fail> {
    let hash = hash64(fbx_id);
    let entry = uc.fbx_attr_map().find(hash, &fbx_id);
    // TODO: Strict / warn about duplicate objects

    if entry.is_none() {
        let entry = uc.fbx_attr_map().insert(hash, &fbx_id);
        ufbxi_check!(uc, entry.is_some(), "entry");
        entry.unwrap().set(FbxAttrEntry {
            node_fbx_id: fbx_id,
            attr_fbx_id: attrib_fbx_id,
        });
    }

    Ok(())
}

// C assigns a possibly-null pointer into a field the generated bindings type as
// `Option<Ref<T>>`; `Ref<T>` is `#[repr(transparent)]` over `NonNull<T>`, so the
// option is niche-packed to a bare pointer and NULL is `None`.
#[inline(always)]
pub(crate) unsafe fn opt_ref<T>(ptr: *mut T) -> Option<Ref<T>> {
    if ptr.is_null() {
        None
    } else {
        // SAFETY: `ptr` is non-null (checked) and the caller vouches that it
        // addresses a live, stable, unmoved `T` with write-capable provenance
        // for as long as the returned `Ref` or its containing struct exists.
        Some(unsafe { Ref::from_ptr(ptr) })
    }
}

// Reads a non-optional `Ref<T>` field (C: a plain `ufbx_element*`) back as the
// bare pointer it is at the ABI level, WITHOUT asserting the `NonNull`
// invariant — for the slots ufbx leaves NULL despite the non-nullable public
// type: the sentinel-terminated `anim_props` run's `element`, `scene.anim`
// after an unchecked default-anim push, and `element.scene` on a standalone
// tessellated mesh. Following a valid `Ref<T>` is `Ref::view`.
#[inline(always)]
pub(crate) unsafe fn ref_ptr<T>(p: *const Ref<T>) -> *mut T {
    // SAFETY: `p` addresses a live `Ref<T>` field (fn contract), which is
    // `repr(transparent)` over `NonNull<T>`, so reading it as `*mut T`
    // reinterprets the same bytes in place.
    unsafe { *(p as *const *mut T) }
}

// ufbx.c:12356-12386 `ufbxi_push_element_size`
///
/// # Safety
/// - `info` addresses a live, initialized `ufbxi_element_info`.
/// - `size` is the size of the element struct C's `type_name` names for
///   `type_`. The element allocation is sized from `size` ALONE
///   (`aligned_size`, ufbx.c:12358) while the header records `type_`
///   (ufbx.c:12370), and finalize later casts that allocation to the struct
///   `type_` names and writes through it — a `size` smaller than that struct
///   turns those writes into out-of-bounds writes.
/// - `info->name`, `info->props` and `info->dom_node` are stored into the
///   element BY POINTER (ufbx.c:12373-12375) and are read for as long as the
///   scene lives, `name.data` past `name.length` (`strcmp` in
///   `ufbxi_cmp_name_element_less`, ufbx.c:18638, and every C-ABI reader of the
///   public `ufbx_string`). So `name.data` must be NUL-terminated and, with
///   `props` and `dom_node`, must stay live and unmoved for the scene's
///   lifetime — pooled strings and uc-owned buffers.
#[inline(never)]
#[must_use]
pub(crate) fn push_element_size(
    uc: &Context,
    info: &ElementInfoView,
    size: usize,
    type_: ElementType,
) -> *mut Element {
    ufbx_assert!(size >= size_of::<Element>());

    // C-parity: `~0x7u` in `(size + 7u) & ~0x7u` is an `unsigned int`
    // (0xFFFFFFF8) zero-extended to `size_t`, so the mask also clears the upper
    // 32 bits. Unreachable in practice (`size` is always a `sizeof`), ported
    // verbatim anyway.
    let aligned_size: usize = size.wrapping_add(7) & (!0x7u32 as usize);

    let typed_id: u32 = uc.tmp_typed_element_offsets_at(type_ as usize).num_items() as u32;
    // C: `uint32_t element_id = uc->num_elements++;` — post-increment yields
    // the OLD value.
    let element_id: u32 = uc.num_elements();
    uc.set_num_elements(uc.num_elements().wrapping_add(1));

    ufbxi_check_return!(
        uc,
        !uc.tmp_typed_element_offsets_at(type_ as usize)
            .push_copy_fast_ref(&uc.tmp_element_byte_offset())
            .is_null(),
        core::ptr::null_mut(),
        "((size_t*)ufbxi_push_size_copy_fast((&uc->tmp_typed_element_offsets[type]), sizeof(size_t), (1), (&uc->tmp_element_byte_offset)))"
    );
    ufbxi_check_return!(
        uc,
        !uc.tmp_element_offsets_view()
            .push_copy_fast_ref(&uc.tmp_element_byte_offset())
            .is_null(),
        core::ptr::null_mut(),
        "((size_t*)ufbxi_push_size_copy_fast((&uc->tmp_element_offsets), sizeof(size_t), (1), (&uc->tmp_element_byte_offset)))"
    );
    ufbxi_check_return!(
        uc,
        // The copy only READS the source slot, so a temporary holding the same
        // id stands in for C's `&info->fbx_id`.
        !uc.tmp_element_fbx_ids_view()
            .push_copy_fast_ref(&info.fbx_id())
            .is_null(),
        core::ptr::null_mut(),
        "((uint64_t*)ufbxi_push_size_copy_fast((&uc->tmp_element_fbx_ids), sizeof(uint64_t), (1), (&info->fbx_id)))"
    );
    uc.set_tmp_element_byte_offset(uc.tmp_element_byte_offset().wrapping_add(aligned_size));

    let elem: *mut Element =
        uc.tmp_elements_view().push_zero::<u64>(aligned_size / 8) as *mut Element;
    ufbxi_check_return!(uc, !elem.is_null(), core::ptr::null_mut(), "elem");
    // C: `elem->props = info->props;` is a struct memcpy; `Props` is not `Copy`
    // (it holds an `Option<Ref<Props>>`) but has no drop glue, so the bitwise
    // duplicate `info.props()` yields stores without double-free.
    // SAFETY: `elem` is the fresh non-null zeroed push result checked above,
    // sized to hold an `ufbx_element` header, so each projection addresses a
    // live, properly aligned field of its own.
    let elem_view: &View<Element> = unsafe { View::<Element>::from_ptr(elem) };
    elem_view.set_type(type_);
    elem_view.set_element_id(element_id);
    elem_view.set_typed_id(typed_id);
    elem_view.set_name(info.name());
    elem_view.props().write_value(info.props());
    elem_view.set_dom_node(info.dom_node());

    if let Some(p_element_id) = uc.p_element_id_view() {
        p_element_id.write_value(element_id);
    }

    ufbxi_check_return!(
        uc,
        !uc.tmp_element_ptrs_view().push_copy_fast_ref(&elem).is_null(),
        core::ptr::null_mut(),
        "((ufbx_element**)ufbxi_push_size_copy_fast((&uc->tmp_element_ptrs), sizeof(ufbx_element*), (1), (&elem)))"
    );

    ufbxi_check_return!(
        uc,
        insert_fbx_id(uc, info.fbx_id(), element_id).is_ok(),
        core::ptr::null_mut(),
        "ufbxi_insert_fbx_id(uc, info->fbx_id, element_id)"
    );

    elem
}

// ufbx.c:12388-12418 `ufbxi_push_synthetic_element_size`
///
/// # Safety
/// `name` stays a raw pointer: it is null or NUL-terminated, and the pointer
/// ITSELF is stored in `elem->name.data`, whose bytes are read past
/// `name.length` — at minimum the terminator, by `ufbxi_cmp_name_element_less`
/// (`strcmp`, ufbx.c:18638) and by every C-ABI reader of the public
/// NUL-terminated `ufbx_string`. A `&[u8]` parameter would narrow the escaping
/// pointer's provenance to the `strlen` run and could not carry the
/// scene-long lifetime either: the bytes must stay live and unmoved for as
/// long as the scene. `size` must be the size of the element struct `type_`
/// selects (the `ufbxi_push_synthetic_element` macro's `sizeof(type_name)`).
#[inline(never)]
#[must_use]
pub(crate) fn push_synthetic_element_size(
    uc: &Context,
    p_fbx_id: &ScalarView<u64>,
    node: Option<&NodeView>,
    name: String,
    size: usize,
    type_: ElementType,
) -> *mut Element {
    // C-parity: `~0x7u` in `(size + 7u) & ~0x7u` is an `unsigned int`
    // (0xFFFFFFF8) zero-extended to `size_t`, so the mask also clears the upper
    // 32 bits. Unreachable in practice (`size` is always a `sizeof`), ported
    // verbatim anyway.
    let aligned_size: usize = size.wrapping_add(7) & (!0x7u32 as usize);

    let typed_id: u32 = uc.tmp_typed_element_offsets_at(type_ as usize).num_items() as u32;
    let element_id: u32 = uc.num_elements();
    uc.set_num_elements(uc.num_elements().wrapping_add(1));

    ufbxi_check_return!(
        uc,
        !uc.tmp_typed_element_offsets_at(type_ as usize)
            .push_copy_fast_ref(&uc.tmp_element_byte_offset())
            .is_null(),
        core::ptr::null_mut(),
        "((size_t*)ufbxi_push_size_copy_fast((&uc->tmp_typed_element_offsets[type]), sizeof(size_t), (1), (&uc->tmp_element_byte_offset)))"
    );
    ufbxi_check_return!(
        uc,
        !uc.tmp_element_offsets_view()
            .push_copy_fast_ref(&uc.tmp_element_byte_offset())
            .is_null(),
        core::ptr::null_mut(),
        "((size_t*)ufbxi_push_size_copy_fast((&uc->tmp_element_offsets), sizeof(size_t), (1), (&uc->tmp_element_byte_offset)))"
    );
    uc.set_tmp_element_byte_offset(uc.tmp_element_byte_offset().wrapping_add(aligned_size));

    ufbx_assert!(size >= size_of::<Element>());
    let elem: *mut Element =
        uc.tmp_elements_view().push_zero::<u64>(aligned_size / 8) as *mut Element;
    ufbxi_check_return!(uc, !elem.is_null(), core::ptr::null_mut(), "elem");
    // SAFETY: `elem` is the fresh non-null zeroed push result checked above,
    // sized to hold an `ufbx_element` header — a live, arena-owned slot in uc's
    // `tmp_elements` buffer, which only appends, so it stays alive, unmoved and
    // write-capable for the rest of this call.
    let elem_view: &View<Element> = unsafe { View::<Element>::from_ptr(elem) };

    elem_view.set_type(type_);
    elem_view.set_element_id(element_id);
    elem_view.set_typed_id(typed_id);
    elem_view.set_dom_node(get_dom_node(uc, node));
    if !name.data.is_null() {
        elem_view.set_name(View::<String, Const>::from_ref(&name).c_str());
    }

    ufbxi_check_return!(
        uc,
        !uc.tmp_element_ptrs_view().push_copy_fast_ref(&elem).is_null(),
        core::ptr::null_mut(),
        "((ufbx_element**)ufbxi_push_size_copy_fast((&uc->tmp_element_ptrs), sizeof(ufbx_element*), (1), (&elem)))"
    );

    p_fbx_id.set(push_synthetic_id(uc));

    ufbxi_check_return!(
        uc,
        !uc.tmp_element_fbx_ids_view()
 .push_copy_fast_ref(&p_fbx_id.get())
        .is_null(),
        core::ptr::null_mut(),
        "((uint64_t*)ufbxi_push_size_copy_fast((&uc->tmp_element_fbx_ids), sizeof(uint64_t), (1), (p_fbx_id)))"
    );
    ufbxi_check_return!(
        uc,
        insert_fbx_id(uc, p_fbx_id.get(), element_id).is_ok(),
        core::ptr::null_mut(),
        "ufbxi_insert_fbx_id(uc, *p_fbx_id, element_id)"
    );

    elem
}

// ufbx.c:12420 `#define ufbxi_push_element(uc, info, type_name, type_enum)`
//
// `type_enum` is `T::TYPE`. The element is returned as a view over its slot in
// `uc`'s `tmp_elements`, which only appends until the load is torn down.
#[inline(always)]
#[must_use]
pub(crate) fn push_element<'a, T: ElementKind>(
    uc: &'a Context,
    info: &View<ElementInfo, Mut>,
) -> Option<&'a View<T>> {
    let elem: *mut T =
        ufbxi_maybe_null!(push_element_size(uc, info, size_of::<T>(), T::TYPE) as *mut T);
    // SAFETY: non-null, it is the zeroed `size_of::<T>()`-byte slot just pushed.
    unsafe { View::<T>::from_ptr_opt(elem) }
}

// ufbx.c:12421 `#define ufbxi_push_synthetic_element(uc, p_fbx_id, node, name, type_name, type_enum)`
///
/// # Safety
/// `name` stays a raw pointer for the reason `push_synthetic_element_size`
/// documents: it is null or NUL-terminated, the pointer ITSELF is stored in
/// `elem->name.data`, and its bytes must stay live and unmoved for as long as
/// the scene.
#[inline(always)]
#[must_use]
pub(crate) fn push_synthetic_element<'a, T: ElementKind>(
    uc: &'a Context,
    p_fbx_id: &ScalarView<u64>,
    node: Option<&NodeView>,
    name: String,
) -> Option<&'a View<T>> {
    // SAFETY: `name` is null or NUL-terminated and its bytes are the caller's
    // interned/pooled string, live for the scene — the pointer is passed
    // through unnarrowed because the element stores it; `T` is the element
    // struct of `T::TYPE` (`ElementKind`) — `push_synthetic_element_size`'s
    // contract. A non-null result is the zeroed `size_of::<T>()`-byte slot just
    // pushed on `uc`'s append-only `tmp_elements`.
    unsafe {
        View::<T>::from_ptr_opt(ufbxi_maybe_null!(push_synthetic_element_size(
            uc,
            p_fbx_id,
            node,
            name,
            size_of::<T>(),
            T::TYPE
        ) as *mut T))
    }
}

// ufbx.c:12423-12431 `ufbxi_connect_oo`
#[inline(never)]
pub(crate) fn connect_oo(uc: &Context, src: u64, dst: u64) -> Result<(), Fail> {
    let conn = uc.tmp_connections_view().push_one::<TmpConnection>();
    ufbxi_check!(uc, conn.is_some(), "conn");
    conn.unwrap().write_value(TmpConnection {
        src,
        dst,
        dst_prop: EMPTY_STRING.0,
        src_prop: EMPTY_STRING.0,
    });
    Ok(())
}

// ufbx.c:12433-12442 `ufbxi_connect_op`
#[inline(never)]
pub(crate) fn connect_op(uc: &Context, src: u64, dst: u64, prop: String) -> Result<(), Fail> {
    let conn = uc.tmp_connections_view().push_one::<TmpConnection>();
    ufbxi_check!(uc, conn.is_some(), "conn");
    conn.unwrap().write_value(TmpConnection {
        src,
        dst,
        src_prop: EMPTY_STRING.0,
        dst_prop: prop,
    });
    Ok(())
}

// ufbx.c:12444-12453 `ufbxi_connect_pp`
#[inline(never)]
pub(crate) fn connect_pp(
    uc: &Context,
    src: u64,
    dst: u64,
    src_prop: String,
    dst_prop: String,
) -> Result<(), Fail> {
    let conn = uc.tmp_connections_view().push_one::<TmpConnection>();
    ufbxi_check!(uc, conn.is_some(), "conn");
    conn.unwrap().write_value(TmpConnection {
        src,
        dst,
        src_prop,
        dst_prop,
    });
    Ok(())
}

// Synthetic property names are interned static byte runs: the stored pointer
// carries their identity and remains live with the resulting scene property.
// Their first in-run NUL supplies C's `strlen` result; four preceding bytes are
// required for the property key.
#[inline(always)]
fn synthetic_name_length(name: &'static [u8]) -> usize {
    name.iter()
        .position(|&c| c == b'\0')
        .expect("synthetic property name must contain NUL")
}

// ufbx.c:12455-12467 `ufbxi_init_synthetic_int_prop`
#[inline(never)]
pub(crate) fn init_synthetic_int_prop(
    dst: &mut Prop,
    name: &'static [u8],
    value: i64,
    type_: PropType,
) {
    let dst = PropView::from_mut(dst);
    dst.set_type(type_);
    let length: usize = synthetic_name_length(name);
    dst.set_name(String::from_static(name, length));
    dst.value_vec4_view().set_x(value as Real);
    dst.set_flags(PropFlags::from_raw(
        PropFlags::SYNTHETIC.raw() | PropFlags::VALUE_REAL.raw() | PropFlags::VALUE_INT.raw(),
    ));
    dst.set_value_int(value);
    dst.set_value_str(EMPTY_STRING.0);
    assert!(
        length >= 4,
        "synthetic property name must be at least four bytes"
    );
    dst.set_internal_key(get_name_key(&name[..4]));
}

// ufbx.c:12469-12481 `ufbxi_init_synthetic_real_prop`
#[inline(never)]
pub(crate) fn init_synthetic_real_prop(
    dst: &mut Prop,
    name: &'static [u8],
    value: Real,
    type_: PropType,
) {
    dst.type_ = type_;
    dst.name.data = name.as_ptr();
    dst.name.length = synthetic_name_length(name);
    // C-parity: bare `(int64_t)` cast on a float operand — `as` (saturating),
    // per PORTING.md "Integer semantics".
    dst.value_vec4.x = value;
    dst.flags = PropFlags::from_raw(PropFlags::SYNTHETIC.raw() | PropFlags::VALUE_REAL.raw());
    dst.value_int = value as i64;
    dst.value_str.data = EMPTY_CHAR.as_ptr();

    assert!(
        dst.name.length >= 4,
        "synthetic property name must be at least four bytes"
    );
    dst._internal_key = get_name_key(&name[..4]);
}

// ufbx.c:12483-12495 `ufbxi_init_synthetic_vec3_prop`
#[inline(never)]
pub(crate) fn init_synthetic_vec3_prop(
    dst: &PropView,
    name: &'static [u8],
    value: &Vec3,
    type_: PropType,
) {
    dst.set_type(type_);
    dst.name_view()
        .set(String::from_static(name, synthetic_name_length(name)));
    // C: `dst->value_vec3 = *value;` writes only x/y/z of the value union.
    dst.value_vec4_view().xyz_view().set_vec3(*value);
    dst.set_flags(PropFlags::from_raw(
        PropFlags::SYNTHETIC.raw() | PropFlags::VALUE_VEC3.raw(),
    ));
    // C: `ufbxi_f64_to_i64(dst->value_real)` — `ufbx_real` argument promoted to
    // the `double` parameter.
    let value_real: Real = dst.value_vec4_view().x();
    dst.set_value_int(f64_to_i64(as_f64!(value_real)));
    dst.value_str_view().set(EMPTY_STRING.0);

    assert!(
        dst.name_view().length() >= 4,
        "synthetic property name must be at least four bytes"
    );
    dst.set_internal_key(get_name_key(&name[..4]));
}

// ufbx.c:12497-12509 `ufbxi_set_own_prop_vec3_uniform`
#[inline(never)]
pub(crate) fn set_own_prop_vec3_uniform(props: &PropsView, name: &[u8], value: Real) {
    // C: `ufbx_props local_props = *props;` — struct memcpy; `Props` is not
    // `Copy` but has no drop glue.
    let mut local_props: Props = props.copied();
    local_props.defaults = None;
    // `name` is the interned static run itself — `find_prop`'s
    // pointer-identity carrier (its length is never read).
    let prop: Option<&PropView> =
        crate::native::parse::find_prop(PropsView::from_mut(&mut local_props), name);
    if let Some(prop) = prop {
        prop.set_value_vec4(Vec4 {
            x: value,
            y: value,
            z: value,
            w: 0.0,
        });
        // C-parity: bare `(int64_t)` cast on a float operand (saturating `as`).
        prop.set_value_int(value as i64);
    }
    // `local_props` is a bitwise copy sharing the original's pointers; forgetting it
    // documents that this copy must not be dropped as an owner (defensive against a
    // future `Drop`), even though the type currently has no drop glue.
}

// ufbx.c:12511-12514 `ufbxi_node_extra`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct NodeExtra {
    pub geometry_helper_id: u32,
    pub scale_helper_id: u32,
}

crate::native::zeroed::zeroable_struct! {
    NodeExtra { geometry_helper_id, scale_helper_id }
}

view_fields! {
    NodeExtra {
        geometry_helper_id set_geometry_helper_id: u32,
        scale_helper_id set_scale_helper_id: u32,
    }
}

impl ElementExtra for UfbxNode {
    type Extra = NodeExtra;
}

// ufbx.c:12516-12550 `ufbxi_setup_geometry_transform_helper`
#[inline(never)]
pub(crate) fn setup_geometry_transform_helper(
    uc: &Context,
    node: &View<UfbxNode, Mut>,
    node_fbx_id: u64,
) -> Result<(), Fail> {
    let node_props: &PropsView = node.element().props();
    let geo_translation: Vec3 = find_vec3(node_props, &sp::GeometricTranslation, 0.0, 0.0, 0.0);
    let geo_rotation: Vec3 = find_vec3(node_props, &sp::GeometricRotation, 0.0, 0.0, 0.0);
    let geo_scaling: Vec3 = find_vec3(node_props, &sp::GeometricScaling, 1.0, 1.0, 1.0);
    if !is_vec3_zero(geo_translation) || !is_vec3_zero(geo_rotation) || !is_vec3_one(geo_scaling) {
        // C: `uint64_t geo_fbx_id;` — written by `ufbxi_push_synthetic_element`
        // before any read; zero-initialized here (no upstream `ufbxi_uninit` marker).
        let mut geo_fbx_id: u64 = 0;
        // SAFETY: `geo_fbx_id` is an unaliased local the callee writes, the
        // helper name is uc's own NUL-terminated option string, and `UfbxNode`
        // is the element struct for `ElementType::Node`.
        let geo_node: Option<&View<UfbxNode>> = push_synthetic_element::<UfbxNode>(
            uc,
            ScalarView::from_mut(&mut geo_fbx_id),
            None,
            // SAFETY: `ufbxi_load_imp()` interned the option before parsing.
            unsafe {
                uc.opts_view()
                    .geometry_transform_helper_name_view()
                    .interned()
            },
        );
        ufbxi_check!(uc, geo_node.is_some(), "geo_node");
        let geo_node: &View<UfbxNode> = geo_node.unwrap();
        ufbxi_check!(
            uc,
            !uc.tmp_node_ids_view()
 .push_copy_ref(&geo_node.element().element_id())
            .is_null(),
            "((uint32_t*)ufbxi_push_size_copy((&uc->tmp_node_ids), sizeof(uint32_t), (1), (&geo_node->element.element_id)))"
        );
        // C: `geo_node->element.dom_node = node->element.dom_node;` — pointer
        // copy; `Option<Ref<T>>` is niche-packed to a bare pointer.
        geo_node.element().set_dom_node(node.element().dom_node());

        let props = uc.result_view().push_zero_run::<Prop>(3);
        ufbxi_check!(uc, props.is_some(), "props");
        let props = props.unwrap();

        init_synthetic_vec3_prop(
            props.at(0),
            &sp::Lcl_Rotation,
            &geo_rotation,
            PropType::Rotation,
        );
        init_synthetic_vec3_prop(
            props.at(1),
            &sp::Lcl_Scaling,
            &geo_scaling,
            PropType::Scaling,
        );
        init_synthetic_vec3_prop(
            props.at(2),
            &sp::Lcl_Translation,
            &geo_translation,
            PropType::Translation,
        );

        // C writes `data` then `count`; the pair is published as one list
        // descriptor so no reader can observe a mismatched run.
        geo_node.element().props().props_view().set_run(props);

        node.set_has_geometry_transform(true);
        geo_node.set_is_geometry_transform_helper(true);

        connect_oo(uc, geo_fbx_id, node_fbx_id)?;
        uc.set_has_geometry_transform_nodes(true);

        let extra: Option<&View<NodeExtra>> = push_element_extra(uc, node);
        ufbxi_check!(uc, extra.is_some(), "extra");
        extra
            .unwrap()
            .set_geometry_helper_id(geo_node.element().element_id());
    }

    Ok(())
}

// ufbx.c:12552-12555 `ufbxi_scale_helper_prop`
#[repr(C)]
pub(crate) struct ScaleHelperProp {
    // C: `const char *name` — a borrow of the interned `ufbxi_*` static, which
    // `ufbxi_find_prop` matches by ADDRESS.
    pub name: &'static [u8],
    pub default_value: Vec3,
}

// ufbx.c:12557-12562 `ufbxi_scale_helper_props`
static SCALE_HELPER_PROPS: [ScaleHelperProp; 4] = [
    ScaleHelperProp {
        name: &sp::GeometricRotation,
        default_value: Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
    },
    ScaleHelperProp {
        name: &sp::GeometricScaling,
        default_value: Vec3 {
            x: 1.0,
            y: 1.0,
            z: 1.0,
        },
    },
    ScaleHelperProp {
        name: &sp::GeometricTranslation,
        default_value: Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
    },
    ScaleHelperProp {
        name: &sp::Lcl_Scaling,
        default_value: Vec3 {
            x: 1.0,
            y: 1.0,
            z: 1.0,
        },
    },
];

// ufbx.c:12564-12603 `ufbxi_setup_scale_helper`
#[inline(never)]
pub(crate) fn setup_scale_helper(
    uc: &Context,
    node: &View<UfbxNode, Mut>,
    node_fbx_id: u64,
) -> Result<(), Fail> {
    // C: `uint64_t scale_fbx_id;` — written by `ufbxi_push_synthetic_element`
    // before any read; zero-initialized here (no upstream `ufbxi_uninit` marker).
    let mut scale_fbx_id: u64 = 0;
    // SAFETY: `scale_fbx_id` is an unaliased local the callee writes, the
    // helper name is uc's own NUL-terminated option string, and `UfbxNode` is
    // the element struct for `ElementType::Node`.
    let scale_node: Option<&View<UfbxNode>> = push_synthetic_element::<UfbxNode>(
        uc,
        ScalarView::from_mut(&mut scale_fbx_id),
        None,
        // SAFETY: `ufbxi_load_imp()` interned the option before parsing.
        unsafe { uc.opts_view().scale_helper_name_view().interned() },
    );
    ufbxi_check!(uc, scale_node.is_some(), "scale_node");
    let scale_node: &View<UfbxNode> = scale_node.unwrap();
    ufbxi_check!(
        uc,
        // C copies the four `element_id` bytes out of the element; reading the
        // leaf and pushing a copy of that value stores the same bytes.
        !uc.tmp_node_ids_view()
            .push_copy_ref(&scale_node.element().element_id())
            .is_null(),
        "((uint32_t*)ufbxi_push_size_copy((&uc->tmp_node_ids), sizeof(uint32_t), (1), (&scale_node->element.element_id)))"
    );
    // C: `scale_node->element.dom_node = node->element.dom_node;` — pointer
    // copy; `Option<Ref<T>>` is niche-packed to a bare pointer.
    scale_node.element().set_dom_node(node.element().dom_node());

    // SAFETY: `scale_node` views the fresh non-null element checked above,
    // which lives in the element arena and outlives this scene's nodes — the
    // storage-lifetime half of `to_ref`'s contract.
    node.set_scale_helper(Some(unsafe { scale_node.to_ref() }));
    scale_node.set_is_scale_helper(true);

    connect_oo(uc, scale_fbx_id, node_fbx_id)?;
    uc.set_has_scale_helper_nodes(true);

    let extra: Option<&View<NodeExtra>> = push_element_extra(uc, node);
    ufbxi_check!(uc, extra.is_some(), "extra");
    extra
        .unwrap()
        .set_scale_helper_id(scale_node.element().element_id());

    let max_props: usize = SCALE_HELPER_PROPS.len();
    let helper_props = uc.result_view().push_run::<Prop>(max_props);
    ufbxi_check!(uc, helper_props.is_some(), "helper_props");
    let helper_props = helper_props.unwrap();

    let mut num_props: usize = 0;
    // C: `ufbx_props props_copy = node->props;` — struct memcpy.
    let mut props_copy: Props = node.element().props().copied();
    props_copy.defaults = None;
    let mut i: usize = 0;
    while i < max_props {
        let hp: &ScaleHelperProp = &SCALE_HELPER_PROPS[i];
        let src_prop: &PropView = match find_prop(PropsView::from_mut(&mut props_copy), hp.name) {
            Some(prop) => prop,
            None => {
                i += 1;
                continue;
            }
        };

        helper_props.write_at(num_props, src_prop.copied());
        num_props += 1;
        // C: `src_prop->value_vec3 = hp->default_value;`
        let default_value: Vec3 = hp.default_value;
        src_prop
            .value_vec4_view()
            .xyz_view()
            .set_vec3(default_value);
        // C-parity: bare `(int64_t)` cast on a float operand (saturating `as`).
        src_prop.set_value_int(src_prop.value_vec4_view().x() as i64);
        i += 1;
    }
    // `props_copy` is a bitwise copy sharing the original's pointers; forgetting it
    // documents that this copy must not be dropped as an owner (defensive against a
    // future `Drop`), even though the type currently has no drop glue.

    // `helper_props` is the result-buffer run whose first `num_props` entries
    // were filled in above; the C's field-write order is kept.
    let scale_props = scale_node.element().props().props_view();
    scale_props.set_run(helper_props.subrun(0, num_props));

    Ok(())
}

// ufbx.c:12605-12631 `ufbxi_read_model`
#[inline(never)]
pub(crate) fn read_model(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    ufbxi_ignore!(node);
    let elem_node: Option<&View<UfbxNode>> = push_element::<UfbxNode>(uc, info);
    ufbxi_check!(uc, elem_node.is_some(), "elem_node");
    let elem_node: &View<UfbxNode> = elem_node.unwrap();
    ufbxi_check!(
        uc,
        !uc.tmp_node_ids_view()
 .push_copy_ref(&elem_node.element().element_id())
        .is_null(),
        "((uint32_t*)ufbxi_push_size_copy((&uc->tmp_node_ids), sizeof(uint32_t), (1), (&elem_node->element.element_id)))"
    );

    let inherit_type: i64 = find_int(elem_node.element().props(), &sp::InheritType, -1);
    match inherit_type {
        // RrSs
        0 => elem_node.set_original_inherit_mode(InheritMode::ComponentwiseScale),
        // Rrs
        2 => elem_node.set_original_inherit_mode(InheritMode::IgnoreParentScale),
        _ => {}
    }

    if uc.opts_view().inherit_mode_handling() == InheritModeHandling::Preserve {
        elem_node.set_inherit_mode(elem_node.original_inherit_mode());
    } else if uc.opts_view().inherit_mode_handling() == InheritModeHandling::Ignore {
        elem_node.set_original_inherit_mode(InheritMode::Normal);
        elem_node.set_inherit_mode(InheritMode::Normal);
    }

    Ok(())
}

// ufbx.c:12633-12639 `ufbxi_read_element`
///
/// # Safety
/// `push_element_size`'s contract, passed straight through: `info` addresses a
/// live `ufbxi_element_info` whose escaping `name`/`props`/`dom_node` outlive
/// the scene, and `size` is the size of the element struct for `type_`.
#[inline(never)]
pub(crate) fn read_element<T: ElementKind>(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    ufbxi_ignore!(node);
    let elem: Option<&View<T>> = push_element::<T>(uc, info);
    ufbxi_check!(uc, elem.is_some(), "elem");
    Ok(())
}
// ufbx.c:12641-12657 `ufbxi_read_unknown`
// `node_name` is the interned run itself: its pointer is stored into
// `unknown->super_type.data` (the pointer-identity carrier) and its length is
// measured by `strlen`, exactly as C does.
//
// # Safety
// `node_name` must be NUL-terminated within its own run — `strlen` walks it
// from `node_name.as_ptr()`, an obligation `&[u8]` does not carry.
#[inline(never)]
pub(crate) fn read_unknown(
    uc: &Context,
    node: &NodeView,
    element: &View<ElementInfo, Mut>,
    type_: String,
    sub_type: String,
    node_name: String,
) -> Result<(), Fail> {
    ufbxi_ignore!(node);
    let unknown: Option<&View<Unknown>> = push_element::<Unknown>(uc, element);
    ufbxi_check!(uc, unknown.is_some(), "unknown");
    let unknown: &View<Unknown> = unknown.unwrap();
    unknown.set_type(type_);
    unknown.set_sub_type(sub_type);
    unknown.set_super_type(node_name);

    // `type`, `sub_type` and `node_name` are raw strings so they may need to be sanitized.
    push_string_place_str(uc.string_pool_view(), unknown.type_view(), false)?;
    push_string_place_str(uc.string_pool_view(), unknown.sub_type_view(), false)?;
    push_string_place_str(uc.string_pool_view(), unknown.super_type_view(), false)?;

    Ok(())
}

// ufbx.c:12659-12662 `typedef struct { ufbx_vertex_vec3 elem; uint32_t index; } ufbxi_tangent_layer;`
#[repr(C)]
pub(crate) struct TangentLayer {
    pub elem: VertexVec3,
    pub index: u32,
}

// Navigation surface over a tmp-stack tangent/bitangent layer slot: `elem()`
// is the by-value C struct assignment (`uv_set->vertex_bitangent = layer->elem`),
// `elem_view()` the in-place projection for the `exists` read and `elem_raw()`
// the address-of-parity projection the vertex-element reader writes through.
#[allow(dead_code)]
impl<M: Mode> View<TangentLayer, M> {
    #[inline(always)]
    pub(crate) fn elem(&self) -> VertexVec3 {
        view_read_shared!(self, elem)
    }
    #[inline(always)]
    pub(crate) fn elem_view(&self) -> &View<VertexVec3, M> {
        view_project!(self, elem)
    }
    #[inline(always)]
    pub(crate) fn index(&self) -> u32 {
        view_read_shared!(self, index)
    }
}

#[allow(dead_code)]
impl View<TangentLayer> {
    #[inline(always)]
    pub(crate) fn set_index(&self, value: u32) {
        view_write!(self, index, value)
    }
    #[inline(always)]
    pub(crate) fn elem_raw(&self) -> *mut VertexVec3 {
        view_raw_mut!(self, elem)
    }
}

// ufbx.c:12664 `static ufbx_real ufbxi_zero_element[8] = { 0 };`
// C-parity: the C datum is NOT `const` — its address is stored into
// `attrib->values.data` (a non-const `ufbx_real *`), so the port needs an
// interior-mutable static rather than a plain immutable one. Nothing ever
// writes through it. `Sync` wrapper as for `EMPTY_STRING` in `native::api`.
#[repr(transparent)]
struct ZeroElement(core::cell::UnsafeCell<[Real; 8]>);
unsafe impl Sync for ZeroElement {}
static ZERO_ELEMENT: ZeroElement = ZeroElement(core::cell::UnsafeCell::new([0.0; 8]));

// Sentinel pointers used for zero/sequential index buffers
// ufbx.c:12666-12668 `ufbxi_sentinel_index_zero` / `ufbxi_sentinel_index_consecutive`
// (compared by ADDRESS, never dereferenced through the attribute; the payload
// values are debug tells).
pub(crate) static SENTINEL_INDEX_ZERO: [u32; 1] = [100000000];
pub(crate) static SENTINEL_INDEX_CONSECUTIVE: [u32; 1] = [123456789];

/// C: `list.data = (uint32_t*)ufbxi_sentinel_index_*; list.count = count;`
///
/// # Safety
/// The list must not be read before `ufbxi_finalize_scene()` patches it to the shared
/// index run, whose size (`max_zero_indices` or `max_consecutive_indices`) must cover
/// `count`.
#[inline(always)]
pub(crate) unsafe fn set_sentinel(list: &ListView<u32>, sentinel: &'static [u32; 1], count: usize) {
    // SAFETY: fn contract; only the address is used until the list is patched.
    unsafe {
        list.set_data(sentinel.as_ptr());
        list.set_count(count);
    }
}

// ufbx.c:12670-12694 `ufbxi_fix_index`
#[inline(never)]
pub(crate) fn fix_index(
    uc: &Context,
    p_dst: &View<u32>,
    index: u32,
    one_past_max_val: usize,
) -> Result<(), Fail> {
    match uc.opts_view().index_error_handling() {
        IndexErrorHandling::Clamp => {
            ufbxi_check!(uc, one_past_max_val > 0);
            ufbxi_check!(
                uc,
                one_past_max_val <= u32::MAX as usize,
                "one_past_max_val <= UINT32_MAX"
            );
            p_dst.write_value((one_past_max_val as u32).wrapping_sub(1));
            ufbxi_check!(
                uc,
                ufbxi_warnf!(uc, WarningType::IndexClamped, "Clamped index").is_ok(),
                "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_INDEX_CLAMPED, ~0u, \"Clamped index\")"
            );
        }
        IndexErrorHandling::NoIndex => {
            p_dst.write_value(NO_INDEX);
        }
        IndexErrorHandling::AbortLoading => {
            // C-parity: `one_past_max_val` is a `size_t` passed through `%u`,
            // which reads an `unsigned int` — the low 32 bits on the oracle
            // targets. The `as u32` narrowing reproduces that exactly.
            ufbxi_fmt_err_info!(
                Some(uc.error_view()),
                "%u (max %u)",
                index,
                (if one_past_max_val != 0 {
                    one_past_max_val - 1
                } else {
                    0
                }) as u32
            );
            ufbxi_fail_msg!(uc, "UFBX_INDEX_ERROR_HANDLING_ABORT_LOADING", "Bad index");
            // C: no `break` here — `ufbxi_fail_msg()` returns, so the
            // fallthrough into `UNSAFE_IGNORE` below is unreachable.
        }
        IndexErrorHandling::UnsafeIgnore => {
            p_dst.write_value(index);
        }
        // C `default:` — unreachable in Rust because the match above is
        // exhaustive over the enum, but kept for diff parity.
        #[allow(unreachable_patterns)]
        _ => {
            ufbxi_unreachable!("Unhandled index_error_handling");
            return Err(Fail::unrecorded());
        }
    }

    Ok(())
}

// ufbx.c:12696-12732 `ufbxi_check_indices`
/// # Safety
/// `indices` must address `num_indices` initialized `u32`s and be writable when
/// `owns_indices` is true. `dst.count()` must equal `num_indexers`. Any input
/// run published without copying must stay live and unmoved with `dst`.
#[inline(never)]
pub(crate) fn check_indices(
    uc: &Context,
    dst: &ListView<u32>,
    indices: Run<'_, u32>,
    owns_indices: bool,
    num_indexers: usize,
    num_elems: usize,
) -> Result<(), Fail> {
    let mut indices = indices;
    let mut num_indices = indices.len();
    let mut owns_indices = owns_indices;

    // If the indices are truncated extend them with `UFBX_NO_INDEX`, the following normalization pass
    // will handle them the same way as other out-of-bounds indices.
    if num_indices < num_indexers {
        let new_indices: Option<Run<'_, u32>> = uc.result_view().push_run::<u32>(num_indexers);
        ufbxi_check!(uc, new_indices.is_some(), "new_indices");
        let new_indices = new_indices.unwrap();

        new_indices.subrun(0, num_indices).copy_from(indices);
        for i in num_indices..num_indexers {
            new_indices.write_at(i, NO_INDEX);
        }

        indices = new_indices;
        num_indices = num_indexers;
        owns_indices = true;
    }

    // Normalize out-of-bounds indices to `invalid_index`
    for i in 0..num_indices {
        let ix: u32 = indices.copy_at(i);
        if ix as usize >= num_elems {
            // If the indices refer to an external buffer we need to
            // allocate a separate buffer for them
            if !owns_indices {
                let new_indices = uc.result_view().push_copy_run(indices);
                ufbxi_check!(uc, new_indices.is_some(), "indices");
                indices = new_indices.unwrap();
                owns_indices = true;
            }
            let p_dst: &View<u32> = indices.at(i);
            fix_index(uc, p_dst, ix, num_elems)?;
        }
    }

    dst.set_run(indices.subrun(0, num_indexers));

    Ok(())
}

// ufbx.c:12734-12737 `ufbx_static_assert(vertex_{real,vec2,vec3,vec4}_size, ...)`
const _: () = assert!(size_of::<VertexReal>() == size_of::<VertexAttrib>());
const _: () = assert!(size_of::<VertexVec2>() == size_of::<VertexAttrib>());
const _: () = assert!(size_of::<VertexVec3>() == size_of::<VertexAttrib>());
const _: () = assert!(size_of::<VertexVec4>() == size_of::<VertexAttrib>());

// ufbx.c:12739-12743 `ufbxi_warn_polygon_mapping`
//
// `data_name` and `mapping` stay raw: they feed the two `%s` conversions and
// nothing else, so the printf scans each to its terminator and neither a
// length nor a provenance-carrying borrow expresses that obligation
// (PORTING.md "Fn boundaries take borrows, not raw pointers" names printf
// `%s` as the case where an honest `unsafe fn` beats a safe signature over a
// slice the callee still walks past).
//
// # Safety
// `data_name` and `mapping` must each point at a NUL-terminated run — a
// string-pool-interned name, a `ufbxi_*` name constant or the empty literal —
// readable from the pointer through its terminator.
#[inline(never)]
pub(crate) fn warn_polygon_mapping(
    uc: &Context,
    data_name: &[u8],
    mapping: String,
) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        ufbxi_warnf!(
            uc,
            WarningType::MissingPolygonMapping,
            "Ignoring geometry '%s' with bad mapping mode '%s'",
            data_name,
            View::<String, Const>::from_ref(&mapping).bytes(),
        )
        .is_ok(),
        "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_MISSING_POLYGON_MAPPING, ~0u, \"Ignoring geometry '%s' with bad mapping mode '%s'\", data_name, mapping)"
    );
    Ok(())
}

// Navigation surface over a `ufbx_void_list` field — the type-erased sibling of
// `View<List<T>>`. The generator emits list views for the typed `ufbx_*_list`
// members only, so `ufbx_vertex_attrib.values` gets its accessors by hand.
#[allow(dead_code)]
impl<M: Mode> View<VoidList, M> {
    #[inline(always)]
    pub(crate) fn data(&self) -> *mut c_void {
        view_read_shared!(self, data)
    }
    #[inline(always)]
    pub(crate) fn count(&self) -> usize {
        view_read_shared!(self, count)
    }
}

#[allow(dead_code)]
impl View<VoidList> {
    #[inline(always)]
    pub(crate) fn set_data(&self, value: *mut c_void) {
        view_write!(self, data, value)
    }
    #[inline(always)]
    pub(crate) fn set_count(&self, value: usize) {
        view_write!(self, count, value)
    }
}

// In-place projection of the untyped value list, which the generated
// `View<VertexAttrib, M>` surface reaches only as a raw pointer (`values_raw`).
impl<M: Mode> View<VertexAttrib, M> {
    #[inline(always)]
    pub(crate) fn values_view(&self) -> &View<VoidList, M> {
        view_project!(self, values)
    }
}

// ufbx.c:12745-12930 `ufbxi_read_vertex_element`
//
// `data_name` / `index_name` / `w_name` are the interned name runs themselves:
// their POINTERS are the identity keys `ufbxi_find_array` matches on, and
// `data_name` / `w_name` additionally reach the `%s` conversions of the warning
// formats. `w_name` is `Option` for C's nullable `w_name`.
//
// # Safety
// `data_name` and `w_name` must be NUL-terminated within their own run — the
// `%s` conversions walk them from `as_ptr()`, an obligation `&[u8]` does not
// carry.
#[inline(never)]
pub(crate) fn read_vertex_element(
    uc: &Context,
    mesh: &View<Mesh>,
    node: &NodeView,
    attrib: &View<VertexAttrib>,
    data_name: &[u8],
    index_name: &[u8],
    w_name: Option<&[u8]>,
    data_type: u8,
    num_components: usize,
) -> Result<(), Fail> {
    // C: `ufbx_real **p_dst_data = (ufbx_real**)&attrib->values.data;` — the
    // destination is the attribute's own `values.data` slot, reached in place;
    // the `ufbx_real**` cast survives at the two writes through it below.
    let p_dst_data: &View<VoidList> = attrib.values_view();

    let data: Option<&View<ValueArray>> = find_array(node, data_name.as_ptr(), data_type);
    let indices: Option<&View<ValueArray>> = find_array(node, index_name.as_ptr(), b'i');

    if !uc.opts_view().strict() {
        if data.is_none() {
            return Ok(());
        }
    }

    ufbxi_check!(uc, data.is_some(), "data");
    let data: &View<ValueArray> = data.unwrap();
    ufbxi_check!(
        uc,
        data.size() % num_components == 0,
        "data->size % num_components == 0"
    );

    let num_elems: usize = data.size() / num_components;

    // HACK: If there's no elements at all keep the attribute as NULL
    // TODO: Strict mode for this?
    if num_elems == 0 {
        return Ok(());
    }

    ufbxi_check!(
        uc,
        num_elems > 0 && num_elems < i32::MAX as usize,
        "num_elems > 0 && num_elems < INT32_MAX"
    );

    attrib.set_exists(true);

    // C: `const char *mapping = "";` — an anonymous empty literal, never
    // pointer-equal to any interned `ufbxi_*` name constant.
    let mut mapping: String = EMPTY_STRING.0;
    if let Some(got) = find_val1::<Checked<String>>(node, sp::MappingInformationType.as_ptr()) {
        mapping = got.0;
    }

    attrib
        .values_view()
        .set_count(if num_elems != 0 { num_elems } else { 1 });

    // Data array is always used as-is, if empty set the data to a global
    // zero buffer so invalid zero index can point to some valid data.
    // The zero data is offset by 4 elements to accommodate for invalid index (-1)
    if num_elems > 0 {
        p_dst_data.set_data(data.data() as *mut Real as *mut c_void);
    } else {
        // SAFETY: `ZERO_ELEMENT` is a static 8-`Real` buffer, so offsetting by
        // 4 stays inside it.
        let zero: *mut Real = unsafe { (ZERO_ELEMENT.0.get() as *mut Real).add(4) };
        p_dst_data.set_data(zero as *mut c_void);
    }

    // HACK: Some old exporters seem to use ByPolygon to mean ByPolygonVertex,
    // it should be quite safe to remap this
    if mapping.data == sp::ByPolygon.as_ptr() {
        let num_indices: usize = if let Some(indices) = indices {
            indices.size()
        } else {
            num_elems
        };
        if num_indices == mesh.num_indices() {
            mapping = String::from_static(&sp::ByPolygonVertex, sp::ByPolygonVertex.len() - 1);
        }
    }

    if let Some(indices) = indices {
        let num_indices: usize = indices.size();
        // The `'i'` array's payload is a run of `size` `u32`s.
        let index_data: Run<'_, u32> = indices.data_run::<u32>();

        if mapping.data == sp::ByPolygonVertex.as_ptr() {
            // Indexed by polygon vertex: We can use the provided indices directly.
            check_indices(
                uc,
                attrib.indices_view(),
                index_data,
                true,
                mesh.num_indices(),
                num_elems,
            )?;
        } else if mapping.data == sp::ByVertex.as_ptr() || mapping.data == sp::ByVertice.as_ptr() {
            // Indexed by vertex: Follow through the position index mapping to get the final indices.
            let new_index_data = uc.result_view().push_run::<u32>(mesh.num_indices());
            ufbxi_check!(uc, new_index_data.is_some(), "new_index_data");
            let new_index_data = new_index_data.unwrap();

            // `vertex_indices` is the mesh's own initialized list; the loop
            // reads it through the bounded list accessor and writes only the
            // disjoint fresh `new_index_data` run, whose length is exactly the
            // `mesh.num_indices()` the loop counts to.

            for i in 0..mesh.num_indices() {
                let ix: u32 = mesh.vertex_indices_view().copy_at(i);
                if (ix as usize) < num_indices {
                    new_index_data.write_at(i, index_data.copy_at(ix as usize));
                } else {
                    let p_dst: &View<u32> = new_index_data.at(i);
                    fix_index(uc, p_dst, ix, num_elems)?;
                }
            }

            check_indices(
                uc,
                attrib.indices_view(),
                new_index_data,
                true,
                mesh.num_indices(),
                num_elems,
            )?;
            attrib.set_unique_per_vertex(true);
        } else if mapping.data == sp::ByPolygon.as_ptr() {
            // Indexed by polygon: Generate new indices based on polygons
            let new_index_data = uc.result_view().push_run::<u32>(mesh.num_indices());
            ufbxi_check!(uc, new_index_data.is_some(), "new_index_data");
            let new_index_data = new_index_data.unwrap();

            let num_faces: usize = mesh.num_faces();
            // `faces` is the mesh's own initialized list; the loop reads it
            // through the bounded list accessor and writes only the disjoint
            // fresh `new_index_data` run.

            for face_ix in 0..num_faces {
                let face: Face = mesh.faces_view().copy_at(face_ix);
                let mut index: u32 = NO_INDEX;
                if face_ix < num_indices {
                    index = index_data.copy_at(face_ix);
                }
                if index as usize >= num_elems {
                    let invalid_index = index;
                    let p_dst: &View<u32> = View::<u32, Mut>::from_mut(&mut index);
                    fix_index(uc, p_dst, invalid_index, num_elems)?;
                }
                for i in 0..face.num_indices as usize {
                    new_index_data.write_at(face.index_begin as usize + i, index);
                }
            }

            attrib.indices_view().set_run(new_index_data);
        } else if mapping.data == sp::AllSame.as_ptr() {
            // Indexed by all same: ??? This could be possibly used for making
            // holes with invalid indices, but that seems really fringe.
            // Just use the shared zero index buffer for this.
            uc.set_max_zero_indices(max_sz(uc.max_zero_indices(), mesh.num_indices()));
            // SAFETY: the 1-element sentinel is only a tag: `max_zero_indices`
            // was just raised to cover this list's `mesh.num_indices()` count,
            // and `patch_index_pointer` replaces the sentinel with that
            // zero-filled result buffer before any element is read.
            unsafe {
                set_sentinel(
                    attrib.indices_view(),
                    &SENTINEL_INDEX_ZERO,
                    mesh.num_indices(),
                )
            };
            attrib.set_unique_per_vertex(true);
        } else {
            attrib.set_zero();
            warn_polygon_mapping(uc, data_name, mapping)?;
            return Ok(());
        }
    } else {
        if mapping.data == sp::ByPolygonVertex.as_ptr() {
            // Direct by polygon index: Use shared consecutive array if there's enough
            // elements, otherwise use a unique truncated consecutive index array.
            if num_elems >= mesh.num_indices() {
                uc.set_max_consecutive_indices(max_sz(
                    uc.max_consecutive_indices(),
                    mesh.num_indices(),
                ));
                // SAFETY: the 1-element sentinel is only a tag:
                // `max_consecutive_indices` was just raised to cover this
                // list's `mesh.num_indices()` count, and `patch_index_pointer`
                // replaces the sentinel with that consecutive result buffer
                // before any element is read.
                unsafe {
                    set_sentinel(
                        attrib.indices_view(),
                        &SENTINEL_INDEX_CONSECUTIVE,
                        mesh.num_indices(),
                    )
                };
            } else {
                let index_data = uc.result_view().push_run::<u32>(mesh.num_indices());
                ufbxi_check!(uc, index_data.is_some(), "index_data");
                let index_data = index_data.unwrap();
                for i in 0..mesh.num_indices() {
                    index_data.write_at(i, i as u32);
                }
                check_indices(
                    uc,
                    attrib.indices_view(),
                    index_data,
                    true,
                    mesh.num_indices(),
                    num_elems,
                )?;
            }
        } else if mapping.data == sp::ByVertex.as_ptr() || mapping.data == sp::ByVertice.as_ptr() {
            // Direct by vertex: We can re-use the position indices..
            check_indices(
                uc,
                attrib.indices_view(),
                Run::from_list(mesh.vertex_position().indices_view()),
                false,
                mesh.num_indices(),
                num_elems,
            )?;
            attrib.set_unique_per_vertex(true);
        } else if mapping.data == sp::ByPolygon.as_ptr() {
            // Direct by polygon: Generate new indices based on polygons
            let new_index_data = uc.result_view().push_run::<u32>(mesh.num_indices());
            ufbxi_check!(uc, new_index_data.is_some(), "new_index_data");
            let new_index_data = new_index_data.unwrap();

            let num_faces: u32 = mesh.num_faces() as u32;
            // `faces` is the mesh's own initialized list; the loop reads it
            // through the bounded list accessor and writes only the disjoint
            // fresh `new_index_data` run.
            for face_ix in 0..num_faces {
                let face: Face = mesh.faces_view().copy_at(face_ix as usize);
                for i in 0..face.num_indices as usize {
                    new_index_data.write_at(face.index_begin as usize + i, face_ix);
                }
            }

            check_indices(
                uc,
                attrib.indices_view(),
                new_index_data,
                true,
                mesh.num_indices(),
                num_elems,
            )?;
        } else if mapping.data == sp::AllSame.as_ptr() {
            // Direct by all same: This cannot fail as the index list is just zero.
            uc.set_max_zero_indices(max_sz(uc.max_zero_indices(), mesh.num_indices()));
            // SAFETY: the 1-element sentinel is only a tag: `max_zero_indices`
            // was just raised to cover this list's `mesh.num_indices()` count,
            // and `patch_index_pointer` replaces the sentinel with that
            // zero-filled result buffer before any element is read.
            unsafe {
                set_sentinel(
                    attrib.indices_view(),
                    &SENTINEL_INDEX_ZERO,
                    mesh.num_indices(),
                )
            };
            attrib.set_unique_per_vertex(true);
        } else {
            attrib.set_zero();
            warn_polygon_mapping(uc, data_name, mapping)?;
            return Ok(());
        }
    }

    if uc.opts_view().retain_vertex_attrib_w() {
        if let Some(w_name) = w_name {
            let w_data: Option<&View<ValueArray>> = find_array(node, w_name.as_ptr(), b'r');
            if let Some(w_data) = w_data {
                if w_data.size() == num_elems {
                    attrib.values_w_view().set_run(w_data.data_run::<Real>());
                } else {
                    ufbxi_check!(
                        uc,
                        ufbxi_warnf!(
                            uc,
                            WarningType::BadVertexWAttribute,
                            "Bad W array size %s=%zu, %s=%zu",
                            w_name,
                            w_data.size(),
                            data_name,
                            num_elems,
                        )
                        .is_ok(),
                        "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_BAD_VERTEX_W_ATTRIBUTE, ~0u, \"Bad W array size %s=%zu, %s=%zu\", w_name, w_data->size, data_name, num_elems)"
                    );
                }
            }
        }
    }

    Ok(())
}

// ufbx.c:12932-12964 `ufbxi_read_truncated_array`
/// # Safety
/// `fmt` must select array elements with the same size, alignment and value
/// validity as `T`. The source array payload, or the result-buffer copy made
/// here, must remain live and unmoved for every later use of `dst`. `name`
/// must point at a NUL-terminated run (it feeds the warnings' `%s`).
#[inline(never)]
pub(crate) fn read_truncated_array<T: ArrayElem + crate::native::zeroed::Zeroable>(
    uc: &Context,
    dst: &ListView<T>,
    node: &NodeView,
    name: &'static [u8],
    fmt: u8,
    size: usize,
) -> Result<(), Fail> {
    let arr: Option<&View<ValueArray>> = find_array(node, name.as_ptr(), fmt);
    let Some(arr) = arr else {
        ufbxi_check!(
            uc,
            ufbxi_warnf!(
                uc,
                WarningType::MissingGeometryData,
                "Missing geometry data: %s",
                name,
            )
            .is_ok(),
            "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_MISSING_GEOMETRY_DATA, ~0u, \"Missing geometry data: %s\", name)"
        );
        return Ok(());
    };

    let mut data: Run<'_, T> = arr.data_run::<T>();
    if arr.size() < size {
        ufbxi_check!(
            uc,
            ufbxi_warnf!(
                uc,
                WarningType::TruncatedArray,
                "Truncated array: %s",
                name
            )
            .is_ok(),
            "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_TRUNCATED_ARRAY, ~0u, \"Truncated array: %s\", name)"
        );

        let new_data = uc.result_view().push_run::<T>(size);
        ufbxi_check!(uc, new_data.is_some(), "new_data");
        let new_data = new_data.unwrap();
        new_data.subrun(0, data.len()).copy_from(data);
        // Extend the array with the last element if possible
        if data.len() > 0 {
            let first_elem: T = data.copy_at(data.len() - 1);
            for i in data.len()..size {
                new_data.write_at(i, first_elem);
            }
        } else {
            for elem in new_data.iter() {
                elem.set_zero();
            }
        }
        data = new_data;
    }

    dst.set_run(data.subrun(0, size));
    Ok(())
}

// ufbx.c:12966-13001 `ufbxi_get_truncated_int_array`
// C's `ufbx_uint32_list *dst` out-param is the returned value.
/// Fetch an `'i'` array as `size` values, extending a short one. The result is
/// empty with a null `data` when the array is missing; otherwise it addresses
/// `size` initialized values in the parse buffer.
///
/// # Safety
/// `name` must point at a NUL-terminated run (it feeds the warnings' `%s`). The
/// result lives in `uc`'s temporary parse buffers: it must be read before they
/// are next cleared.
#[inline(never)]
pub(crate) fn get_truncated_int_array<'a>(
    uc: &'a Context,
    node: &'a NodeView,
    name: &'static [u8],
    size: usize,
) -> Result<Run<'a, u32, Const>, Fail> {
    let arr: Option<&View<ValueArray>> = find_array(node, name.as_ptr(), b'i');
    let Some(arr) = arr else {
        ufbxi_check!(
            uc,
            ufbxi_warnf!(
                uc,
                WarningType::MissingGeometryData,
                "Missing geometry data: %s",
                name,
            )
            .is_ok(),
            "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_MISSING_GEOMETRY_DATA, ~0u, \"Missing geometry data: %s\", name)"
        );
        return Ok(Run::<u32>::empty().as_const());
    };

    let data: Run<'a, u32, Const> = arr.run::<u32>();
    if arr.size() < size {
        ufbxi_check!(
            uc,
            ufbxi_warnf!(
                uc,
                WarningType::TruncatedArray,
                "Truncated array: %s",
                name
            )
            .is_ok(),
            "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_TRUNCATED_ARRAY, ~0u, \"Truncated array: %s\", name)"
        );

        let new_data = uc.tmp_parse_view().push_run::<u32>(size);
        ufbxi_check!(uc, new_data.is_some(), "dst->data");
        let new_data = new_data.unwrap();
        new_data.subrun(0, data.len()).copy_from(data);
        if data.len() > 0 {
            let last: u32 = data.copy_at(data.len() - 1);
            for i in data.len()..size {
                new_data.write_at(i, last);
            }
        } else {
            for elem in new_data.iter() {
                elem.set_zero();
            }
        }
        Ok(new_data.as_const())
    } else {
        Ok(data.subrun(0, size))
    }
}
// ufbx.c:13003-13008 `ufbxi_uv_set_less`
#[inline(never)]
pub(crate) fn uv_set_less(a: &View<UvSet, Const>, b: &View<UvSet, Const>) -> bool {
    a.index() < b.index()
}

// ufbx.c:13010-13015 `ufbxi_color_set_less`
#[inline(never)]
pub(crate) fn color_set_less(a: &View<ColorSet, Const>, b: &View<ColorSet, Const>) -> bool {
    a.index() < b.index()
}

// ufbx.c:13017-13022 `ufbxi_sort_uv_sets`
#[inline(never)]
pub(crate) fn sort_uv_sets(uc: &Context, sets: Run<'_, UvSet>) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(sets.len() * size_of::<UvSet>()),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbx_uv_set)))"
    );
    stable_sort_run(32, sets, uc.tmp_arr_run(), uv_set_less);
    Ok(())
}

// ufbx.c:13024-13029 `ufbxi_sort_color_sets`
#[inline(never)]
pub(crate) fn sort_color_sets(uc: &Context, sets: Run<'_, ColorSet>) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(sets.len() * size_of::<ColorSet>()),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbx_color_set)))"
    );
    stable_sort_run(32, sets, uc.tmp_arr_run(), color_set_less);
    Ok(())
}

// ufbx.c:13031-13035 `ufbxi_blend_offset`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct BlendOffset {
    pub vertex: u32,
    pub position_offset: Vec3,
    pub normal_offset: Vec3,
}
view_fields! {
    BlendOffset {
        vertex set_vertex: u32,
        position_offset set_position_offset: Vec3,
        normal_offset set_normal_offset: Vec3,
    }
}

// ufbx.c:13037-13042 `ufbxi_blend_offset_less`
#[inline(never)]
pub(crate) fn blend_offset_less(
    a: &View<BlendOffset, Const>,
    b: &View<BlendOffset, Const>,
) -> bool {
    a.copied().vertex < b.copied().vertex
}

// ufbx.c:13044-13049 `ufbxi_sort_blend_offsets`
#[inline(never)]
pub(crate) fn sort_blend_offsets(uc: &Context, offsets: Run<'_, BlendOffset>) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(offsets.len() * size_of::<BlendOffset>()),
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbxi_blend_offset)))"
    );
    stable_sort_run(16, offsets, uc.tmp_arr_run(), blend_offset_less);
    Ok(())
}

// ufbx.c:13051-13116 `ufbxi_read_shape`
#[inline(never)]
pub(crate) fn read_shape(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let node_vertices = find_child(node, sp::Vertices.as_ptr());
    let node_indices = find_child(node, sp::Indexes.as_ptr());
    let node_normals = find_child(node, sp::Normals.as_ptr());
    if node_vertices.is_none() || node_indices.is_none() {
        return Ok(());
    }
    let node_vertices: &NodeView = node_vertices.unwrap();
    let node_indices: &NodeView = node_indices.unwrap();

    let shape: Option<&View<BlendShape>> = push_element::<BlendShape>(uc, info);
    ufbxi_check!(uc, shape.is_some(), "shape");
    let shape: &View<BlendShape> = shape.unwrap();

    if uc.opts_view().ignore_geometry() {
        return Ok(());
    }

    let vertices: Option<&View<ValueArray>> = get_array(node_vertices, b'r');
    let indices: Option<&View<ValueArray>> = get_array(node_indices, b'i');

    ufbxi_check!(
        uc,
        vertices.is_some() && indices.is_some(),
        "vertices && indices"
    );
    let vertices: &View<ValueArray> = vertices.unwrap();
    let indices: &View<ValueArray> = indices.unwrap();
    ufbxi_check!(uc, vertices.size() % 3 == 0, "vertices->size % 3 == 0");
    ufbxi_check!(
        uc,
        indices.size() == vertices.size() / 3,
        "indices->size == vertices->size / 3"
    );

    let num_offsets: usize = indices.size();
    shape.set_num_offsets(num_offsets);

    shape
        .position_offsets_view()
        .set_run(vertices.data_run::<Vec3>());
    shape
        .offset_vertices_view()
        .set_run(indices.data_run::<u32>());

    if let Some(node_normals) = node_normals {
        let normals: Option<&View<ValueArray>> = get_array(node_normals, b'r');
        ufbxi_check!(
            uc,
            normals.is_some_and(|normals| normals.size() == vertices.size()),
            "normals && normals->size == vertices->size"
        );
        // The check above returned unless `normals` is a live descriptor whose
        // `'r'` payload matches `vertices`, i.e. `num_offsets` `ufbx_vec3`s.
        let normals: &View<ValueArray> = normals.unwrap();
        shape
            .normal_offsets_view()
            .set_run(normals.data_run::<Vec3>());
    }

    // Sort the blend shape vertices only if absolutely necessary
    let mut sorted: bool = true;
    for i in 1..num_offsets {
        // `offset_vertices` is the `num_offsets`-long index run published
        // above, so both bounded reads are in bounds.
        let offset_vertices = shape.offset_vertices_view();
        if offset_vertices.copy_at(i - 1) > offset_vertices.copy_at(i) {
            sorted = false;
            break;
        }
    }

    if !sorted {
        let offset_run = uc.tmp_stack_view().push_run::<BlendOffset>(num_offsets);
        ufbxi_check!(uc, offset_run.is_some(), "offsets");
        let offset_run = offset_run.unwrap();

        for i in 0..num_offsets {
            // The `shape` lists were published above over the parse-tree
            // payloads of `num_offsets` entries each, so the bounded reads are
            // in bounds; `at(i)` bounds the destination slot in the fresh run.
            // C: the three fields are assigned in this order, and
            // `normal_offset` is left untouched without a `Normals` node.

            let dst: &View<BlendOffset> = offset_run.at(i);
            dst.set_vertex(shape.offset_vertices_view().copy_at(i));
            dst.set_position_offset(shape.position_offsets_view().copy_at(i));
            if node_normals.is_some() {
                dst.set_normal_offset(shape.normal_offsets_view().copy_at(i));
            }
        }

        sort_blend_offsets(uc, offset_run)?;

        for i in 0..num_offsets {
            // The `shape` lists carry the same `num_offsets` count as the run,
            // and they point into the parse tree's own mutable array payloads,
            // so `at(i)` writes back through their original provenance.

            let src: &View<BlendOffset> = offset_run.at(i);
            shape.offset_vertices_view().at(i).write_value(src.vertex());
            shape
                .position_offsets_view()
                .at(i)
                .write_value(src.position_offset());
            if node_normals.is_some() {
                shape
                    .normal_offsets_view()
                    .at(i)
                    .write_value(src.normal_offset());
            }
        }
        uc.tmp_stack_view().pop_discard::<BlendOffset>(num_offsets);
    }

    Ok(())
}

// Rust-port infrastructure (not a ufbx.c section): the read surface the
// per-element readers need on a `ufbxi_element_info` they receive as a view —
// the FBX id leaf, and the name and property table as sub-views.
pub(crate) type ElementInfoView = View<ElementInfo>;

impl ElementInfoView {
    #[inline(always)]
    pub(crate) fn fbx_id(&self) -> u64 {
        view_read!(self, fbx_id)
    }
    #[inline(always)]
    pub(crate) fn name(&self) -> String {
        view_read!(self, name)
    }
    /// The property table BY VALUE — C's `elem->props = info->props;` struct
    /// assignment. `Props` is not `Copy` (it holds an `Option<Ref<Props>>`) but
    /// has no drop glue, so the bitwise duplicate is the ported memcpy.
    #[inline(always)]
    pub(crate) fn props(&self) -> Props {
        view_read!(self, props)
    }
    #[inline(always)]
    pub(crate) fn dom_node(&self) -> Option<Ref<crate::generated::DomNode>> {
        view_read!(self, dom_node)
    }
    #[inline(always)]
    pub(crate) fn props_view(&self) -> &PropsView {
        view_project!(self, props)
    }
    #[inline(always)]
    pub(crate) fn name_view(&self) -> &StringView {
        view_project!(self, name)
    }
}

// ufbx.c:13118-13178 `ufbxi_read_synthetic_blend_shapes`
#[inline(never)]
pub(crate) fn read_synthetic_blend_shapes(
    uc: &Context,
    node: &NodeView,
    info: &ElementInfoView,
) -> Result<(), Fail> {
    let mut deformer: Option<&View<BlendDeformer>> = None;
    let mut deformer_fbx_id: u64 = 0;

    // C: `ufbxi_for (ufbxi_node, n, node->children, node->num_children)`
    let children = node.children_iter();
    for n in children {
        if n.name() != sp::Shape.as_ptr() {
            continue;
        }

        // C: `ufbx_string name;` — fully written by `ufbxi_get_val1` before any
        // read; zero-initialized here (no upstream `ufbxi_uninit` marker).
        let name: String = ufbxi_check_some!(
            uc,
            get_val1::<Checked<String>>(n),
            "ufbxi_get_val1(n, \"S\", &name)"
        )
        .0;

        if deformer.is_none() {
            deformer = push_synthetic_element::<BlendDeformer>(
                uc,
                ScalarView::from_mut(&mut deformer_fbx_id),
                Some(n),
                name,
            );
            ufbxi_check!(uc, deformer.is_some(), "deformer");
            connect_oo(uc, deformer_fbx_id, info.fbx_id())?;
        }

        let mut channel_fbx_id: u64 = 0;
        let channel: Option<&View<BlendChannel>> = push_synthetic_element::<BlendChannel>(
            uc,
            ScalarView::from_mut(&mut channel_fbx_id),
            Some(n),
            name,
        );
        ufbxi_check!(uc, channel.is_some(), "channel");
        let channel: &View<BlendChannel> = channel.unwrap();

        // C: `ufbx_real_list weight_list = { NULL, 0 };`
        let weight_list: List<Real> = crate::native::zeroed::zeroed();
        ufbxi_check!(
            uc,
            !uc.tmp_full_weights_view()
                .push_copy_ref(&weight_list)
                .is_null(),
            "((ufbx_real_list*)ufbxi_push_size_copy((&uc->tmp_full_weights), sizeof(ufbx_real_list), (1), (&weight_list)))"
        );

        let num_shape_props: usize = 1;
        let shape_props = uc.result_view().push_zero_run::<Prop>(num_shape_props);
        ufbxi_check!(uc, shape_props.is_some(), "shape_props");
        let shape_props = shape_props.unwrap();
        let shape_prop = shape_props.at(0);
        shape_prop.set_name(String::from_static(
            &sp::DeformPercent,
            sp::DeformPercent.len() - 1,
        ));
        shape_prop.set_internal_key(get_name_key(&sp::DeformPercent));
        shape_prop.set_type(PropType::Number);
        shape_prop.value_vec4_view().set_x(0.0 as Real);
        shape_prop.set_value_str(EMPTY_STRING.0);
        shape_prop.set_value_blob(EMPTY_BLOB.0);

        let self_prop: Option<&PropView> = find_prop_len(
            info.props_view(),
            View::<String, Const>::from_ref(&name).bytes(),
        );
        if self_prop.is_some_and(|prop| {
            prop.type_() == PropType::Number || prop.type_() == PropType::Integer
        }) {
            // `is_some_and` above guarantees `self_prop` is `Some`.
            shape_prop
                .value_vec4_view()
                .set_x(self_prop.unwrap().value_vec4().x);
            connect_pp(uc, info.fbx_id(), channel_fbx_id, name, shape_prop.name())?;
        } else if uc.version() < 6000 {
            connect_pp(uc, info.fbx_id(), channel_fbx_id, name, shape_prop.name())?;
        }

        channel.element().set_name(name);
        channel.element().props().props_view().set_run(shape_props);

        // C: `ufbxi_element_info shape_info = { 0 };`
        let mut shape_info: ElementInfo = crate::native::zeroed::zeroed();

        shape_info.fbx_id = push_synthetic_id(uc);
        shape_info.name = name;
        shape_info.dom_node = get_dom_node(uc, Some(n));

        read_shape(uc, n, View::<ElementInfo, Mut>::from_mut(&mut shape_info))?;

        connect_oo(uc, channel_fbx_id, deformer_fbx_id)?;
        connect_oo(uc, shape_info.fbx_id, channel_fbx_id)?;
    }

    Ok(())
}

// ufbx.c:13180-13258 `ufbxi_process_indices`
#[inline(never)]
pub(crate) fn process_indices(uc: &Context, mesh: &View<Mesh>) -> Result<(), Fail> {
    // The mesh header describes the mutable polygon-index run installed by the
    // reader; deriving the carrier here keeps its count tied to
    // `mesh->num_indices` and preserves null-with-zero.
    let index_list = mesh.vertex_indices_view();
    let index_data = Run::from_list(index_list);

    // Count the number of faces and allocate the index list
    // Indices less than zero (~actual_index) ends a polygon
    let mut num_total_faces: usize = 0;
    // C: `ufbxi_for (uint32_t, p_ix, index_data, mesh->num_indices)`
    let mut index_ix: usize = 0;
    while index_ix < index_data.len() {
        num_total_faces =
            num_total_faces.wrapping_add(if (index_list.copy_at(index_ix) as i32) < 0 {
                1usize
            } else {
                0usize
            });
        index_ix += 1;
    }
    let faces = uc.result_view().push_run::<Face>(num_total_faces);
    ufbxi_check!(uc, faces.is_some(), "mesh->faces.data");
    let faces = faces.unwrap();

    let mut num_triangles: usize = 0;
    let mut max_face_triangles: usize = 0;
    let mut num_bad_faces: [usize; 3] = [0; 3];

    let mut face_ix: usize = 0;
    let mut face_begin_ix: usize = 0;
    // C: `ufbxi_for (uint32_t, p_ix, index_data, mesh->num_indices)`
    let mut index_ix: usize = 0;
    while index_ix < index_data.len() {
        let mut ix: u32 = index_list.copy_at(index_ix);
        // Un-negate final indices of polygons
        if (ix as i32) < 0 {
            ix = !ix;
            index_data.write_at(index_ix, ix);
            let num_indices: u32 = (index_ix - face_begin_ix + 1) as u32;
            faces.write_at(
                face_ix,
                Face {
                    index_begin: face_begin_ix as u32,
                    num_indices,
                },
            );
            if num_indices >= 3 {
                num_triangles = num_triangles.wrapping_add((num_indices - 2) as usize);
                max_face_triangles = max_sz(max_face_triangles, (num_indices - 2) as usize);
            } else {
                num_bad_faces[num_indices as usize] =
                    num_bad_faces[num_indices as usize].wrapping_add(1);
            }
            face_ix += 1;
            face_begin_ix = index_ix + 1;
        }
        ufbxi_check!(
            uc,
            (ix as usize) < mesh.num_vertices(),
            "(size_t)ix < mesh->num_vertices"
        );
        index_ix += 1;
    }

    mesh.vertex_position().indices_view().set_run(index_data);
    mesh.set_num_faces(to_size(face_ix as isize));
    mesh.faces_view().set_run(faces.subrun(0, mesh.num_faces()));
    mesh.set_num_triangles(num_triangles);
    mesh.set_max_face_triangles(max_face_triangles);
    mesh.set_num_empty_faces(num_bad_faces[0]);
    mesh.set_num_point_faces(num_bad_faces[1]);
    mesh.set_num_line_faces(num_bad_faces[2]);

    let vertex_first_index = uc.result_view().push_run::<u32>(mesh.num_vertices());
    ufbxi_check!(
        uc,
        vertex_first_index.is_some(),
        "mesh->vertex_first_index.data"
    );
    mesh.vertex_first_index_view()
        .set_run(vertex_first_index.unwrap());

    // C: `ufbxi_for_list(uint32_t, p_vx_ix, mesh->vertex_first_index)`
    // The stored count/data pair is a checked result-arena run.
    let vertex_first_index_list = mesh.vertex_first_index_view();
    let vertex_first_index = Run::from_list(vertex_first_index_list);
    let mut vertex_ix: usize = 0;
    while vertex_ix < vertex_first_index.len() {
        vertex_first_index.write_at(vertex_ix, NO_INDEX);
        vertex_ix += 1;
    }

    {
        let num_vertices: usize = mesh.num_vertices();
        let mut ix: usize = 0;
        while ix < index_data.len() {
            let vx: u32 = index_list.copy_at(ix);
            if (vx as usize) < num_vertices {
                if vertex_first_index_list.copy_at(vx as usize) == NO_INDEX {
                    vertex_first_index.write_at(vx as usize, ix as u32);
                }
            } else {
                fix_index(uc, index_data.at(ix), vx, mesh.num_vertices())?;
            }
            ix += 1;
        }
    }

    // HACK(consecutive-faces): Prepare for finalize to re-use a consecutive/zero
    // index buffer for face materials..
    uc.set_max_zero_indices(max_sz(uc.max_zero_indices(), mesh.num_faces()));
    uc.set_max_consecutive_indices(max_sz(uc.max_consecutive_indices(), mesh.num_faces()));

    Ok(())
}

// ufbx.c:13260-13281 `ufbxi_patch_mesh_reals`
#[inline(never)]
pub(crate) fn patch_mesh_reals(mesh: &View<Mesh>) {
    mesh.vertex_position().set_value_reals(3);
    mesh.vertex_normal().set_value_reals(3);
    mesh.vertex_uv().set_value_reals(2);
    mesh.vertex_tangent().set_value_reals(3);
    mesh.vertex_bitangent().set_value_reals(3);
    mesh.vertex_color().set_value_reals(4);
    mesh.vertex_crease().set_value_reals(1);
    mesh.skinned_position().set_value_reals(3);
    mesh.skinned_normal().set_value_reals(3);

    // C: `ufbxi_nounroll ufbxi_for_list(ufbx_uv_set, set, mesh->uv_sets)`
    for set in Run::from_list(mesh.uv_sets_view()).iter() {
        set.vertex_uv().set_value_reals(2);
        set.vertex_tangent().set_value_reals(3);
        set.vertex_bitangent().set_value_reals(3);
    }

    // C: `ufbxi_nounroll ufbxi_for_list(ufbx_color_set, set, mesh->color_sets)`
    for set in Run::from_list(mesh.color_sets_view()).iter() {
        set.vertex_color().set_value_reals(4);
    }
}

// ufbx.c:13283-13285 `typedef struct { uint32_t id, index; } ufbxi_id_group;`
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct IdGroup {
    pub id: u32,
    pub index: u32,
}

crate::native::zeroed::zeroable_struct! {
    IdGroup { id, index }
}

// ufbx.c:13287-13292 `ufbxi_less_int32`
pub(crate) fn less_int32(a: &View<u32, Const>, b: &View<u32, Const>) -> bool {
    (a.copied() as i32) < (b.copied() as i32)
}

// ufbx.c:13294 `ufbx_static_assert(mesh_mat_point_faces, ...)`
const _: () = assert!(
    core::mem::offset_of!(MeshPart, num_point_faces)
        - core::mem::offset_of!(MeshPart, num_empty_faces)
        == size_of::<usize>()
);
// ufbx.c:13295 `ufbx_static_assert(mesh_mat_line_faces, ...)`
const _: () = assert!(
    core::mem::offset_of!(MeshPart, num_line_faces)
        - core::mem::offset_of!(MeshPart, num_empty_faces)
        == 2 * size_of::<usize>()
);

/// C: `part->face_indices.data[part->face_indices.count++] = index;`
#[inline(always)]
fn push_part_face(part: &View<MeshPart>, index: u32) {
    let list = part.face_indices_view();
    let count: usize = list.count();
    ufbx_assert!(count < part.num_faces());
    // SAFETY: the list starts out empty over a `num_faces`-long run of the shared
    // `face_indices` allocation, and `count` is still below that.
    unsafe {
        (list.data() as *mut u32).add(count).write(index);
        list.set_count(count + 1);
    }
}

// ufbx.c:13296-13306 `ufbxi_mesh_part_add_face`
#[inline(always)]
pub(crate) fn mesh_part_add_face(part: &View<MeshPart>, num_indices: u32) {
    part.set_num_faces(part.num_faces().wrapping_add(1));
    if num_indices >= 3 {
        part.set_num_triangles(
            part.num_triangles()
                .wrapping_add((num_indices - 2) as usize),
        );
    } else {
        // `num_empty/point/line_faces` are consecutive, see static asserts above.
        // cppcheck-suppress objectIndex
        // C-parity: indexing off one field into its two siblings (the static
        // asserts above pin the offsets); ported as pointer arithmetic from the
        // field address rather than a match on `num_indices`.
        // C: `(&part->num_empty_faces)[num_indices]++;`
        match num_indices {
            0 => part.set_num_empty_faces(part.num_empty_faces().wrapping_add(1)),
            1 => part.set_num_point_faces(part.num_point_faces().wrapping_add(1)),
            _ => part.set_num_line_faces(part.num_line_faces().wrapping_add(1)),
        }
    }
}

// C: `ufbxi_id_group seen_ids[1 << UFBXI_FACE_GROUP_HASH_BITS];`
const SEEN_IDS_COUNT: usize = 1usize << FACE_GROUP_HASH_BITS;

// ufbx.c:13308-13438 `ufbxi_assign_face_groups`
#[inline(never)]
pub(crate) fn assign_face_groups(
    buf: &BufView,
    error: &crate::native::error::ErrorView,
    mesh: &View<Mesh>,
    p_consecutive_indices: Option<&View<usize>>,
    retain_parts: bool,
) -> Result<(), Fail> {
    let num_faces: usize = mesh.num_faces();
    ufbxi_check_err!(error, num_faces > 0);
    ufbxi_check_err!(
        error,
        num_faces < u32::MAX as usize,
        "num_faces < UINT32_MAX"
    );
    ufbxi_check_err!(
        error,
        mesh.face_group().count == num_faces,
        "mesh->face_group.count == num_faces"
    );

    let ids = buf.push_run::<u32>(num_faces);
    ufbxi_check_err!(error, ids.is_some(), "ids");
    let ids = ids.unwrap();

    let mut num_ids: u32 = 0;

    // C declares `seen_ids` uninitialized and clears it with `memset()`.
    let mut seen_ids: [IdGroup; SEEN_IDS_COUNT] = crate::native::zeroed::zeroed();

    let mut seed: u32 = 2654435769u32;
    let mut rehash_threshold: u32 = 256;

    // The mesh's own `count`-long run of `uint32_t` group IDs, as per-element
    // scalar handles: C walks it three times (`ufbxi_for_list`), reading and
    // rewriting entries in place.
    let face_group: Run<'_, u32> = Run::from_list(mesh.face_group_view());

    // Loosely deduplicate group IDs
    // C: `ufbxi_for_list(uint32_t, p_id, mesh->face_group)`
    for p_id in face_group.iter() {
        let id: u32 = p_id.copied();
        let id_hash: u32 = id.wrapping_mul(seed) >> (32u32 - FACE_GROUP_HASH_BITS);
        let slot = &mut seen_ids[id_hash as usize];
        if slot.id != id || slot.index == 0 {
            slot.id = id;
            // C: `if (++seen_ids[id_hash].index > rehash_threshold)`
            slot.index = slot.index.wrapping_add(1);
            if slot.index > rehash_threshold {
                seed = seed.wrapping_mul(seed);
                rehash_threshold = rehash_threshold.wrapping_mul(2);
            }
            // C: `ids[num_ids++] = id;`
            ids.write_at(num_ids as usize, id);
            num_ids = num_ids.wrapping_add(1);
        }
    }

    let sorted_ids = ids.subrun(0, num_ids as usize);
    unstable_sort_run(sorted_ids, less_int32);

    // The written prefix of `ids`, as per-element scalar handles.

    let mut num_groups: usize = 0;
    let mut i: usize = 0;
    while i < num_ids as usize {
        let id: u32 = sorted_ids.copy_at(i);
        // C: `ids[num_groups++] = id;` — `num_groups <= i < num_ids` since it
        // advances at most once per outer iteration.
        sorted_ids.write_at(num_groups, id);
        num_groups += 1;
        // C: `do { i++; } while (i < num_ids && ids[i] == id);`
        loop {
            i += 1;
            if !(i < num_ids as usize && sorted_ids.copy_at(i) == id) {
                break;
            }
        }
    }

    // Allocate group info structs
    let group_views = buf.push_zero_run::<FaceGroup>(num_groups);
    ufbxi_check_err!(error, group_views.is_some(), "groups");
    let group_views = group_views.unwrap();
    let groups = group_views;
    let group_views = group_views.iter();

    // C: `for (size_t i = 0; i < num_groups; i++)` — `num_groups <= num_ids <=
    // num_faces`, so the zip stops at `num_groups`.
    for (group, id) in group_views.zip(sorted_ids.iter()) {
        group.set_id(id.copied() as i32);
        group.name_view().set(EMPTY_STRING.0);
    }

    // `groups` is the `num_groups`-long run pushed on `buf`.
    mesh.face_groups_view().set_run(groups);

    let mut parts: Option<Run<'_, MeshPart>> = None;
    if retain_parts {
        parts = buf.push_zero_run::<MeshPart>(num_groups);
        ufbxi_check_err!(error, parts.is_some(), "parts");
        // `parts` is the non-null `num_groups`-long run just pushed on `buf`.
        mesh.face_group_parts_view().set_run(parts.unwrap());
    }

    // Optimization: Use `consecutive_indices` for a single group
    // C: `if (p_consecutive_indices && num_groups == 1)` — the nullable slot's
    // presence is the `Option` discriminant, tested first as C short-circuits.
    if let Some(p_consecutive_indices) = p_consecutive_indices {
        if num_groups == 1 {
            for p_id in face_group.iter() {
                p_id.set_zero();
            }

            if let Some(parts) = parts {
                let part: &View<MeshPart> = parts.at(0);
                // SAFETY: the 1-element sentinel is only a tag: the caller's
                // `max_consecutive_indices` is raised to `num_faces` just
                // below, and finalize's `patch_index_pointer` on the single
                // part swaps the sentinel for that consecutive result buffer
                // before any element is read.
                unsafe {
                    set_sentinel(
                        part.face_indices_view(),
                        &SENTINEL_INDEX_CONSECUTIVE,
                        num_faces,
                    )
                };
                part.set_num_empty_faces(mesh.num_empty_faces());
                part.set_num_point_faces(mesh.num_point_faces());
                part.set_num_line_faces(mesh.num_line_faces());
                part.set_num_faces(num_faces);
                part.set_num_triangles(mesh.num_triangles());
            }

            p_consecutive_indices.write_value(max_sz(p_consecutive_indices.copied(), num_faces));
            return Ok(());
        }
    }

    seen_ids = crate::native::zeroed::zeroed();

    // Count faces and triangles per group and reassign IDs
    // C: `const ufbx_face *p_face = mesh->faces.data;` — advanced in lockstep
    // with the `face_group` walk below, whose count equals `num_faces`.
    let p_faces = Run::from_list(mesh.faces_view()).iter();
    // `face_groups` holds the `groups` run assigned above; `face_group_parts`
    // holds `parts` where `retain_parts` is set.
    let face_groups = mesh.face_groups_view();
    let part_list = mesh.face_group_parts_view();
    // C: `ufbxi_for_list(uint32_t, p_id, mesh->face_group)`
    for (p_id, p_face) in face_group.iter().zip(p_faces) {
        let id: u32 = p_id.copied();
        let id_hash: u32 = id.wrapping_mul(seed) >> (32u32 - FACE_GROUP_HASH_BITS);

        let num_indices: u32 = p_face.num_indices();

        let mut index: usize;
        if seen_ids[id_hash as usize].id == id && seen_ids[id_hash as usize].index > 0 {
            index = (seen_ids[id_hash as usize].index - 1) as usize;
            p_id.write_value(index as u32);
        } else {
            let signed_id: i32 = id as i32;
            index = usize::MAX;
            // C: `ufbxi_macro_lower_bound_eq(ufbx_face_group, 8, &index, groups,
            // 0, num_groups, ...)` — the search window is the whole `groups`
            // run, which `mesh->face_groups` was just set to. C leaves `index`
            // untouched on a miss.
            if let Some(found) =
                face_groups.lower_bound_eq(8, |a| a.id() < signed_id, |a| a.id() == signed_id)
            {
                index = found;
            }
            ufbx_assert!(index < num_groups);
            seen_ids[id_hash as usize].id = id;
            seen_ids[id_hash as usize].index = (index as u32).wrapping_add(1);
        }

        if parts.is_some() {
            // C: `ufbxi_mesh_part_add_face(&parts[index], num_indices);`
            mesh_part_add_face(part_list.at(index), num_indices);
        }

        p_id.write_value(index as u32);
    }

    let Some(parts) = parts else {
        return Ok(());
    };

    // Subdivide `ids` for per-group `face_indices`
    // C advances `face_indices` through `ids`; here it is the index into it.
    let mut face_indices: usize = 0;
    let mut part_index: u32 = 0;
    // C: `ufbxi_for(ufbx_mesh_part, part, parts, num_groups)`
    for part in parts.iter() {
        part.set_index(part_index);
        part_index = part_index.wrapping_add(1);
        // `face_indices` sub-divides the `num_faces`-long `ids` run, whose total
        // length is the sum of the parts' `num_faces`.
        part.face_indices_view()
            .set_run(ids.subrun(face_indices, part.num_faces()));
        part.face_indices_view().truncate(0);
        face_indices += part.num_faces();
    }
    ufbx_assert!(face_indices == num_faces);

    // Collect per-group faces
    let mut face_index: u32 = 0;
    // C: `ufbxi_for_list(uint32_t, p_id, mesh->face_group)`
    for p_id in face_group.iter() {
        // C: `ufbx_mesh_part *part = &parts[*p_id];` — the loop above rewrote
        // every entry to a group index below `num_groups`.
        push_part_face(part_list.at(p_id.copied() as usize), face_index);
        face_index = face_index.wrapping_add(1);
    }

    Ok(())
}

// ufbx.c:13440-13473 `ufbxi_update_face_groups`
#[inline(never)]
pub(crate) fn update_face_groups(
    buf: &BufView,
    error: &crate::native::error::ErrorView,
    mesh: &View<Mesh>,
    need_copy: bool,
) -> Result<(), Fail> {
    let num_faces: usize = mesh.faces().count;
    let num_groups: usize = mesh.face_group_parts().count;
    if num_groups == 0 {
        return Ok(());
    }

    if need_copy {
        ufbxi_check_err!(
            error,
            mesh.face_group_parts_view().push_zero(buf, num_groups),
            "mesh->face_group_parts.data"
        );
    }

    let ids = buf.push_run::<u32>(num_faces);
    ufbxi_check_err!(error, ids.is_some(), "face_indices");
    let ids = ids.unwrap();
    let mut face_indices: usize = 0;

    // C: `ufbxi_nounroll for (size_t i = 0; i < num_faces; i++)`
    for i in 0..num_faces {
        // `i < num_faces` bounds the parallel per-face runs, and every
        // `face_group` entry is a group index below
        // `face_group_parts.count == num_groups`.
        let group_ix = mesh.face_group_view().copy_at(i) as usize;
        let part: &View<MeshPart> = mesh.face_group_parts_view().at(group_ix);
        let num_indices: u32 = mesh.faces_view().at(i).num_indices();
        mesh_part_add_face(part, num_indices);
    }

    let mut part_index: u32 = 0;
    // C: `ufbxi_for_list(ufbx_mesh_part, part, mesh->face_group_parts)`
    for part in Run::from_list(mesh.face_group_parts_view()).iter() {
        part.set_index(part_index);
        part_index = part_index.wrapping_add(1);
        part.face_indices_view()
            .set_run(ids.subrun(face_indices, part.num_faces()));
        part.face_indices_view().truncate(0);
        face_indices += part.num_faces();
    }

    // C: `ufbxi_nounroll for (uint32_t i = 0; i < num_faces; i++)`
    let mut i: u32 = 0;
    while (i as usize) < num_faces {
        // As in the counting loop, `i < num_faces` and the stored group index
        // is below `num_groups`.
        let group_ix = mesh.face_group_view().copy_at(i as usize) as usize;
        let part: &View<MeshPart> = mesh.face_group_parts_view().at(group_ix);
        // C: `part->face_indices.data[part->face_indices.count++] = i;`
        push_part_face(part, i);
        i = i.wrapping_add(1);
    }

    Ok(())
}

// C casts the guarded `int32_t` straight to `ufbx_subdivision_display_mode`;
// Rust needs an explicit mapping. The caller's guard (`smoothness >= 0 &&
// smoothness <= UFBX_SUBDIVISION_DISPLAY_SMOOTH`) leaves 0..3.
#[inline(always)]
fn subdivision_display_mode_from_raw(raw: i32) -> SubdivisionDisplayMode {
    match raw {
        0 => SubdivisionDisplayMode::Disabled,
        1 => SubdivisionDisplayMode::Hull,
        2 => SubdivisionDisplayMode::HullAndSmooth,
        _ => SubdivisionDisplayMode::Smooth,
    }
}

// C casts the guarded `int32_t` straight to `ufbx_subdivision_boundary`; Rust
// needs an explicit mapping. The caller's guard (`boundary >= 0 && boundary <=
// UFBX_SUBDIVISION_BOUNDARY_SHARP_CORNERS - 1`) leaves 0..1, and the value
// stored is `boundary + 1`, ie. 1..2.
#[inline(always)]
fn subdivision_boundary_from_raw(raw: i32) -> SubdivisionBoundary {
    match raw {
        1 => SubdivisionBoundary::Legacy,
        _ => SubdivisionBoundary::SharpCorners,
    }
}

// ufbx.c:13475-13887 `ufbxi_read_mesh`
// C-parity: the C local is `ufbx_mesh *ufbxi_restrict mesh` — `restrict` has no
// Rust analogue and collapses away.
#[inline(never)]
pub(crate) fn read_mesh(uc: &Context, node: &NodeView, info: &ElementInfoView) -> Result<(), Fail> {
    let mesh: Option<&View<Mesh>> = push_element::<Mesh>(uc, info);
    ufbxi_check!(uc, mesh.is_some(), "mesh");
    let mesh: &View<Mesh> = mesh.unwrap();

    // In up to version 7100 FBX files blend shapes are contained within the same geometry node
    if uc.version() <= 7100 {
        read_synthetic_blend_shapes(uc, node, info)?;
    }

    patch_mesh_reals(mesh);

    // Sometimes there are empty meshes in FBX files?
    // TODO: Should these be included in output? option? strict mode?
    let node_vertices = find_child(node, sp::Vertices.as_ptr());
    let node_indices = find_child(node, sp::PolygonVertexIndex.as_ptr());
    if node_vertices.is_none() {
        return Ok(());
    }
    let node_vertices: &NodeView = node_vertices.unwrap();

    if uc.opts_view().ignore_geometry() {
        return Ok(());
    }

    let vertices: Option<&View<ValueArray>> = get_array(node_vertices, b'r');
    let indices: Option<&View<ValueArray>> = if let Some(node_indices) = node_indices {
        get_array(node_indices, b'i')
    } else {
        None
    };
    let edge_indices: Option<&View<ValueArray>> = find_array(node, sp::Edges.as_ptr(), b'i');
    ufbxi_check!(uc, vertices.is_some(), "vertices");
    // If node_indices exists, it must be an array
    ufbxi_check!(
        uc,
        node_indices.is_none() || indices.is_some(),
        "!node_indices || indices"
    );
    let vertices: &View<ValueArray> = vertices.unwrap();
    ufbxi_check!(uc, vertices.size() % 3 == 0, "vertices->size % 3 == 0");

    mesh.set_num_vertices(vertices.size() / 3);
    mesh.set_num_indices(if let Some(indices) = indices {
        indices.size()
    } else {
        0
    });

    // The `'i'` array's payload is a run of `size` `u32`s.
    let mut index_data: Run<'_, u32> = if let Some(indices) = indices {
        indices.data_run::<u32>()
    } else {
        Run::empty()
    };

    // Duplicate `index_data` for modification if we retain DOM
    if uc.opts_view().retain_dom() {
        let index_copy = uc.result_view().push_copy_run(index_data);
        ufbxi_check!(uc, index_copy.is_some(), "index_data");
        index_data = index_copy.unwrap();
    }

    // The `'r'` payload of `vertices` is `size == num_vertices * 3` reals, i.e.
    // `num_vertices` `ufbx_vec3` values.
    mesh.vertices_view().set_run(vertices.data_run::<Vec3>());
    mesh.vertex_indices_view().set_run(index_data);

    mesh.vertex_position().set_exists(true);
    mesh.vertex_position()
        .values_view()
        .set_run(vertices.data_run::<Vec3>());
    mesh.vertex_position().indices_view().set_run(index_data);
    mesh.vertex_position().set_unique_per_vertex(true);

    // Check/make sure that the last index is negated (last of polygon)
    let vertex_indices = mesh.vertex_indices_view();
    if mesh.num_indices() > 0 {
        let last = mesh.num_indices() - 1;
        if vertex_indices.copy_at(last) as i32 >= 0 {
            if uc.opts_view().strict() {
                ufbxi_fail!(uc, "Non-negated last index");
            }
            let value = vertex_indices.copy_at(last);
            vertex_indices.at(last).write_value(!value);
        }
    }

    // Read edges before un-negating the indices
    if let Some(edge_indices) = edge_indices {
        let num_edges: usize = edge_indices.size();
        let edges_write = uc.result_view().push_run::<Edge>(num_edges);
        ufbxi_check!(uc, edges_write.is_some(), "edges");
        let edges_write = edges_write.unwrap();
        let edge_data = edge_indices.run::<u32>();

        let mut dst_ix: usize = 0;

        // Edges are represented using a single index into PolygonVertexIndex.
        // The edge is between two consecutive vertices in the polygon.
        // The `'i'` array's payload is a run of `size` `u32`s.
        for i in 0..num_edges {
            let mut index_ix: u32 = edge_data.copy_at(i);
            if index_ix as usize >= mesh.num_indices() {
                if uc.opts_view().strict() {
                    ufbxi_fail!(uc, "Edge index out of bounds");
                }
                continue;
            }
            let edge = edges_write.at(dst_ix);
            edge.set_a(index_ix);
            if (vertex_indices.copy_at(index_ix as usize) as i32) < 0 {
                // Previous index is the last one of this polygon, rewind to first index.
                while index_ix > 0 && vertex_indices.copy_at(index_ix as usize - 1) as i32 >= 0 {
                    index_ix = index_ix.wrapping_sub(1);
                }
            } else {
                // Connect to the next index in the same polygon
                index_ix = index_ix.wrapping_add(1);
            }
            ufbxi_check!(
                uc,
                (index_ix as usize) < mesh.num_indices(),
                "index_ix < mesh->num_indices"
            );
            edge.set_b(index_ix);
            dst_ix += 1;
        }

        // `edges` is the `num_edges`-long result-arena run, of which `dst_ix`
        // were filled.
        mesh.edges_view().set_run(edges_write.subrun(0, dst_ix));
        mesh.set_num_edges(mesh.edges().count);
    }

    process_indices(uc, mesh)?;

    // Count the number of UV/color sets
    let mut num_uv: usize = 0;
    let mut num_color: usize = 0;
    let mut num_bitangents: usize = 0;
    let mut num_tangents: usize = 0;
    // C: `ufbxi_for (ufbxi_node, n, node->children, node->num_children)`
    for n in node.children_iter() {
        if n.name() == sp::LayerElementUV.as_ptr() {
            num_uv += 1;
        }
        if n.name() == sp::LayerElementColor.as_ptr() {
            num_color += 1;
        }
        if n.name() == sp::LayerElementBinormal.as_ptr() {
            num_bitangents += 1;
        }
        if n.name() == sp::LayerElementTangent.as_ptr() {
            num_tangents += 1;
        }
    }

    let mut num_textures: usize = 0;

    let bitangents = uc
        .tmp_stack_view()
        .push_zero_run::<TangentLayer>(num_bitangents);
    let tangents = uc
        .tmp_stack_view()
        .push_zero_run::<TangentLayer>(num_tangents);
    ufbxi_check!(uc, bitangents.is_some(), "bitangents");
    let bitangents = bitangents.unwrap();
    ufbxi_check!(uc, tangents.is_some(), "tangents");
    let tangents = tangents.unwrap();
    let bitangents_run: Run<'_, TangentLayer> = bitangents;
    let tangents_run: Run<'_, TangentLayer> = tangents;

    let uv_sets = uc.result_view().push_zero_run::<UvSet>(num_uv);
    let color_sets = uc.result_view().push_zero_run::<ColorSet>(num_color);

    ufbxi_check!(uc, uv_sets.is_some(), "mesh->uv_sets.data");
    ufbxi_check!(uc, color_sets.is_some(), "mesh->color_sets.data");

    let mut num_bitangents_read: usize = 0;
    let mut num_tangents_read: usize = 0;
    let uv_sets = uv_sets.unwrap();
    mesh.uv_sets_view().set_run(uv_sets.subrun(0, 0));
    let color_sets = color_sets.unwrap();
    mesh.color_sets_view().set_run(color_sets.subrun(0, 0));
    // C: `ufbxi_for (ufbxi_node, n, node->children, node->num_children)`
    for n in node.children_iter() {
        if n.name_bytes().first() != Some(&b'L') {
            // All names start with 'LayerElement*'
            continue;
        }

        if n.name() == sp::LayerElementNormal.as_ptr() {
            if mesh.vertex_normal().exists() {
                continue;
            }
            let attrib: &View<VertexAttrib> = mesh.vertex_normal().attrib_view();
            read_vertex_element(
                uc,
                mesh,
                n,
                attrib,
                &sp::Normals,
                &sp::NormalsIndex,
                Some(&sp::NormalsW[..]),
                b'r',
                3,
            )?;
        } else if n.name() == sp::LayerElementBinormal.as_ptr() {
            // The counting pass above found exactly `num_bitangents`
            // `LayerElementBinormal` children, and this branch consumes one slot
            // per such child, so `num_bitangents_read < num_bitangents` — the
            // bound `at` checks against the run's own length.
            let layer: &View<TangentLayer> = bitangents_run.at(num_bitangents_read);
            num_bitangents_read += 1;

            if let Some(got) = get_val1::<i32>(n) {
                layer.set_index(got as u32);
            }
            let attrib: &View<VertexAttrib> = layer.elem_view().attrib_view();
            read_vertex_element(
                uc,
                mesh,
                n,
                attrib,
                &sp::Binormals,
                &sp::BinormalsIndex,
                Some(&sp::BinormalsW[..]),
                b'r',
                3,
            )?;
            if !layer.elem_view().exists() {
                num_bitangents_read -= 1;
            }
        } else if n.name() == sp::LayerElementTangent.as_ptr() {
            // The counting pass above found exactly `num_tangents`
            // `LayerElementTangent` children, and this branch consumes one slot
            // per such child, so `num_tangents_read < num_tangents` — the bound
            // `at` checks against the run's own length.
            let layer: &View<TangentLayer> = tangents_run.at(num_tangents_read);
            num_tangents_read += 1;

            if let Some(got) = get_val1::<i32>(n) {
                layer.set_index(got as u32);
            }
            let attrib: &View<VertexAttrib> = layer.elem_view().attrib_view();
            read_vertex_element(
                uc,
                mesh,
                n,
                attrib,
                &sp::Tangents,
                &sp::TangentsIndex,
                Some(&sp::TangentsW[..]),
                b'r',
                3,
            )?;
            if !layer.elem_view().exists() {
                num_tangents_read -= 1;
            }
        } else if n.name() == sp::LayerElementUV.as_ptr() {
            let set: &View<UvSet> = uv_sets.at(mesh.uv_sets().count);
            mesh.uv_sets_view()
                .set_run(uv_sets.subrun(0, mesh.uv_sets().count + 1));

            if let Some(got) = get_val1::<i32>(n) {
                set.set_index(got as u32);
            }
            if let Some(got) = find_val1::<Checked<String>>(n, sp::Name.as_ptr()) {
                set.set_name(got.0);
            } else {
                set.set_name(EMPTY_STRING.0);
            }

            let attrib: &View<VertexAttrib> = set.vertex_uv().attrib_view();
            read_vertex_element(uc, mesh, n, attrib, &sp::UV, &sp::UVIndex, None, b'r', 2)?;
            if !set.vertex_uv().exists() {
                mesh.uv_sets_view().truncate(mesh.uv_sets().count - 1);
            }
        } else if n.name() == sp::LayerElementColor.as_ptr() {
            let set: &View<ColorSet> = color_sets.at(mesh.color_sets().count);
            mesh.color_sets_view()
                .set_run(color_sets.subrun(0, mesh.color_sets().count + 1));

            if let Some(got) = get_val1::<i32>(n) {
                set.set_index(got as u32);
            }
            if let Some(got) = find_val1::<Checked<String>>(n, sp::Name.as_ptr()) {
                set.set_name(got.0);
            } else {
                set.set_name(EMPTY_STRING.0);
            }

            let attrib: &View<VertexAttrib> = set.vertex_color().attrib_view();
            read_vertex_element(
                uc,
                mesh,
                n,
                attrib,
                &sp::Colors,
                &sp::ColorIndex,
                None,
                b'r',
                4,
            )?;
            if !set.vertex_color().exists() {
                mesh.color_sets_view().truncate(mesh.color_sets().count - 1);
            }
        } else if n.name() == sp::LayerElementVertexCrease.as_ptr() {
            let attrib: &View<VertexAttrib> = mesh.vertex_crease().attrib_view();
            read_vertex_element(
                uc,
                mesh,
                n,
                attrib,
                &sp::VertexCrease,
                &sp::VertexCreaseIndex,
                None,
                b'r',
                1,
            )?;
        } else if n.name() == sp::LayerElementEdgeCrease.as_ptr() {
            // C: `const char *mapping = "";`
            let mut mapping: String = EMPTY_STRING.0;
            if let Some(got) =
                find_val1::<Unchecked<String>>(n, sp::MappingInformationType.as_ptr())
            {
                mapping = got.0;
            }
            if mapping.data == sp::ByEdge.as_ptr() {
                if mesh.edge_crease().count != 0 {
                    continue;
                }
                read_truncated_array::<Real>(
                    uc,
                    mesh.edge_crease_view(),
                    n,
                    &sp::EdgeCrease,
                    b'r',
                    mesh.num_edges(),
                )?;
            } else {
                warn_polygon_mapping(uc, &sp::EdgeCrease, mapping)?;
            }
        } else if n.name() == sp::LayerElementSmoothing.as_ptr() {
            // C: `const char *mapping = "";`
            let mut mapping: String = EMPTY_STRING.0;
            if let Some(got) =
                find_val1::<Unchecked<String>>(n, sp::MappingInformationType.as_ptr())
            {
                mapping = got.0;
            }
            if mapping.data == sp::ByEdge.as_ptr() {
                if mesh.edge_smoothing().count != 0 {
                    continue;
                }

                let masks: Run<'_, u32, Const> =
                    get_truncated_int_array(uc, n, &sp::Smoothing, mesh.num_edges())?;

                if masks.len() > 0 {
                    let smoothing = uc.result_view().push_run::<bool>(masks.len());
                    ufbxi_check!(uc, smoothing.is_some(), "smoothing.data");
                    let smoothing = smoothing.unwrap();

                    for i in 0..masks.len() {
                        smoothing.write_at(i, masks.copy_at(i) != 0);
                    }
                    mesh.edge_smoothing_view().set_run(smoothing);
                }
            } else if mapping.data == sp::ByPolygon.as_ptr() {
                if mesh.face_smoothing_mask().count != 0 {
                    continue;
                }

                let masks: Run<'_, u32, Const> =
                    get_truncated_int_array(uc, n, &sp::Smoothing, mesh.num_faces())?;

                if masks.len() > 0 {
                    let mask_data = uc.result_view().push_copy_run(masks);
                    ufbxi_check!(uc, mask_data.is_some(), "mesh->face_smoothing_mask.data");
                    mesh.face_smoothing_mask_view().set_run(mask_data.unwrap());

                    // Patch the old `face_smoothing` attribute for any non-zero smoothing masks
                    let smoothing = uc.result_view().push_run::<bool>(masks.len());
                    ufbxi_check!(uc, smoothing.is_some(), "smoothing");
                    let smoothing = smoothing.unwrap();

                    for i in 0..masks.len() {
                        smoothing.write_at(i, masks.copy_at(i) != 0);
                    }
                    mesh.face_smoothing_view().set_run(smoothing);
                }
            } else {
                warn_polygon_mapping(uc, &sp::Smoothing, mapping)?;
            }
        } else if n.name() == sp::LayerElementVisibility.as_ptr() {
            // C: `const char *mapping = "";`
            let mut mapping: String = EMPTY_STRING.0;
            if let Some(got) =
                find_val1::<Unchecked<String>>(n, sp::MappingInformationType.as_ptr())
            {
                mapping = got.0;
            }
            if mapping.data == sp::ByEdge.as_ptr() {
                if mesh.edge_visibility().count != 0 {
                    continue;
                }
                read_truncated_array::<bool>(
                    uc,
                    mesh.edge_visibility_view(),
                    n,
                    &sp::Visibility,
                    b'b',
                    mesh.num_edges(),
                )?;
            } else {
                warn_polygon_mapping(uc, &sp::Visibility, mapping)?;
            }
        } else if n.name() == sp::LayerElementMaterial.as_ptr() {
            if mesh.face_material().count != 0 {
                continue;
            }
            // C: `const char *mapping = "";`
            let mut mapping: String = EMPTY_STRING.0;
            if let Some(got) =
                find_val1::<Unchecked<String>>(n, sp::MappingInformationType.as_ptr())
            {
                mapping = got.0;
            }
            if mapping.data == sp::ByPolygon.as_ptr() {
                read_truncated_array::<u32>(
                    uc,
                    mesh.face_material_view(),
                    n,
                    &sp::Materials,
                    b'i',
                    mesh.num_faces(),
                )?;
            } else if mapping.data == sp::AllSame.as_ptr() {
                let arr: Option<&View<ValueArray>> = find_array(n, sp::Materials.as_ptr(), b'i');
                ufbxi_check!(
                    uc,
                    arr.is_some_and(|arr| arr.size() >= 1),
                    "arr && arr->size >= 1"
                );
                // The check above returned unless `arr` is a live descriptor
                // with `size >= 1`, whose `'i'` payload is a run of `size` `u32`s.
                let arr: &View<ValueArray> = arr.unwrap();
                let material: u32 = arr.run::<u32>().copy_at(0);
                // SAFETY: `count` is published ahead of `data`, as in C; both
                // branches below set `data` before the list is next read.

                if material == 0 {
                    // The zero sentinel stands in for a `num_faces` run of zeros.
                    // SAFETY: the 1-element sentinel is only a tag:
                    // `process_indices` raised `max_zero_indices` to this
                    // mesh's `num_faces`, and finalize's `patch_index_pointer`
                    // swaps the sentinel for that zero-filled result buffer
                    // before any element is read.
                    unsafe {
                        set_sentinel(
                            mesh.face_material_view(),
                            &SENTINEL_INDEX_ZERO,
                            mesh.num_faces(),
                        )
                    };
                } else {
                    let face_material = uc.result_view().push_run::<u32>(mesh.num_faces());
                    ufbxi_check!(uc, face_material.is_some(), "mesh->face_material.data");
                    mesh.face_material_view().set_run(face_material.unwrap());
                    // C: `ufbxi_for_list(uint32_t, p_mat, mesh->face_material)`
                    for p_mat in Run::from_list(mesh.face_material_view()).iter() {
                        p_mat.write_value(material);
                    }
                }
            } else {
                warn_polygon_mapping(uc, &sp::Materials, mapping)?;
            }
        } else if n.name() == sp::LayerElementPolygonGroup.as_ptr() {
            if mesh.face_group().count != 0 {
                continue;
            }
            // C: `const char *mapping = NULL;`
            let mapping: String = ufbxi_check_some!(
                uc,
                find_val1::<Unchecked<String>>(n, sp::MappingInformationType.as_ptr()),
                "ufbxi_find_val1(n, ufbxi_MappingInformationType, \"c\", (char**)&mapping)"
            )
            .0;
            if mapping.data == sp::ByPolygon.as_ptr() {
                read_truncated_array::<u32>(
                    uc,
                    mesh.face_group_view(),
                    n,
                    &sp::PolygonGroup,
                    b'i',
                    mesh.num_faces(),
                )?;
            }
        } else if n.name() == sp::LayerElementHole.as_ptr() {
            if mesh.face_group().count != 0 {
                continue;
            }
            // C: `const char *mapping = NULL;`
            let mapping: String = ufbxi_check_some!(
                uc,
                find_val1::<Unchecked<String>>(n, sp::MappingInformationType.as_ptr()),
                "ufbxi_find_val1(n, ufbxi_MappingInformationType, \"c\", (char**)&mapping)"
            )
            .0;
            if mapping.data == sp::ByPolygon.as_ptr() {
                read_truncated_array::<bool>(
                    uc,
                    mesh.face_hole_view(),
                    n,
                    &sp::Hole,
                    b'b',
                    mesh.num_faces(),
                )?;
            }
        } else if n.name_bytes().starts_with(b"LayerElement") {
            // Make sure the name has no internal zero bytes
            let name_bytes = n.name_bytes();
            ufbxi_check!(
                uc,
                memchr(name_bytes, b'\0').is_null(),
                "!memchr(n->name, '\\0', n->name_len)"
            );

            // What?! 6x00 stores textures in mesh geometry, eg. "LayerElementTexture",
            // "LayerElementDiffuseFactorTextures", "LayerElementEmissive_Textures"...
            let mut prop_name: String = EMPTY_STRING.0;
            if n.name_len() > 20 && name_bytes.ends_with(b"Textures") {
                let mut length: usize = name_bytes.len() - 20;
                if name_bytes[12 + length - 1] == b'_' {
                    length -= 1;
                }
                prop_name = View::<String, Const>::from_ref(&n.name_str()).substr(12, length);
            } else if c_strcmp(n.name_bytes(), b"LayerElementTexture") == 0 {
                prop_name = String::from_static(b"Diffuse\0", 7);
            }

            if prop_name.length > 0 {
                // `prop_name` is a live local whose `data` spans `length`
                // readable bytes.
                push_string_place_str(
                    uc.string_pool_view(),
                    StringView::from_mut(&mut prop_name),
                    false,
                )?;
                // C: `const char *mapping = NULL;`
                if let Some(Unchecked(mapping)) =
                    find_val1::<Unchecked<String>>(n, sp::MappingInformationType.as_ptr())
                {
                    let arr: Option<&View<ValueArray>> =
                        find_array(n, sp::TextureId.as_ptr(), b'i');

                    let tex = uc
                        .tmp_mesh_textures_view()
                        .push_zero_one::<TmpMeshTexture>();
                    ufbxi_check!(uc, tex.is_some(), "tex");
                    let tex = tex.unwrap();
                    if let Some(arr) = arr {
                        tex.face_texture_view().set_run(arr.data_run::<u32>());
                    }
                    tex.set_prop_name(prop_name);
                    tex.set_all_same(mapping.data == sp::AllSame.as_ptr());
                    num_textures += 1;
                }
            }
        }
    }

    // Always use a default zero material, this will be removed if no materials are found
    if mesh.face_material().count == 0 {
        uc.set_max_zero_indices(max_sz(uc.max_zero_indices(), mesh.num_faces()));
        // The zero sentinel stands in for a `num_faces` run of zeros.
        // SAFETY: the 1-element sentinel is only a tag: `max_zero_indices` was
        // just raised to `num_faces`, and finalize's `patch_index_pointer`
        // swaps the sentinel for that zero-filled result buffer before any
        // element is read.
        unsafe {
            set_sentinel(
                mesh.face_material_view(),
                &SENTINEL_INDEX_ZERO,
                mesh.num_faces(),
            )
        };
    }

    if uc.opts_view().strict() {
        ufbxi_check!(
            uc,
            mesh.uv_sets().count == num_uv,
            "mesh->uv_sets.count == num_uv"
        );
        ufbxi_check!(
            uc,
            mesh.color_sets().count == num_color,
            "mesh->color_sets.count == num_color"
        );
        ufbxi_check!(
            uc,
            num_bitangents_read == num_bitangents,
            "num_bitangents_read == num_bitangents"
        );
        ufbxi_check!(
            uc,
            num_tangents_read == num_tangents,
            "num_tangents_read == num_tangents"
        );
    }

    // Connect bitangents/tangents to UV sets
    // C: `ufbxi_for (ufbxi_node, n, node->children, node->num_children)`
    for n in node.children_iter() {
        if n.name() != sp::Layer.as_ptr() {
            continue;
        }
        let mut uv_set: Option<&View<UvSet>> = None;
        let mut bitangent_layer: Option<&View<TangentLayer>> = None;
        let mut tangent_layer: Option<&View<TangentLayer>> = None;

        // C: `ufbxi_for (ufbxi_node, c, n->children, n->num_children)`
        for c in n.children_iter() {
            if c.name() != sp::LayerElement.as_ptr() {
                continue;
            }
            // C: `uint32_t index; const char *type;` — both written by the
            // guarded `ufbxi_find_val1` calls before any read.
            let Some(index) = find_val1::<i32>(c, sp::TypedIndex.as_ptr()) else {
                continue;
            };
            let index: u32 = index as u32;
            let Some(Checked(type_)) = find_val1::<Checked<*const u8>>(c, sp::Type.as_ptr()) else {
                continue;
            };

            if type_ == sp::LayerElementUV.as_ptr() {
                // C: `ufbxi_for(ufbx_uv_set, set, mesh->uv_sets.data, mesh->uv_sets.count)`
                for set in Run::from_list(mesh.uv_sets_view()).iter() {
                    if set.index() == index {
                        uv_set = Some(set);
                        break;
                    }
                }
            } else if type_ == sp::LayerElementBinormal.as_ptr() {
                // C: `ufbxi_for(ufbxi_tangent_layer, layer, bitangents, num_bitangents_read)`
                // The layer loop filled the run's first
                // `num_bitangents_read <= num_bitangents` entries, which is the
                // bound `subrun` checks against the run's own length.
                for layer in bitangents_run.subrun(0, num_bitangents_read).iter() {
                    if layer.index() == index {
                        bitangent_layer = Some(layer);
                        break;
                    }
                }
            } else if type_ == sp::LayerElementTangent.as_ptr() {
                // C: `ufbxi_for(ufbxi_tangent_layer, layer, tangents, num_tangents_read)`
                // The layer loop filled the run's first
                // `num_tangents_read <= num_tangents` entries, which is the
                // bound `subrun` checks against the run's own length.
                for layer in tangents_run.subrun(0, num_tangents_read).iter() {
                    if layer.index() == index {
                        tangent_layer = Some(layer);
                        break;
                    }
                }
            }
        }

        if let Some(uv_set) = uv_set {
            if let Some(bitangent_layer) = bitangent_layer {
                uv_set.set_vertex_bitangent(bitangent_layer.elem());
            }
            if let Some(tangent_layer) = tangent_layer {
                uv_set.set_vertex_tangent(tangent_layer.elem());
            }
        }
    }

    mesh.set_skinned_is_local(true);
    mesh.set_skinned_position(mesh.vertex_position().copied());
    mesh.set_skinned_normal(mesh.vertex_normal().copied());

    patch_mesh_reals(mesh);

    if mesh.face_group().count > 0 && mesh.face_groups().count == 0 {
        // C: `&uc->max_consecutive_indices` — uc's own live, initialized
        // `size_t` counter slot.
        let p_consecutive_indices: &View<usize> = uc.max_consecutive_indices_view();
        assign_face_groups(
            uc.result_view(),
            uc.error_view(),
            mesh,
            Some(p_consecutive_indices),
            uc.retain_mesh_parts(),
        )?;
    }

    // Sort UV and color sets by set index
    sort_uv_sets(uc, Run::from_list(mesh.uv_sets_view()))?;
    sort_color_sets(uc, Run::from_list(mesh.color_sets_view()))?;

    if num_textures > 0 {
        let extra: Option<&View<MeshExtra>> = push_element_extra(uc, mesh);
        ufbxi_check!(uc, extra.is_some(), "extra");
        ufbxi_check!(
            uc,
            extra.unwrap().textures_view().push_pop(
                uc.tmp_view(),
                uc.tmp_mesh_textures_view(),
                num_textures
            ),
            "extra->texture_arr"
        );
    }

    // Subdivision

    if let Some(got) = find_val1::<i32>(node, sp::PreviewDivisionLevels.as_ptr()) {
        mesh.set_subdivision_preview_levels(got as u32);
    }
    if let Some(got) = find_val1::<i32>(node, sp::RenderDivisionLevels.as_ptr()) {
        mesh.set_subdivision_render_levels(got as u32);
    }

    // C: `int32_t smoothness, boundary;` — written by the guarded
    // `ufbxi_find_val1` calls below.
    if let Some(smoothness) = find_val1::<i32>(node, sp::Smoothness.as_ptr()) {
        if smoothness >= 0 && smoothness <= SubdivisionDisplayMode::Smooth as i32 {
            mesh.set_subdivision_display_mode(subdivision_display_mode_from_raw(smoothness));
        }
    }
    if let Some(boundary) = find_val1::<i32>(node, sp::BoundaryRule.as_ptr()) {
        if boundary >= 0 && boundary < SubdivisionBoundary::SharpCorners as i32 {
            mesh.set_subdivision_boundary(subdivision_boundary_from_raw(boundary + 1));
        }
    }

    Ok(())
}

// ufbx.c:13889-13899 `ufbxi_read_nurbs_topology`
#[inline(never)]
pub(crate) fn read_nurbs_topology(form: &[u8]) -> NurbsTopology {
    // C: `strcmp(form, "Open")` over the NUL-terminated `'C'` value — `c_strcmp`
    // stops at the first NUL like `strcmp`, and an exhausted slice reads as NUL.
    if c_strcmp(form, b"Open\0") == 0 {
        return NurbsTopology::Open;
    } else if c_strcmp(form, b"Closed\0") == 0 {
        return NurbsTopology::Closed;
    } else if c_strcmp(form, b"Periodic\0") == 0 {
        return NurbsTopology::Periodic;
    }
    NurbsTopology::Open
}

// ufbx.c:13901-13929 `ufbxi_read_nurbs_curve`
#[inline(never)]
pub(crate) fn read_nurbs_curve(
    uc: &Context,
    node: &NodeView,
    info: &ElementInfoView,
) -> Result<(), Fail> {
    let nurbs: Option<&View<NurbsCurve>> = push_element::<NurbsCurve>(uc, info);
    ufbxi_check!(uc, nurbs.is_some(), "nurbs");
    let nurbs: &View<NurbsCurve> = nurbs.unwrap();

    let mut dimension: i32 = 3;

    nurbs.basis().set_order(ufbxi_check_some!(
        uc,
        find_val1::<i32>(node, sp::Order.as_ptr()),
        "ufbxi_find_val1(node, ufbxi_Order, \"I\", &nurbs->basis.order)"
    ) as u32);
    if let Some(got) = find_val1::<i32>(node, sp::Dimension.as_ptr()) {
        dimension = got;
    }
    let Checked(form) = ufbxi_check_some!(
        uc,
        find_val1::<Checked<String>>(node, sp::Form.as_ptr()),
        "ufbxi_find_val1(node, ufbxi_Form, \"C\", (char**)&form)"
    );
    let form: String = View::<String, Const>::from_ref(&form).c_str();
    nurbs.basis().set_topology(read_nurbs_topology(
        View::<String, Const>::from_ref(&form).bytes(),
    ));
    nurbs.basis().set_is_2d(dimension == 2);

    if !uc.opts_view().ignore_geometry() {
        let points: Option<&View<ValueArray>> = find_array(node, sp::Points.as_ptr(), b'r');
        let knot: Option<&View<ValueArray>> = find_array(node, sp::KnotVector.as_ptr(), b'r');
        ufbxi_check!(uc, points.is_some(), "points");
        ufbxi_check!(uc, knot.is_some(), "knot");
        let points: &View<ValueArray> = points.unwrap();
        let knot: &View<ValueArray> = knot.unwrap();
        ufbxi_check!(uc, points.size() % 4 == 0, "points->size % 4 == 0");

        nurbs
            .control_points_view()
            .set_run(points.data_run::<Vec4>());
        nurbs
            .basis()
            .knot_vector_view()
            .set_run(knot.data_run::<Real>());
    }

    Ok(())
}

// ufbx.c:13931-13977 `ufbxi_read_nurbs_surface`
#[inline(never)]
pub(crate) fn read_nurbs_surface(
    uc: &Context,
    node: &NodeView,
    info: &ElementInfoView,
) -> Result<(), Fail> {
    let nurbs: Option<&View<NurbsSurface>> = push_element::<NurbsSurface>(uc, info);
    ufbxi_check!(uc, nurbs.is_some(), "nurbs");
    let nurbs: &View<NurbsSurface> = nurbs.unwrap();

    let (order_u, order_v) = ufbxi_check_some!(
        uc,
        find_val2::<i32, i32>(node, sp::NurbsSurfaceOrder.as_ptr()),
        "ufbxi_find_val2(node, ufbxi_NurbsSurfaceOrder, \"II\", &nurbs->basis_u.order, &nurbs->basis_v.order)"
    );
    nurbs.basis_u().set_order(order_u as u32);
    nurbs.basis_v().set_order(order_v as u32);
    let (dimension_u, dimension_v) = ufbxi_check_some!(
        uc,
        find_val2::<usize, usize>(node, sp::Dimensions.as_ptr()),
        "ufbxi_find_val2(node, ufbxi_Dimensions, \"ZZ\", &dimension_u, &dimension_v)"
    );
    let (step_u, step_v) = ufbxi_check_some!(
        uc,
        find_val2::<i32, i32>(node, sp::Step.as_ptr()),
        "ufbxi_find_val2(node, ufbxi_Step, \"II\", &step_u, &step_v)"
    );
    let (Checked(form_u), Checked(form_v)) = ufbxi_check_some!(
        uc,
        find_val2::<Checked<String>, Checked<String>>(node, sp::Form.as_ptr()),
        "ufbxi_find_val2(node, ufbxi_Form, \"CC\", (char**)&form_u, (char**)&form_v)"
    );
    if let Some(flip_normals) = find_val1::<bool>(node, sp::FlipNormals.as_ptr()) {
        nurbs.set_flip_normals(flip_normals);
    }

    // Support control point area up to 2^32, as a larger control point array cannot be represented in binary FBX.
    // This guards against users doing `dimension_u * dimension_v`, causing a 32-bit overflow.
    // C shape kept: the guard and the division read as upstream writes them.
    #[allow(clippy::manual_checked_ops)]
    if dimension_u > 0 {
        ufbxi_check!(
            uc,
            dimension_v <= u32::MAX as usize / dimension_u,
            "dimension_v <= UINT32_MAX / dimension_u"
        );
    }

    let form_u: String = View::<String, Const>::from_ref(&form_u).c_str();
    let form_v: String = View::<String, Const>::from_ref(&form_v).c_str();
    nurbs.basis_u().set_topology(read_nurbs_topology(
        View::<String, Const>::from_ref(&form_u).bytes(),
    ));
    nurbs.basis_v().set_topology(read_nurbs_topology(
        View::<String, Const>::from_ref(&form_v).bytes(),
    ));
    nurbs.set_num_control_points_u(dimension_u);
    nurbs.set_num_control_points_v(dimension_v);
    nurbs.set_span_subdivision_u(if step_u > 0 { step_u as u32 } else { 4u32 });
    nurbs.set_span_subdivision_v(if step_v > 0 { step_v as u32 } else { 4u32 });

    if !uc.opts_view().ignore_geometry() {
        let points: Option<&View<ValueArray>> = find_array(node, sp::Points.as_ptr(), b'r');
        let knot_u: Option<&View<ValueArray>> = find_array(node, sp::KnotVectorU.as_ptr(), b'r');
        let knot_v: Option<&View<ValueArray>> = find_array(node, sp::KnotVectorV.as_ptr(), b'r');
        ufbxi_check!(uc, points.is_some(), "points");
        ufbxi_check!(uc, knot_u.is_some(), "knot_u");
        ufbxi_check!(uc, knot_v.is_some(), "knot_v");
        let points: &View<ValueArray> = points.unwrap();
        let knot_u: &View<ValueArray> = knot_u.unwrap();
        let knot_v: &View<ValueArray> = knot_v.unwrap();
        ufbxi_check!(uc, points.size() % 4 == 0, "points->size % 4 == 0");
        ufbxi_check!(
            uc,
            points.size() / 4 == dimension_u.wrapping_mul(dimension_v),
            "points->size / 4 == (size_t)dimension_u * (size_t)dimension_v"
        );

        nurbs
            .control_points_view()
            .set_run(points.data_run::<Vec4>());
        nurbs
            .basis_u()
            .knot_vector_view()
            .set_run(knot_u.data_run::<Real>());
        nurbs
            .basis_v()
            .knot_vector_view()
            .set_run(knot_v.data_run::<Real>());
    }

    Ok(())
}

// ufbx.c:13979-14038 `ufbxi_read_line`
#[inline(never)]
pub(crate) fn read_line(uc: &Context, node: &NodeView, info: &ElementInfoView) -> Result<(), Fail> {
    let line: Option<&View<LineCurve>> = push_element::<LineCurve>(uc, info);
    ufbxi_check!(uc, line.is_some(), "line");
    let line: &View<LineCurve> = line.unwrap();

    if !uc.opts_view().ignore_geometry() {
        let points: Option<&View<ValueArray>> = find_array(node, sp::Points.as_ptr(), b'r');
        let points_index: Option<&View<ValueArray>> =
            find_array(node, sp::PointsIndex.as_ptr(), b'i');
        ufbxi_check!(uc, points.is_some(), "points");
        ufbxi_check!(uc, points_index.is_some(), "points_index");
        let points: &View<ValueArray> = points.unwrap();
        let points_index: &View<ValueArray> = points_index.unwrap();
        ufbxi_check!(uc, points.size() % 3 == 0, "points->size % 3 == 0");

        if points.size() > 0 {
            let num_control_points: usize = points.size() / 3;
            let num_point_indices: usize = points_index.size();

            line.control_points_view()
                .set_run(points.data_run::<Vec3>());
            line.point_indices_view()
                .set_run(points_index.data_run::<u32>());

            ufbxi_check!(
                uc,
                line.control_points_view().count() < i32::MAX as usize,
                "line->control_points.count < INT32_MAX"
            );

            // Count end points
            let mut num_segments: usize = 1;
            let point_indices = line.point_indices_view();
            if num_point_indices > 0 {
                for i in 0..num_point_indices - 1 {
                    let ix: u32 = point_indices.copy_at(i);
                    num_segments =
                        num_segments.wrapping_add(if (ix as i32) < 0 { 1usize } else { 0usize });
                }
            }

            let mut prev_end: usize = 0;
            let segments = uc.result_view().push_run::<LineSegment>(num_segments);
            ufbxi_check!(uc, segments.is_some(), "line->segments.data");
            let segments = segments.unwrap();

            let mut num_segments_written: usize = 0;

            for i in 0..num_point_indices {
                let p_dst: &View<u32> = point_indices.at(i);
                let mut ix: u32 = point_indices.copy_at(i);
                if (ix as i32) < 0 {
                    ix = !ix;
                    if i + 1 < num_point_indices {
                        // C: `&line->segments.data[line->segments.count++]` —
                        // the index uses the pre-increment value.
                        let segment: &View<LineSegment> = segments.at(num_segments_written);
                        num_segments_written += 1;
                        segment.set_index_begin(prev_end as u32);
                        segment.set_num_indices(i.wrapping_sub(prev_end) as u32);
                        prev_end = i;
                    }
                }

                if (ix as usize) < num_control_points {
                    p_dst.write_value(ix);
                } else {
                    fix_index(uc, p_dst, ix, num_control_points)?;
                }
            }

            let segment: &View<LineSegment> = segments.at(num_segments_written);
            num_segments_written += 1;
            segment.set_index_begin(prev_end as u32);
            segment
                .set_num_indices(to_size(num_point_indices.wrapping_sub(prev_end) as isize) as u32);
            ufbx_assert!(num_segments_written == num_segments);

            line.segments_view().set_run(segments);
        }
    }

    Ok(())
}

// Rust-port infrastructure (not a ufbx.c section): the write surface
// `read_transform_matrix` needs on the `ufbx_matrix` destination its callers
// hand it — the twelve leaves C assigns.
pub(crate) type MatrixView = View<Matrix>;

impl MatrixView {
    #[inline(always)]
    pub(crate) fn set_m00(&self, value: Real) {
        view_write!(self, m00, value);
    }
    #[inline(always)]
    pub(crate) fn set_m10(&self, value: Real) {
        view_write!(self, m10, value);
    }
    #[inline(always)]
    pub(crate) fn set_m20(&self, value: Real) {
        view_write!(self, m20, value);
    }
    #[inline(always)]
    pub(crate) fn set_m01(&self, value: Real) {
        view_write!(self, m01, value);
    }
    #[inline(always)]
    pub(crate) fn set_m11(&self, value: Real) {
        view_write!(self, m11, value);
    }
    #[inline(always)]
    pub(crate) fn set_m21(&self, value: Real) {
        view_write!(self, m21, value);
    }
    #[inline(always)]
    pub(crate) fn set_m02(&self, value: Real) {
        view_write!(self, m02, value);
    }
    #[inline(always)]
    pub(crate) fn set_m12(&self, value: Real) {
        view_write!(self, m12, value);
    }
    #[inline(always)]
    pub(crate) fn set_m22(&self, value: Real) {
        view_write!(self, m22, value);
    }
    #[inline(always)]
    pub(crate) fn set_m03(&self, value: Real) {
        view_write!(self, m03, value);
    }
    #[inline(always)]
    pub(crate) fn set_m13(&self, value: Real) {
        view_write!(self, m13, value);
    }
    #[inline(always)]
    pub(crate) fn set_m23(&self, value: Real) {
        view_write!(self, m23, value);
    }
}

// ufbx.c:14040-14046 `ufbxi_read_transform_matrix`
#[inline(never)]
pub(crate) fn read_transform_matrix(m: &MatrixView, data: Run<'_, Real, Const>) {
    m.set_m00(data.copy_at(0));
    m.set_m10(data.copy_at(1));
    m.set_m20(data.copy_at(2));
    m.set_m01(data.copy_at(4));
    m.set_m11(data.copy_at(5));
    m.set_m21(data.copy_at(6));
    m.set_m02(data.copy_at(8));
    m.set_m12(data.copy_at(9));
    m.set_m22(data.copy_at(10));
    m.set_m03(data.copy_at(12));
    m.set_m13(data.copy_at(13));
    m.set_m23(data.copy_at(14));
}

// ufbx.c:14048-14060 `ufbxi_read_bone`
#[inline(never)]
pub(crate) fn read_bone(
    uc: &Context,
    node: &NodeView,
    info: &ElementInfoView,
    sub_type: &[u8],
) -> Result<(), Fail> {
    let _ = node; // C: `(void)node;`

    let bone: Option<&View<Bone>> = push_element::<Bone>(uc, info);
    ufbxi_check!(uc, bone.is_some(), "bone");
    let bone: &View<Bone> = bone.unwrap();

    // C-parity: `sub_type` is matched by POINTER IDENTITY against the interned
    // `ufbxi_Root` constant, so compare the borrowed run's own address.
    if sub_type.as_ptr() == sp::Root.as_ptr() {
        bone.set_is_root(true);
    }

    Ok(())
}

// ufbx.c:14062-14073 `ufbxi_read_marker`
#[inline(never)]
pub(crate) fn read_marker(
    uc: &Context,
    node: &NodeView,
    info: &ElementInfoView,
    sub_type: &[u8],
    type_: MarkerType,
) -> Result<(), Fail> {
    let _ = node; // C: `(void)node;`
    let _ = sub_type; // C: `(void)sub_type;`

    let marker: Option<&View<Marker>> = push_element::<Marker>(uc, info);
    ufbxi_check!(uc, marker.is_some(), "marker");
    let marker: &View<Marker> = marker.unwrap();

    marker.set_type(type_);

    Ok(())
}

// ufbx.c:14075-14105 `ufbxi_read_skin`
#[inline(never)]
pub(crate) fn read_skin(uc: &Context, node: &NodeView, info: &ElementInfoView) -> Result<(), Fail> {
    let skin: Option<&View<SkinDeformer>> = push_element::<SkinDeformer>(uc, info);
    ufbxi_check!(uc, skin.is_some(), "skin");
    let skin: &View<SkinDeformer> = skin.unwrap();

    if let Some(Checked(skinning_type)) =
        find_val1::<Checked<String>>(node, sp::SkinningType.as_ptr())
    {
        let skinning_type = View::<String, Const>::from_ref(&skinning_type).c_str();
        let skinning_type: &[u8] = View::<String, Const>::from_ref(&skinning_type).bytes();
        if skinning_type == b"Rigid" {
            skin.set_skinning_method(SkinningMethod::Rigid);
        } else if skinning_type == b"Linear" {
            skin.set_skinning_method(SkinningMethod::Linear);
        } else if skinning_type == b"DualQuaternion" {
            skin.set_skinning_method(SkinningMethod::DualQuaternion);
        } else if skinning_type == b"Blend" {
            skin.set_skinning_method(SkinningMethod::BlendedDqLinear);
        }
    }

    let indices: Option<&View<ValueArray>> = find_array(node, sp::Indexes.as_ptr(), b'i');
    let weights: Option<&View<ValueArray>> = find_array(node, sp::BlendWeights.as_ptr(), b'r');
    // C: `if (indices && weights)` — both operands are side-effect free.
    if let (Some(indices), Some(weights)) = (indices, weights) {
        // TODO strict: ufbxi_check(indices->size == weights->size);
        skin.set_num_dq_weights(min_sz(indices.size(), weights.size()));

        skin.dq_vertices_view().set_run(indices.data_run::<u32>());
        skin.dq_weights_view().set_run(weights.data_run::<Real>());

        skin.dq_vertices_view().truncate(skin.num_dq_weights());
        skin.dq_weights_view().truncate(skin.num_dq_weights());
    }

    Ok(())
}

// ufbx.c:14107-14135 `ufbxi_read_skin_cluster`
#[inline(never)]
pub(crate) fn read_skin_cluster(
    uc: &Context,
    node: &NodeView,
    info: &ElementInfoView,
) -> Result<(), Fail> {
    let cluster: Option<&View<SkinCluster>> = push_element::<SkinCluster>(uc, info);
    ufbxi_check!(uc, cluster.is_some(), "cluster");
    let cluster: &View<SkinCluster> = cluster.unwrap();

    let indices: Option<&View<ValueArray>> = find_array(node, sp::Indexes.as_ptr(), b'i');
    let weights: Option<&View<ValueArray>> = find_array(node, sp::Weights.as_ptr(), b'r');

    // C: `if (indices && weights)` — both operands are side-effect free.
    if let (Some(indices), Some(weights)) = (indices, weights) {
        ufbxi_check!(
            uc,
            indices.size() == weights.size(),
            "indices->size == weights->size"
        );
        cluster.set_num_weights(indices.size());
        cluster.vertices_view().set_run(indices.data_run::<u32>());
        cluster.weights_view().set_run(weights.data_run::<Real>());
    }

    let transform: Option<&View<ValueArray>> = find_array(node, sp::Transform.as_ptr(), b'r');
    let transform_link: Option<&View<ValueArray>> =
        find_array(node, sp::TransformLink.as_ptr(), b'r');
    // C: `if (transform && transform_link)` — both operands are side-effect free.
    if let (Some(transform), Some(transform_link)) = (transform, transform_link) {
        ufbxi_check!(uc, transform.size() >= 16, "transform->size >= 16");
        ufbxi_check!(
            uc,
            transform_link.size() >= 16,
            "transform_link->size >= 16"
        );

        read_transform_matrix(cluster.mesh_node_to_bone_view(), transform.run::<Real>());
        read_transform_matrix(cluster.bind_to_world_view(), transform_link.run::<Real>());
    }

    Ok(())
}

// ufbx.c:14137-14169 `ufbxi_read_blend_channel`
#[inline(never)]
pub(crate) fn read_blend_channel(
    uc: &Context,
    node: &NodeView,
    info: &ElementInfoView,
) -> Result<(), Fail> {
    let channel: Option<&View<BlendChannel>> = push_element::<BlendChannel>(uc, info);
    ufbxi_check!(uc, channel.is_some(), "channel");
    let channel: &View<BlendChannel> = channel.unwrap();

    // C: `ufbx_real_list list = { NULL, 0 };`
    let mut list: List<Real> = crate::native::zeroed::zeroed();
    let full_weights: Option<&View<ValueArray>> = find_array(node, sp::FullWeights.as_ptr(), b'r');
    if let Some(full_weights) = full_weights {
        // The `'r'` payload is a run of `size` reals.
        View::<List<Real>, Mut>::from_mut(&mut list).set_run(full_weights.data_run::<Real>());
    }
    ufbxi_check!(
        uc,
        !uc.tmp_full_weights_view().push_copy_ref(&list).is_null(),
        // C-parity: verbatim post-expansion `#cond` text (see the C11 6.10.3.1
        // note in `sort_shader_prop_bindings`).
        "((ufbx_real_list*)ufbxi_push_size_copy((&uc->tmp_full_weights), sizeof(ufbx_real_list), (1), (&list)))"
    );

    // Blender saves blend shapes with DeformPercent as a field, not a property.
    // However, the animations are mapped to the DeformPercent property.
    let deform_percent = find_child(node, sp::DeformPercent.as_ptr());
    // C: `if (channel->element.props.props.count == 0 && deform_percent)` — the
    // `count == 0` operand is checked first, then the `deform_percent` presence;
    // both are side-effect free, so the nested form preserves the `&&` order.
    if channel.element().props().props_view().count() == 0 {
        if let Some(deform_percent) = deform_percent {
            let num_shape_props: usize = 1;
            let shape_props = uc.result_view().push_zero_run::<Prop>(num_shape_props);
            ufbxi_check!(uc, shape_props.is_some(), "shape_props");
            let shape_props = shape_props.unwrap();
            let shape_prop = shape_props.at(0);
            shape_prop.set_name(String::from_static(
                &sp::DeformPercent,
                sp::DeformPercent.len() - 1,
            ));
            shape_prop.set_internal_key(get_name_key(&sp::DeformPercent));
            shape_prop.set_type(PropType::Number);
            shape_prop.value_vec4_view().set_x(100.0 as Real);
            shape_prop.set_value_str(EMPTY_STRING.0);
            if let Some(got) = get_val1::<AsReal>(deform_percent) {
                shape_prop.value_vec4_view().set_x(got.0);
            }
            channel.element().props().props_view().set_run(shape_props);
        }
    }

    Ok(())
}

// ufbx.c:14171-14187 `typedef enum { ... } ufbxi_key_flags;`
// C-parity: `UFBXI_KEY_INTERPOLATION_LINEAR` (ufbx.c:14173) and
// `UFBXI_KEY_TANGENT_AUTO` (ufbx.c:14175) are enumerators defined for
// completeness with zero references in ufbx.c, and `UFBXI_KEY_VELOCITY_RIGHT` /
// `UFBXI_KEY_VELOCITY_NEXT_LEFT` (ufbx.c:14185-14186) are referenced only from
// the `#if 0` block at ufbx.c:14439-14455 (ported as the commented-out block
// below). C does not warn on unreferenced enumerators.
pub(crate) const KEY_INTERPOLATION_CONSTANT: u32 = 0x2;
#[allow(dead_code)]
pub(crate) const KEY_INTERPOLATION_LINEAR: u32 = 0x4;
pub(crate) const KEY_INTERPOLATION_CUBIC: u32 = 0x8;
#[allow(dead_code)]
pub(crate) const KEY_TANGENT_AUTO: u32 = 0x100;
pub(crate) const KEY_TANGENT_TCB: u32 = 0x200;
pub(crate) const KEY_TANGENT_USER: u32 = 0x400;
pub(crate) const KEY_TANGENT_BROKEN: u32 = 0x800;
pub(crate) const KEY_CONSTANT_NEXT: u32 = 0x100;
pub(crate) const KEY_CLAMP: u32 = 0x1000;
pub(crate) const KEY_TIME_INDEPENDENT: u32 = 0x2000;
pub(crate) const KEY_CLAMP_PROGRESSIVE: u32 = 0x4000;
pub(crate) const KEY_WEIGHTED_RIGHT: u32 = 0x1000000;
pub(crate) const KEY_WEIGHTED_NEXT_LEFT: u32 = 0x2000000;
#[allow(dead_code)]
pub(crate) const KEY_VELOCITY_RIGHT: u32 = 0x10000000;
#[allow(dead_code)]
pub(crate) const KEY_VELOCITY_NEXT_LEFT: u32 = 0x20000000;

// ufbx.c:14189-14250 `ufbxi_solve_auto_tangent`
#[inline(never)]
pub(crate) fn solve_auto_tangent(
    uc: &Context,
    prev_time: f64,
    time: f64,
    next_time: f64,
    prev_value: Real,
    value: Real,
    next_value: Real,
    weight_left: f32,
    weight_right: f32,
    auto_bias: f32,
    flags: u32,
) -> f32 {
    // Clamp tangent to zero if near either left or right key
    if flags & KEY_CLAMP != 0 {
        if math::fmin(
            math::fabs(as_f64!(prev_value - value)),
            math::fabs(as_f64!(next_value - value)),
        ) <= uc.opts_view().key_clamp_threshold()
        {
            return 0.0f32;
        }
    }

    // Time-independent: Set the initial slope to be the difference between the two keyframes.
    // C: the `ufbx_real` numerator is promoted to `double` by the `double`
    // denominator; the division itself happens in `double`.
    let mut slope: f64 = as_f64!(next_value - prev_value) / (next_time - prev_time);

    // Non-time-independent tangents seem to blend between left/right tangent and the total difference.
    if (flags & KEY_TIME_INDEPENDENT) == 0 {
        let slope_left: f64 = as_f64!(value - prev_value) / (time - prev_time);
        let slope_right: f64 = as_f64!(next_value - value) / (next_time - time);
        let delta: f64 = (time - prev_time) / (next_time - prev_time);
        slope = slope * 0.5 + (slope_left * (1.0 - delta) + slope_right * delta) * 0.5;

        let bias_weight: f64 = math::fabs(auto_bias as f64) / 100.0;
        if bias_weight > 0.0001 {
            let bias_target: f64 = if auto_bias as f64 > 0.0 {
                slope_right
            } else {
                slope_left
            };
            let bias_delta: f64 = bias_target - slope;
            slope = slope * (1.0 - bias_weight) + bias_target * bias_weight;

            // Auto bias larger than 500 (positive or negative) adds an absolute
            // value to the slope, determined by `((bias-500) / 100)^2 * 40`.
            let abs_bias_weight: f64 = bias_weight - 5.0;
            if abs_bias_weight > 0.0 {
                let mut bias_sign: f64 = if math::fabs(bias_delta) > 0.00001 {
                    bias_delta
                } else {
                    auto_bias as f64
                };
                bias_sign = if bias_sign > 0.0 { 1.0 } else { -1.0 };
                slope += abs_bias_weight * abs_bias_weight * bias_sign * 40.0;
            }
        }
    }

    // Prevent overshooting by clamping the slope in case either
    // tangent goes above/below the endpoints.
    if flags & KEY_CLAMP_PROGRESSIVE != 0 {
        // Split the slope to sign and a non-negative absolute value
        let slope_sign: f64 = if slope >= 0.0 { 1.0 } else { -1.0 };
        let mut abs_slope: f64 = slope_sign * slope;

        // Find limits for the absolute value of the slope
        let range_left: f64 = weight_left as f64 * (time - prev_time);
        let range_right: f64 = weight_right as f64 * (next_time - time);
        let mut max_left: f64 = if range_left > 0.0 {
            slope_sign * as_f64!(value - prev_value) / range_left
        } else {
            0.0
        };
        let mut max_right: f64 = if range_right > 0.0 {
            slope_sign * as_f64!(next_value - value) / range_right
        } else {
            0.0
        };

        // Clamp negative values and NaNs to zero
        if !(max_left > 0.0) {
            max_left = 0.0;
        }
        if !(max_right > 0.0) {
            max_right = 0.0;
        }

        // Clamp the absolute slope from both sides
        if abs_slope > max_left {
            abs_slope = max_left;
        }
        if abs_slope > max_right {
            abs_slope = max_right;
        }

        slope = slope_sign * abs_slope;
    }

    slope as f32
}

// ufbx.c:14252-14273 `ufbxi_solve_auto_tangent_left`
pub(crate) fn solve_auto_tangent_left(
    uc: &Context,
    prev_time: f64,
    time: f64,
    prev_value: Real,
    value: Real,
    weight_left: f32,
    auto_bias: f32,
    flags: u32,
) -> f32 {
    let _ = weight_left; // C: `(void)weight_left;`
    if flags & KEY_CLAMP_PROGRESSIVE != 0 {
        return 0.0f32;
    }
    if flags & KEY_CLAMP != 0 {
        if math::fabs(as_f64!(prev_value - value)) <= uc.opts_view().key_clamp_threshold() {
            return 0.0f32;
        }
    }

    let mut slope: f64 = as_f64!(value - prev_value) / (time - prev_time);

    if (flags & KEY_TIME_INDEPENDENT) == 0 {
        let abs_bias_weight: f64 = math::fabs(auto_bias as f64) / 100.0 - 5.0;
        if abs_bias_weight > 0.0 {
            let bias_sign: f64 = if auto_bias as f64 > 0.0 { 1.0 } else { -1.0 };
            slope += abs_bias_weight * abs_bias_weight * bias_sign * 40.0;
        }
    }

    slope as f32
}

// ufbx.c:14275-14296 `ufbxi_solve_auto_tangent_right`
pub(crate) fn solve_auto_tangent_right(
    uc: &Context,
    time: f64,
    next_time: f64,
    value: Real,
    next_value: Real,
    weight_right: f32,
    auto_bias: f32,
    flags: u32,
) -> f32 {
    let _ = weight_right; // C: `(void)weight_right;`
    if flags & KEY_CLAMP_PROGRESSIVE != 0 {
        return 0.0f32;
    }
    if flags & KEY_CLAMP != 0 {
        if math::fabs(as_f64!(next_value - value)) <= uc.opts_view().key_clamp_threshold() {
            return 0.0f32;
        }
    }

    let mut slope: f64 = as_f64!(next_value - value) / (next_time - time);

    if (flags & KEY_TIME_INDEPENDENT) == 0 {
        let abs_bias_weight: f64 = math::fabs(auto_bias as f64) / 100.0 - 5.0;
        if abs_bias_weight > 0.0 {
            let bias_sign: f64 = if auto_bias as f64 > 0.0 { 1.0 } else { -1.0 };
            slope += abs_bias_weight * abs_bias_weight * bias_sign * 40.0;
        }
    }

    slope as f32
}

// ufbx.c:14298-14308 `ufbxi_solve_tcb`
pub(crate) fn solve_tcb(
    p_slope_left: &mut f32,
    p_slope_right: &mut f32,
    tension: f64,
    continuity: f64,
    bias: f64,
    slope_left: f64,
    slope_right: f64,
    edge: bool,
) {
    let factor: f64 = if edge { 1.0 } else { 0.5 };
    let d00: f64 = factor * (1.0 - tension) * (1.0 + bias) * (1.0 - continuity);
    let d01: f64 = factor * (1.0 - tension) * (1.0 - bias) * (1.0 + continuity);
    let d10: f64 = factor * (1.0 - tension) * (1.0 + bias) * (1.0 + continuity);
    let d11: f64 = factor * (1.0 - tension) * (1.0 - bias) * (1.0 - continuity);

    *p_slope_left = (d00 * slope_left + d01 * slope_right) as f32;
    *p_slope_right = (d10 * slope_left + d11 * slope_right) as f32;
}

// Rust-port infrastructure (not a ufbx.c section): the `ufbx_extrapolation *`
// out-parameter of `ufbxi_read_extrapolation` travels as a view over the curve's
// own extrapolation fields, projected in place out of the (scene-arena) element.
impl View<AnimCurve> {
    #[inline(always)]
    pub(crate) fn pre_extrapolation_view(&self) -> &View<Extrapolation> {
        view_project!(self, pre_extrapolation)
    }

    #[inline(always)]
    pub(crate) fn post_extrapolation_view(&self) -> &View<Extrapolation> {
        view_project!(self, post_extrapolation)
    }
}

impl View<Extrapolation> {
    #[inline(always)]
    pub(crate) fn set_mode(&self, value: ExtrapolationMode) {
        view_write!(self, mode, value)
    }

    #[inline(always)]
    pub(crate) fn set_repeat_count(&self, value: i32) {
        view_write!(self, repeat_count, value)
    }
}

// ufbx.c:14310-14338 `ufbxi_read_extrapolation`
// `name` is the interned static run itself: `ufbxi_find_child` compares names by
// pointer VALUE, so the run's own address is the identity and the bytes are never
// dereferenced.
#[inline(never)]
pub(crate) fn read_extrapolation(
    p_extrapolation: &View<Extrapolation>,
    node: &NodeView,
    name: &[u8],
) {
    let child = find_child(node, name.as_ptr());
    let mut mode: ExtrapolationMode = ExtrapolationMode::Constant;
    let mut repeat_count: i32 = -1;

    if let Some(child) = child {
        // C: `int32_t mode_ch;` — uninitialized, only read when
        // `ufbxi_find_val1()` succeeded and wrote it.
        if let Some(mode_ch) = find_val1::<i32>(child, sp::Type.as_ptr()) {
            // C `switch (mode_ch)` over character literals; Rust patterns
            // cannot contain casts, so the `case` labels are named consts.
            const CASE_A: i32 = b'A' as i32;
            const CASE_C: i32 = b'C' as i32;
            const CASE_K: i32 = b'K' as i32;
            const CASE_M: i32 = b'M' as i32;
            const CASE_R: i32 = b'R' as i32;
            match mode_ch {
                CASE_A => mode = ExtrapolationMode::RepeatRelative,
                CASE_C => mode = ExtrapolationMode::Constant,
                CASE_K => mode = ExtrapolationMode::Slope,
                CASE_M => mode = ExtrapolationMode::Mirror,
                CASE_R => mode = ExtrapolationMode::Repeat,
                _ => { /* Unknown */ }
            }
            if let Some(got) = find_val1::<i32>(child, sp::Repetition.as_ptr()) {
                repeat_count = got;
                if repeat_count < 0 {
                    repeat_count = -1;
                }
            }
        }
    }

    p_extrapolation.set_mode(mode);
    p_extrapolation.set_repeat_count(repeat_count);
}

// ufbx.c:14340-14615 `ufbxi_read_animation_curve`
#[inline(never)]
pub(crate) fn read_animation_curve(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let curve: Option<&View<AnimCurve>> = push_element::<AnimCurve>(uc, info);
    ufbxi_check!(uc, curve.is_some(), "curve");
    let curve: &View<AnimCurve> = curve.unwrap();

    read_extrapolation(curve.pre_extrapolation_view(), node, &sp::Pre_Extrapolation);
    read_extrapolation(
        curve.post_extrapolation_view(),
        node,
        &sp::Post_Extrapolation,
    );

    if uc.opts_view().ignore_animation() {
        return Ok(());
    }

    // C: `ufbxi_value_array *times, *values, *attr_flags, *attrs, *refs;`
    // — declared uninitialized, each written by the `ufbxi_check(x = ...)`
    // assignment-in-condition below. Each descriptor is unwrapped right after
    // its own presence check.
    let times: Option<&View<ValueArray>> = find_array(node, sp::KeyTime.as_ptr(), b'l');
    ufbxi_check!(
        uc,
        times.is_some(),
        "times = ufbxi_find_array(node, ufbxi_KeyTime, 'l')"
    );
    let times: &View<ValueArray> = times.unwrap();
    let values: Option<&View<ValueArray>> = find_array(node, sp::KeyValueFloat.as_ptr(), b'r');
    ufbxi_check!(
        uc,
        values.is_some(),
        "values = ufbxi_find_array(node, ufbxi_KeyValueFloat, 'r')"
    );
    let values: &View<ValueArray> = values.unwrap();
    let attr_flags: Option<&View<ValueArray>> = find_array(node, sp::KeyAttrFlags.as_ptr(), b'i');
    ufbxi_check!(
        uc,
        attr_flags.is_some(),
        "attr_flags = ufbxi_find_array(node, ufbxi_KeyAttrFlags, 'i')"
    );
    let attr_flags: &View<ValueArray> = attr_flags.unwrap();
    let attrs: Option<&View<ValueArray>> = find_array(node, sp::KeyAttrDataFloat.as_ptr(), b'?');
    ufbxi_check!(
        uc,
        attrs.is_some(),
        "attrs = ufbxi_find_array(node, ufbxi_KeyAttrDataFloat, '?')"
    );
    let attrs: &View<ValueArray> = attrs.unwrap();
    let refs: Option<&View<ValueArray>> = find_array(node, sp::KeyAttrRefCount.as_ptr(), b'i');
    ufbxi_check!(
        uc,
        refs.is_some(),
        "refs = ufbxi_find_array(node, ufbxi_KeyAttrRefCount, 'i')"
    );
    let refs: &View<ValueArray> = refs.unwrap();

    // Time and value arrays that define the keyframes should be parallel
    ufbxi_check!(
        uc,
        times.size() == values.size(),
        "times->size == values->size"
    );

    // Flags and attributes are run-length encoded where KeyAttrRefCount (refs)
    // is an array that describes how many times to repeat a given flag/attribute.
    // Attributes consist of 4 32-bit floating point values per key.
    ufbxi_check!(
        uc,
        attr_flags.size() == refs.size(),
        "attr_flags->size == refs->size"
    );
    ufbxi_check!(
        uc,
        attrs.size() == refs.size().wrapping_mul(4u32 as usize),
        "attrs->size == refs->size * 4u"
    );

    let num_keys: usize = times.size();
    let keys = uc.result_view().push_run::<Keyframe>(num_keys);
    ufbxi_check!(uc, keys.is_some(), "keys");
    let keys = keys.unwrap();

    // C: `int64_t *p_time = (int64_t*)times->data;`
    //    `ufbx_real *p_value = (ufbx_real*)values->data;`
    //    `int32_t *p_flag = (int32_t*)attr_flags->data;`
    //    `float *p_attr = (float*)attrs->data;`
    //    `int32_t *p_ref = (int32_t*)refs->data, *p_ref_end = p_ref + refs->size;`
    // The five walking cursors are two indices over the payload runs: `i`, the
    // loop counter the `p_time`/`p_value` cursors advance with (one step per
    // key), and `run_ix`, the run-length cursor `p_flag`/`p_attr`/`p_ref` share
    // (`p_attr` addresses the four-float group at `run_ix * 4`). C's
    // `p_ref < p_ref_end` is `run_ix < refs_data.len()`.
    let times_data = times.run::<i64>();
    let values_data = values.run::<Real>();
    let flags_data = attr_flags.run::<i32>();
    // C-parity: `(float*)attrs->data` reinterprets the `'?'` (any-type) payload;
    // the array parser types a `KeyAttrDataFloat` array as `'i'` or `'f'`
    // (ufbx.c:8181-8184), both of which `run::<f32>()` accepts.
    let attrs_data = attrs.run::<f32>();
    let refs_data = refs.run::<i32>();

    // The previous key defines the weight/slope of the left tangent
    let mut slope_left: f32 = 0.0f32;
    let mut weight_left: f32 = 0.333333f32;
    // float velocity_left = 0.0f;

    let mut prev_time: f64 = 0.0;
    let mut next_time: f64 = 0.0;

    let mut refs_left: i32 = 0;
    let mut run_ix: usize = 0;
    if num_keys > 0 {
        // `times_data` holds `num_keys` entries, which is non-empty in this branch.
        next_time = times_data.copy_at(0) as f64 / uc.ktime_sec_double();
        if run_ix < refs_data.len() {
            refs_left = refs_data.copy_at(run_ix);
        }
    }

    // C: `for (size_t i = 0; i < num_keys; i++) { ufbx_keyframe *key = &keys[i]; ... }`
    for (i, key) in keys.iter().enumerate() {
        ufbxi_check!(uc, refs_left > 0, "refs_left > 0");

        let value: Real = values_data.copy_at(i);
        if i == 0 {
            curve.set_min_value(value);
            curve.set_max_value(value);
        } else {
            curve.set_min_value(min_real(curve.min_value(), value));
            curve.set_max_value(max_real(curve.max_value(), value));
        }

        key.set_time(next_time);
        key.set_value(value);

        if i + 1 < num_keys {
            next_time = times_data.copy_at(i + 1) as f64 / uc.ktime_sec_double();
        }

        // `refs_left > 0` (checked above) holds only while `run_ix` is still
        // below `refs_data.len()`, and `flags_data`/`attrs_data` are `refs.size`
        // and `refs.size * 4` long, so the current run's flag and four-float
        // group are in bounds.
        let flags: u32 = flags_data.copy_at(run_ix) as u32;

        // C: `p_attr[k]` — the four-float group of the current run.
        let attr_ix: usize = run_ix * 4;
        let mut slope_right: f32 = attrs_data.copy_at(attr_ix);
        let mut weight_right: f32 = 0.333333f32;
        //float velocity_right = 0.0f;
        let mut next_slope_left: f32 = attrs_data.copy_at(attr_ix + 1);
        let mut next_weight_left: f32 = 0.333333f32;
        // float next_velocity_left = 0.0f;

        if (flags & (KEY_WEIGHTED_RIGHT | KEY_WEIGHTED_NEXT_LEFT)) != 0 {
            // At least one of the tangents is weighted. The weights are encoded as
            // two 0.4 _decimal_ fixed point values that are packed into 32 bits and
            // interpreted as a 32-bit float.
            // C: `uint32_t packed_weights;` + `memcpy(&packed_weights, &p_attr[2], sizeof(uint32_t));`
            let packed_weights: u32 = attrs_data.copy_at(attr_ix + 2).to_bits();

            if flags & KEY_WEIGHTED_RIGHT != 0 {
                // Right tangent is weighted
                weight_right = (packed_weights & 0xffff) as f32 * 0.0001f32;
            }

            if flags & KEY_WEIGHTED_NEXT_LEFT != 0 {
                // Next left tangent is weighted
                next_weight_left = (packed_weights >> 16) as f32 * 0.0001f32;
            }
        }
        // C: `#if 0` (velocities are parsed but unused)
        //
        //     if ((flags & (UFBXI_KEY_VELOCITY_RIGHT|UFBXI_KEY_VELOCITY_NEXT_LEFT)) != 0) {
        //         // Velocities are encoded in the same way as weights, see above.
        //         uint32_t packed_velocities;
        //         memcpy(&packed_velocities, &p_attr[3], sizeof(uint32_t));
        //
        //         if (flags & UFBXI_KEY_VELOCITY_RIGHT) {
        //             // Right tangent has velocity
        //             velocity_right = (float)(int16_t)(packed_velocities & 0xffff) * 0.0001f;
        //         }
        //
        //         if (flags & UFBXI_KEY_VELOCITY_NEXT_LEFT) {
        //             // Next left tangent has velocity
        //             next_velocity_left = (float)(int16_t)(packed_velocities >> 16) * 0.0001f;
        //         }
        //     }
        //
        // C: `#endif`

        if flags & KEY_INTERPOLATION_CONSTANT != 0 {
            // Constant interpolation: Set cubic tangents to flat.

            if flags & KEY_CONSTANT_NEXT != 0 {
                // Take constant value from next key
                key.set_interpolation(Interpolation::ConstantNext);
            } else {
                // Take constant value from the previous key
                key.set_interpolation(Interpolation::ConstantPrev);
            }

            // C: `weight_right = next_weight_left = 0.333333f;`
            next_weight_left = 0.333333f32;
            weight_right = next_weight_left;
            // C: `slope_right = next_slope_left = 0.0f;`
            next_slope_left = 0.0f32;
            slope_right = next_slope_left;
        } else if flags & KEY_INTERPOLATION_CUBIC != 0 {
            // Cubic interpolation
            key.set_interpolation(Interpolation::Cubic);

            if flags & KEY_TANGENT_TCB != 0 {
                let mut tcb_slope_left: f64 = 0.0;
                let mut tcb_slope_right: f64 = 0.0;
                let mut tcb_edge: bool = false;
                if i > 0 && key.time() > prev_time {
                    // `i > 0` bounds the element preceding element `i` of the
                    // `num_keys`-long `values` run.
                    tcb_slope_left = as_f64!(key.value() - values_data.copy_at(i - 1))
                        / (key.time() - prev_time);
                } else {
                    tcb_edge = true;
                }
                if i + 1 < num_keys && next_time > key.time() {
                    // `i + 1 < num_keys` bounds the element following element `i`
                    // of the `values` run.
                    tcb_slope_right = as_f64!(values_data.copy_at(i + 1) - key.value())
                        / (next_time - key.time());
                } else {
                    tcb_edge = true;
                }

                solve_tcb(
                    &mut slope_left,
                    &mut slope_right,
                    attrs_data.copy_at(attr_ix) as f64,
                    attrs_data.copy_at(attr_ix + 1) as f64,
                    attrs_data.copy_at(attr_ix + 2) as f64,
                    tcb_slope_left,
                    tcb_slope_right,
                    tcb_edge,
                );

                // TODO: How to handle these?
                next_slope_left = 0.0f32;
                next_weight_left = 0.333333f32;
                // next_velocity_left = 0.0f;
            } else if flags & KEY_TANGENT_USER != 0 {
                // User tangents

                if flags & KEY_TANGENT_BROKEN != 0 {
                    // Broken tangents: No need to modify slopes
                } else {
                    // Unified tangents: Use right slope for both sides
                    // TODO: ??? slope_left = slope_right;
                }
            } else {
                // TODO: Auto break (0x800)

                if i > 0 && i + 1 < num_keys && key.time() > prev_time && next_time > key.time() {
                    if math::fabs((slope_left + slope_right) as f64) <= 0.0001f32 as f64 {
                        // C: `slope_left = slope_right = ufbxi_solve_auto_tangent(...)`
                        // `i > 0` / `i + 1 < num_keys` bound the neighbouring
                        // elements of the `values` run around element `i`.
                        slope_right = solve_auto_tangent(
                            uc,
                            prev_time,
                            key.time(),
                            next_time,
                            values_data.copy_at(i - 1),
                            key.value(),
                            values_data.copy_at(i + 1),
                            weight_left,
                            weight_right,
                            slope_right,
                            flags,
                        );
                        slope_left = slope_right;
                    } else {
                        slope_left = solve_auto_tangent(
                            uc,
                            prev_time,
                            key.time(),
                            next_time,
                            values_data.copy_at(i - 1),
                            key.value(),
                            values_data.copy_at(i + 1),
                            weight_left,
                            weight_right,
                            -slope_left,
                            flags,
                        );
                        slope_right = solve_auto_tangent(
                            uc,
                            prev_time,
                            key.time(),
                            next_time,
                            values_data.copy_at(i - 1),
                            key.value(),
                            values_data.copy_at(i + 1),
                            weight_left,
                            weight_right,
                            slope_right,
                            flags,
                        );
                    }
                } else if i > 0 && key.time() > prev_time {
                    // C: `slope_left = slope_right = ufbxi_solve_auto_tangent_left(...)`
                    // `i > 0` bounds the element preceding element `i`.
                    slope_right = solve_auto_tangent_left(
                        uc,
                        prev_time,
                        key.time(),
                        values_data.copy_at(i - 1),
                        key.value(),
                        weight_left,
                        -slope_left,
                        flags,
                    );
                    slope_left = slope_right;
                } else if i + 1 < num_keys && next_time > key.time() {
                    // C: `slope_left = slope_right = ufbxi_solve_auto_tangent_right(...)`
                    // `i + 1 < num_keys` bounds the element following element `i`.
                    slope_right = solve_auto_tangent_right(
                        uc,
                        key.time(),
                        next_time,
                        key.value(),
                        values_data.copy_at(i + 1),
                        weight_right,
                        slope_right,
                        flags,
                    );
                    slope_left = slope_right;
                } else {
                    // Only / invalid keyframe: Set both slopes to zero
                    // C: `slope_left = slope_right = 0.0f;`
                    slope_right = 0.0f32;
                    slope_left = slope_right;
                }

                // ??? Looks like at least MotionBuilder adjusts weight and auto bias to
                // implement velocity and the velocity information in the file is purely
                // for UI (?) If auto bias is not accounted for the velocity computation
                // below results in the correct tangents, but with auto bias the velocity
                // seems to be accounted for twice resulting in incorrect values...
                //
                // C: `#if 0`
                //
                //     if (weight_left >= UFBX_EPSILON) {
                //         slope_left *= (float)(1.0 - ufbx_fmin(velocity_left / weight_left, 1.0));
                //     }
                //     if (weight_right >= UFBX_EPSILON) {
                //         slope_right *= (float)(1.0 - ufbx_fmin(velocity_right / weight_right, 1.0));
                //     }
                //
                // C: `#endif`
            }
        } else {
            // Linear or unknown interpolation: Set cubic tangents to match
            // the linear interpolation with weights of 1/3.
            key.set_interpolation(Interpolation::Linear);

            weight_right = 0.333333f32;
            next_weight_left = 0.333333f32;

            if next_time > key.time() {
                let delta_time: f64 = next_time - key.time();
                if delta_time > 0.0 {
                    // `next_time` still equals `key.time()` on the last key (it is
                    // only advanced while `i + 1 < num_keys`), so reaching this
                    // branch implies `i + 1 < num_keys`, bounding the next element
                    // of the `values` run.
                    let slope: f64 = as_f64!(values_data.copy_at(i + 1) - key.value()) / delta_time;
                    // C: `slope_right = next_slope_left = (float)slope;`
                    next_slope_left = slope as f32;
                    slope_right = next_slope_left;
                } else {
                    // C: `slope_right = next_slope_left = 0.0f;`
                    next_slope_left = 0.0f32;
                    slope_right = next_slope_left;
                }
            } else {
                // C: `slope_right = next_slope_left = 0.0f;`
                next_slope_left = 0.0f32;
                slope_right = next_slope_left;
            }
        }

        // Set the tangents based on weights (dx relative to the time difference
        // between the previous/next key) and slope (simply d = slope * dx)
        if key.time() > prev_time {
            let delta: f64 = key.time() - prev_time;
            // C: `key->left.dx = (float)(weight_left * delta);`
            //    `key->left.dy = key->left.dx * slope_left;` — `dx` holds the
            //    stored `(float)` value the `dy` product reads back.
            let dx: f32 = (weight_left as f64 * delta) as f32;
            key.set_left(Tangent {
                dx,
                dy: dx * slope_left,
            });
        } else {
            key.set_left(Tangent {
                dx: 0.0f32,
                dy: 0.0f32,
            });
        }

        if next_time > key.time() {
            let delta: f64 = next_time - key.time();
            // C: `key->right.dx = (float)(weight_right * delta);`
            //    `key->right.dy = key->right.dx * slope_right;`
            let dx: f32 = (weight_right as f64 * delta) as f32;
            key.set_right(Tangent {
                dx,
                dy: dx * slope_right,
            });
        } else {
            key.set_right(Tangent {
                dx: 0.0f32,
                dy: 0.0f32,
            });
        }

        slope_left = next_slope_left;
        weight_left = next_weight_left;
        // velocity_left = next_velocity_left;
        prev_time = key.time();

        // Decrement attribute refcount and potentially move to the next one.
        // C: `if (--refs_left == 0)`
        refs_left = refs_left.wrapping_sub(1);
        if refs_left == 0 {
            // C: `p_flag++; p_attr += 4; p_ref++;` — the three cursors share
            // `run_ix`, which the `refs_data.len()` comparison below re-bounds
            // before any read.
            run_ix += 1;
            if run_ix < refs_data.len() {
                refs_left = refs_data.copy_at(run_ix);
            }
        }
        // C: `p_time++; p_value++;` — the `enumerate` counter advances both.
    }

    curve.keyframes_view().set_run(keys);

    Ok(())
}

// ufbx.c:14617-14629 `ufbxi_read_material`
#[inline(never)]
pub(crate) fn read_material(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let material: Option<&View<Material>> = push_element::<Material>(uc, info);
    ufbxi_check!(uc, material.is_some(), "material");
    let material: &View<Material> = material.unwrap();

    if let Some(got) = find_val1::<Checked<String>>(node, sp::ShadingModel.as_ptr()) {
        material.set_shading_model_name(got.0);
    } else {
        material.set_shading_model_name(EMPTY_STRING.0);
    }

    material.set_shader_prop_prefix(EMPTY_STRING.0);

    Ok(())
}

// ufbx.c:14631-14653 `ufbxi_read_texture`
#[inline(never)]
pub(crate) fn read_texture(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let texture: Option<&View<Texture>> = push_element::<Texture>(uc, info);
    ufbxi_check!(uc, texture.is_some(), "texture");
    let texture: &View<Texture> = texture.unwrap();

    texture.set_type(TextureType::File);

    texture.set_filename(EMPTY_STRING.0);
    texture.set_absolute_filename(EMPTY_STRING.0);
    texture.set_relative_filename(EMPTY_STRING.0);

    if let Some(got) = find_val1::<Checked<String>>(node, sp::FileName.as_ptr()) {
        texture.set_absolute_filename(got.0);
    }
    if let Some(got) = find_val1::<Checked<String>>(node, sp::Filename.as_ptr()) {
        texture.set_absolute_filename(got.0);
    }
    if let Some(got) = find_val1::<Checked<String>>(node, sp::RelativeFileName.as_ptr()) {
        texture.set_relative_filename(got.0);
    }
    if let Some(got) = find_val1::<Checked<String>>(node, sp::RelativeFilename.as_ptr()) {
        texture.set_relative_filename(got.0);
    }

    if let Some(got) = find_val1::<Blob>(node, sp::FileName.as_ptr()) {
        texture.set_raw_absolute_filename(got);
    }
    if let Some(got) = find_val1::<Blob>(node, sp::Filename.as_ptr()) {
        texture.set_raw_absolute_filename(got);
    }
    if let Some(got) = find_val1::<Blob>(node, sp::RelativeFileName.as_ptr()) {
        texture.set_raw_relative_filename(got);
    }
    if let Some(got) = find_val1::<Blob>(node, sp::RelativeFilename.as_ptr()) {
        texture.set_raw_relative_filename(got);
    }

    Ok(())
}

// ufbx.c:14655-14682 `ufbxi_read_layered_texture`
#[inline(never)]
pub(crate) fn read_layered_texture(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let texture: Option<&View<Texture>> = push_element::<Texture>(uc, info);
    ufbxi_check!(uc, texture.is_some(), "texture");
    let texture: &View<Texture> = texture.unwrap();

    texture.set_type(TextureType::Layered);

    texture.set_filename(EMPTY_STRING.0);
    texture.set_absolute_filename(EMPTY_STRING.0);
    texture.set_relative_filename(EMPTY_STRING.0);

    let extra: Option<&View<TextureExtra>> = push_element_extra(uc, texture);
    ufbxi_check!(uc, extra.is_some(), "extra");

    let alphas: Option<&View<ValueArray>> = find_array(node, sp::Alphas.as_ptr(), b'r');
    if let Some(alphas) = alphas {
        extra
            .unwrap()
            .alphas_view()
            .set_run(alphas.data_run::<Real>());
    }

    let blend_modes: Option<&View<ValueArray>> = find_array(node, sp::BlendModes.as_ptr(), b'i');
    if let Some(blend_modes) = blend_modes {
        extra
            .unwrap()
            .blend_modes_view()
            .set_run(blend_modes.data_run::<i32>());
    }

    Ok(())
}

// ufbx.c:14684-14707 `ufbxi_read_video`
#[inline(never)]
pub(crate) fn read_video(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let video: Option<&View<Video>> = push_element::<Video>(uc, info);
    ufbxi_check!(uc, video.is_some(), "video");
    let video: &View<Video> = video.unwrap();

    video.set_filename(EMPTY_STRING.0);
    video.set_absolute_filename(EMPTY_STRING.0);
    video.set_relative_filename(EMPTY_STRING.0);

    if let Some(got) = find_val1::<Checked<String>>(node, sp::FileName.as_ptr()) {
        video.set_absolute_filename(got.0);
    }
    if let Some(got) = find_val1::<Checked<String>>(node, sp::Filename.as_ptr()) {
        video.set_absolute_filename(got.0);
    }
    if let Some(got) = find_val1::<Checked<String>>(node, sp::RelativeFileName.as_ptr()) {
        video.set_relative_filename(got.0);
    }
    if let Some(got) = find_val1::<Checked<String>>(node, sp::RelativeFilename.as_ptr()) {
        video.set_relative_filename(got.0);
    }

    if let Some(got) = find_val1::<Blob>(node, sp::FileName.as_ptr()) {
        video.set_raw_absolute_filename(got);
    }
    if let Some(got) = find_val1::<Blob>(node, sp::Filename.as_ptr()) {
        video.set_raw_absolute_filename(got);
    }
    if let Some(got) = find_val1::<Blob>(node, sp::RelativeFileName.as_ptr()) {
        video.set_raw_relative_filename(got);
    }
    if let Some(got) = find_val1::<Blob>(node, sp::RelativeFilename.as_ptr()) {
        video.set_raw_relative_filename(got);
    }

    let content_node = find_child(node, sp::Content.as_ptr());
    read_embedded_blob(uc, video.content_view(), content_node)?;

    Ok(())
}

// ufbx.c:14709-14726 `ufbxi_read_anim_stack`
#[inline(never)]
pub(crate) fn read_anim_stack(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let _ = node; // C: `(void)node;`

    let stack: Option<&View<AnimStack>> = push_element::<AnimStack>(uc, info);
    ufbxi_check!(uc, stack.is_some(), "stack");
    let stack: &View<AnimStack> = stack.unwrap();

    let hash: u32 = crate::native::hash::hash_ptr!(info.name_view().data());
    // The map only reads the key slot, so a temporary holding the same interned
    // name pointer stands in for C's `&info->name.data`.
    let key: *const u8 = info.name_view().data();
    let entry = uc.anim_stack_map().find(hash, &key);
    if entry.is_none() {
        let entry = uc.anim_stack_map().insert(hash, &key);
        ufbxi_check!(uc, entry.is_some(), "entry");
        entry.unwrap().set(TmpAnimStack {
            name: key,
            stack: stack.get(),
        });
    }

    Ok(())
}

// ufbx.c:14728-14770 `ufbxi_read_pose`
#[inline(never)]
pub(crate) fn read_pose(
    uc: &Context,
    node: &NodeView,
    info: &ElementInfoView,
    sub_type: &[u8],
) -> Result<(), Fail> {
    let pose: Option<&View<Pose>> = push_element::<Pose>(uc, info);
    ufbxi_check!(uc, pose.is_some(), "pose");
    let pose: &View<Pose> = pose.unwrap();

    // TODO: What are the actual other types?
    // C-parity: `sub_type` is matched by POINTER IDENTITY against the interned
    // `ufbxi_BindPose` constant, so compare the borrowed run's own address.
    pose.set_is_bind_pose(sub_type.as_ptr() == sp::BindPose.as_ptr());

    let mut num_bones: usize = 0;
    // C: `ufbxi_for(ufbxi_node, n, node->children, node->num_children)`
    for n in node.children_iter() {
        if n.name() != sp::PoseNode.as_ptr() {
            continue;
        }

        // Bones are linked with FBX names/IDs bypassing the connection system (!?)
        // C: `uint64_t fbx_id;` — written on every path that does not `continue`.
        let mut fbx_id: u64;
        if uc.version() < 7000 {
            let Some(Unchecked(name)) = find_val1::<Unchecked<*const u8>>(n, sp::Node.as_ptr())
            else {
                continue;
            };
            fbx_id = synthetic_id_from_string(uc, name);
            ufbxi_check!(uc, fbx_id != 0, "fbx_id");
        } else {
            let Some(got) = find_val1::<i64>(n, sp::Node.as_ptr()) else {
                continue;
            };
            fbx_id = got as u64;
            validate_fbx_id(uc, &mut fbx_id)?;
        }

        let matrix: Option<&View<ValueArray>> = find_array(n, sp::Matrix.as_ptr(), b'r');
        let Some(matrix) = matrix else {
            continue;
        };
        ufbxi_check!(uc, matrix.size() >= 16, "matrix->size >= 16");

        let tmp_pose = uc.tmp_stack_view().push_one::<TmpBonePose>();
        ufbxi_check!(uc, tmp_pose.is_some(), "tmp_pose");
        let tmp_pose = tmp_pose.unwrap();

        num_bones += 1;
        tmp_pose.set_bone_fbx_id(fbx_id);
        read_transform_matrix(tmp_pose.bone_to_world_view(), matrix.run::<Real>());
    }

    // HACK: Transport `ufbxi_tmp_bone_pose` array through the `ufbx_bone_pose` pointer
    // The `num_bones` `TmpBonePose` values pushed by the loop are the top of
    // `tmp_stack`, so `push_pop` moves exactly that run into `tmp`; C's
    // field-write order is kept.
    let tmp_poses = uc
        .tmp_view()
        .push_pop_run::<TmpBonePose>(uc.tmp_stack_view(), num_bones);
    ufbxi_check!(uc, tmp_poses.is_some(), "pose->bone_poses.data");
    // HACK: Transport `ufbxi_tmp_bone_pose` array through the `ufbx_bone_pose` pointer
    // SAFETY: `ufbxi_finalize_scene()` reads the list back as `TmpBonePose` before it
    // stores the real `ufbx_bone_pose` array; nothing reads it in between.
    unsafe {
        pose.bone_poses_view()
            .set_data(tmp_poses.unwrap().as_ptr() as *const BonePose);
        pose.bone_poses_view().set_count(num_bones);
    }

    Ok(())
}

// ufbx.c:14772-14778 `ufbxi_sort_shader_prop_bindings`
#[inline(never)]
pub(crate) fn sort_shader_prop_bindings(
    uc: &Context,
    bindings: Run<'_, ShaderPropBinding>,
) -> Result<(), Fail> {
    ufbxi_check!(
        uc,
        uc.grow_tmp_arr(bindings
                    .len()
                    .wrapping_mul(size_of::<ShaderPropBinding>())),
        // C-parity: `ufbxi_check`'s `cond` is not preceded by `#`/`##` in its own
        // replacement list, so argument prescan expands `ufbxi_grow_array` before
        // `ufbxi_cond_str` stringifies it (C11 6.10.3.1). Verbatim post-expansion text.
        "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->tmp_arr)), (&uc->tmp_arr), (&uc->tmp_arr_size), (count * sizeof(ufbx_shader_prop_binding)))"
    );
    macro_stable_sort_run(32, bindings, uc.tmp_arr_run(), |a, b| {
        sp::str_less(a.shader_prop_view().bytes(), b.shader_prop_view().bytes())
    });
    Ok(())
}

// ufbx.c:14781-14818 `ufbxi_read_binding_table`
#[inline(never)]
pub(crate) fn read_binding_table(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let bindings: Option<&View<ShaderBinding>> = push_element::<ShaderBinding>(uc, info);
    ufbxi_check!(uc, bindings.is_some(), "bindings");
    let bindings: &View<ShaderBinding> = bindings.unwrap();

    let mut num_entries: usize = 0;
    // C: `ufbxi_for (ufbxi_node, n, node->children, node->num_children)`
    for n in node.children_iter() {
        if n.name() != sp::Entry.as_ptr() {
            continue;
        }

        // C: `ufbx_string src, dst; const char *src_type, *dst_type;` — all
        // four written by the `"SCSC"` fetch before any read.
        let Some((Checked(src), Checked(src_type), Checked(dst), Checked(dst_type))) =
            get_val4::<Checked<String>, Checked<*const u8>, Checked<String>, Checked<*const u8>>(n)
        else {
            continue;
        };

        if src_type == sp::FbxPropertyEntry.as_ptr() && dst_type == sp::FbxSemanticEntry.as_ptr() {
            let bind = ShaderPropBinding {
                material_prop: src,
                shader_prop: dst,
            };
            ufbxi_check!(
                uc,
                !uc.tmp_stack_view().push_copy_ref(&bind).is_null(),
                "bind"
            );
            num_entries += 1;
        } else if src_type == sp::FbxSemanticEntry.as_ptr()
            && dst_type == sp::FbxPropertyEntry.as_ptr()
        {
            let bind = ShaderPropBinding {
                material_prop: dst,
                shader_prop: src,
            };
            ufbxi_check!(
                uc,
                !uc.tmp_stack_view().push_copy_ref(&bind).is_null(),
                "bind"
            );
            num_entries += 1;
        }
    }

    ufbxi_check!(
        uc,
        bindings
            .prop_bindings_view()
            .push_pop(uc.result_view(), uc.tmp_stack_view(), num_entries),
        "bindings->prop_bindings.data"
    );

    sort_shader_prop_bindings(uc, Run::from_list(bindings.prop_bindings_view()))?;

    Ok(())
}

// ufbx.c:14820-14828 `ufbxi_read_selection_set`
#[inline(never)]
pub(crate) fn read_selection_set(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let _ = node; // C: `(void)node;`

    let set: Option<&View<SelectionSet>> = push_element::<SelectionSet>(uc, info);
    ufbxi_check!(uc, set.is_some(), "set");

    Ok(())
}

// ufbx.c:14830-14837 `ufbxi_find_uint32_list`
// `name` stays a raw `*const u8`: it is an interned pooled-string pointer
// compared by IDENTITY inside `find_child` (never dereferenced), the same
// convention `find_array`/`find_val1` carry as safe fns.
//
// # Safety
// The array named `name`, if `node` has one, must be parsed into the result
// buffer (`UFBXI_ARRAY_FLAG_RESULT` in `ufbxi_is_array_node`), so its payload
// lives as long as the scene that `dst` belongs to.
#[inline(never)]
pub(crate) fn find_uint32_list(dst: &View<List<u32>, Mut>, node: &NodeView, name: &'static [u8]) {
    let arr: Option<&View<ValueArray>> = find_array(node, name.as_ptr(), b'i');
    if let Some(arr) = arr {
        dst.set_run(arr.data_run::<u32>());
    }
}

// ufbx.c:14839-14854 `ufbxi_read_selection_node`
#[inline(never)]
pub(crate) fn read_selection_node(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let sel: Option<&View<SelectionNode>> = push_element::<SelectionNode>(uc, info);
    ufbxi_check!(uc, sel.is_some(), "sel");
    let sel: &View<SelectionNode> = sel.unwrap();

    let mut in_set: i32 = 0;
    if let Some(got) = find_val1::<i32>(node, sp::IsTheNodeInSet.as_ptr()) {
        in_set = got;
    }
    // C: `if (ufbxi_find_val1(...) && in_set != 0)` — the write above happens
    // exactly when the fetch succeeds, so the combined test reads as follows.
    if in_set != 0 {
        sel.set_include_node(true);
    }

    find_uint32_list(sel.vertices_view(), node, &sp::VertexIndexArray);
    find_uint32_list(sel.edges_view(), node, &sp::EdgeIndexArray);
    find_uint32_list(sel.faces_view(), node, &sp::PolygonIndexArray);

    Ok(())
}

// ufbx.c:14856-14866 `ufbxi_read_character`
#[inline(never)]
pub(crate) fn read_character(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let _ = node; // C: `(void)node;`

    let character: Option<&View<Character>> = push_element::<Character>(uc, info);
    ufbxi_check!(uc, character.is_some(), "character");

    // TODO: There's some extremely cursed all-caps data in characters

    Ok(())
}

// ufbx.c:14868-14881 `ufbxi_read_audio_clip`
#[inline(never)]
pub(crate) fn read_audio_clip(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let audio: Option<&View<AudioClip>> = push_element::<AudioClip>(uc, info);
    ufbxi_check!(uc, audio.is_some(), "audio");
    let audio: &View<AudioClip> = audio.unwrap();

    audio.set_filename(EMPTY_STRING.0);
    audio.set_absolute_filename(EMPTY_STRING.0);
    audio.set_relative_filename(EMPTY_STRING.0);

    let content_node = find_child(node, sp::Content.as_ptr());
    let content_blob: &BlobView = audio.content_view();
    read_embedded_blob(uc, content_blob, content_node)?;

    Ok(())
}

// ufbx.c:14883-14886 `typedef struct { ufbx_constraint_type type; const char *name; } ufbxi_constraint_type;`
// Named `ConstraintTypeEntry` rather than the mechanical `ConstraintType`
// because the public `ufbx_constraint_type` already owns that Rust name in
// `generated.rs`.
#[repr(C)]
pub(crate) struct ConstraintTypeEntry {
    pub type_: ConstraintType,
    pub name: &'static [u8],
}
// The table below is immutable and its `name` pointers reference immutable
// string literals, so sharing is sound (same rationale as `ScaleHelperProp`).

// ufbx.c:14888-14895 `ufbxi_constraint_types`
static CONSTRAINT_TYPES: [ConstraintTypeEntry; 6] = [
    ConstraintTypeEntry {
        type_: ConstraintType::Aim,
        name: b"Aim",
    },
    ConstraintTypeEntry {
        type_: ConstraintType::Parent,
        name: b"Parent-Child",
    },
    ConstraintTypeEntry {
        type_: ConstraintType::Position,
        name: b"Position From Positions",
    },
    ConstraintTypeEntry {
        type_: ConstraintType::Rotation,
        name: b"Rotation From Rotations",
    },
    ConstraintTypeEntry {
        type_: ConstraintType::Scale,
        name: b"Scale From Scales",
    },
    ConstraintTypeEntry {
        type_: ConstraintType::SingleChainIk,
        name: b"Single Chain IK",
    },
];

// ufbx.c:14897-14918 `ufbxi_read_constraint`
#[inline(never)]
pub(crate) fn read_constraint(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let _ = node; // C: `(void)node;`

    let constraint: Option<&View<Constraint>> = push_element::<Constraint>(uc, info);
    ufbxi_check!(uc, constraint.is_some(), "constraint");
    let constraint: &View<Constraint> = constraint.unwrap();

    if let Some(got) = find_val1::<Checked<String>>(node, sp::Type.as_ptr()) {
        constraint.set_type_name(got.0);
    } else {
        constraint.set_type_name(EMPTY_STRING.0);
    }

    // C: `ufbxi_for(const ufbxi_constraint_type, ctype, ufbxi_constraint_types, ufbxi_arraycount(ufbxi_constraint_types))`
    for ctype in CONSTRAINT_TYPES.iter() {
        if constraint.type_name_view().c_str().as_ref().as_bytes() == ctype.name {
            constraint.set_type(ctype.type_);
            break;
        }
    }

    // TODO: There's some extremely cursed all-caps data in characters

    Ok(())
}

// ufbx.c:14920-15022 `ufbxi_read_synthetic_attribute`
//
// # Safety
// `sub_type` and `super_type` must each be NUL-terminated within their own run:
// `strlen` walks `sub_type` from `as_ptr()` for the unknown-attribute fallback
// and `read_unknown` walks `super_type` the same way — an obligation `&[u8]`
// does not carry.
#[inline(never)]
pub(crate) fn read_synthetic_attribute(
    uc: &Context,
    node: &NodeView,
    info: &ElementInfoView,
    type_str: String,
    sub_type: String,
    super_type: String,
) -> Result<(), Fail> {
    let mut sub_type: String = sub_type;

    // Some legacy (version 6000) files store mesh nodes without any `sub_type`
    // There seems to be no robust indicator, so detect it from `Vertices` and `PolygonVertexIndex`
    // C-parity: `sub_type` is matched by POINTER IDENTITY against the interned
    // constants, so compare the borrowed run's own address; the interned
    // `ufbxi_Mesh` static carries its own terminator, matching the run-plus-NUL
    // span this parameter takes.
    if sub_type.data == EMPTY_CHAR.as_ptr() {
        let node_vertices = find_child(node, sp::Vertices.as_ptr());
        let node_indices = find_child(node, sp::PolygonVertexIndex.as_ptr());
        if node_vertices.is_some() && node_indices.is_some() {
            sub_type = String::from_static(&sp::Mesh, sp::Mesh.len() - 1);
        }
    }

    if (sub_type.data == EMPTY_CHAR.as_ptr() || sub_type.data == sp::Model.as_ptr())
        && type_str.data == sp::Model.as_ptr()
    {
        // Plain model
        return Ok(());
    }

    // C: `ufbxi_element_info attrib_info = *info;` — struct assignment is a
    // memcpy; `ufbxi_element_info` has no Rust `Copy` (it embeds the generated
    // `ufbx_props`), so read the bytes through the view instead.
    let mut attrib_info: ElementInfo = info.copied();

    attrib_info.fbx_id = push_synthetic_id(uc);

    // Use type and name from NodeAttributeName if it exists *uniquely*
    // C: `ufbx_string type_and_name;` — fully written by `ufbxi_find_val1`
    // before any read; zero-initialized here (no upstream `ufbxi_uninit` marker).
    if let Some(Unchecked(type_and_name)) =
        find_val1::<Unchecked<String>>(node, sp::NodeAttributeName.as_ptr())
    {
        // C: `ufbx_string attrib_type_str, attrib_name_str;` — both written by
        // `ufbxi_split_type_and_name`; zero-initialized here.
        let (mut attrib_type_str, mut attrib_name_str): (String, String) =
            crate::native::zeroed::zeroed();
        split_type_and_name(
            uc,
            View::from_ref(&type_and_name),
            &mut attrib_type_str,
            &mut attrib_name_str,
        )?;
        if attrib_name_str.length > 0 {
            attrib_info.name = attrib_name_str;
            let attrib_id: u64 = synthetic_id_from_string(uc, type_and_name.data);
            ufbxi_check!(uc, attrib_id != 0, "attrib_id");
            if info.fbx_id() != attrib_id && !fbx_id_exists(uc, attrib_id) {
                attrib_info.fbx_id = attrib_id;
            }
        }
    }

    // 6x00: Link the node to the node attribute so property connections can be
    // redirected from connections if necessary.
    insert_fbx_attr(uc, info.fbx_id(), attrib_info.fbx_id)?;

    // Split properties between the node and the attribute.
    // Consider all user properties as node properties.
    let ps: Run<'_, Prop> = Run::from_list(info.props_view().props_view());
    let mut dst: usize = 0;
    let mut src: usize = 0;
    let end: usize = ps.len();
    while src < end {
        if !is_node_property_name(uc, ps.at(src).name().data)
            && (ps.at(src).flags().raw() & PropFlags::USER_DEFINED.raw()) == 0
        {
            ufbxi_check!(
                uc,
                uc.tmp_stack_view().push_copy_run(ps.subrun(src, 1)).is_some(),
                // C-parity: verbatim post-expansion `#cond` text (see the C11
                // 6.10.3.1 note in `sort_shader_prop_bindings`).
                "((ufbx_prop*)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbx_prop), (1), (&ps[src])))"
            );
            src += 1;
        } else if dst != src {
            // C: `ps[dst++] = ps[src++];`
            ps.write_at(dst, ps.at(src).copied());
            dst += 1;
            src += 1;
        } else {
            dst += 1;
            src += 1;
        }
    }
    let attrib_props = View::<ElementInfo, Mut>::from_mut(&mut attrib_info)
        .props_view()
        .props_view();
    ufbxi_check!(
        uc,
        attrib_props.push_pop(uc.result_view(), uc.tmp_stack_view(), end - dst),
        "attrib_info.props.props.data"
    );
    info.props_view().props_view().truncate(dst);

    if sub_type.data == sp::Mesh.as_ptr() {
        read_mesh(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if sub_type.data == sp::Light.as_ptr() {
        read_element::<Light>(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if sub_type.data == sp::Camera.as_ptr() {
        read_element::<Camera>(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if sub_type.data == sp::LimbNode.as_ptr()
        || sub_type.data == sp::Limb.as_ptr()
        || sub_type.data == sp::Root.as_ptr()
    {
        read_bone(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
            View::<String, Const>::from_ref(&sub_type).bytes(),
        )?;
    } else if sub_type.data == sp::Null.as_ptr() || sub_type.data == sp::Marker.as_ptr() {
        read_element::<Empty>(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if sub_type.data == sp::NurbsCurve.as_ptr() {
        if find_child(node, sp::KnotVector.as_ptr()).is_none() {
            return Ok(());
        }
        read_nurbs_curve(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if sub_type.data == sp::NurbsSurface.as_ptr() {
        if find_child(node, sp::KnotVectorU.as_ptr()).is_none() {
            return Ok(());
        }
        if find_child(node, sp::KnotVectorV.as_ptr()).is_none() {
            return Ok(());
        }
        read_nurbs_surface(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if sub_type.data == sp::Line.as_ptr() {
        if find_child(node, sp::Points.as_ptr()).is_none() {
            return Ok(());
        }
        if find_child(node, sp::PointsIndex.as_ptr()).is_none() {
            return Ok(());
        }
        read_line(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if sub_type.data == sp::TrimNurbsSurface.as_ptr() {
        if find_child(node, sp::Layer.as_ptr()).is_none() {
            return Ok(());
        }
        read_element::<NurbsTrimSurface>(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if sub_type.data == sp::Boundary.as_ptr() {
        read_element::<NurbsTrimBoundary>(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if sub_type.data == sp::CameraStereo.as_ptr() {
        read_element::<StereoCamera>(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if sub_type.data == sp::CameraSwitcher.as_ptr() {
        read_element::<CameraSwitcher>(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if sub_type.data == sp::FKEffector.as_ptr() {
        read_marker(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
            View::<String, Const>::from_ref(&sub_type).bytes(),
            MarkerType::FkEffector,
        )?;
    } else if sub_type.data == sp::IKEffector.as_ptr() {
        read_marker(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
            View::<String, Const>::from_ref(&sub_type).bytes(),
            MarkerType::IkEffector,
        )?;
    } else if sub_type.data == sp::LodGroup.as_ptr() {
        read_element::<LodGroup>(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else {
        // C-parity: the length is `strlen`, not the borrowed run's own
        // length; `sub_type` is NUL-terminated within its run (fn contract).
        let sub_type_str: String = View::<String, Const>::from_ref(&sub_type).c_str();
        read_unknown(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
            type_str,
            sub_type_str,
            super_type,
        )?;
    }

    connect_oo(uc, attrib_info.fbx_id, info.fbx_id())?;
    Ok(())
}

// ufbx.c:15024-15028 `ufbxi_read_global_settings`
#[inline(never)]
pub(crate) fn read_global_settings(uc: &Context, node: &NodeView) -> Result<(), Fail> {
    read_properties(uc, node, uc.scene_view().settings_view().props_view())?;
    Ok(())
}

// ufbx.c:15030-15182 `ufbxi_read_object`
#[inline(never)]
pub(crate) fn read_object(uc: &Context, node: &NodeView) -> Result<(), Fail> {
    let mut info: ElementInfo = crate::native::zeroed::zeroed();
    info.dom_node = get_dom_node(uc, Some(node));

    if node.name() == sp::GlobalSettings.as_ptr() {
        read_global_settings(uc, node)?;
        return Ok(());
    }

    // C: `ufbx_string type_and_name, sub_type_str;` — both written by the
    // `ufbxi_get_val*` fetches below before any read (a failed fetch returns
    // early).
    let type_and_name: String;
    let mut sub_type_str: String;

    // Failing to parse the object properties is not an error since
    // there's some weird objects mixed in every now and then.
    // FBX version 7000 and up uses 64-bit unique IDs per object,
    // older FBX versions just use name/type pairs, which we can
    // use as IDs since all strings are interned into a string pool.
    if uc.version() >= 7000 {
        let Some((fbx_id, Unchecked(tn), Unchecked(st))) =
            get_val3::<i64, Unchecked<String>, Unchecked<String>>(node)
        else {
            return Ok(());
        };
        info.fbx_id = fbx_id as u64;
        type_and_name = tn;
        sub_type_str = st;
        validate_fbx_id(uc, &mut info.fbx_id)?;
    } else {
        let Some((Unchecked(tn), Unchecked(st))) =
            get_val2::<Unchecked<String>, Unchecked<String>>(node)
        else {
            return Ok(());
        };
        type_and_name = tn;
        sub_type_str = st;
        info.fbx_id = synthetic_id_from_string(uc, type_and_name.data);
        ufbxi_check!(uc, info.fbx_id != 0, "info.fbx_id");
    }

    // Remove the "Fbx" prefix from sub-types, remember to re-intern!
    if sub_type_str.length > 3 {
        let sub_type_view = StringView::from_mut(&mut sub_type_str);
        if memcmp(&sub_type_view.bytes()[..3], b"Fbx") == 0 {
            sub_type_view.set(sub_type_view.substr(3, sub_type_view.length() - 3));
            push_string_place_str(uc.string_pool_view(), sub_type_view, false)?;
        }
    }

    // C: `ufbx_string type_str;` — fully written by `ufbxi_split_type_and_name`.
    let mut type_str: String = crate::native::zeroed::zeroed();
    split_type_and_name(
        uc,
        View::from_ref(&type_and_name),
        &mut type_str,
        &mut info.name,
    )?;

    let name: *const u8 = node.name();
    let sub_type: *const u8 = sub_type_str.data;
    read_properties(uc, node, PropsView::from_mut(&mut info.props))?;
    // `find_template` matches on the interned runs' ADDRESSES, so borrow the
    // bytes `name` / `sub_type` already point at. `slice::from_raw_parts` (not
    // `slice_from_ptr`) keeps a zero-length run's own pointer, which the
    // identity comparison needs.
    let name_str: String = node.name_str();
    let sub_type_str: String = sub_type_str;
    let sub_type_view = View::<String, Const>::from_ref(&sub_type_str);
    let sub_type_bytes: &[u8] = sub_type_view.bytes();

    info.props.defaults = find_template(uc, node.name_bytes(), sub_type_bytes);

    if name == sp::Model.as_ptr() {
        if uc.version() < 7000 {
            read_synthetic_attribute(
                uc,
                node,
                View::<ElementInfo, Mut>::from_mut(&mut info),
                type_str,
                sub_type_str,
                name_str,
            )?;
        }
        read_model(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::NodeAttribute.as_ptr() {
        if sub_type == sp::Light.as_ptr() {
            read_element::<Light>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else if sub_type == sp::Camera.as_ptr() {
            read_element::<Camera>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else if sub_type == sp::LimbNode.as_ptr()
            || sub_type == sp::Limb.as_ptr()
            || sub_type == sp::Root.as_ptr()
        {
            read_bone(
                uc,
                node,
                View::<ElementInfo, Mut>::from_mut(&mut info),
                sub_type_bytes,
            )?;
        } else if sub_type == sp::Null.as_ptr() || sub_type == sp::Marker.as_ptr() {
            read_element::<Empty>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else if sub_type == sp::CameraStereo.as_ptr() {
            read_element::<StereoCamera>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else if sub_type == sp::CameraSwitcher.as_ptr() {
            read_element::<CameraSwitcher>(
                uc,
                node,
                View::<ElementInfo, Mut>::from_mut(&mut info),
            )?;
        } else if sub_type == sp::FKEffector.as_ptr() {
            read_marker(
                uc,
                node,
                View::<ElementInfo, Mut>::from_mut(&mut info),
                sub_type_bytes,
                MarkerType::FkEffector,
            )?;
        } else if sub_type == sp::IKEffector.as_ptr() {
            read_marker(
                uc,
                node,
                View::<ElementInfo, Mut>::from_mut(&mut info),
                sub_type_bytes,
                MarkerType::IkEffector,
            )?;
        } else if sub_type == sp::LodGroup.as_ptr() {
            read_element::<LodGroup>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else {
            read_unknown(
                uc,
                node,
                View::<ElementInfo, Mut>::from_mut(&mut info),
                type_str,
                sub_type_str,
                name_str,
            )?;
        }
    } else if name == sp::Geometry.as_ptr() {
        if sub_type == sp::Mesh.as_ptr() {
            read_mesh(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else if sub_type == sp::Shape.as_ptr() {
            read_shape(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else if sub_type == sp::NurbsCurve.as_ptr() {
            read_nurbs_curve(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else if sub_type == sp::NurbsSurface.as_ptr() {
            read_nurbs_surface(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else if sub_type == sp::Line.as_ptr() {
            read_line(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else if sub_type == sp::TrimNurbsSurface.as_ptr() {
            read_element::<NurbsTrimSurface>(
                uc,
                node,
                View::<ElementInfo, Mut>::from_mut(&mut info),
            )?;
        } else if sub_type == sp::Boundary.as_ptr() {
            read_element::<NurbsTrimBoundary>(
                uc,
                node,
                View::<ElementInfo, Mut>::from_mut(&mut info),
            )?;
        } else {
            read_unknown(
                uc,
                node,
                View::<ElementInfo, Mut>::from_mut(&mut info),
                type_str,
                sub_type_str,
                name_str,
            )?;
        }
    } else if name == sp::Deformer.as_ptr() {
        if sub_type == sp::Skin.as_ptr() {
            read_skin(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else if sub_type == sp::Cluster.as_ptr() {
            read_skin_cluster(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else if sub_type == sp::BlendShape.as_ptr() {
            read_element::<BlendDeformer>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else if sub_type == sp::BlendShapeChannel.as_ptr() {
            read_blend_channel(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else if sub_type == sp::VertexCacheDeformer.as_ptr() {
            read_element::<CacheDeformer>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else {
            read_unknown(
                uc,
                node,
                View::<ElementInfo, Mut>::from_mut(&mut info),
                type_str,
                sub_type_str,
                name_str,
            )?;
        }
    } else if name == sp::Material.as_ptr() {
        read_material(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::Texture.as_ptr() {
        read_texture(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::LayeredTexture.as_ptr() {
        read_layered_texture(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::Video.as_ptr() {
        read_video(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::AnimationStack.as_ptr() {
        read_anim_stack(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::AnimationLayer.as_ptr() {
        read_element::<AnimLayer>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::AnimationCurveNode.as_ptr() {
        read_element::<AnimValue>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::AnimationCurve.as_ptr() {
        read_animation_curve(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::Pose.as_ptr() {
        read_pose(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut info),
            sub_type_bytes,
        )?;
    } else if name == sp::Implementation.as_ptr() {
        read_element::<Shader>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::BindingTable.as_ptr() {
        read_binding_table(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::Collection.as_ptr() {
        if sub_type == sp::SelectionSet.as_ptr() {
            read_selection_set(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        }
    } else if name == sp::CollectionExclusive.as_ptr() {
        if sub_type == sp::DisplayLayer.as_ptr() {
            read_element::<DisplayLayer>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        }
    } else if name == sp::SelectionNode.as_ptr() {
        read_selection_node(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::Constraint.as_ptr() {
        if sub_type == sp::Character.as_ptr() {
            read_character(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        } else {
            read_constraint(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
        }
    } else if name == sp::SceneInfo.as_ptr() {
        read_scene_info(uc, node)?;
    } else if name == sp::Cache.as_ptr() {
        read_element::<CacheFile>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::ObjectMetaData.as_ptr() {
        read_element::<MetadataObject>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::AudioLayer.as_ptr() {
        read_element::<AudioLayer>(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else if name == sp::Audio.as_ptr() {
        read_audio_clip(uc, node, View::<ElementInfo, Mut>::from_mut(&mut info))?;
    } else {
        read_unknown(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut info),
            type_str,
            sub_type_str,
            name_str,
        )?;
    }

    Ok(())
}

// ufbx.c:15184-15204 `ufbxi_read_objects`
#[inline(never)]
pub(crate) fn read_objects(uc: &Context) -> Result<(), Fail> {
    loop {
        // Push a deferred element ID for tagging warnings
        let p_element_id = uc.tmp_element_id_view().push_one::<u32>();
        ufbxi_check!(uc, p_element_id.is_some(), "uc->p_element_id");
        let p_element_id = p_element_id.unwrap();
        p_element_id.write_value(NO_INDEX);
        uc.set_p_element_id(p_element_id.get());
        uc.warnings_view()
            .set_deferred_element_id_plus_one(uc.tmp_element_id_view().num_items() as u32);

        // C: `ufbxi_node *node;` — the `None` `tmp_buf` selects uc's own temp
        // buffer, as in the C call; `None` is the C `node == NULL` end signal.
        let Some(node) = parse_toplevel_child(uc, None)? else {
            break;
        };

        read_object(uc, node)?;

        uc.warnings_view().set_deferred_element_id_plus_one(0);
        uc.set_p_element_id(core::ptr::null_mut());
    }

    Ok(())
}

// ufbx.c:15206-15210 `typedef struct { ufbxi_node **nodes; size_t num_nodes; uint32_t task_index; } ufbxi_object_batch;`
#[derive(Clone, Copy)]
pub(crate) struct ObjectBatch<'a> {
    pub nodes: Run<'a, *mut Node>,
    pub num_nodes: usize,
    pub task_index: u32,
}

// ufbx.c:15212-15317 `ufbxi_read_objects_threaded`
#[inline(never)]
pub(crate) fn read_objects_threaded(uc: &Context) -> Result<(), Fail> {
    uc.set_parse_threaded(true);

    let mut parsed_to_end = false;
    // C: `ufbxi_object_batch batches[UFBX_THREAD_GROUP_COUNT]; // ufbxi_uninit`
    // + `memset(batches, 0, sizeof(batches));` — collapsed into a zero
    // initializer (precedent: `bits_counts` in `native::deflate`).
    let mut batches: [ObjectBatch; THREAD_GROUP_COUNT] = [ObjectBatch {
        nodes: Run::empty(),
        num_nodes: 0,
        task_index: 0,
    }; THREAD_GROUP_COUNT]; // ufbxi_uninit

    let mut empty_count: usize = 0;
    let mut batch_index: usize = 0;
    while empty_count < THREAD_GROUP_COUNT {
        // C: `ufbxi_object_batch *batch = &batches[batch_index];` — `batches` is
        // a loader-thread stack local no pool thread can reach, and C's `&`
        // makes no aliasing claim, so the element is addressed in place at each
        // use rather than bound to a `&mut` held live across the pool calls.

        thread_pool_wait_group(uc.thread_pool_view())?;

        if batches[batch_index].num_nodes > 0 {
            // C: `ufbxi_for_ptr(ufbxi_node, p_node, batch->nodes, batch->num_nodes)`
            // SAFETY: `batch->nodes` is the `push_pop`-materialized contiguous
            // run of `num_nodes` node pointers this batch owns; the group's
            // tasks are joined (`thread_pool_wait_group` above) and `tmp_buf` is
            // cleared only after the walk, so the run is live and unmoved for
            // the borrow. `ScalarView` (interior-mutable `Cell`) is the element
            // handle, so the borrow coexists with the writes the parse does
            // through uc.
            for p_node in batches[batch_index].nodes.iter() {
                buf_clear(uc.tmp_parse_view());

                // Push a deferred element ID for tagging warnings
                let p_element_id = uc.tmp_element_id_view().push_one::<u32>();
                ufbxi_check!(uc, p_element_id.is_some(), "uc->p_element_id");
                let p_element_id = p_element_id.unwrap();
                p_element_id.write_value(NO_INDEX);
                uc.set_p_element_id(p_element_id.get());
                uc.warnings_view()
                    .set_deferred_element_id_plus_one(uc.tmp_element_id_view().num_items() as u32);

                // SAFETY: the run entry points at a `tmp_buf`-allocated parse
                // node kept live until the batch is retired.
                read_object(uc, unsafe { NodeView::from_ptr(p_node.copied()) })?;

                uc.warnings_view().set_deferred_element_id_plus_one(0);
                uc.set_p_element_id(core::ptr::null_mut());
            }
            batches[batch_index].num_nodes = 0;
        }

        let tmp_buf: &BufView = uc.tmp_thread_parse_at(batch_index);

        // ASCII data may be in `tmp_buf`, so copy it to safety in case
        if uc.ascii_view().src_buf() == tmp_buf.get() {
            // C: `ufbxi_ascii *ua = &uc->ascii;`
            let ua: &AsciiView = uc.ascii_view();
            // SAFETY: `src`/`src_end` delimit one source window, so the two are
            // derived from the same allocation and their difference is well
            // defined.
            let size: usize = to_size(unsafe { ua.src_end().offset_from(ua.src()) });
            if uc.read_buffer_size() < size {
                ufbxi_check!(
                    uc,
                    uc.grow_read_buffer(size),
                    // C-parity: verbatim post-expansion `#cond` text (see the C11
                    // 6.10.3.1 note in `sort_shader_prop_bindings`).
                    "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->read_buffer)), (&uc->read_buffer), (&uc->read_buffer_size), (size))"
                );
            }
            // SAFETY: `ua.src()` spans the `size` bytes computed from the window
            // above, `uc.read_buffer()` has room for `size` bytes (grown when it
            // was short), and the source window lives in `tmp_buf` while the read
            // buffer is a separate `ator_tmp` allocation, so the two are disjoint.
            unsafe { core::ptr::copy_nonoverlapping(ua.src(), uc.read_buffer(), size) };
            // C: `uc->data = uc->data_begin = ua->src = uc->read_buffer;`
            // SAFETY: the scan window becomes the `size` bytes just copied to
            // the front of `read_buffer` (which holds at least `size`), with
            // `src_yield` set inside it right below. The parser cursor only
            // mirrors `src` (sizes left stale; nothing reads through the
            // parser window in ASCII mode).
            unsafe {
                ua.set_src(uc.read_buffer());
                uc.set_data_begin(ua.src());
                uc.set_data(uc.data_begin());
                ua.set_src_end(uc.read_buffer().wrapping_add(size));
            }
            ua.set_src_is_retained(false);
            ua.set_src_buf(core::ptr::null_mut());
            // SAFETY: `src`/`src_end` address the same `read_buffer` allocation,
            // so their difference is well defined.
            if to_size(unsafe { ua.src_end().offset_from(ua.src()) }) < uc.progress_interval() {
                // SAFETY: `src_end` is the window's own end.
                unsafe { ua.set_src_yield(ua.src_end()) };
            } else {
                // SAFETY: this branch has `src_end - src >= progress_interval`,
                // so the yield cursor lands inside the window.
                unsafe { ua.set_src_yield(ua.src().wrapping_add(uc.progress_interval())) };
            }
            // SAFETY: mirrors the scan cursor, as above.
            unsafe { uc.set_data(ua.src()) };
        }

        buf_clear(tmp_buf);

        if !parsed_to_end {
            let mut num_nodes: usize = 0;
            let task_start: u32 = uc.thread_pool_view().start_index();
            let mut max_tasks: u32 = uc.thread_pool_view().num_tasks() / THREAD_GROUP_COUNT as u32;
            max_tasks = min32(
                max_tasks,
                thread_pool_available_tasks(uc.thread_pool_view()),
            );
            let max_memory: usize =
                uc.opts_view().thread_opts_view().memory_limit() / THREAD_GROUP_COUNT;

            loop {
                // C: `ufbxi_node *node;` — `None` is the C `node == NULL` end
                // signal. The batch array stores raw node pointers, so the
                // returned view is unwrapped back to one right away.
                let Some(node) = parse_toplevel_child(uc, Some(tmp_buf))? else {
                    parsed_to_end = true;
                    break;
                };
                let node: *mut Node = node.get();
                ufbxi_check!(
                    uc,
                    !uc.tmp_stack_view().push_copy_ref(&node).is_null(),
                    // C-parity: verbatim post-expansion `#cond` text (see the C11
                    // 6.10.3.1 note in `sort_shader_prop_bindings`).
                    "((ufbxi_node**)ufbxi_push_size_copy((&uc->tmp_stack), sizeof(ufbxi_node*), (1), (&node)))"
                );
                num_nodes += 1;

                let num_tasks: u32 = uc.thread_pool_view().start_index().wrapping_sub(task_start);
                if num_tasks >= max_tasks {
                    break;
                }

                let memory_used: usize = tmp_buf.pushed_size() + tmp_buf.pos();
                if memory_used >= max_memory {
                    break;
                }
            }

            batches[batch_index].num_nodes = num_nodes;
            let nodes = tmp_buf.push_pop_run::<*mut Node>(uc.tmp_stack_view(), num_nodes);
            ufbxi_check!(uc, nodes.is_some(), "batch->nodes");
            batches[batch_index].nodes = nodes.unwrap();
            batches[batch_index].task_index = uc.thread_pool_view().start_index();
        }

        // Not safe to refer to this buffer anymore
        uc.ascii_view().set_src_is_retained(false);

        thread_pool_flush_group(uc.thread_pool_view());

        if batches[batch_index].num_nodes == 0 {
            empty_count += 1;
        }

        batch_index = (batch_index + 1) % THREAD_GROUP_COUNT;
    }

    thread_pool_wait_all(uc.thread_pool_view())?;

    uc.set_parse_threaded(false);

    Ok(())
}

// ufbx.c:15319-15393 `ufbxi_read_connections`
#[inline(never)]
pub(crate) fn read_connections(uc: &Context) -> Result<(), Fail> {
    // Read the connections to the list first
    // C: `ufbxi_node *node;` — the `None` `tmp_buf` selects uc's own temp buffer,
    // as in the C call; the C `for(;;) { ...; if (!node) break; ... }` loop reads
    // as a `while let` over the `None` end signal.
    while let Some(node) = parse_toplevel_child(uc, None)? {
        // C: `uint64_t src_id, dst_id;` — written on every path that does not
        // `continue`.
        let mut src_id: u64;
        let mut dst_id: u64;
        let mut src_prop: String = EMPTY_STRING.0;
        let mut dst_prop: String = EMPTY_STRING.0;

        if uc.version() < 7000 {
            // C: `const char *src_name, *dst_name;` — written on every path
            // that does not `continue`.
            let src_name: *const u8;
            let dst_name: *const u8;
            // Pre-7000 versions use Type::Name pairs as identifiers

            // This branch: `node` is a parse-tree NodeView; the strings the
            // fetches yield are pooled and NUL-terminated, which is what the
            // re-intern and the synthetic-id hashes below require.
            {
                let Some(Unchecked(type_)) = get_val1::<Unchecked<*const u8>>(node) else {
                    continue;
                };

                if type_ == sp::OO.as_ptr() {
                    let Some((Ignore, Unchecked(v1), Unchecked(v2))) =
                        get_val3::<Ignore, Unchecked<*const u8>, Unchecked<*const u8>>(node)
                    else {
                        continue;
                    };
                    src_name = v1;
                    dst_name = v2;
                } else if type_ == sp::OP.as_ptr() {
                    let Some((Ignore, Unchecked(v1), Unchecked(v2), Unchecked(v3))) =
                        get_val4::<
                            Ignore,
                            Unchecked<*const u8>,
                            Unchecked<*const u8>,
                            Unchecked<String>,
                        >(node)
                    else {
                        continue;
                    };
                    src_name = v1;
                    dst_name = v2;
                    dst_prop = v3;
                } else if type_ == sp::PO.as_ptr() {
                    let Some((Ignore, Unchecked(v1), Unchecked(v2), Unchecked(v3))) =
                        get_val4::<
                            Ignore,
                            Unchecked<*const u8>,
                            Unchecked<String>,
                            Unchecked<*const u8>,
                        >(node)
                    else {
                        continue;
                    };
                    src_name = v1;
                    src_prop = v2;
                    dst_name = v3;
                } else if type_ == sp::PP.as_ptr() {
                    let Some((Ignore, Unchecked(v1), Unchecked(v2), Unchecked(v3), Unchecked(v4))) =
                        get_val5::<
                            Ignore,
                            Unchecked<*const u8>,
                            Unchecked<String>,
                            Unchecked<*const u8>,
                            Unchecked<String>,
                        >(node)
                    else {
                        continue;
                    };
                    src_name = v1;
                    src_prop = v2;
                    dst_name = v3;
                    dst_prop = v4;
                } else {
                    // TODO: Strict mode?
                    continue;
                }

                if src_prop.length > 0 {
                    push_string_place_str(
                        uc.string_pool_view(),
                        StringView::from_mut(&mut src_prop),
                        false,
                    )?;
                }
                if dst_prop.length > 0 {
                    push_string_place_str(
                        uc.string_pool_view(),
                        StringView::from_mut(&mut dst_prop),
                        false,
                    )?;
                }

                src_id = synthetic_id_from_string(uc, src_name);
                dst_id = synthetic_id_from_string(uc, dst_name);
                ufbxi_check!(uc, src_id != 0 && dst_id != 0, "src_id && dst_id");
            }
        } else {
            // Post-7000 versions use proper unique 64-bit IDs

            let Some(Checked(type_)) = get_val1::<Checked<*const u8>>(node) else {
                continue;
            };

            if type_ == sp::OO.as_ptr() {
                let Some((Ignore, v1, v2)) = get_val3::<Ignore, i64, i64>(node) else {
                    continue;
                };
                src_id = v1 as u64;
                dst_id = v2 as u64;
            } else if type_ == sp::OP.as_ptr() {
                let Some((Ignore, v1, v2, Checked(v3))) =
                    get_val4::<Ignore, i64, i64, Checked<String>>(node)
                else {
                    continue;
                };
                src_id = v1 as u64;
                dst_id = v2 as u64;
                dst_prop = v3;
            } else if type_ == sp::PO.as_ptr() {
                let Some((Ignore, v1, Checked(v2), v3)) =
                    get_val4::<Ignore, i64, Checked<String>, i64>(node)
                else {
                    continue;
                };
                src_id = v1 as u64;
                src_prop = v2;
                dst_id = v3 as u64;
            } else if type_ == sp::PP.as_ptr() {
                let Some((Ignore, v1, Checked(v2), v3, Checked(v4))) =
                    get_val5::<Ignore, i64, Checked<String>, i64, Checked<String>>(node)
                else {
                    continue;
                };
                src_id = v1 as u64;
                src_prop = v2;
                dst_id = v3 as u64;
                dst_prop = v4;
            } else {
                // TODO: Strict mode?
                continue;
            }

            validate_fbx_id(uc, &mut src_id)?;
            validate_fbx_id(uc, &mut dst_id)?;
        }

        let conn = uc.tmp_connections_view().push_one::<TmpConnection>();
        ufbxi_check!(uc, conn.is_some(), "conn");
        conn.unwrap().write_value(TmpConnection {
            src: src_id,
            dst: dst_id,
            src_prop,
            dst_prop,
        });
    }

    Ok(())
}

// -- Pre-7000 "Take" based animation
// ufbx.c:15395 banner. The `// -- Reading the parsed data` section above ENDS
// at ufbx.c:15393 (`ufbxi_read_connections`).

// ufbx.c:15397-15404 `ufbxi_double_to_char`
#[inline(always)]
pub(crate) fn double_to_char(value: f64) -> u8 {
    if value >= 0.0 && value <= 127.0 {
        // C-parity: `(char)(int)value`. The guard bounds `value` to [0, 127]
        // so the float→int conversion is in range (no saturation divergence)
        // and the narrowing to `char` is exact. C `char` storage → `u8`
        // (PORTING.md "Naming"); the value is never negative here, so the
        // signed-`char` value rule does not apply.
        value as i32 as u8
    } else {
        0
    }
}

// ufbx.c:15406-15666 `ufbxi_read_take_anim_channel`
///
/// # Safety
/// `name` stays a raw pointer for the reason `push_synthetic_element`
/// documents: it is null or NUL-terminated, the pointer ITSELF is stored in
/// the pushed curve's `element.name.data`, and its bytes must stay live and
/// unmoved for as long as the scene — an obligation no borrow in this port
/// expresses.
#[inline(never)]
pub(crate) fn read_take_anim_channel(
    uc: &Context,
    node: &NodeView,
    value_fbx_id: u64,
    name: String,
    p_default: &View<Real>,
) -> Result<(), Fail> {
    if let Some(got) = find_val1::<AsReal>(node, sp::Default.as_ptr()) {
        p_default.write_value(got.0);
    }

    // Find the key array, early return with success if not found as we may have only a default
    let keys: Option<&View<ValueArray>> = find_array(node, sp::Key.as_ptr(), b'd');
    let Some(keys) = keys else {
        return Ok(());
    };

    let mut curve_fbx_id: u64 = 0;
    let curve: Option<&View<AnimCurve>> = push_synthetic_element::<AnimCurve>(
        uc,
        ScalarView::from_mut(&mut curve_fbx_id),
        Some(node),
        name,
    );
    ufbxi_check!(uc, curve.is_some(), "curve");
    let curve: &View<AnimCurve> = curve.unwrap();

    connect_op(uc, curve_fbx_id, value_fbx_id, curve.element().name())?;

    read_extrapolation(curve.pre_extrapolation_view(), node, &sp::Pre_Extrapolation);
    read_extrapolation(
        curve.post_extrapolation_view(),
        node,
        &sp::Post_Extrapolation,
    );

    if uc.opts_view().ignore_animation() {
        return Ok(());
    }

    let mut key_ver: i32 = 0;
    if let Some(got) = find_val1::<i32>(node, sp::KeyVer.as_ptr()) {
        key_ver = got;
    }
    if key_ver <= 0 {
        if uc.version() < 5000 {
            key_ver = 4003;
        } else if uc.version() < 6000 {
            key_ver = 4004;
        } else {
            key_ver = 4005;
        }
    }

    let num_keys: usize = ufbxi_check_some!(
        uc,
        find_val1::<usize>(node, sp::KeyCount.as_ptr()),
        "ufbxi_find_val1(node, ufbxi_KeyCount, \"Z\", &num_keys)"
    );
    let keyframes = uc.result_view().push_run::<Keyframe>(num_keys);
    ufbxi_check!(uc, keyframes.is_some(), "curve->keyframes.data");
    let keyframes = keyframes.unwrap();

    let mut slope_left: f32 = 0.0f32;
    let mut weight_left: f32 = 0.333333f32;

    let mut next_time: f64 = 0.0;
    let mut next_value: f64 = 0.0;
    let mut prev_time: f64 = 0.0;

    // The pre-7000 keyframe data is stored as a _heterogenous_ array containing 64-bit integers,
    // floating point values, and _bare characters_. We cast all values to double and interpret them.
    // C's `double *data, *data_end` pointer pair is an index cursor into the
    // payload run: `data` is the current offset, `data_end` the run length, so
    // `data_end - data` and `data == data_end` read exactly as the C does.
    let data_all = keys.run::<f64>();
    let mut data: usize = 0;
    let data_end: usize = data_all.len();

    if num_keys > 0 {
        ufbxi_check!(uc, data_end - data >= 2, "data_end - data >= 2");
        next_time = data_all.copy_at(data) / uc.ktime_sec_double();
        next_value = data_all.copy_at(data + 1);
    }

    for i in 0..num_keys {
        let key: &View<Keyframe> = keyframes.at(i);

        if i == 0 {
            curve.set_min_value(next_value as Real);
            curve.set_max_value(next_value as Real);
        } else {
            curve.set_min_value(min_real(curve.min_value(), next_value as Real));
            curve.set_max_value(max_real(curve.max_value(), next_value as Real));
        }

        // First three values: Time, Value, InterpolationMode
        ufbxi_check!(uc, data_end - data >= 3, "data_end - data >= 3");
        key.set_time(next_time);
        key.set_value(next_value as Real);
        let mode: u8 = double_to_char(data_all.copy_at(data + 2));
        data += 3;

        let mut slope_right: f32 = 0.0f32;
        let mut weight_right: f32 = 0.333333f32;
        let mut next_slope_left: f32 = 0.0f32;
        let mut next_weight_left: f32 = 0.333333f32;
        let mut auto_slope: bool = false;

        if mode == b'U' {
            // Cubic interpolation
            key.set_interpolation(Interpolation::Cubic);

            ufbxi_check!(uc, data_end - data >= 1, "data_end - data >= 1");
            let slope_mode: u8 = double_to_char(data_all.copy_at(data));
            data += 1;

            let mut num_weights: usize = 1;
            if slope_mode == b's' || slope_mode == b'b' {
                // Slope mode 's'/'b' (standard? broken?) always have two explicit slopes
                // TODO: `b` might actually be some kind of TCB curve
                ufbxi_check!(uc, data_end - data >= 2, "data_end - data >= 2");
                slope_right = data_all.copy_at(data) as f32;
                next_slope_left = data_all.copy_at(data + 1) as f32;
                data += 2;
                // TODO: This looks very suspicious, but we have observed files with
                // KeyVer=4002 -> followed by 'n', then next key
                // KeyVer=4003 -> no weight mode, directly followed by key
                // KeyVer=4004 -> followed by 'n', then next key
                if key_ver == 4003 {
                    num_weights = 0;
                }
            } else if slope_mode == b'a' {
                // Parameterless slope mode 'a' seems to appear in baked animations. Let's just assume
                // automatic tangents for now as they're the least likely to break with
                // objectionable artifacts. We need to defer the automatic tangent resolve
                // until we have read the next time/value.
                // TODO: Solve what this is more thoroughly, using auto slope for now to reduce artifacts
                auto_slope = true;
                if key_ver <= 4004 {
                    num_weights = 0;
                }
            } else if slope_mode == b'p' {
                // TODO: What is this mode? It seems to have negative values sometimes?
                // Also it seems to have _two_ trailing weights values, currently observed:
                // `n,n` and `a,X,Y,n`...
                // Ignore unknown values for now
                // TODO: Solve what this is more thoroughly, using auto slope for now to reduce artifacts
                auto_slope = true;
                ufbxi_check!(uc, data_end - data >= 2, "data_end - data >= 2");
                data += 2;
                if key_ver <= 4004 {
                    num_weights = 1;
                } else {
                    num_weights = 2;
                }
            } else if slope_mode == b'q' {
                // TODO: What is this mode? It seems to have negative values sometimes?
                // Also it seems to have _two_ trailing weights values, currently observed:
                // `d,d` and `n`...
                // Ignore unknown values for now
                // TODO: This has only been observed with KeyVer=4003/4005, it might have two weights in 4004
                // TODO: Solve what this is more thoroughly, using auto slope for now to reduce artifacts
                auto_slope = true;
                ufbxi_check!(uc, data_end - data >= 2, "data_end - data >= 2");
                data += 2;
                if key_ver <= 4004 {
                    num_weights = 1;
                } else {
                    num_weights = 2;
                }
            } else if slope_mode == b't' {
                // TODO: What is this mode? It seems that it does not have any weights and the
                // third value seems _tiny_ (around 1e-30?)
                // TODO: This looks like simple TCB parameters, currently falling back to auto.
                auto_slope = true;
                ufbxi_check!(uc, data_end - data >= 3, "data_end - data >= 3");
                data += 3;
                num_weights = 0;
            } else if slope_mode == b'd' {
                // TODO: What is this mode? It has a single parameter (currently observed `0`)
                // and a single weight.
                // TODO: Solve what this is more thoroughly, using auto slope for now to reduce artifacts
                auto_slope = true;
                ufbxi_check!(uc, data_end - data >= 1, "data_end - data >= 1");
                data += 1;
            } else {
                ufbxi_fail!(uc, "Unknown slope mode");
            }

            // C: `for (; num_weights > 0; num_weights--)`
            while num_weights > 0 {
                ufbxi_check!(uc, data_end - data >= 1, "data_end - data >= 1");
                let weight_mode: u8 = double_to_char(data_all.copy_at(data));
                data += 1;

                if weight_mode == b'n' {
                    // Automatic weights (0.3333...)
                } else if weight_mode == b'a' {
                    // Manual weights: RightWeight, NextLeftWeight
                    ufbxi_check!(uc, data_end - data >= 2, "data_end - data >= 2");
                    weight_right = data_all.copy_at(data) as f32;
                    next_weight_left = data_all.copy_at(data + 1) as f32;
                    data += 2;
                } else if weight_mode == b'l' {
                    // Next left tangent is weighted
                    ufbxi_check!(uc, data_end - data >= 1, "data_end - data >= 1");
                    next_weight_left = data_all.copy_at(data) as f32;
                    data += 1;
                } else if weight_mode == b'r' {
                    // Right tangent is weighted
                    ufbxi_check!(uc, data_end - data >= 1, "data_end - data >= 1");
                    weight_right = data_all.copy_at(data) as f32;
                    data += 1;
                } else if weight_mode == b'c' {
                    // TODO: What is this mode? At least it has no parameters so let's
                    // just assume automatic weights for the time being (0.3333...)
                } else {
                    ufbxi_fail!(uc, "Unknown weight mode");
                }

                num_weights -= 1;
            }
        } else if mode == b'L' {
            // Linear interpolation: No parameters
            key.set_interpolation(Interpolation::Linear);
        } else if mode == b'C' {
            // Constant interpolation: Single parameter (use prev/next)
            if key_ver >= 4004 {
                ufbxi_check!(uc, data_end - data >= 1, "data_end - data >= 1");
                key.set_interpolation(if double_to_char(data_all.copy_at(data)) == b'n' {
                    Interpolation::ConstantNext
                } else {
                    Interpolation::ConstantPrev
                });
                data += 1;
            } else {
                key.set_interpolation(Interpolation::ConstantPrev);
            }
        } else {
            ufbxi_fail!(uc, "Unknown key mode");
        }

        // Retrieve next key and value
        if i + 1 < num_keys {
            ufbxi_check!(uc, data_end - data >= 2, "data_end - data >= 2");
            next_time = data_all.copy_at(data) / uc.ktime_sec_double();
            next_value = data_all.copy_at(data + 1);
        }

        if auto_slope {
            if i > 0 {
                // C: `slope_left = slope_right = ufbxi_solve_auto_tangent(...)`
                // C's `key[-1]` is the previous keyframe of the same run, viewed
                // from the list base — already written by the previous iteration.
                slope_right = solve_auto_tangent(
                    uc,
                    prev_time,
                    key.time(),
                    next_time,
                    keyframes.at(i - 1).value(),
                    key.value(),
                    next_value as Real,
                    weight_left,
                    weight_right,
                    0.0f32,
                    KEY_CLAMP_PROGRESSIVE | KEY_TIME_INDEPENDENT,
                );
                slope_left = slope_right;
            } else {
                // C: `slope_left = slope_right = 0.0f;`
                slope_right = 0.0f32;
                slope_left = slope_right;
            }
        }

        // Set up linear cubic tangents if necessary
        if key.interpolation() == Interpolation::Linear {
            if next_time > key.time() {
                let slope: f64 = (next_value - as_f64!(key.value())) / (next_time - key.time());
                // C: `slope_right = next_slope_left = (float)slope;`
                next_slope_left = slope as f32;
                slope_right = next_slope_left;
            } else {
                // C: `slope_right = next_slope_left = 0.0f;`
                next_slope_left = 0.0f32;
                slope_right = next_slope_left;
            }
        }

        if key.time() > prev_time {
            let delta: f64 = key.time() - prev_time;
            // C: `key->left.dx = (float)(weight_left * delta);`
            //    `key->left.dy = key->left.dx * slope_left;`
            let left_dx: f32 = (weight_left as f64 * delta) as f32;
            key.set_left(Tangent {
                dx: left_dx,
                dy: left_dx * slope_left,
            });
        } else {
            key.set_left(Tangent {
                dx: 0.0f32,
                dy: 0.0f32,
            });
        }

        if next_time > key.time() {
            let delta: f64 = next_time - key.time();
            // C: `key->right.dx = (float)(weight_right * delta);`
            //    `key->right.dy = key->right.dx * slope_right;`
            let right_dx: f32 = (weight_right as f64 * delta) as f32;
            key.set_right(Tangent {
                dx: right_dx,
                dy: right_dx * slope_right,
            });
        } else {
            key.set_right(Tangent {
                dx: 0.0f32,
                dy: 0.0f32,
            });
        }

        slope_left = next_slope_left;
        weight_left = next_weight_left;
        prev_time = key.time();
    }

    ufbxi_check!(uc, data == data_end, "data == data_end");

    curve.keyframes_view().set_run(keyframes);

    Ok(())
}

// Recursion limited as it is further called only for `name="T"/"R"/"S"` and
// cannot enter the `name=="Transform"` branch.
// ufbx.c:15670-15747 `ufbxi_read_take_prop_channel`
// `ufbxi_recursive_function(int, ufbxi_read_take_prop_channel, ..., 2, ...)`
// (ufbx.c:15671-15672): under regression a thread-local depth guard wraps the
// recursive body; otherwise the macro is empty and the wrapper is a plain call.
#[inline(never)]
pub(crate) fn read_take_prop_channel(
    uc: &Context,
    node: &NodeView,
    target_fbx_id: u64,
    layer_fbx_id: u64,
    name: String,
) -> Result<(), Fail> {
    #[cfg(feature = "regression")]
    {
        std::thread_local! {
            static UFBXI_RECURSION_DEPTH: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
        }
        UFBXI_RECURSION_DEPTH.with(|d| {
            ufbx_assert!(d.get() < 2);
            d.set(d.get() + 1);
        });
        let ret = read_take_prop_channel_rec(uc, node, target_fbx_id, layer_fbx_id, name);
        UFBXI_RECURSION_DEPTH.with(|d| d.set(d.get() - 1));
        ret
    }
    #[cfg(not(feature = "regression"))]
    read_take_prop_channel_rec(uc, node, target_fbx_id, layer_fbx_id, name)
}

// ufbx.c:15673-15747 `ufbxi_read_take_prop_channel_rec` (the
// `ufbxi_recursive_function` body; see the wrapper above)
#[inline(never)]
fn read_take_prop_channel_rec(
    uc: &Context,
    node: &NodeView,
    target_fbx_id: u64,
    layer_fbx_id: u64,
    mut name: String,
) -> Result<(), Fail> {
    if name.data == sp::Transform.as_ptr() {
        // Pre-7000 have transform keyframes in a deeply nested structure,
        // flatten it to make it resemble post-7000 structure a bit closer:
        // old: Model: { Channel: "Transform" { Channel: "T" { Channel "X": { ... } } } }
        // new: Model: { Channel: "Lcl Translation" { Channel "X": { ... } } }

        // C: `ufbxi_for(ufbxi_node, child, node->children, node->num_children)`
        for child in node.children_iter() {
            if child.name() != sp::Channel.as_ptr() {
                continue;
            }

            let old_name: *const u8 = ufbxi_check_some!(
                uc,
                get_val1::<Checked<*const u8>>(child),
                "ufbxi_get_val1(child, \"C\", (char**)&old_name)"
            )
            .0;

            // C: `ufbx_string new_name;` — both fields written in every branch
            // that does not `continue`.
            let new_name: String;
            if old_name == sp::T.as_ptr() {
                new_name = String::from_static(&sp::Lcl_Translation, sp::Lcl_Translation.len() - 1);
            } else if old_name == sp::R.as_ptr() {
                new_name = String::from_static(&sp::Lcl_Rotation, sp::Lcl_Rotation.len() - 1);
            } else if old_name == sp::S.as_ptr() {
                new_name = String::from_static(&sp::Lcl_Scaling, sp::Lcl_Scaling.len() - 1);
            } else {
                continue;
            }

            // Read child as a top-level property channel
            read_take_prop_channel(uc, child, target_fbx_id, layer_fbx_id, new_name)?;
        }
    } else {
        // Pre-6000 FBX files store blend shape keys with a " (Shape)" suffix
        if uc.version() < 6000 {
            let suffix = b" (Shape)";
            let suffix_len = suffix.len();
            let name_view = View::<String, Const>::from_ref(&name);
            let name_bytes = name_view.bytes();
            if name.length > suffix_len
                && memcmp(&name_bytes[name.length - suffix_len..], suffix) == 0
            {
                name.length -= suffix_len;
                // `name` is a live local whose `data` spans the shortened
                // `length` bytes.
                push_string_place_str(
                    uc.string_pool_view(),
                    StringView::from_mut(&mut name),
                    false,
                )?;
            }
        }

        // Find 1-3 channel nodes that contain a `Key:` node
        let mut channel_nodes: [Option<&NodeView>; 3] = [None; 3];
        let mut channel_names: [String; 3] = crate::native::zeroed::zeroed();
        let mut num_channel_nodes: usize = 0;

        if find_child(node, sp::Key.as_ptr()).is_some()
            || find_child(node, sp::Default.as_ptr()).is_some()
        {
            // Channel has only a single curve
            channel_nodes[0] = Some(node);
            channel_names[0] = name;
            num_channel_nodes = 1;
        } else {
            // Channel is a compound of multiple curves
            // C: `ufbxi_for(ufbxi_node, child, node->children, node->num_children)`
            for child in node.children_iter() {
                if child.name() != sp::Channel.as_ptr() {
                    continue;
                }
                if find_child(child, sp::Key.as_ptr()).is_none()
                    && find_child(child, sp::Default.as_ptr()).is_none()
                {
                    continue;
                }
                if let Some(got) = get_val1::<Checked<String>>(child) {
                    channel_names[num_channel_nodes] = got.0;
                } else {
                    continue;
                }
                channel_nodes[num_channel_nodes] = Some(child);
                // C: `if (++num_channel_nodes == 3) break;`
                num_channel_nodes += 1;
                if num_channel_nodes == 3 {
                    break;
                }
            }
        }

        // Early return: No valid channels found, not an error
        if num_channel_nodes == 0 {
            return Ok(());
        }

        let mut value_fbx_id: u64 = 0;
        // Upstream does NOT `ufbxi_check(value)` here (ufbx.c:15733); the
        // deliberate null check after this call is documented below.
        let value: Option<&View<AnimValue>> = push_synthetic_element::<AnimValue>(
            uc,
            ScalarView::from_mut(&mut value_fbx_id),
            Some(node),
            name,
        );
        // PORT DIVERGENCE (ufbx.c:15735): C omits this check, so a null `value`
        // from an allocation failure (a failed `push_synthetic_element` does not
        // force the `connect_oo` below to fail) reaches the projection in the
        // loop and is dereferenced. Guard it here, matching every other
        // `push_synthetic_element` site; reconcile once upstream lands the fix.
        ufbxi_check!(uc, value.is_some(), "value");
        let value: &View<AnimValue> = value.unwrap();

        // Add a "virtual" connection between the animated property and the layer/target
        connect_oo(uc, value_fbx_id, layer_fbx_id)?;
        connect_op(uc, value_fbx_id, target_fbx_id, name)?;

        for i in 0..num_channel_nodes {
            // C-parity: `&value->default_value.v[i]` — `ufbx_vec3` is a union
            // of `{ x, y, z }` and `ufbx_real v[3]`; the generator emits only
            // the named-struct member, so the array view is reached by cast.
            let default_value = value.default_value_view().reals();
            let p_default: &View<Real> = default_value.at(i);
            read_take_anim_channel(
                uc,
                channel_nodes[i].unwrap(),
                value_fbx_id,
                channel_names[i],
                p_default,
            )?;
        }
    }

    Ok(())
}

// ufbx.c:15749-15769 `ufbxi_read_take_object`
#[inline(never)]
pub(crate) fn read_take_object(
    uc: &Context,
    node: &NodeView,
    layer_fbx_id: u64,
) -> Result<(), Fail> {
    // Takes are used only in pre-7000 FBX versions so objects are identified
    // by their unique Type::Name pair that we use as unique IDs through the
    // pooled interned string pointers.
    let type_and_name: *const u8 = ufbxi_check_some!(
        uc,
        get_val1::<Unchecked<*const u8>>(node),
        "ufbxi_get_val1(node, \"c\", (char**)&type_and_name)"
    )
    .0;
    let target_fbx_id: u64 = synthetic_id_from_string(uc, type_and_name);
    ufbxi_check!(uc, target_fbx_id != 0, "target_fbx_id");

    // Add all suitable Channels as animated properties
    // C: `ufbxi_for(ufbxi_node, child, node->children, node->num_children)`
    for child in node.children_iter() {
        // C: `ufbx_string name;` — written by the `ufbxi_get_val1` guard below.
        // SAFETY: all-zero is a valid `ufbx_string`; `child` is a NodeView from
        // `node`'s own child run and `name` is an unaliased local of exactly
        // the type the `S` format writes, so on success it is pooled and safe
        // to hand to the channel reader.
        if child.name() != sp::Channel.as_ptr() {
            continue;
        }

        let Some(Checked(name)) = get_val1::<Checked<String>>(child) else {
            continue;
        };

        read_take_prop_channel(uc, child, target_fbx_id, layer_fbx_id, name)?;
    }

    Ok(())
}

// ufbx.c:15771-15832 `ufbxi_read_take`
#[inline(never)]
pub(crate) fn read_take(uc: &Context, node: &NodeView) -> Result<(), Fail> {
    let mut tmp_props: [Prop; 4] = crate::native::zeroed::zeroed();
    let mut num_props: u32 = 0;

    // C: `int64_t start, stop;` — written by each successful `"LL"` fetch.
    // The synthetic props are initialized in place into the local `tmp_props`
    // array — at most four are ever written, which is its length — from `sp::*`
    // static property names retained by the resulting props.
    if let Some((start, stop)) = find_val2::<i64, i64>(node, sp::LocalTime.as_ptr()) {
        init_synthetic_int_prop(
            &mut tmp_props[num_props as usize],
            &sp::LocalStart,
            start,
            PropType::Integer,
        );
        num_props += 1;
        init_synthetic_int_prop(
            &mut tmp_props[num_props as usize],
            &sp::LocalStop,
            stop,
            PropType::Integer,
        );
        num_props += 1;
    }
    if let Some((start, stop)) = find_val2::<i64, i64>(node, sp::ReferenceTime.as_ptr()) {
        init_synthetic_int_prop(
            &mut tmp_props[num_props as usize],
            &sp::ReferenceStart,
            start,
            PropType::Integer,
        );
        num_props += 1;
        init_synthetic_int_prop(
            &mut tmp_props[num_props as usize],
            &sp::ReferenceStop,
            stop,
            PropType::Integer,
        );
        num_props += 1;
    }

    // C: `const char *name;` — written by the `ufbxi_get_val1` check below.
    let name: String = ufbxi_check_some!(
        uc,
        get_val1::<Checked<String>>(node),
        "ufbxi_get_val1(node, \"C\", (char**)&name)"
    )
    .0;

    // Hack: For post-7000 files we are only interested in the animation times
    // for fallback in case the information is missing in the stacks.
    if uc.version() >= 7000 {
        let hash: u32 = crate::native::hash::hash_ptr!(name.data);
        if let Some(entry) = uc.anim_stack_map().find(hash, &name.data) {
            // SAFETY: the entry was filled by `read_anim_stack` with a live
            // element in uc's own `tmp_elements` arena.
            let stack: &View<AnimStack> = unsafe { View::<AnimStack>::from_ptr(entry.get().stack) };
            let props = stack.element().props().props_view();
            if props.count() == 0 {
                ufbxi_check!(
                    uc,
                    props.push_copy(uc.result_view(), &tmp_props[..num_props as usize]),
                    "stack->props.props.data"
                );
            }
        }

        return Ok(());
    }

    let mut stack_fbx_id: u64 = 0;
    let mut layer_fbx_id: u64 = 0;

    // Treat the Take as a post-7000 version animation stack and layer.
    let stack: Option<&View<AnimStack>> = push_synthetic_element::<AnimStack>(
        uc,
        ScalarView::from_mut(&mut stack_fbx_id),
        Some(node),
        name,
    );
    ufbxi_check!(uc, stack.is_some(), "stack");
    let stack: &View<AnimStack> = stack.unwrap();

    ufbxi_check!(
        uc,
        stack
            .element()
            .props()
            .props_view()
            .push_copy(uc.result_view(), &tmp_props[..num_props as usize]),
        "stack->props.props.data"
    );

    let layer: Option<&View<AnimLayer>> = push_synthetic_element::<AnimLayer>(
        uc,
        ScalarView::from_mut(&mut layer_fbx_id),
        Some(node),
        String::from_static(&sp::BaseLayer, sp::BaseLayer.len() - 1),
    );
    ufbxi_check!(uc, layer.is_some(), "layer");

    connect_oo(uc, layer_fbx_id, stack_fbx_id)?;

    // Read all properties of objects included in the take
    // C: `ufbxi_for(ufbxi_node, child, node->children, node->num_children)`
    for child in node.children_iter() {
        // TODO: Do some object types have another name?
        if child.name() != sp::Model.as_ptr() {
            continue;
        }

        read_take_object(uc, child, layer_fbx_id)?;
    }

    Ok(())
}

// ufbx.c:15834-15847 `ufbxi_read_takes`
#[inline(never)]
pub(crate) fn read_takes(uc: &Context) -> Result<(), Fail> {
    // C: `ufbxi_node *node;` — the `None` `tmp_buf` selects uc's own temp buffer,
    // as in the C call; the C `for(;;) { ...; if (!node) break; ... }` loop reads
    // as a `while let` over the `None` end signal.
    while let Some(node) = parse_toplevel_child(uc, None)? {
        if node.name() == sp::Take.as_ptr() {
            read_take(uc, node)?;
        }
    }

    Ok(())
}

// ufbx.c:15849-15899 `ufbxi_read_legacy_settings`
#[inline(never)]
pub(crate) fn read_legacy_settings(uc: &Context, node: &NodeView) -> Result<(), Fail> {
    if uc.read_legacy_settings() {
        return Ok(());
    }
    uc.set_read_legacy_settings(true);

    let mut tmp_props: [Prop; 2] = crate::native::zeroed::zeroed();
    let mut num_props: u32 = 0;

    let frame_rate = find_child_strcmp(node, b"FrameRate");
    if let Some(frame_rate) = frame_rate {
        let mut fps: f64 = 0.0;

        if let Some(got) = get_val1::<f64>(frame_rate) {
            fps = got;
        } else {
            // C: `ufbx_string str;` — written by the `ufbxi_get_val1()` below.
            if let Some(Checked(str_)) = get_val1::<Checked<String>>(frame_rate) {
                // C: `char *end;` — written by `ufbxi_parse_double()`.
                let mut end: *const u8 = core::ptr::null();
                let str_view = View::<String, Const>::from_ref(&str_);
                let input = str_view.bytes();
                let val: f64 = parse_double(input, &mut end, uc.double_parse_flags());
                if end == input.as_ptr().wrapping_add(input.len()) {
                    fps = val;
                }
            }
        }
        if fps > 0.0 {
            init_synthetic_real_prop(
                &mut tmp_props[num_props as usize],
                &sp::CustomFrameRate,
                fps as Real,
                PropType::Number,
            );
            num_props += 1;
            init_synthetic_real_prop(
                &mut tmp_props[num_props as usize],
                &sp::TimeMode,
                // C: `UFBX_TIME_MODE_CUSTOM` implicitly converted to `ufbx_real`.
                TimeMode::Custom as u32 as Real,
                PropType::Integer,
            );
            num_props += 1;
        }
    }

    if num_props > 0 {
        let props: &PropsView = uc.scene_view().settings_view().props_view();

        let num_existing: usize = props.props_count();
        let new_count: usize = num_props as usize + num_existing;
        let new_props = uc.result_view().push_run::<Prop>(new_count);
        ufbxi_check!(uc, new_props.is_some(), "new_props");
        let new_props = new_props.unwrap();
        new_props
            .subrun(0, num_props as usize)
            .copy_from_slice(&tmp_props[..num_props as usize]);
        if num_existing > 0 {
            new_props
                .subrun(num_props as usize, num_existing)
                .copy_from(Run::from_list(props.props_view()));
        }
        sort_properties(uc, new_props)?;
        props.props_view().set_run(new_props);
        deduplicate_properties(props.props_view());

        ufbxi_check!(
            uc,
            !props.props_data().is_null(),
            "uc->scene.settings.props.props.data"
        );
    }

    Ok(())
}

// ufbx.c:15901-15908 `ufbxi_unscaled_transform_to_matrix`
#[inline(never)]
pub(crate) fn unscaled_transform_to_matrix<M: Mode>(t: &View<Transform, M>) -> Matrix {
    // C: `ufbx_transform transform = *t;` — the three leaves copied off the view.
    let mut transform: Transform = Transform {
        translation: t.translation(),
        rotation: t.rotation(),
        scale: t.scale(),
    };
    transform.scale.x = 1.0;
    transform.scale.y = 1.0;
    transform.scale.z = 1.0;
    transform_to_matrix(View::<Transform, Const>::from_ref(&transform))
}

// ufbx.c:15910-15920 `ufbxi_setup_root_node`
#[inline(never)]
pub(crate) fn setup_root_node(uc: &Context, root: &View<UfbxNode, Mut>) {
    if uc.opts_view().use_root_transform() {
        root.set_local_transform(uc.opts_view().root_transform());
        // SAFETY: the projected transform belongs to the live context options
        // view and remains frozen for this value computation.
        let root_transform =
            unsafe { View::<Transform, Const>::from_ptr(uc.opts_view().root_transform_ptr()) };
        root.set_node_to_parent(transform_to_matrix(root_transform));
    } else {
        root.set_local_transform(IDENTITY_TRANSFORM);
        root.set_node_to_parent(IDENTITY_MATRIX);
    }
    root.set_is_root(true);
}

// ufbx.c:15922-15925 `ufbxi_supports_version`
#[inline(always)]
pub(crate) fn supports_version(version: u32) -> bool {
    version >= 3000 && version <= 7700
}

// ufbx.c:15927-16019 `ufbxi_read_root`
#[inline(never)]
pub(crate) fn read_root(uc: &Context) -> Result<(), Fail> {
    // FBXHeaderExtension: Some metadata (optional)
    parse_toplevel(uc, sp::FBXHeaderExtension.as_ptr())?;
    read_header_extension(uc)?;

    // The ASCII exporter version is stored in top-level
    if uc.exporter() == Exporter::BlenderAscii {
        parse_toplevel(uc, sp::Creator.as_ptr())?;
        if let Some(top_node) = uc.top_node_view() {
            if let Some(got) = get_val1::<Checked<String>>(top_node) {
                uc.scene_view().metadata_view().creator_view().set(got.0);
            }
        }
    }

    // Resolve the exporter before continuing
    match_exporter(uc)?;
    if uc.version() < 7000 {
        init_node_prop_names(uc)?;
    }
    // Don't allow changing version from this point onwards
    uc.ascii_view().set_found_version(true);

    // Document: Read root ID
    if uc.version() >= 7000 {
        parse_toplevel(uc, sp::Documents.as_ptr())?;
        read_document(uc)?;
    } else {
        // Pre-7000: Root node has a specific type-name pair "Model::Scene"
        // (or reversed in binary). Use the interned name as ID as usual.
        let root_name: &'static [u8] = if uc.from_ascii() {
            b"Model::Scene\0"
        } else {
            b"Scene\x00\x01Model\0"
        };
        let root_name = sp::push_static_string(uc.string_pool_view(), root_name, 12);
        ufbxi_check!(uc, root_name.is_some(), "root_name");
        uc.set_root_id(synthetic_id_from_string(uc, root_name.unwrap().data));
        ufbxi_check!(uc, uc.root_id() != 0, "uc->root_id");
    }

    // Add a nameless root node with the root ID
    {
        // C: `ufbxi_element_info root_info = { uc->root_id };`

        let mut root_info: ElementInfo = crate::native::zeroed::zeroed();
        root_info.fbx_id = uc.root_id();
        root_info.name = EMPTY_STRING.0;
        let root: Option<&View<UfbxNode>> =
            push_element::<UfbxNode>(uc, View::<ElementInfo>::from_mut(&mut root_info));
        ufbxi_check!(uc, root.is_some(), "root");
        let root: &View<UfbxNode> = root.unwrap();
        setup_root_node(uc, root);
        ufbxi_check!(
            uc,
            !uc.tmp_node_ids_view()
                .push_copy_ref(&root.element().element_id())
                .is_null(),
            // C-parity: verbatim post-expansion `#cond` text (see the C11
            // 6.10.3.1 note in `sort_shader_prop_bindings`).
            "((uint32_t*)ufbxi_push_size_copy((&uc->tmp_node_ids), sizeof(uint32_t), (1), (&root->element.element_id)))"
        );
    }

    // Definitions: Object type counts and property templates (optional)
    parse_toplevel(uc, sp::Definitions.as_ptr())?;
    read_definitions(uc)?;

    // Objects: Actual scene data
    parse_toplevel(uc, sp::Objects.as_ptr())?;
    if !uc.sure_fbx() {
        // If the file is a bit iffy about being a real FBX file reject it if
        // even the objects are not found.
        ufbxi_check_msg!(
            uc,
            !uc.top_node().is_null(),
            "Not an FBX file",
            "uc->top_node"
        );
    }
    if uc.thread_pool_view().enabled() {
        read_objects_threaded(uc)?;
    } else {
        read_objects(uc)?;
    }

    // Connections: Relationships between nodes
    parse_toplevel(uc, sp::Connections.as_ptr())?;
    read_connections(uc)?;

    // Takes: Pre-7000 animation data
    parse_toplevel(uc, sp::Takes.as_ptr())?;
    read_takes(uc)?;

    // Check if there's a top-level GlobalSettings that we skimmed over
    parse_toplevel(uc, sp::GlobalSettings.as_ptr())?;
    if let Some(top_node) = uc.top_node_view() {
        read_global_settings(uc, top_node)?;
    }

    // Version5: Pre-6000 settings
    parse_toplevel(uc, sp::Version5.as_ptr())?;
    if let Some(top_node) = uc.top_node_view() {
        let settings = find_child_strcmp(top_node, b"Settings");
        if let Some(settings) = settings {
            read_legacy_settings(uc, settings)?;
        }
    }

    // Force parsing all the nodes by parsing a toplevel that cannot be found
    if uc.opts_view().retain_dom() {
        parse_toplevel(uc, core::ptr::null())?;
    }

    Ok(())
}

// ufbx.c:16021-16026 `typedef struct { const char *prop_name; ufbx_prop_type prop_type; const char *node_name; const char *node_fmt; } ufbxi_legacy_prop;`
#[repr(C)]
pub(crate) struct LegacyProp {
    prop_name: &'static [u8],
    prop_type: PropType,
    node_name: &'static [u8],
    node_fmt: &'static [u8],
}
// Type invariant: every instance is an entry of one of the immutable tables
// below; `prop_name`, `node_name`, and `node_fmt` name NUL-terminated immutable
// statics, and `prop_name` remains live for every scene property that stores it.
// The pointer fields are private so safe code outside this module cannot create
// an entry that violates the invariant. Sharing therefore follows the same
// rationale as `ScaleHelperProp`.

// C: `ufbxi_arraycount(ufbxi_legacy_light_props)`
const LEGACY_LIGHT_PROPS_COUNT: usize = 7;

// ufbx.c:16029-16037 `ufbxi_legacy_light_props`
// Must be alphabetically sorted!
static LEGACY_LIGHT_PROPS: [LegacyProp; LEGACY_LIGHT_PROPS_COUNT] = [
    LegacyProp {
        prop_name: &sp::CastLight,
        prop_type: PropType::Boolean,
        node_name: b"CastLight",
        node_fmt: b"L",
    },
    LegacyProp {
        prop_name: &sp::CastShadows,
        prop_type: PropType::Boolean,
        node_name: b"CastShadows",
        node_fmt: b"L",
    },
    LegacyProp {
        prop_name: &sp::Color,
        prop_type: PropType::Color,
        node_name: b"Color",
        node_fmt: b"RRR",
    },
    LegacyProp {
        prop_name: &sp::ConeAngle,
        prop_type: PropType::Number,
        node_name: b"ConeAngle",
        node_fmt: b"R",
    },
    LegacyProp {
        prop_name: &sp::HotSpot,
        prop_type: PropType::Number,
        node_name: b"HotSpot",
        node_fmt: b"R",
    },
    LegacyProp {
        prop_name: &sp::Intensity,
        prop_type: PropType::Number,
        node_name: b"Intensity",
        node_fmt: b"R",
    },
    LegacyProp {
        prop_name: &sp::LightType,
        prop_type: PropType::Integer,
        node_name: b"LightType",
        node_fmt: b"L",
    },
];

// C: `ufbxi_arraycount(ufbxi_legacy_camera_props)`
const LEGACY_CAMERA_PROPS_COUNT: usize = 11;

// ufbx.c:16040-16052 `ufbxi_legacy_camera_props`
// Must be alphabetically sorted!
static LEGACY_CAMERA_PROPS: [LegacyProp; LEGACY_CAMERA_PROPS_COUNT] = [
    LegacyProp {
        prop_name: &sp::ApertureMode,
        prop_type: PropType::Integer,
        node_name: b"ApertureMode",
        node_fmt: b"L",
    },
    LegacyProp {
        prop_name: &sp::AspectH,
        prop_type: PropType::Number,
        node_name: b"AspectH",
        node_fmt: b"R",
    },
    LegacyProp {
        prop_name: &sp::AspectRatioMode,
        prop_type: PropType::Integer,
        node_name: b"AspectType",
        node_fmt: b"L",
    },
    LegacyProp {
        prop_name: &sp::AspectW,
        prop_type: PropType::Number,
        node_name: b"AspectW",
        node_fmt: b"R",
    },
    LegacyProp {
        prop_name: &sp::FieldOfView,
        prop_type: PropType::Number,
        node_name: b"Aperture",
        node_fmt: b"R",
    },
    LegacyProp {
        prop_name: &sp::FieldOfViewX,
        prop_type: PropType::Number,
        node_name: b"FieldOfViewXProperty",
        node_fmt: b"R",
    },
    LegacyProp {
        prop_name: &sp::FieldOfViewY,
        prop_type: PropType::Number,
        node_name: b"FieldOfViewYProperty",
        node_fmt: b"R",
    },
    LegacyProp {
        prop_name: &sp::FilmHeight,
        prop_type: PropType::Number,
        node_name: b"CameraAperture",
        node_fmt: b"_R",
    },
    LegacyProp {
        prop_name: &sp::FilmSqueezeRatio,
        prop_type: PropType::Number,
        node_name: b"SqueezeRatio",
        node_fmt: b"R",
    },
    LegacyProp {
        prop_name: &sp::FilmWidth,
        prop_type: PropType::Number,
        node_name: b"CameraAperture",
        node_fmt: b"R_",
    },
    LegacyProp {
        prop_name: &sp::FocalLength,
        prop_type: PropType::Number,
        node_name: b"FocalLength",
        node_fmt: b"R",
    },
];

// C: `ufbxi_arraycount(ufbxi_legacy_bone_props)`
const LEGACY_BONE_PROPS_COUNT: usize = 1;

// ufbx.c:16055-16057 `ufbxi_legacy_bone_props`
// Must be alphabetically sorted!
static LEGACY_BONE_PROPS: [LegacyProp; LEGACY_BONE_PROPS_COUNT] = [LegacyProp {
    prop_name: &sp::Size,
    prop_type: PropType::Number,
    node_name: b"Size",
    node_fmt: b"R",
}];

// C: `ufbxi_arraycount(ufbxi_legacy_material_props)`
const LEGACY_MATERIAL_PROPS_COUNT: usize = 6;

// ufbx.c:16060-16067 `ufbxi_legacy_material_props`
// Must be alphabetically sorted!
static LEGACY_MATERIAL_PROPS: [LegacyProp; LEGACY_MATERIAL_PROPS_COUNT] = [
    LegacyProp {
        prop_name: &sp::AmbientColor,
        prop_type: PropType::Color,
        node_name: b"Ambient",
        node_fmt: b"RRR",
    },
    LegacyProp {
        prop_name: &sp::DiffuseColor,
        prop_type: PropType::Color,
        node_name: b"Diffuse",
        node_fmt: b"RRR",
    },
    LegacyProp {
        prop_name: &sp::EmissiveColor,
        prop_type: PropType::Color,
        node_name: b"Emissive",
        node_fmt: b"RRR",
    },
    LegacyProp {
        prop_name: &sp::ShadingModel,
        prop_type: PropType::Color,
        node_name: b"ShadingModel",
        node_fmt: b"S",
    },
    LegacyProp {
        prop_name: &sp::Shininess,
        prop_type: PropType::Number,
        node_name: b"Shininess",
        node_fmt: b"R",
    },
    LegacyProp {
        prop_name: &sp::SpecularColor,
        prop_type: PropType::Color,
        node_name: b"Specular",
        node_fmt: b"RRR",
    },
];

// ufbx.c:16069-16129 `ufbxi_read_legacy_prop`
// C returns `int` 0/1 without ever touching `uc->error` (callers do
// `if (!ufbxi_read_legacy_prop(...)) continue;`), so this is a predicate, not
// a `Result` — same shape as `ufbxi_get_val_at`.
#[inline(never)]
#[must_use]
pub(crate) fn read_legacy_prop(node: &NodeView, prop: &PropView, legacy_prop: &LegacyProp) -> bool {
    let mut value_ix: usize = 0;
    let mut flags: u32 = 0;

    for (fmt_ix, &c) in legacy_prop.node_fmt.iter().enumerate() {
        match c {
            b'L' => {
                ufbx_assert!(value_ix == 0);
                if let Some(got) = get_val_at::<i64>(node, fmt_ix) {
                    prop.set_value_int(got);
                } else {
                    return false;
                }
                prop.set_value_vec4(Vec4 {
                    x: prop.value_int() as Real,
                    y: 0.0,
                    z: 0.0,
                    w: 0.0,
                });
                prop.set_value_str(EMPTY_STRING.0);
                prop.set_value_blob(EMPTY_BLOB.0);
                flags |= PropFlags::VALUE_INT.raw();
                value_ix += 1;
            }
            b'R' => {
                ufbx_assert!(value_ix < 4);
                if let Some(got) = get_val_at::<AsReal>(node, fmt_ix) {
                    // The first component initializes the whole collapsed
                    // union arm; later components preserve the values written
                    // by preceding format characters.
                    let mut value = if value_ix == 0 {
                        Vec4 {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                            w: 0.0,
                        }
                    } else {
                        prop.value_vec4()
                    };
                    match value_ix {
                        0 => value.x = got.0,
                        1 => value.y = got.0,
                        2 => value.z = got.0,
                        3 => value.w = got.0,
                        _ => ufbxi_unreachable!("Invalid legacy property value index"),
                    }
                    if value_ix == 0 {
                        // C: `ufbxi_f64_to_i64(prop->value_real)` — `ufbx_real`
                        // argument promoted to the `double` parameter.
                        prop.set_value_int(f64_to_i64(as_f64!(value.x)));
                        prop.set_value_str(EMPTY_STRING.0);
                        prop.set_value_blob(EMPTY_BLOB.0);
                    }
                    prop.set_value_vec4(value);
                } else {
                    return false;
                }
                flags &= !(PropFlags::VALUE_REAL.raw()
                    | PropFlags::VALUE_VEC2.raw()
                    | PropFlags::VALUE_VEC3.raw()
                    | PropFlags::VALUE_VEC4.raw());
                flags |= PropFlags::VALUE_REAL.raw() << value_ix;
                value_ix += 1;
            }
            b'S' => {
                ufbx_assert!(value_ix == 0);
                if let Some(got) = get_val_at::<Checked<String>>(node, fmt_ix) {
                    prop.set_value_str(got.0);
                } else {
                    return false;
                }
                // `vals[fmt_ix]` is known to be a string, fetch non-sanitized blob directly
                // C reads `s.raw_data`/`s.raw_length` in place; the `'b'` fetch
                // yields exactly that pair for a string value.
                if let Some(blob) = get_val_at::<Blob>(node, fmt_ix) {
                    prop.set_value_blob(blob);
                }
                prop.set_value_vec4(Vec4 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    w: 0.0,
                });
                prop.set_value_int(0);
                flags |= PropFlags::VALUE_STR.raw();
                value_ix += 1;
            }
            b'_' => {}
            _ => {
                ufbxi_unreachable!("Unhandled legacy fmt");
            }
        }
    }

    prop.set_flags(PropFlags::from_raw(flags));

    true
}

// ufbx.c:16131-16151 `ufbxi_read_legacy_props`
#[inline(never)]
#[must_use]
pub(crate) fn read_legacy_props(
    node: &NodeView,
    props: &mut [Prop],
    legacy_props: &[LegacyProp],
) -> usize {
    assert!(props.len() >= legacy_props.len());
    let mut num_props: usize = 0;
    for legacy_prop in legacy_props {
        let n: &NodeView = match find_child_strcmp(node, legacy_prop.node_name) {
            Some(n) => n,
            None => continue,
        };
        let prop = PropView::from_mut(&mut props[num_props]);
        if !read_legacy_prop(n, prop, legacy_prop) {
            continue;
        }

        let name = String::from_static(legacy_prop.prop_name, legacy_prop.prop_name.len() - 1);
        prop.set_name(name);
        prop.set_internal_key(get_name_key(prop.name_view().bytes()));
        prop.set_flags(PropFlags::from_raw(0));
        prop.set_type(legacy_prop.prop_type);
        num_props += 1;
    }

    num_props
}

// ufbx.c:16153-16169 `ufbxi_read_legacy_material`
///
/// # Safety
/// `name` stays a raw pointer for the reason `push_synthetic_element`
/// documents: it is null or NUL-terminated, the pointer ITSELF is stored in
/// the pushed material's `element.name.data`, and its bytes must stay live and
/// unmoved for as long as the scene — an obligation no borrow in this port
/// expresses.
#[inline(never)]
pub(crate) fn read_legacy_material(
    uc: &Context,
    node: &NodeView,
    p_fbx_id: &ScalarView<u64>,
    name: String,
) -> Result<(), Fail> {
    let material: Option<&View<Material>> =
        push_synthetic_element::<Material>(uc, p_fbx_id, Some(node), name);
    ufbxi_check!(uc, material.is_some(), "material");
    let material: &View<Material> = material.unwrap();

    // C: `ufbx_prop tmp_props[ufbxi_arraycount(ufbxi_legacy_material_props)];`
    // — uninitialized in C; only the `num_props` prefix that
    // `ufbxi_read_legacy_props()` wrote is ever read (upstream carries no
    // `// ufbxi_uninit` marker here).
    let mut tmp_props: [Prop; LEGACY_MATERIAL_PROPS_COUNT] = crate::native::zeroed::zeroed();
    let num_props: usize = read_legacy_props(node, &mut tmp_props, &LEGACY_MATERIAL_PROPS);

    material.set_shading_model_name(EMPTY_STRING.0);
    ufbxi_check!(
        uc,
        material
            .element()
            .props()
            .props_view()
            .push_copy(uc.result_view(), &tmp_props[..num_props]),
        "material->props.props.data"
    );

    material.set_shader_prop_prefix(EMPTY_STRING.0);

    Ok(())
}

// ufbx.c:16171-16200 `ufbxi_read_legacy_link`
///
/// # Safety
/// `name` stays a raw pointer for the reason `push_synthetic_element`
/// documents: it is null or NUL-terminated, the pointer ITSELF is stored in
/// the pushed skin cluster's `element.name.data`, and its bytes must stay live
/// and unmoved for as long as the scene — an obligation no borrow in this port
/// expresses.
#[inline(never)]
pub(crate) fn read_legacy_link(
    uc: &Context,
    node: &NodeView,
    p_fbx_id: &ScalarView<u64>,
    name: String,
) -> Result<(), Fail> {
    let cluster: Option<&View<SkinCluster>> =
        push_synthetic_element::<SkinCluster>(uc, p_fbx_id, Some(node), name);
    ufbxi_check!(uc, cluster.is_some(), "cluster");
    let cluster: &View<SkinCluster> = cluster.unwrap();

    // TODO: Merge with ufbxi_read_skin_cluster(), at least partially?
    let indices: Option<&View<ValueArray>> = find_array(node, sp::Indexes.as_ptr(), b'i');
    let weights: Option<&View<ValueArray>> = find_array(node, sp::Weights.as_ptr(), b'r');

    // C: `if (indices && weights)` — both operands are side-effect free.
    if let (Some(indices), Some(weights)) = (indices, weights) {
        ufbxi_check!(
            uc,
            indices.size() == weights.size(),
            "indices->size == weights->size"
        );
        cluster.set_num_weights(indices.size());
        cluster.vertices_view().set_run(indices.data_run::<u32>());
        cluster.weights_view().set_run(weights.data_run::<Real>());
    }

    let transform: Option<&View<ValueArray>> = find_array(node, sp::Transform.as_ptr(), b'r');
    let transform_link: Option<&View<ValueArray>> =
        find_array(node, sp::TransformLink.as_ptr(), b'r');
    // C: `if (transform && transform_link)` — both operands are side-effect free.
    if let (Some(transform), Some(transform_link)) = (transform, transform_link) {
        ufbxi_check!(uc, transform.size() >= 16, "transform->size >= 16");
        ufbxi_check!(
            uc,
            transform_link.size() >= 16,
            "transform_link->size >= 16"
        );

        read_transform_matrix(cluster.mesh_node_to_bone_view(), transform.run::<Real>());
        read_transform_matrix(cluster.bind_to_world_view(), transform_link.run::<Real>());
    }

    Ok(())
}

// ufbx.c:16202-16215 `ufbxi_read_legacy_light`
#[inline(never)]
pub(crate) fn read_legacy_light(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let light: Option<&View<Light>> = push_element::<Light>(uc, info);
    ufbxi_check!(uc, light.is_some(), "light");
    let light: &View<Light> = light.unwrap();

    // C: `ufbx_prop tmp_props[ufbxi_arraycount(ufbxi_legacy_light_props)];`
    let mut tmp_props: [Prop; LEGACY_LIGHT_PROPS_COUNT] = crate::native::zeroed::zeroed();
    let num_props: usize = read_legacy_props(node, &mut tmp_props, &LEGACY_LIGHT_PROPS);

    ufbxi_check!(
        uc,
        light
            .element()
            .props()
            .props_view()
            .push_copy(uc.result_view(), &tmp_props[..num_props]),
        "light->props.props.data"
    );

    Ok(())
}

// ufbx.c:16217-16230 `ufbxi_read_legacy_camera`
#[inline(never)]
pub(crate) fn read_legacy_camera(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let camera: Option<&View<Camera>> = push_element::<Camera>(uc, info);
    ufbxi_check!(uc, camera.is_some(), "camera");
    let camera: &View<Camera> = camera.unwrap();

    // C: `ufbx_prop tmp_props[ufbxi_arraycount(ufbxi_legacy_camera_props)];`
    let mut tmp_props: [Prop; LEGACY_CAMERA_PROPS_COUNT] = crate::native::zeroed::zeroed();
    let num_props: usize = read_legacy_props(node, &mut tmp_props, &LEGACY_CAMERA_PROPS);

    ufbxi_check!(
        uc,
        camera
            .element()
            .props()
            .props_view()
            .push_copy(uc.result_view(), &tmp_props[..num_props]),
        "camera->props.props.data"
    );

    Ok(())
}

// ufbx.c:16232-16250 `ufbxi_read_legacy_limb_node`
#[inline(never)]
pub(crate) fn read_legacy_limb_node(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    let bone: Option<&View<Bone>> = push_element::<Bone>(uc, info);
    ufbxi_check!(uc, bone.is_some(), "bone");
    let bone: &View<Bone> = bone.unwrap();

    // C: `ufbx_prop tmp_props[ufbxi_arraycount(ufbxi_legacy_bone_props)];`
    let mut tmp_props: [Prop; LEGACY_BONE_PROPS_COUNT] = crate::native::zeroed::zeroed();
    let mut num_props: usize = 0;

    let prop_node = find_child_strcmp(node, b"Properties");
    if let Some(prop_node) = prop_node {
        num_props = read_legacy_props(prop_node, &mut tmp_props, &LEGACY_BONE_PROPS);
    }

    ufbxi_check!(
        uc,
        bone.element()
            .props()
            .props_view()
            .push_copy(uc.result_view(), &tmp_props[..num_props]),
        "bone->props.props.data"
    );

    Ok(())
}

// ufbx.c:16252-16410 `ufbxi_read_legacy_mesh`
#[inline(never)]
pub(crate) fn read_legacy_mesh(
    uc: &Context,
    node: &NodeView,
    info: &View<ElementInfo, Mut>,
) -> Result<(), Fail> {
    // Only read polygon meshes, ignore eg. NURBS without error
    let node_vertices = find_child(node, sp::Vertices.as_ptr());
    let node_indices = find_child(node, sp::PolygonVertexIndex.as_ptr());
    if node_vertices.is_none() || node_indices.is_none() {
        return Ok(());
    }
    let node_vertices: &NodeView = node_vertices.unwrap();
    let node_indices: &NodeView = node_indices.unwrap();

    let mesh: Option<&View<Mesh>> = push_element::<Mesh>(uc, info);
    ufbxi_check!(uc, mesh.is_some(), "mesh");
    let mesh: &View<Mesh> = mesh.unwrap();

    read_synthetic_blend_shapes(uc, node, info)?;

    patch_mesh_reals(mesh);

    if uc.opts_view().ignore_geometry() {
        return Ok(());
    }

    let vertices: Option<&View<ValueArray>> = get_array(node_vertices, b'r');
    let indices: Option<&View<ValueArray>> = get_array(node_indices, b'i');
    ufbxi_check!(
        uc,
        vertices.is_some() && indices.is_some(),
        "vertices && indices"
    );
    let vertices: &View<ValueArray> = vertices.unwrap();
    let indices: &View<ValueArray> = indices.unwrap();
    ufbxi_check!(uc, vertices.size() % 3 == 0, "vertices->size % 3 == 0");

    // `vertices`'s `'r'` payload holds `size` reals, a multiple of 3 (checked),
    // hence `size / 3` `ufbx_vec3` positions.
    mesh.set_num_vertices(vertices.size() / 3);
    mesh.set_num_indices(indices.size());

    // The `'i'` array's payload is a run of `size` `u32`s.
    let mut index_data: Run<'_, u32> = indices.data_run::<u32>();

    // Duplicate `index_data` for modification if we retain DOM
    if uc.opts_view().retain_dom() {
        let index_copy = uc.result_view().push_copy_run(index_data);
        ufbxi_check!(uc, index_copy.is_some(), "index_data");
        index_data = index_copy.unwrap();
    }

    // `vertices`'s payload is the `num_vertices` `ufbx_vec3` run and
    // `index_data` the `num_indices` index run.
    mesh.vertices_view().set_run(vertices.data_run::<Vec3>());
    mesh.vertex_indices_view().set_run(index_data);

    mesh.vertex_position().set_exists(true);
    mesh.vertex_position()
        .values_view()
        .set_run(vertices.data_run::<Vec3>());
    mesh.vertex_position().indices_view().set_run(index_data);
    mesh.vertex_position().set_unique_per_vertex(true);

    // Check/make sure that the last index is negated (last of polygon)
    let vertex_indices = mesh.vertex_indices_view();
    if mesh.num_indices() > 0 {
        let last = mesh.num_indices() - 1;
        if vertex_indices.copy_at(last) as i32 >= 0 {
            if uc.opts_view().strict() {
                ufbxi_fail!(uc, "Non-negated last index");
            }
            let value = vertex_indices.copy_at(last);
            vertex_indices.at(last).write_value(!value);
        }
    }

    process_indices(uc, mesh)?;

    // Normals are either per-vertex or per-index in legacy FBX files?
    // If the version is 5000 prefer per-vertex, otherwise per-index...
    let normals: Option<&View<ValueArray>> = find_array(node, sp::Normals.as_ptr(), b'r');
    if let Some(normals) = normals {
        let num_normals: usize = normals.size() / 3;
        let per_vertex: bool = num_normals == mesh.num_vertices();
        let per_index: bool = num_normals == mesh.num_indices();
        if per_vertex && (!per_index || uc.version() == 5000) {
            // `normals`'s `'r'` payload holds `num_normals` `ufbx_vec3` normals,
            // one per vertex in this branch, and `vertex_indices.data` is the
            // index run installed above.
            mesh.vertex_normal().set_exists(true);
            mesh.vertex_normal().set_unique_per_vertex(true);
            mesh.vertex_normal()
                .values_view()
                .set_run(normals.data_run::<Vec3>());
            mesh.vertex_normal()
                .indices_view()
                .set(mesh.vertex_indices());
        } else if per_index {
            uc.set_max_consecutive_indices(max_sz(
                uc.max_consecutive_indices(),
                mesh.num_indices(),
            ));
            // `normals`'s `'r'` payload holds `num_normals` `ufbx_vec3` normals,
            // one per index in this branch, addressed through the
            // consecutive-index sentinel.
            mesh.vertex_normal().set_exists(true);
            mesh.vertex_normal().set_unique_per_vertex(false);
            mesh.vertex_normal()
                .values_view()
                .set_run(normals.data_run::<Vec3>());
            unsafe {
                set_sentinel(
                    mesh.vertex_normal().indices_view(),
                    &SENTINEL_INDEX_CONSECUTIVE,
                    mesh.num_indices(),
                )
            };
        }
    }

    // Optional UV values are stored pretty much like a modern vertex element
    let uv_info = find_child(node, sp::GeometryUVInfo.as_ptr());
    if let Some(uv_info) = uv_info {
        let sets = uc.result_view().push_zero_run::<UvSet>(1);
        ufbxi_check!(uc, sets.is_some(), "set");
        let sets = sets.unwrap();
        let set = sets.at(0);
        set.set_index(0);
        set.name_view().set(EMPTY_STRING.0);
        let attrib: &View<VertexAttrib> = set.vertex_uv().attrib_view();
        read_vertex_element(
            uc,
            mesh,
            uv_info,
            attrib,
            &sp::TextureUV,
            &sp::TextureUVVerticeIndex,
            None,
            b'r',
            2,
        )?;

        // `set` is the fresh single-element UV-set allocation pushed above.
        mesh.uv_sets_view().set_run(sets);
        // C: `mesh->vertex_uv = set->vertex_uv;` — struct assignment is a
        // memcpy; `VertexVec2` is not `Copy` in `generated.rs`.
        mesh.set_vertex_uv(set.vertex_uv().copied());
    }

    // Material indices
    {
        // C: `const char *mapping = NULL;`
        let mapping: String = ufbxi_check_some!(
            uc,
            find_val1::<Checked<String>>(node, sp::MaterialAssignation.as_ptr()),
            "ufbxi_find_val1(node, ufbxi_MaterialAssignation, \"C\", (char**)&mapping)"
        )
        .0;
        if mapping.data == sp::ByPolygon.as_ptr() {
            read_truncated_array::<u32>(
                uc,
                mesh.face_material_view(),
                node,
                &sp::Materials,
                b'i',
                mesh.num_faces(),
            )?;
        } else if mapping.data == sp::AllSame.as_ptr() {
            let arr: Option<&View<ValueArray>> = find_array(node, sp::Materials.as_ptr(), b'i');
            let mut material: u32 = 0;
            if arr.is_some_and(|arr| arr.size() >= 1) {
                // The guard above admits only a live descriptor with `size >= 1`,
                // whose `'i'` payload is a run of `size` `u32`s.
                let arr: &View<ValueArray> = arr.unwrap();
                material = arr.run::<u32>().copy_at(0);
            }

            // SAFETY: `count` is published ahead of `data`, as in C; both
            // branches below set `data` before the list is next read.

            if material == 0 {
                // SAFETY: the 1-element sentinel is only a tag:
                // `process_indices` raised `max_zero_indices` to this mesh's
                // `num_faces`, and finalize's `patch_index_pointer` swaps the
                // sentinel for that zero-filled result buffer before any
                // element is read.
                unsafe {
                    set_sentinel(
                        mesh.face_material_view(),
                        &SENTINEL_INDEX_ZERO,
                        mesh.num_faces(),
                    )
                };
            } else {
                let face_material = uc.result_view().push_run::<u32>(mesh.num_faces());
                ufbxi_check!(uc, face_material.is_some(), "mesh->face_material.data");
                mesh.face_material_view().set_run(face_material.unwrap());
                // C: `ufbxi_for_list(uint32_t, p_mat, mesh->face_material)`
                for p_mat in Run::from_list(mesh.face_material_view()).iter() {
                    p_mat.write_value(material);
                }
            }
        }
    }

    let mut skin_fbx_id: u64 = 0;
    let mut skin: Option<&View<SkinDeformer>> = None;

    // Materials, Skin Clusters
    // C: `ufbxi_for(ufbxi_node, child, node->children, node->num_children)`
    for child in node.children_iter() {
        if child.name() == sp::Material.as_ptr() {
            let mut fbx_id: u64 = 0;
            // C: `ufbx_string type_and_name, type, name;` — `type`/`name` are
            // written by `split_type_and_name` below.
            let (mut type_, mut name): (String, String) = crate::native::zeroed::zeroed();
            let Unchecked(type_and_name) = ufbxi_check_some!(
                uc,
                get_val1::<Unchecked<String>>(child),
                "ufbxi_get_val1(child, \"s\", &type_and_name)"
            );
            split_type_and_name(uc, View::from_ref(&type_and_name), &mut type_, &mut name)?;
            read_legacy_material(uc, child, ScalarView::from_mut(&mut fbx_id), name)?;
            connect_oo(uc, fbx_id, info.fbx_id())?;
        } else if child.name() == sp::Link.as_ptr() {
            let mut fbx_id: u64 = 0;
            // C: `ufbx_string type_and_name, type, name;` — `type`/`name` are
            // written by `split_type_and_name` below.
            let (mut type_, mut name): (String, String) = crate::native::zeroed::zeroed();
            let Unchecked(type_and_name) = ufbxi_check_some!(
                uc,
                get_val1::<Unchecked<String>>(child),
                "ufbxi_get_val1(child, \"s\", &type_and_name)"
            );
            split_type_and_name(uc, View::from_ref(&type_and_name), &mut type_, &mut name)?;
            read_legacy_link(uc, child, ScalarView::from_mut(&mut fbx_id), name)?;

            let node_fbx_id: u64 = synthetic_id_from_string(uc, type_and_name.data);
            ufbxi_check!(uc, node_fbx_id != 0, "node_fbx_id");
            connect_oo(uc, node_fbx_id, fbx_id)?;
            if skin.is_none() {
                skin = push_synthetic_element::<SkinDeformer>(
                    uc,
                    ScalarView::from_mut(&mut skin_fbx_id),
                    None,
                    info.name(),
                );
                ufbxi_check!(uc, skin.is_some(), "skin");
                connect_oo(uc, skin_fbx_id, info.fbx_id())?;
            }
            connect_oo(uc, fbx_id, skin_fbx_id)?;
        }
    }

    mesh.set_skinned_is_local(true);
    mesh.set_skinned_position(mesh.vertex_position().copied());
    mesh.set_skinned_normal(mesh.vertex_normal().copied());

    patch_mesh_reals(mesh);

    Ok(())
}

// ufbx.c:16412-16427 `ufbxi_read_legacy_media`
#[inline(never)]
pub(crate) fn read_legacy_media(uc: &Context, node: &NodeView) -> Result<(), Fail> {
    let videos = find_child(node, sp::Video.as_ptr());
    if let Some(videos) = videos {
        // C: `ufbxi_for(ufbxi_node, child, videos->children, videos->num_children)`
        for child in videos.children_iter() {
            let mut video_info: ElementInfo = crate::native::zeroed::zeroed();
            video_info.name = ufbxi_check_some!(
                uc,
                get_val1::<Checked<String>>(child),
                "ufbxi_get_val1(child, \"S\", &video_info.name)"
            )
            .0;
            video_info.fbx_id = push_synthetic_id(uc);
            video_info.dom_node = get_dom_node(uc, Some(node));

            read_video(
                uc,
                child,
                View::<ElementInfo, Mut>::from_mut(&mut video_info),
            )?;
        }
    }

    Ok(())
}

// ufbx.c:16429-16500 `ufbxi_read_legacy_model`
#[inline(never)]
pub(crate) fn read_legacy_model(uc: &Context, node: &NodeView) -> Result<(), Fail> {
    // C: `ufbx_string type_and_name, type, name;` — all three are written
    // before use by the two calls below.
    let mut type_: String = crate::native::zeroed::zeroed();
    let mut name: String = crate::native::zeroed::zeroed();
    let type_and_name: String = ufbxi_check_some!(
        uc,
        get_val1::<Unchecked<String>>(node),
        "ufbxi_get_val1(node, \"s\", &type_and_name)"
    )
    .0;
    split_type_and_name(uc, View::from_ref(&type_and_name), &mut type_, &mut name)?;

    let mut info: ElementInfo = crate::native::zeroed::zeroed();
    info.fbx_id = synthetic_id_from_string(uc, type_and_name.data);
    ufbxi_check!(uc, info.fbx_id != 0, "info.fbx_id");
    info.name = name;
    info.dom_node = get_dom_node(uc, Some(node));

    let elem_node: Option<&View<UfbxNode>> =
        push_element::<UfbxNode>(uc, View::<ElementInfo>::from_mut(&mut info));
    ufbxi_check!(uc, elem_node.is_some(), "elem_node");
    let elem_node: &View<UfbxNode> = elem_node.unwrap();
    ufbxi_check!(
            uc,
            !uc.tmp_node_ids_view()
                .push_copy_ref(&elem_node.element().element_id())
                .is_null(),
            "((uint32_t*)ufbxi_push_size_copy((&uc->tmp_node_ids), sizeof(uint32_t), (1), (&elem_node->element.element_id)))"
        );

    let mut attrib_info: ElementInfo = crate::native::zeroed::zeroed();
    attrib_info.fbx_id = push_synthetic_id(uc);
    attrib_info.name = name;
    attrib_info.dom_node = info.dom_node;

    // If we make unused connections it doesn't matter..
    connect_oo(uc, attrib_info.fbx_id, info.fbx_id)?;

    let mut attrib_type: *const u8 = EMPTY_CHAR.as_ptr();
    if let Some(got) = find_val1::<Checked<*const u8>>(node, sp::Type.as_ptr()) {
        attrib_type = got.0;
    }

    // Each arm hands the same parse-tree NodeView and a handle on the local
    // `attrib_info` to the legacy attribute reader selected by pointer-identity
    // comparison of the pooled `attrib_type`.
    let mut has_attrib: bool = true;
    if attrib_type == sp::Light.as_ptr() {
        read_legacy_light(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if attrib_type == sp::Camera.as_ptr() {
        read_legacy_camera(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if attrib_type == sp::LimbNode.as_ptr() {
        read_legacy_limb_node(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else if find_child(node, sp::Vertices.as_ptr()).is_some() {
        read_legacy_mesh(
            uc,
            node,
            View::<ElementInfo, Mut>::from_mut(&mut attrib_info),
        )?;
    } else {
        has_attrib = false;
    }

    // Mark the node as having an attribute so property connections can be forwarded
    if has_attrib {
        insert_fbx_attr(uc, info.fbx_id, attrib_info.fbx_id)?;
    }

    // Children are represented as an array of strings
    let children: Option<&View<ValueArray>> = find_array(node, sp::Children.as_ptr(), b's');
    if let Some(children) = children {
        for name in children.run::<String>().iter() {
            let child_data: *const u8 = name.data();
            let child_fbx_id: u64 = synthetic_id_from_string(uc, child_data);
            ufbxi_check!(uc, child_fbx_id != 0, "child_fbx_id");
            connect_oo(uc, child_fbx_id, info.fbx_id)?;
        }
    }

    // Non-take animation channels
    // C: `ufbxi_for(ufbxi_node, child, node->children, node->num_children)`
    for child in node.children_iter() {
        if child.name() == sp::Channel.as_ptr() {
            // C: `ufbx_string channel_name;` — written by the guard below.

            if let Some(Checked(channel_name)) = get_val1::<Checked<String>>(child) {
                if uc.legacy_implicit_anim_layer_id() == 0 {
                    // Defer creation so we won't be the first animation stack..
                    uc.set_legacy_implicit_anim_layer_id(push_synthetic_id(uc));
                }
                read_take_prop_channel(
                    uc,
                    child,
                    info.fbx_id,
                    uc.legacy_implicit_anim_layer_id(),
                    channel_name,
                )?;
            }
        }
    }

    Ok(())
}

// ufbx.c:16503-16562 `ufbxi_read_legacy_root`
#[inline(never)]
pub(crate) fn read_legacy_root(uc: &Context) -> Result<(), Fail> {
    init_node_prop_names(uc)?;

    // Some legacy FBX files have an `Fbx_Root` node that could be used as the
    // root node. However no other formats have root node with transforms so it
    // might be better to leave it as-is and create an empty one.
    {
        let mut root_id: u64 = uc.root_id();

        let root: Option<&View<UfbxNode>> = push_synthetic_element::<UfbxNode>(
            uc,
            ScalarView::from_mut(&mut root_id),
            None,
            EMPTY_STRING.0,
        );
        uc.set_root_id(root_id);
        ufbxi_check!(uc, root.is_some(), "root");
        let root: &View<UfbxNode> = root.unwrap();
        setup_root_node(uc, root);
        ufbxi_check!(
            uc,
            !uc.tmp_node_ids_view()
                .push_copy_ref(&root.element().element_id())
                .is_null(),
            // C-parity: verbatim post-expansion `#cond` text (see the C11
            // 6.10.3.1 note in `sort_shader_prop_bindings`).
            "((uint32_t*)ufbxi_push_size_copy((&uc->tmp_node_ids), sizeof(uint32_t), (1), (&root->element.element_id)))"
        );
    }

    // NOTE: `ufbxi_read_header_extension()` is optional so use default KTime definition
    uc.set_ktime_sec(46186158000);
    uc.set_ktime_sec_double(uc.ktime_sec() as f64);

    loop {
        parse_legacy_toplevel(uc)?;
        let Some(node) = uc.top_node_view() else {
            break;
        };
        if node.name() == sp::FBXHeaderExtension.as_ptr() {
            read_header_extension(uc)?;
        } else if node.name() == sp::Media.as_ptr() {
            read_legacy_media(uc, node)?;
        } else if node.name() == sp::Takes.as_ptr() {
            read_takes(uc)?;
        } else if node.name() == sp::Model.as_ptr() {
            read_legacy_model(uc, node)?;
        } else if c_strcmp(node.name_bytes(), b"Settings") == 0 {
            read_legacy_settings(uc, node)?;
        }
    }

    if uc.opts_view().retain_dom() {
        // C: a NULL node retains uc's whole current top-level run.
        retain_toplevel(uc, None)?;
    }

    // Create the implicit animation stack if necessary
    if uc.legacy_implicit_anim_layer_id() != 0 {
        // C: `ufbxi_element_info layer_info = { 0 };`

        let mut layer_info: ElementInfo = crate::native::zeroed::zeroed();
        layer_info.fbx_id = uc.legacy_implicit_anim_layer_id();
        layer_info.name = String::from_static(b"(internal)\0", 10);
        push_string_place_str(
            uc.string_pool_view(),
            StringView::from_mut(&mut layer_info.name),
            true,
        )?;
        let layer: Option<&View<AnimLayer>> =
            push_element::<AnimLayer>(uc, View::<ElementInfo>::from_mut(&mut layer_info));
        ufbxi_check!(uc, layer.is_some(), "layer");

        // C: `ufbxi_element_info stack_info = layer_info;` (struct copy)
        let mut stack_info: ElementInfo =
            View::<ElementInfo, Const>::from_ref(&layer_info).copied();
        stack_info.fbx_id = push_synthetic_id(uc);
        let stack: Option<&View<AnimStack>> =
            push_element::<AnimStack>(uc, View::<ElementInfo>::from_mut(&mut stack_info));
        ufbxi_check!(uc, stack.is_some(), "stack");

        connect_oo(uc, layer_info.fbx_id, stack_info.fbx_id)?;
    }

    Ok(())
}

// Filename manipulation

// ufbx.c:16566-16577 `ufbxi_trim_delimiters`
#[inline(never)]
#[must_use]
pub(crate) fn trim_delimiters(uc: &Context, data: &[u8]) -> usize {
    let mut length = data.len();
    while length > 0 {
        // C-parity: `char c = data[length - 1];` — `c` is only compared
        // against ASCII separators, so the signedness of C `char` is not
        // observable here (PORTING.md "char (value…)").
        let c: u8 = data[length - 1];
        let is_separator: bool = c == b'/' || c == uc.opts_view().path_separator();
        if is_separator {
            length -= 1;
            break;
        }
        length -= 1;
    }
    length
}

// ufbx.c:16579-16608 `ufbxi_init_file_paths`
#[inline(never)]
pub(crate) fn init_file_paths(uc: &Context) -> Result<(), Fail> {
    let filename = uc.opts_view().filename_view();
    let raw_filename = uc.opts_view().raw_filename_view();

    // SAFETY: the caller's option strings stay readable while the scene loads, and
    // the copies are replaced with pooled strings below.
    let (filename, raw_filename, raw_filename_str) = unsafe {
        (
            String::new_c(filename.data(), filename.length()),
            Blob::new_c(raw_filename.data(), raw_filename.size()),
            String::new_c(raw_filename.data(), raw_filename.size()),
        )
    };
    let metadata = uc.scene_view().metadata_view();
    if filename.length > 0 {
        metadata.set_filename(filename);
    } else if raw_filename.size > 0 {
        metadata.set_filename(raw_filename_str);
    }

    if raw_filename.size > 0 {
        metadata.set_raw_filename(raw_filename);
    } else if filename.length > 0 {
        metadata.set_raw_filename(Blob::from_string(filename));
    }

    push_string_place_str(
        uc.string_pool_view(),
        uc.scene_view().metadata_view().filename_view(),
        false,
    )?;
    push_string_place_blob(
        uc.string_pool_view(),
        uc.scene_view().metadata_view().raw_filename_view(),
        true,
    )?;

    let filename = uc.scene_view().metadata_view().filename_view();
    let relative_root = filename.substr(0, trim_delimiters(uc, filename.bytes()));
    uc.scene_view()
        .metadata_view()
        .relative_root_view()
        .set(relative_root);

    let raw_filename = uc.scene_view().metadata_view().raw_filename_view();
    let raw_relative_root = raw_filename.sub_blob(0, trim_delimiters(uc, raw_filename.bytes()));
    uc.scene_view()
        .metadata_view()
        .raw_relative_root_view()
        .set(raw_relative_root);

    push_string_place_str(
        uc.string_pool_view(),
        uc.scene_view().metadata_view().relative_root_view(),
        false,
    )?;
    push_string_place_blob(
        uc.string_pool_view(),
        uc.scene_view().metadata_view().raw_relative_root_view(),
        true,
    )?;

    Ok(())
}

// ufbx.c:16610-16613 `ufbxi_strblob` — untagged overlay discriminated by the
// sibling `raw` argument threaded through every accessor (PORTING.md "Unions").
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) union Strblob {
    pub str_: String,
    pub blob: Blob,
}

// Every accessor selects the same member from the shared `raw` flag. These
// assertions pin the layout identity that the C union relies on.
const _: () = assert!(size_of::<Strblob>() == size_of::<String>());
const _: () = assert!(size_of::<Strblob>() == size_of::<Blob>());

// ufbx's `(ufbxi_strblob*)&elem->filename` casts: a `String` / `Blob` place
// viewed in place through the union it is a member of. The `raw` flag that
// selects the member at every accessor must match the place's own type, as
// the C casts do (`false` for `ufbx_string` places, `true` for `ufbx_blob`).
impl<M: Mode> View<String, M> {
    #[inline(always)]
    pub(crate) fn strblob_view(&self) -> &View<Strblob, M> {
        // SAFETY: in-place reinterpretation of the receiver's own slot as the
        // union it is the `str_` member of (same size, asserted above); the
        // view inherits the receiver's provenance, mode, and lifetime.
        unsafe { View::mint(self.as_ptr() as *mut Strblob) }
    }
}

impl<M: Mode> View<Blob, M> {
    #[inline(always)]
    pub(crate) fn strblob_view(&self) -> &View<Strblob, M> {
        // SAFETY: in-place reinterpretation of the receiver's own slot as the
        // union it is the `blob` member of (same size, asserted above); the
        // view inherits the receiver's provenance, mode, and lifetime.
        unsafe { View::mint(self.as_ptr() as *mut Strblob) }
    }
}

// ufbx.c:16626-16634 `ufbxi_strblob_data` + `ufbxi_strblob_length` as one run:
// the `raw`-selected member's bytes, borrowed for the view's own lifetime.
#[inline(always)]
pub(crate) fn strblob_bytes<M: Mode>(strblob: &View<Strblob, M>, raw: bool) -> &[u8] {
    // SAFETY: per the mint's per-leaf discipline the `raw`-selected member is
    // a valid `ufbx_string` / `ufbx_blob`: `data` addresses `length` / `size`
    // readable bytes that stay live and unwritten while this view borrow lasts
    // (interned pool strings are never moved or rewritten; ufbx.c:4905).
    unsafe { slice_from_ptr(strblob_data(strblob, raw), strblob_length(strblob, raw)) }
}

// ufbx.c:16615-16624 `ufbxi_strblob_set` string member
#[inline(never)]
pub(crate) fn strblob_set_string(dst: &View<Strblob>, value: String) {
    // C canonicalizes an empty string to `ufbxi_empty_char`, regardless of the
    // input pointer. The projected member covers the whole layout-identical
    // union descriptor.
    let value = if value.length == 0 {
        EMPTY_STRING.0
    } else {
        value
    };
    let str_: &StringView = view_project!(dst, str_);
    str_.set(value);
}

// ufbx.c:16615-16624 `ufbxi_strblob_set` blob member
#[inline(never)]
pub(crate) fn strblob_set_blob(dst: &View<Strblob>, value: Blob) {
    // The projected member covers the whole layout-identical union descriptor.
    let blob: &BlobView = view_project!(dst, blob);
    blob.set(value);
}

// ufbx.c:16626-16629 `ufbxi_strblob_data`
#[inline(always)]
pub(crate) fn strblob_data<M: Mode>(strblob: &View<Strblob, M>, raw: bool) -> *const u8 {
    // `raw` selects the same member used by the typed `strblob_set_*` calls.
    if raw {
        view_read_shared!(strblob, blob).data
    } else {
        view_read_shared!(strblob, str_).data
    }
}

// ufbx.c:16631-16634 `ufbxi_strblob_length`
#[inline(always)]
pub(crate) fn strblob_length<M: Mode>(strblob: &View<Strblob, M>, raw: bool) -> usize {
    // `raw` selects the same member used by the typed `strblob_set_*` calls.
    if raw {
        view_read_shared!(strblob, blob).size
    } else {
        view_read_shared!(strblob, str_).length
    }
}

// ufbx.c:16636-16644 `ufbxi_is_absolute_path`
#[inline(never)]
#[must_use]
pub(crate) fn is_absolute_path(path: &[u8]) -> bool {
    if !path.is_empty() && (path[0] == b'/' || path[0] == b'\\') {
        return true;
    } else if path.len() > 2 && path[1] == b':' && (path[2] == b'\\' || path[2] == b'/') {
        return true;
    }
    false
}

// ufbx.c:16646-16729 `ufbxi_resolve_relative_filename`
#[inline(never)]
pub(crate) fn resolve_relative_filename<M: Mode>(
    uc: &Context,
    p_dst: &View<Strblob>,
    p_src: &View<Strblob, M>,
    raw: bool,
) -> Result<(), Fail> {
    // C: `const char *src` / `size_t src_length` — the walking `src` cursor is
    // carried as `src_ix`, an offset into the source path run, so that
    // `src_ix + src_length == src_run.len()` holds at every step below.
    let src_run: Run<'_, u8, Const> = Run::from_slice(strblob_bytes(p_src, raw));
    let mut src_ix: usize = 0;
    let mut src_length: usize = src_run.len();

    // Skip leading directory separators and early return if the relative path is empty
    while src_length > 0 && (src_run.copy_at(src_ix) == b'/' || src_run.copy_at(src_ix) == b'\\') {
        src_ix += 1;
        src_length -= 1;
    }
    if src_length == 0 {
        if raw {
            strblob_set_blob(p_dst, Blob::empty());
        } else {
            strblob_set_string(p_dst, EMPTY_STRING.0);
        }
        return Ok(());
    }

    let prefix_run: Run<'_, u8, Const> = if raw {
        Run::from_slice(
            uc.scene_view()
                .metadata_view()
                .raw_relative_root_view()
                .bytes(),
        )
    } else {
        Run::from_slice(uc.scene_view().metadata_view().relative_root_view().bytes())
    };
    let mut prefix_length: usize = prefix_run.len();

    // Retain absolute paths. The temporary shared slice ends with this test;
    // later code may publish through `p_dst`, which can alias an input header.
    if is_absolute_path(&strblob_bytes(p_src, raw)[src_ix..]) {
        prefix_length = 0;
    }

    // Undo directories from `prefix` for every `..`
    while prefix_length > 0
        && src_length >= 3
        && src_run.copy_at(src_ix) == b'.'
        && src_run.copy_at(src_ix + 1) == b'.'
        && (src_run.copy_at(src_ix + 2) == b'/' || src_run.copy_at(src_ix + 2) == b'\\')
    {
        let mut part_start: usize = prefix_length;
        while part_start > 0
            && !(prefix_run.copy_at(part_start - 1) == b'/'
                || prefix_run.copy_at(part_start - 1) == b'\\')
        {
            part_start -= 1;
        }
        let part_len: usize = prefix_length - part_start;

        if part_len == 2
            && prefix_run.copy_at(part_start) == b'.'
            && prefix_run.copy_at(part_start + 1) == b'.'
        {
            // Prefix itself ends in `..`, cannot cancel out a leading `../`
            break;
        }

        // Eat the leading '/' before the part segment
        prefix_length = if part_start > 0 { part_start - 1 } else { 0 };

        if part_len == 1 && prefix_run.copy_at(part_start) == b'.' {
            // Single '.' -> remove and continue without cancelling out a leading `../`
            continue;
        }

        src_ix += 3;
        src_length -= 3;
    }

    let result_cap: usize = prefix_length + src_length + 1;
    let out = uc.tmp_stack_view().push_run::<u8>(result_cap);
    ufbxi_check!(uc, out.is_some(), "result");
    let out = out.unwrap();

    // C: `char *ptr = result;` — the walking write cursor is carried as
    // `out_ix`, an offset into the scratch run, so `ptr == result + out_ix`.
    let mut out_ix: usize = 0;

    // Copy prefix and suffix converting separators in the process
    if prefix_length > 0 {
        out.subrun(0, prefix_length)
            .copy_from(prefix_run.subrun(0, prefix_length));
        out.write_at(prefix_length, uc.opts_view().path_separator());
        out_ix = prefix_length + 1;
    }
    let mut i: usize = 0;
    while i < src_length {
        let mut c: u8 = src_run.copy_at(src_ix + i);
        if c == b'/' || c == b'\\' {
            c = uc.opts_view().path_separator();
        }
        out.write_at(out_ix, c);
        out_ix += 1;
        i += 1;
    }

    // Intern the string and pop the temporary buffer
    // C: `ufbxi_to_size(ptr - result)` — `out_ix` is that same distance, the
    // count of bytes written into the scratch run above.
    ufbx_assert!(out_ix <= result_cap);
    let dst: String = push_string_run(uc.string_pool_view(), out.subrun(0, out_ix), raw)?;
    uc.tmp_stack_view().pop_discard::<u8>(result_cap);

    // `dst` is the interned string, which outlives the popped scratch run. The
    // discriminator visibly selects the matching union member for publication.
    if raw {
        strblob_set_blob(p_dst, Blob::from_string(dst));
    } else {
        strblob_set_string(p_dst, dst);
    }

    Ok(())
}

// Open file utility

// ufbx.c:16733-16748 `ufbxi_open_file`
// C: `const char *path, size_t path_len` is one `String`; like every `ufbx_string`
// it is readable through its NUL terminator, which the callback may rely on.
#[inline(never)]
pub(crate) fn open_file<N: Mode, M: Mode>(
    cb: &View<RawOpenFileCb, N>,
    stream: &crate::prelude::RawStreamView,
    path: String,
    original_filename: Option<&View<Blob, M>>,
    ator: Option<&AllocatorView>,
    type_: OpenFileType,
) -> bool {
    // C: `if (!cb || !cb->fn) return false;` — no caller passes a NULL `cb`.
    let cb: RawOpenFileCb = cb.copied();
    let Some(fn_) = cb.fn_ else {
        return false;
    };

    let mut info = OpenFileInfo {
        context: ator.map_or(0, |ator| ator.get() as OpenFileContext),
        type_,
        original_filename: match original_filename {
            Some(original_filename) => original_filename.copied(),
            None => Blob::from_string(path),
        },
    };

    // SAFETY: the callback and its `user` are the pair the caller of the public entry
    // point vouched for, `stream` is a live writable stream, and `path` is readable
    // for its length and terminator.
    unsafe { fn_(cb.user, stream.get(), path.data, path.length, &raw mut info) }
}

// ufbx.c:16755-16768 `ufbxi_update_vertex_first_index`
pub(crate) fn update_vertex_first_index(mesh: &View<Mesh>) {
    // C: `ufbxi_for_list(uint32_t, p_vx_ix, mesh->vertex_first_index)`
    let vertex_first_index = Run::from_list(mesh.vertex_first_index_view());
    let mut vx_ix: usize = 0;
    while vx_ix < vertex_first_index.len() {
        vertex_first_index.write_at(vx_ix, NO_INDEX);
        vx_ix += 1;
    }

    // The fill above initializes the complete run before this lookup phase
    // reads any destination slot through the list's initialized read surface.
    let num_vertices: u32 = mesh.num_vertices() as u32;
    let mut ix: usize = 0;
    while ix < mesh.num_indices() {
        let vx: u32 = mesh.vertex_indices_view().copy_at(ix);
        if vx < num_vertices && mesh.vertex_first_index_view().copy_at(vx as usize) == NO_INDEX {
            vertex_first_index.write_at(vx as usize, ix as u32);
        }
        ix += 1;
    }
}

// ufbx.c `ufbxi_patch_zero(dst, src)`, through a view's getter and setter.
macro_rules! patch_zero {
    ($view:expr, $get:ident, $set:ident, $src:expr) => {{
        ufbx_assert!($view.$get() == 0 || $view.$get() == $src);
        if $view.$get() == 0 {
            $view.$set($src);
        }
    }};
}

// ufbx.c:16770-16844 `ufbxi_finalize_mesh`
#[inline(never)]
pub(crate) fn finalize_mesh(
    buf: &BufView,
    error: &crate::native::error::ErrorView,
    mesh: &View<Mesh>,
) -> Result<(), Fail> {
    if mesh.vertices().count == 0 {
        // The bitwise copy mirrors C's struct assignment of two non-`Copy` list
        // structs, and both stay owned by the same mesh.
        mesh.set_vertices(mesh.vertex_position().values());
    }
    if mesh.vertex_indices().count == 0 {
        // As above, for the index list.
        mesh.set_vertex_indices(mesh.vertex_position().indices());
    }

    patch_zero!(mesh, num_vertices, set_num_vertices, mesh.vertices().count);
    patch_zero!(
        mesh,
        num_indices,
        set_num_indices,
        mesh.vertex_indices().count
    );
    patch_zero!(mesh, num_faces, set_num_faces, mesh.faces().count);

    if mesh.num_triangles() == 0 || mesh.max_face_triangles() == 0 {
        let mut num_triangles: usize = 0;
        let mut max_face_triangles: usize = 0;
        let mut num_bad_faces: [usize; 3] = [0; 3];
        // C: `ufbxi_nounroll ufbxi_for_list(ufbx_face, face, mesh->faces)`
        for face in Run::from_list(mesh.faces_view()).iter() {
            if face.num_indices() >= 3 {
                let tris: usize = face.num_indices() as usize - 2;
                num_triangles = num_triangles.wrapping_add(tris);
                max_face_triangles = max_sz(max_face_triangles, tris);
            } else {
                // The `< 3` branch bounds the index into `num_bad_faces`.
                num_bad_faces[face.num_indices() as usize] += 1;
            }
        }

        patch_zero!(mesh, num_triangles, set_num_triangles, num_triangles);
        patch_zero!(
            mesh,
            max_face_triangles,
            set_max_face_triangles,
            max_face_triangles
        );
        patch_zero!(mesh, num_empty_faces, set_num_empty_faces, num_bad_faces[0]);
        patch_zero!(mesh, num_point_faces, set_num_point_faces, num_bad_faces[1]);
        patch_zero!(mesh, num_line_faces, set_num_line_faces, num_bad_faces[2]);
    }

    if !mesh.skinned_position().exists() {
        mesh.set_skinned_is_local(true);
        mesh.set_skinned_position(mesh.vertex_position().copied());
        mesh.set_skinned_normal(mesh.vertex_normal().copied());
    }

    if mesh.vertex_first_index().count == 0 {
        // The push result is a fresh `num_vertices`-long run owned by `buf`.
        let vertex_first_index = buf.push_run::<u32>(mesh.num_vertices());
        ufbxi_check_err!(
            error,
            vertex_first_index.is_some(),
            "mesh->vertex_first_index.data"
        );
        mesh.vertex_first_index_view()
            .set_run(vertex_first_index.unwrap());
        update_vertex_first_index(mesh);
    }

    if mesh.uv_sets().count == 0 && mesh.vertex_uv().exists() {
        let uv_sets = buf.push_zero_run::<UvSet>(1);
        ufbxi_check_err!(error, uv_sets.is_some(), "uv_set");
        let uv_sets = uv_sets.unwrap();
        let uv_set = uv_sets.at(0);
        uv_set.set_name(EMPTY_STRING.0);
        uv_set.vertex_uv().write_value(mesh.vertex_uv().copied());
        uv_set
            .vertex_tangent()
            .write_value(mesh.vertex_tangent().copied());
        uv_set
            .vertex_bitangent()
            .write_value(mesh.vertex_bitangent().copied());
        mesh.uv_sets_view().set_run(uv_sets);
    }

    if mesh.color_sets().count == 0 && mesh.vertex_color().exists() {
        let color_sets = buf.push_zero_run::<ColorSet>(1);
        ufbxi_check_err!(error, color_sets.is_some(), "color_set");
        let color_sets = color_sets.unwrap();
        let color_set = color_sets.at(0);
        color_set.set_name(EMPTY_STRING.0);
        color_set
            .vertex_color()
            .write_value(mesh.vertex_color().copied());
        mesh.color_sets_view().set_run(color_sets);
    }

    patch_mesh_reals(mesh);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_prop() -> Prop {
        Prop {
            name: EMPTY_STRING.0,
            _internal_key: 0,
            type_: PropType::Unknown,
            flags: PropFlags::NONE,
            value_str: EMPTY_STRING.0,
            value_blob: EMPTY_BLOB.0,
            value_int: 0,
            value_vec4: Vec4::default(),
        }
    }

    #[test]
    fn synthetic_static_property_initializers() {
        static INT_NAME: &[u8] = b"Abcd integer\0ignored";
        let mut int_prop = empty_prop();
        init_synthetic_int_prop(&mut int_prop, INT_NAME, -37, PropType::Integer);
        assert_eq!(int_prop.name.data, INT_NAME.as_ptr());
        assert_eq!(int_prop.name.length, 12);
        assert_eq!(int_prop._internal_key, get_name_key(b"Abcd"));
        assert_eq!(int_prop.type_, PropType::Integer);
        assert_eq!(
            int_prop.flags.raw(),
            PropFlags::SYNTHETIC.raw() | PropFlags::VALUE_REAL.raw() | PropFlags::VALUE_INT.raw()
        );
        assert_eq!(int_prop.value_vec4.x, -37.0);
        assert_eq!(int_prop.value_int, -37);
        assert_eq!(int_prop.value_str.data, EMPTY_CHAR.as_ptr());

        static REAL_NAME: &[u8] = b"Efgh real\0tail";
        let mut real_prop = empty_prop();
        init_synthetic_real_prop(&mut real_prop, REAL_NAME, 3.75, PropType::Number);
        assert_eq!(real_prop.name.data, REAL_NAME.as_ptr());
        assert_eq!(real_prop.name.length, 9);
        assert_eq!(real_prop._internal_key, get_name_key(b"Efgh"));
        assert_eq!(real_prop.type_, PropType::Number);
        assert_eq!(
            real_prop.flags.raw(),
            PropFlags::SYNTHETIC.raw() | PropFlags::VALUE_REAL.raw()
        );
        assert_eq!(real_prop.value_vec4.x, 3.75);
        assert_eq!(real_prop.value_int, 3);
        assert_eq!(real_prop.value_str.data, EMPTY_CHAR.as_ptr());

        static VEC3_NAME: &[u8] = b"Ijkl vector\0suffix";
        let mut vec3_prop = empty_prop();
        vec3_prop.value_vec4.w = 91.0;
        init_synthetic_vec3_prop(
            PropView::from_mut(&mut vec3_prop),
            VEC3_NAME,
            &Vec3 {
                x: 2.25,
                y: -4.5,
                z: 8.75,
            },
            PropType::Vector,
        );
        assert_eq!(vec3_prop.name.data, VEC3_NAME.as_ptr());
        assert_eq!(vec3_prop.name.length, 11);
        assert_eq!(vec3_prop._internal_key, get_name_key(b"Ijkl"));
        assert_eq!(vec3_prop.type_, PropType::Vector);
        assert_eq!(
            vec3_prop.flags.raw(),
            PropFlags::SYNTHETIC.raw() | PropFlags::VALUE_VEC3.raw()
        );
        assert_eq!(vec3_prop.value_vec4.x, 2.25);
        assert_eq!(vec3_prop.value_vec4.y, -4.5);
        assert_eq!(vec3_prop.value_vec4.z, 8.75);
        assert_eq!(vec3_prop.value_vec4.w, 91.0);
        assert_eq!(vec3_prop.value_int, 2);
        assert_eq!(vec3_prop.value_str.data, EMPTY_CHAR.as_ptr());

        static NO_NUL: &[u8] = b"No NUL here";
        let mut no_nul_prop = empty_prop();
        let no_nul = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            init_synthetic_int_prop(&mut no_nul_prop, NO_NUL, 17, PropType::Distance)
        }));
        assert!(no_nul.is_err());
        assert_eq!(no_nul_prop.type_, PropType::Distance);
        assert_eq!(no_nul_prop.name.length, 0);
        assert_eq!(no_nul_prop.value_int, 0);

        static SHORT: &[u8] = b"abc\0";
        let mut short_prop = empty_prop();
        let short = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            init_synthetic_real_prop(&mut short_prop, SHORT, 6.5, PropType::Number)
        }));
        assert!(short.is_err());
        assert_eq!(short_prop.name.length, 3);
        assert_eq!(short_prop.value_vec4.x, 6.5);
        assert_eq!(short_prop.value_int, 6);
        assert_eq!(short_prop._internal_key, 0);
    }

    #[test]
    fn typed_strblob_publication_preserves_member_and_empty_policy() {
        static STRING_BYTES: &[u8] = b"string";
        static BLOB_BYTES: &[u8] = b"blob\0bytes";

        let mut storage = Strblob {
            str_: EMPTY_STRING.0,
        };
        let storage = View::<Strblob, Mut>::from_mut(&mut storage);

        let string = String::from_static(STRING_BYTES, STRING_BYTES.len());
        strblob_set_string(storage, string);
        assert_eq!(strblob_data(storage, false), STRING_BYTES.as_ptr());
        assert_eq!(strblob_length(storage, false), STRING_BYTES.len());

        strblob_set_string(storage, String::null());
        assert_eq!(strblob_data(storage, false), EMPTY_CHAR.as_ptr());
        assert_eq!(strblob_length(storage, false), 0);

        let blob_string = String::from_static(BLOB_BYTES, BLOB_BYTES.len());
        strblob_set_blob(storage, Blob::from_string(blob_string));
        assert_eq!(strblob_data(storage, true), BLOB_BYTES.as_ptr());
        assert_eq!(strblob_length(storage, true), BLOB_BYTES.len());

        strblob_set_blob(storage, Blob::empty());
        assert!(strblob_data(storage, true).is_null());
        assert_eq!(strblob_length(storage, true), 0);
    }

    #[test]
    fn filename_options_publish_sanitized_and_raw_metadata() {
        let path = format!(
            "{}/../../data/maya_cube_7500_binary.fbx",
            env!("CARGO_MANIFEST_DIR")
        );
        let data = std::fs::read(path).expect("read filename metadata fixture");

        let scene = crate::load_memory(
            &data,
            crate::LoadOpts {
                filename: crate::StringOpt::Ref("path\0/file.fbx"),
                ..Default::default()
            },
        )
        .expect("load with string filename option");
        assert_eq!(scene.metadata.filename.as_ref(), "path\u{fffd}/file.fbx");
        assert_eq!(scene.metadata.filename.length, 16);
        assert_eq!(&*scene.metadata.raw_filename, b"path\0/file.fbx");
        assert_eq!(scene.metadata.relative_root.as_ref(), "path\u{fffd}");
        assert_eq!(&*scene.metadata.raw_relative_root, b"path\0");
        assert!(!scene.nodes.is_empty());

        let scene = crate::load_memory(
            &data,
            crate::LoadOpts {
                raw_filename: crate::BlobOpt::Ref(b"path\0/file.fbx"),
                ..Default::default()
            },
        )
        .expect("load with raw filename option");
        assert_eq!(scene.metadata.filename.as_ref(), "path\u{fffd}/file.fbx");
        assert_eq!(scene.metadata.filename.length, 16);
        assert_eq!(&*scene.metadata.raw_filename, b"path\0/file.fbx");
        assert_eq!(scene.metadata.relative_root.as_ref(), "path\u{fffd}");
        assert_eq!(&*scene.metadata.raw_relative_root, b"path\0");
        assert!(!scene.nodes.is_empty());
    }
}
