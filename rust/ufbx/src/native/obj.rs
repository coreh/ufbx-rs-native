//! Port of the `// -- .obj file` banner section (ufbx.c:16846-18144).
//!
//! Coverage: ufbx.c:16846-17246 — the attribute stride table, the property
//! pop/dedup helper, the `ufbxi_obj_mesh` push/flush pair, the OBJ context
//! init/free, the line reader with its continuation handling, the tokenizer
//! and the vertex / index token parsers. The `#else` (feature-disabled) entry
//! points at ufbx.c:18127-18143 are ported here as well so the module's
//! contract is complete in both feature configurations.
//!
//! Coverage: ufbx.c:17247-17576 — the face/index line reader
//! (`ufbxi_obj_parse_indices` with its mesh flushing, `usemtl` material
//! binding and face-group dedup), the sliding-window multi-index form, the
//! hex digit parser, `usemtl` material creation, the `ufbxi_obj_cmdN` command
//! packers and the vertex/index finalizers (`ufbxi_obj_pop_vertices`,
//! `ufbxi_obj_setup_attrib`, `ufbxi_obj_pad_colors`).
//!
//! Coverage: ufbx.c:17405-17444 (`ufbxi_obj_parse_comment`, unblocked by the
//! `ufbxi_match` family landing in `native/parse.rs`) and ufbx.c:17577-18125 —
//! the mesh finalizer (`ufbxi_obj_pop_meshes`), the `.obj` directive loop
//! (`ufbxi_obj_parse_file`), the `.mtl` parser (`ufbxi_obj_flush_material`,
//! `ufbxi_obj_parse_prop`, `ufbxi_obj_parse_mtl_map`, `ufbxi_obj_parse_mtl`),
//! the `.mtl` locator/loader (`ufbxi_obj_load_mtl`) and the two entry points
//! (`ufbxi_obj_load`, `ufbxi_mtl_load`).
//!
//! The whole section is gated on `UFBXI_FEATURE_FORMAT_OBJ`
//! (`#[cfg(feature = "obj")]`).
// A full `c-abi` + `dev` build requires every ported item to be reachable;
// reduced feature sets legitimately leave gated helpers unused.
#![cfg_attr(not(all(feature = "c-abi", feature = "dev")), allow(dead_code))]
#[cfg(feature = "obj")]
use crate::generated::{
    Face, FaceGroup, Material, Mesh, MeshPart, Node as UfbxNode, OpenFileType, Prop, PropFlags,
    RawStream, ShaderType, Texture, Vec4, VertexAttrib, VoidList, WarningType,
};
#[cfg(feature = "obj")]
use crate::native::allocator::free;
#[cfg(feature = "obj")]
use crate::native::api::EMPTY_STRING;
#[cfg(feature = "obj")]
use crate::native::buf::{buf_free, BufView};
use crate::native::error::Fail;
#[cfg(feature = "obj")]
use crate::native::error::{
    c_strcmp, memcmp, set_err_info, ufbxi_check, ufbxi_fail_msg, EMPTY_CHAR,
};
#[cfg(not(feature = "obj"))]
use crate::native::error::{ufbxi_fail_msg, ufbxi_fmt_err_info};
#[cfg(feature = "obj")]
use crate::native::float_parse::parse_double;
#[cfg(feature = "obj")]
use crate::native::hash::{hash_ptr, map_cmp_const_char_ptr, map_free, map_init};
#[cfg(feature = "obj")]
use crate::native::io::refill;
#[cfg(feature = "obj")]
use crate::native::parse::{
    get_name_key, r#match, report_progress, Context, ElementInfo, FbxIdEntry, ObjAttrib,
    ObjGroupEntry, ObjIndexRange, ObjMesh, OBJ_NUM_ATTRIBS, OBJ_NUM_ATTRIBS_EXT,
};
#[cfg(feature = "obj")]
use crate::prelude::Ref;
// The `#else`-branch stubs still take `&Context`.
#[cfg(not(feature = "obj"))]
use crate::native::parse::Context;
#[cfg(feature = "obj")]
use crate::native::parse_ascii::is_space;
#[cfg(feature = "obj")]
use crate::native::platform::{
    f64_to_i64, max64, max_sz, min64, min_sz, to_size, ufbx_assert, ufbxi_analysis_assert,
    ufbxi_dev_assert, NO_INDEX,
};
#[cfg(feature = "obj")]
use crate::native::read::{
    connect_oo, connect_op, deduplicate_properties, finalize_mesh, find_fbx_id, fix_index,
    init_file_paths, open_file, push_element, push_synthetic_element, resolve_relative_filename,
    setup_root_node, sort_properties, synthetic_id_from_string, update_face_groups, Strblob,
    SENTINEL_INDEX_CONSECUTIVE, SENTINEL_INDEX_ZERO,
};
#[cfg(feature = "obj")]
use crate::native::scene_process::MaterialView;
#[cfg(feature = "obj")]
use crate::native::string_pool::{push_string_place_blob, push_string_place_str, str_c, str_equal};
#[cfg(feature = "obj")]
use crate::native::view::{Const, Mut, Run, View};
#[cfg(feature = "obj")]
use crate::native::warnings::ufbxi_warnf;
#[cfg(feature = "obj")]
use crate::prelude::as_f64;
#[cfg(feature = "obj")]
use crate::prelude::{Blob, BlobView, List, ListView, Real, ScalarView, String, StringView};
#[cfg(feature = "obj")]
use core::ffi::c_void;

// -- .obj file

// ufbx.c:16850-16852 `ufbxi_obj_attrib_stride`
#[cfg(feature = "obj")]
static OBJ_ATTRIB_STRIDE: [u8; 4] = [3, 2, 3, 4];

// ufbx.c:16854 `ufbx_static_assert(obj_attrib_strides, ufbxi_arraycount(ufbxi_obj_attrib_stride) == UFBXI_OBJ_NUM_ATTRIBS_EXT);`
#[cfg(feature = "obj")]
const _: () = assert!(OBJ_ATTRIB_STRIDE.len() == OBJ_NUM_ATTRIBS_EXT);

// Reinterpret-in-place view over an arena-allocated `ObjMesh` (the obj parser's
// own per-mesh scratch struct, living in `uc.obj().tmp_meshes` / popped into
// `uc.tmp`). Threaded through the mesh-navigation cluster (`obj_parse_index`,
// `obj_setup_attrib`) and minted at the roots (`uc.obj().mesh()` in
// `obj_parse_indices`; the popped `meshes` run in `obj_pop_meshes`) so the
// leaf ops read/write mesh fields through anchored accessors instead of raw
// `(*mesh).field` navigation. `ObjMesh` is `Copy`-field-only scratch with
// interior mutability via the view's `UnsafeCell`, so a shared `&ObjMeshView`
// may coexist with `&Context`/`&ObjContext` (distinct arenas), never forming
// a `&ObjMesh`.
#[cfg(feature = "obj")]
pub(crate) type ObjMeshView = View<ObjMesh>;

#[cfg(feature = "obj")]
const _: () = {
    crate::native::view::view_fields! {
        ObjMesh {
            num_faces set_num_faces: usize,
            num_indices set_num_indices: usize,
            vertex_range set_vertex_range (vertex_range_view): [ObjIndexRange; OBJ_NUM_ATTRIBS],
            fbx_node set_fbx_node: Option<Ref<UfbxNode>>,
            fbx_mesh set_fbx_mesh: Option<Ref<Mesh>>,
            fbx_node_id set_fbx_node_id: u64,
            fbx_mesh_id set_fbx_mesh_id: u64,
            usemtl_base set_usemtl_base: u32,
            num_groups set_num_groups: u32,
        }
    }
    crate::native::view::view_fields! {
        ObjIndexRange {
            min_ix set_min_ix: u64,
            max_ix set_max_ix: u64,
        }
    }
};

#[cfg(feature = "obj")]
impl ObjMeshView {
    // C: `mesh->fbx_mesh`, set together with the mesh by `obj_push_mesh`.
    #[inline(always)]
    pub(crate) fn fbx_mesh_view(&self) -> &View<Mesh> {
        self.fbx_mesh().unwrap().view()
    }
    // C: `mesh->vertex_range[attrib]`
    #[inline(always)]
    pub(crate) fn vertex_range_at(&self, attrib: usize) -> &View<ObjIndexRange> {
        self.vertex_range_view().elems().at(attrib)
    }
}

// ufbx.c:16856-16884 `ufbxi_obj_pop_props`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_pop_props(uc: &Context, dst: &ListView<Prop>, count: usize) -> Result<(), Fail> {
    // C: `ufbx_prop_list props; // ufbxi_uninit`
    let mut props: List<Prop> = crate::native::zeroed::zeroed(); // ufbxi_uninit
    props.count = count;
    props.data = uc
        .result_view()
        .push_pop::<Prop>(uc.obj().tmp_props_view(), count);
    ufbxi_check!(uc, !props.data.is_null(), "props.data");

    let props_view = ListView::<Prop>::from_mut(&mut props);
    let prop_run = Run::from_list(props_view);
    // C: `ufbxi_for_list(ufbx_prop, prop, props)`
    for prop in prop_run.iter() {
        prop.set_internal_key(get_name_key(prop.name_view().bytes()));

        let mut value_str: String = prop.value_str();
        if value_str.length == 0 {
            value_str.data = EMPTY_CHAR.as_ptr();
            prop.set_value_str(value_str);
        }

        if prop.value_int() == 0 {
            // C: `prop->value_real` — the first `ufbx_real` of the value
            // union (`value_vec4.x` in the generated struct).
            prop.set_value_int(f64_to_i64(as_f64!(prop.value_vec4().x)));
        }

        let mut value_blob: Blob = prop.value_blob();
        if value_blob.size == 0 && value_str.length > 0 {
            value_blob.data = value_str.data;
            value_blob.size = value_str.length;
            prop.set_value_blob(value_blob);
        }
    }

    if prop_run.len() > 1 {
        // `props` is the local descriptor of the run just sorted, which the
        // dedup compacts in place.
        sort_properties(uc, prop_run)?;
        deduplicate_properties(props_view);
    }

    // C: `*dst = props;`
    dst.set(props);
    Ok(())
}

// ufbx.c:16886-16922 `ufbxi_obj_push_mesh`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_push_mesh(uc: &Context) -> Result<(), Fail> {
    let mesh = uc.obj().tmp_meshes_view().push_zero_one::<ObjMesh>();
    ufbxi_check!(uc, mesh.is_some(), "mesh");
    let mesh: &ObjMeshView = mesh.unwrap();
    uc.obj().set_mesh(mesh.get());

    for i in 0..OBJ_NUM_ATTRIBS {
        // `i < OBJ_NUM_ATTRIBS` bounds the fixed `vertex_range` array.
        mesh.vertex_range_at(i).set_min_ix(u64::MAX);
    }

    // C: `const char *name = "";`
    let mut name: String = EMPTY_STRING.0;
    if uc.opts_view().obj_split_groups() && uc.obj().group_view().length() > 0 {
        name = uc.obj().group_view().copied();
    } else if !uc.opts_view().obj_merge_objects() && uc.obj().object_view().length() > 0 {
        name = uc.obj().object_view().copied();
    } else if !uc.opts_view().obj_merge_groups() && uc.obj().group_view().length() > 0 {
        name = uc.obj().group_view().copied();
    }

    let (mut fbx_node_id, mut fbx_mesh_id): (u64, u64) = (0, 0);
    // SAFETY: `name` is a NUL-terminated literal or an interned pool string, and the
    // pushed elements live in the element arena the refs are later rebased from.
    unsafe {
        mesh.set_fbx_node(
            push_synthetic_element::<UfbxNode>(
                uc,
                ScalarView::from_mut(&mut fbx_node_id),
                None,
                name,
            )
            .map(|elem| elem.to_ref()),
        );
        mesh.set_fbx_mesh(
            push_synthetic_element::<Mesh>(uc, ScalarView::from_mut(&mut fbx_mesh_id), None, name)
                .map(|elem| elem.to_ref()),
        );
    }
    mesh.set_fbx_node_id(fbx_node_id);
    mesh.set_fbx_mesh_id(fbx_mesh_id);
    ufbxi_check!(
        uc,
        mesh.fbx_node().is_some() && mesh.fbx_mesh().is_some(),
        "mesh->fbx_node && mesh->fbx_mesh"
    );

    let fbx_mesh: &View<Mesh> = mesh.fbx_mesh_view();
    fbx_mesh.vertex_position().set_unique_per_vertex(true);

    ufbxi_check!(
        uc,
        // Copies the fresh node element's own `element_id` field onto uc's
        // `tmp_node_ids` arena.
        !uc.tmp_node_ids_view()
            .push_copy_ref(&mesh.fbx_node().unwrap().view::<Mut>().element().element_id())
            .is_null(),
        "((uint32_t*)ufbxi_push_size_copy((&uc->tmp_node_ids), sizeof(uint32_t), (1), (&mesh->fbx_node->element_id)))"
    );

    uc.obj().set_face_material(NO_INDEX);
    uc.obj().set_face_group(0);
    uc.obj().set_face_group_dirty(true);
    uc.obj().set_material_dirty(true);

    // Connects the fresh mesh's own synthetic ids (read through the anchored
    // view) in uc's connection arena.
    connect_oo(uc, mesh.fbx_mesh_id(), mesh.fbx_node_id())?;
    connect_oo(uc, mesh.fbx_node_id(), 0)?;

    Ok(())
}

// ufbx.c:16924-16939 `ufbxi_obj_flush_mesh`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_flush_mesh(uc: &Context) -> Result<(), Fail> {
    let Some(mesh) = uc.obj().mesh_view() else {
        return Ok(());
    };
    let fbx_mesh: &View<Mesh> = mesh.fbx_mesh_view();

    let num_props: usize = uc.obj().tmp_props_view().num_items();
    obj_pop_props(uc, fbx_mesh.element().props().props_view(), num_props)?;

    let num_groups: usize = uc.obj().tmp_face_group_infos_view().num_items();
    // Pops the obj parser's own `tmp_face_group_infos` arena into uc's result
    // arena.
    ufbxi_check!(
        uc,
        fbx_mesh.face_groups_view().push_pop(
            uc.result_view(),
            uc.obj().tmp_face_group_infos_view(),
            num_groups
        ),
        "groups"
    );

    Ok(())
}

// ufbx.c:16941-16979 `ufbxi_obj_init`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_init(uc: &Context) -> Result<(), Fail> {
    uc.set_from_ascii(true);
    uc.obj().set_initialized(true);

    // C: `ufbxi_nounroll for (size_t i = 0; i < UFBXI_OBJ_NUM_ATTRIBS_EXT; i++)`
    // SAFETY: these empty OBJ scratch buffers are context fields published to
    // the context's initialized temp allocator. The context keeps that
    // allocator live and unmoved until every buffer is freed in `obj_free()`.
    unsafe {
        for i in 0..OBJ_NUM_ATTRIBS_EXT {
            uc.obj().tmp_vertices_at(i).set_ator(uc.ator_tmp_mut_ptr());
            uc.obj().tmp_indices_at(i).set_ator(uc.ator_tmp_mut_ptr());
        }
        for buf in [
            uc.obj().tmp_color_valid_view(),
            uc.obj().tmp_faces_view(),
            uc.obj().tmp_face_material_view(),
            uc.obj().tmp_face_smoothing_view(),
            uc.obj().tmp_face_group_view(),
            uc.obj().tmp_face_group_infos_view(),
            uc.obj().tmp_meshes_view(),
            uc.obj().tmp_props_view(),
        ] {
            buf.set_ator(uc.ator_tmp_mut_ptr());
        }
    }

    // C: `uc->data_size += uc->yield_size;`, leaving a stale `yield_size` nothing reads:
    // .obj parsing uses only `data`, `data_size` and `refill`.
    uc.split_yield(0);

    uc.obj().object_view().set(EMPTY_STRING.0);
    uc.obj().group_view().set(EMPTY_STRING.0);

    // SAFETY: the group map is still fresh and empty. `uc`'s initialized temp
    // allocator remains live, unmoved, and write-capable until `obj_free()`
    // releases this map through it; `map_cmp_const_char_ptr` reads no user
    // data, so the null `cmp_user` meets its contract.
    unsafe {
        map_init(
            uc.obj().group_map_view(),
            uc.ator_tmp_view(),
            map_cmp_const_char_ptr,
            core::ptr::null_mut(),
        );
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
            // Copies `root`'s own `element_id` field onto uc's `tmp_node_ids`
            // arena.
            !uc.tmp_node_ids_view()
                .push_copy_ref(&root.element().element_id())
                .is_null(),
            "((uint32_t*)ufbxi_push_size_copy((&uc->tmp_node_ids), sizeof(uint32_t), (1), (&root->element.element_id)))"
        );
    }

    Ok(())
}

// ufbx.c:16981-17002 `ufbxi_obj_free`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_free(uc: &Context) {
    if !uc.obj().initialized() {
        return;
    }

    // Releases the obj parser's own buffers and its group map, reached only
    // once the context is initialized (guard above).
    // C: `ufbxi_nounroll for (size_t i = 0; i < UFBXI_OBJ_NUM_ATTRIBS_EXT; i++)`
    for i in 0..OBJ_NUM_ATTRIBS_EXT {
        buf_free(uc.obj().tmp_vertices_at(i));
        buf_free(uc.obj().tmp_indices_at(i));
    }
    buf_free(uc.obj().tmp_color_valid_view());
    buf_free(uc.obj().tmp_faces_view());
    buf_free(uc.obj().tmp_face_material_view());
    buf_free(uc.obj().tmp_face_smoothing_view());
    buf_free(uc.obj().tmp_face_group_view());
    buf_free(uc.obj().tmp_face_group_infos_view());
    buf_free(uc.obj().tmp_meshes_view());
    buf_free(uc.obj().tmp_props_view());

    map_free(uc.obj().group_map_view());

    // SAFETY: each array is freed with the capacity it was grown to, through
    // the same temp allocator that allocated it.
    unsafe {
        free::<String>(
            Some(uc.ator_tmp_view()),
            uc.obj().tokens(),
            uc.obj().tokens_cap(),
        );
        free::<Ref<Material>>(
            Some(uc.ator_tmp_view()),
            uc.obj().tmp_materials(),
            uc.obj().tmp_materials_cap(),
        );
    }
}

// ufbx.c:17004-17060 `ufbxi_obj_read_line`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_read_line(uc: &Context) -> Result<(), Fail> {
    ufbxi_dev_assert!(!uc.obj().eof());

    let mut offset: usize = 0;

    loop {
        let data: &[u8] = uc.data_bytes();
        let begin: usize = offset;
        // C: `const char *end = begin ? (const char*)memchr(begin, '\n', uc->data_size - offset) : NULL;`
        let end: Option<usize> = data[begin..]
            .iter()
            .position(|&c| c == b'\n')
            .map(|ix| begin + ix);
        let Some(end) = end else {
            if uc.eof() {
                offset = uc.data_size();
                uc.obj().set_eof(true);
                break;
            } else {
                let new_cap: usize = max_sz(1, uc.data_size().wrapping_mul(2));
                ufbxi_check!(
                    uc,
                    !refill(uc, new_cap, false).is_null(),
                    "ufbxi_refill(uc, new_cap, false)"
                );
                continue;
            }
        };

        offset += end - begin + 1;

        // Handle line continuations
        let mut esc: usize = end;
        if esc > begin && data[esc - 1] == b'\r' {
            esc -= 1;
        }
        if esc > begin && data[esc - 1] == b'\\' {
            continue;
        }

        break;
    }

    let line_len: usize = offset;
    uc.obj().line_view().set(uc.take_data(line_len));

    uc.obj()
        .set_read_progress(uc.obj().read_progress() + line_len);
    if uc.obj().read_progress() >= uc.progress_interval() {
        report_progress(uc)?;
        uc.obj()
            .set_read_progress(uc.obj().read_progress() % uc.progress_interval());
    }

    if uc.obj().eof() {
        let new_data = uc.tmp_view().push_run::<u8>(line_len + 1);
        ufbxi_check!(uc, new_data.is_some(), "new_data");
        let new_data = new_data.unwrap();
        new_data
            .subrun(0, line_len)
            .copy_from_slice(uc.obj().line_view().bytes());
        new_data.write_at(line_len, b'\n');
        uc.obj()
            .line_view()
            .set(String::from_run(new_data, line_len + 1));
    }

    Ok(())
}

// ufbx.c:17062-17076 `ufbxi_obj_span_token`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_span_token(uc: &Context, start_token: usize, end_token: usize) -> String {
    ufbx_assert!(start_token < uc.obj().num_tokens());
    let end_token = min_sz(end_token, uc.obj().num_tokens() - 1);

    ufbx_assert!(start_token <= end_token);
    let (start, end): (String, String) = (uc.obj().token(start_token), uc.obj().token(end_token));
    let num_between: usize = to_size(end.data as isize - start.data as isize);

    let mut result = start;
    result.length = num_between + end.length;
    result
}

// ufbx.c:17078-17144 `ufbxi_obj_tokenize`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_tokenize(uc: &Context) -> Result<(), Fail> {
    // `line` always ends in '\n', which bounds every scan below.
    let line: &StringView = uc.obj().line_view();
    let bytes: &[u8] = line.bytes();
    let mut ptr: usize = 0;
    let end: usize = bytes.len();
    uc.obj().set_num_tokens(0);

    loop {
        let mut c: u8;

        // Skip whitespace
        loop {
            c = bytes[ptr];
            if c == b' ' || c == b'\t' || c == b'\r' {
                ptr += 1;
                continue;
            }

            // Treat line continuations as whitespace
            if c == b'\\' {
                let mut p: usize = ptr + 1;
                if bytes[p] == b'\r' {
                    p += 1;
                }
                if bytes[p] == b'\n' && p < end - 1 {
                    ptr = p + 1;
                    continue;
                }
            }

            break;
        }

        c = bytes[ptr];
        if c == b'\n' {
            break;
        }
        if c == b'#' && uc.obj().num_tokens() > 0 {
            break;
        }

        let index: usize = uc.obj().num_tokens();
        uc.obj().set_num_tokens(uc.obj().num_tokens() + 1);
        ufbxi_check!(
            uc,
            uc.grow_obj_tokens(index + 1),
            "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->obj.tokens)), (&uc->obj.tokens), (&uc->obj.tokens_cap), (index + 1))"
        );

        let tok: &StringView = uc.obj().tokens_run().at(index);
        // C: `tok->data = ptr;` — the descriptor's two halves are published
        // together once its length is known, on each of the paths below.
        let tok_data: usize = ptr;

        // Treat comment start as a single token
        if c == b'#' {
            ptr += 1;
            tok.set(line.substr(tok_data, 1));
            continue;
        }

        loop {
            // C: `c = *++ptr;`
            ptr += 1;
            c = bytes[ptr];

            if is_space(c) {
                break;
            }

            if c == b'\\' {
                let mut p: usize = ptr + 1;
                if bytes[p] == b'\r' {
                    p += 1;
                }
                if bytes[p] == b'\n' && p < end - 1 {
                    break;
                }
            }
        }

        tok.set(line.substr(tok_data, ptr - tok_data));
    }

    Ok(())
}

// ufbx.c:17146-17151 `ufbxi_obj_tokenize_line`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_tokenize_line(uc: &Context) -> Result<(), Fail> {
    obj_read_line(uc)?;
    obj_tokenize(uc)?;
    Ok(())
}

// ufbx.c:17153-17187 `ufbxi_obj_parse_vertex`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_parse_vertex(uc: &Context, attrib: ObjAttrib, offset: usize) -> Result<(), Fail> {
    if uc.opts_view().ignore_geometry() {
        return Ok(());
    }

    let dst: &BufView = uc.obj().tmp_vertices_at(attrib as usize);
    let num_values: usize = OBJ_ATTRIB_STRIDE[attrib as usize] as usize;
    uc.obj()
        .vertex_count_at(attrib as usize)
        .set(uc.obj().vertex_count_at(attrib as usize).get() + 1);

    let mut read_values: usize = num_values;
    if attrib == ObjAttrib::Color {
        if offset + read_values > uc.obj().num_tokens() {
            read_values = 3;
        }
    }
    ufbxi_check!(
        uc,
        offset + read_values <= uc.obj().num_tokens(),
        "offset + read_values <= uc->obj.num_tokens"
    );

    let parse_flags: u32 = uc.double_parse_flags();
    let vals = dst.push_fast_run::<Real>(num_values);
    ufbxi_check!(uc, vals.is_some(), "vals");
    let vals = vals.unwrap();
    let tokens: Run<'_, String> = uc.obj().tokens_run();
    for i in 0..read_values {
        // `offset + read_values <= num_tokens` (checked above), so token
        // `offset + i` is in the token run and its span is that token's own
        // bytes; `i < read_values <= num_values` indexes the fresh push.
        let input: &[u8] = tokens.at(offset + i).bytes();
        // C: `char *end; // ufbxi_uninit`
        let mut end: *const u8 = core::ptr::null(); // ufbxi_uninit
        let val: f64 = parse_double(input, &mut end, parse_flags);
        ufbxi_check!(
            uc,
            end == input.as_ptr().wrapping_add(input.len()),
            "end == str.data + str.length"
        );
        vals.write_at(i, val as Real);
    }

    if read_values < num_values {
        ufbx_assert!(read_values + 1 == num_values);
        ufbx_assert!(attrib == ObjAttrib::Color);
        // C: `vals[read_values] = 1.0f;` — `read_values + 1 == num_values`
        // here (asserted above), so the slot is the last of the fresh push.
        vals.write_at(read_values, 1.0f32 as Real);
    }

    Ok(())
}

// ufbx.c:17189-17245 `ufbxi_obj_parse_index`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_parse_index<'a>(
    uc: &Context,
    mesh: &ObjMeshView,
    s: &'a [u8],
    attrib: u32,
) -> Result<&'a [u8], Fail> {
    let mut pos: usize = 0;

    let mut negative: bool = false;
    if s.first() == Some(&b'-') {
        negative = true;
        pos += 1;
    }

    // As .obj indices are never zero we can detect missing indices
    // by simply not writing to it.
    let mut index: u64 = 0;
    while pos != s.len() {
        let c: u8 = s[pos];
        if c >= b'0' && c <= b'9' {
            ufbxi_check!(
                uc,
                index < u64::MAX / 10 - 10,
                "index < UINT64_MAX / 10 - 10"
            );
            index = index * 10 + (c as i32 - b'0' as i32) as u64;
        } else if c == b'/' {
            pos += 1;
            break;
        }
        pos += 1;
    }

    if negative {
        let count: usize = uc.obj().vertex_count_at(attrib as usize).get();
        index = if index <= count as u64 {
            count as u64 - index
        } else {
            u64::MAX
        };
    } else {
        // Corrects to zero based indices and wraps 0 to UINT64_MAX (missing)
        index = index.wrapping_sub(1);
    }

    let fast_indices = uc.obj().fast_indices_at(attrib as usize);
    if fast_indices.count() == 0 {
        let num_push: usize = 128;
        let dst = uc
            .obj()
            .tmp_indices_at(attrib as usize)
            .push_run::<u64>(num_push);
        ufbxi_check!(uc, dst.is_some(), "dst");
        fast_indices.set_run(dst.unwrap());
    }

    // C: `*fast_indices->indices++ = index; fast_indices->num_left--;`
    fast_indices.at(0).write_value(index);
    fast_indices.set_sub_list(fast_indices, 1, fast_indices.count() - 1);

    if index != u64::MAX {
        let a: usize = attrib as usize;
        mesh.vertex_range_at(a)
            .set_min_ix(min64(mesh.vertex_range_at(a).min_ix(), index));
        mesh.vertex_range_at(a)
            .set_max_ix(max64(mesh.vertex_range_at(a).max_ix(), index));
    }

    Ok(&s[pos..])
}

// ufbx.c:17247-17375 `ufbxi_obj_parse_indices`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_parse_indices(
    uc: &Context,
    token_begin: usize,
    num_tokens: usize,
) -> Result<(), Fail> {
    // C's callers cut the window out of the tokenized line; the port checks
    // it here so every token read below is inside the stored token run.
    let line_tokens: usize = uc.obj().num_tokens();
    assert!(token_begin <= line_tokens && num_tokens <= line_tokens - token_begin);
    let mut flush_mesh: bool = false;
    if uc.obj().object_dirty() {
        if !uc.opts_view().obj_merge_objects() {
            flush_mesh = true;
        }
        uc.obj().set_object_dirty(false);
    }

    if uc.obj().group_dirty() {
        if ((uc.obj().object_view().length() == 0 || uc.opts_view().obj_merge_objects())
            && !uc.opts_view().obj_merge_groups())
            || uc.opts_view().obj_split_groups()
        {
            flush_mesh = true;
        }
        uc.obj().set_group_dirty(false);
        uc.obj().set_face_group_dirty(true);
    }

    if uc.obj().mesh().is_null() || flush_mesh {
        obj_flush_mesh(uc)?;
        obj_push_mesh(uc)?;
    }
    // Anchor the current-mesh view at the ObjContext root; thread it into the
    // per-index leaf (`obj_parse_index`) below.
    let mesh: &ObjMeshView = uc.obj().mesh_view().unwrap();

    if uc.obj().material_dirty() {
        if uc.obj().usemtl_fbx_id() != 0 {
            let entry = find_fbx_id(uc, uc.obj().usemtl_fbx_id());
            ufbx_assert!(entry.is_some());
            let entry = entry.unwrap();
            if mesh.usemtl_base() == 0 || entry.get().user_id < mesh.usemtl_base() {
                connect_oo(uc, uc.obj().usemtl_fbx_id(), mesh.fbx_node_id())?;

                // C: `uint32_t index = ++uc->obj.usemtl_index;`
                uc.obj()
                    .set_usemtl_index(uc.obj().usemtl_index().wrapping_add(1));
                let index: u32 = uc.obj().usemtl_index();
                ufbxi_check!(uc, index < u32::MAX, "index < UINT32_MAX");
                entry.set(FbxIdEntry {
                    user_id: index,
                    ..entry.get()
                });

                if mesh.usemtl_base() == 0 {
                    mesh.set_usemtl_base(index);
                }
                uc.obj()
                    .set_face_material(index.wrapping_sub(mesh.usemtl_base()));
            }
            // C-parity: the assignment above is immediately overwritten
            // here; both are in the C source and both are kept.
            uc.obj()
                .set_face_material(entry.get().user_id.wrapping_sub(mesh.usemtl_base()));
        } else {
            uc.obj().set_face_material(NO_INDEX);
        }
    }

    // EARLY RETURN: Rest of the function should only be related to geometry!
    if uc.opts_view().ignore_geometry() {
        return Ok(());
    }

    if num_tokens == 0 && !uc.opts_view().allow_empty_faces() {
        ufbxi_check!(
            uc,
            ufbxi_warnf!(
                uc,
                WarningType::EmptyFaceRemoved,
                "Empty face has been removed"
            )
            .is_ok(),
            "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_EMPTY_FACE_REMOVED, ~0u, \"Empty face has been removed\")"
        );
        return Ok(());
    }

    if uc.obj().face_group_dirty() {
        let mut name: String = EMPTY_STRING.0;
        if uc.obj().group_view().length() > 0
            && (uc.obj().object_view().length() > 0 || uc.opts_view().obj_merge_groups())
            && !uc.opts_view().obj_split_groups()
        {
            name = uc.obj().group();
        }

        let hash: u32 = hash_ptr!(name.data);
        let mut entry = uc.obj().group_map().find(hash, &name.data);
        if entry.is_none() {
            let new_entry = uc.obj().group_map().insert(hash, &name.data);
            ufbxi_check!(uc, new_entry.is_some(), "entry");
            entry = Some(new_entry.unwrap().set(ObjGroupEntry {
                name: name.data,
                mesh_id: 0,
                local_id: 0,
            }));
        }
        let entry = entry.unwrap();

        let fbx_mesh: &View<Mesh> = mesh.fbx_mesh_view();
        let mesh_id: u32 = fbx_mesh.element().element_id();

        if entry.get().mesh_id != mesh_id {
            // C: `uint32_t id = mesh->num_groups++;`
            let id: u32 = mesh.num_groups();
            mesh.set_num_groups(mesh.num_groups().wrapping_add(1));
            entry.set(ObjGroupEntry {
                mesh_id,
                local_id: id,
                ..entry.get()
            });

            let group = uc
                .obj()
                .tmp_face_group_infos_view()
                .push_zero_one::<FaceGroup>();
            ufbxi_check!(uc, group.is_some(), "group");
            let group: &View<FaceGroup> = group.unwrap();
            group.set_id(0);
            group.set_name(name);
        }

        uc.obj().set_face_group(entry.get().local_id);

        if !uc.obj().has_face_group() {
            uc.obj().set_has_face_group(true);
            ufbxi_check!(
                uc,
                // Zero-fills one face-group slot per already-recorded face on
                // the obj parser's own `tmp_face_group` arena.
                !uc.obj()
                    .tmp_face_group_view()
                    .push_zero::<u32>(uc.obj().tmp_faces_view().num_items())
                    .is_null(),
                "((uint32_t*)ufbxi_push_size_zero((&uc->obj.tmp_face_group), sizeof(uint32_t), (uc->obj.tmp_faces.num_items)))"
            );
        }

        uc.obj().set_face_group_dirty(false);
    }

    let num_indices: usize = num_tokens;
    ufbxi_check!(
        uc,
        (u32::MAX as usize).wrapping_sub(mesh.num_indices()) >= num_indices,
        "UINT32_MAX - mesh->num_indices >= num_indices"
    );

    let face = uc.obj().tmp_faces_view().push_fast_run::<Face>(1);
    ufbxi_check!(uc, face.is_some(), "face");

    let face: &View<Face> = face.unwrap().at(0);
    face.set_index_begin(mesh.num_indices() as u32);
    face.set_num_indices(num_indices as u32);

    mesh.set_num_faces(mesh.num_faces() + 1);
    mesh.set_num_indices(mesh.num_indices() + num_indices);

    let p_face_mat = uc.obj().tmp_face_material_view().push_fast_run::<u32>(1);
    ufbxi_check!(uc, p_face_mat.is_some(), "p_face_mat");
    p_face_mat.unwrap().write_at(0, uc.obj().face_material());

    if uc.obj().has_face_smoothing() {
        let p_face_smooth = uc.obj().tmp_face_smoothing_view().push_fast_run::<bool>(1);
        ufbxi_check!(uc, p_face_smooth.is_some(), "p_face_smooth");
        p_face_smooth
            .unwrap()
            .write_at(0, uc.obj().face_smoothing());
    }

    if uc.obj().has_face_group() {
        let p_face_group = uc.obj().tmp_face_group_view().push_fast_run::<u32>(1);
        ufbxi_check!(uc, p_face_group.is_some(), "p_face_group");
        p_face_group.unwrap().write_at(0, uc.obj().face_group());
    }

    for ix in 0..num_indices {
        let mut tok = uc.obj().tokens_run().at(token_begin + ix).bytes();
        for attrib in 0..OBJ_NUM_ATTRIBS as u32 {
            tok = obj_parse_index(uc, mesh, tok, attrib)?;
        }
    }

    Ok(())
}

// ufbx.c:17377-17383 `ufbxi_obj_parse_multi_indices`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_parse_multi_indices(uc: &Context, window: usize) -> Result<(), Fail> {
    // C: `for (size_t begin = 1; begin + window <= uc->obj.num_tokens; begin++)`
    let mut begin: usize = 1;
    while begin + window <= uc.obj().num_tokens() {
        // `begin + window <= num_tokens` (loop condition) keeps the window in
        // range of the tokenizer's stored token run.
        obj_parse_indices(uc, begin, window)?;
        begin += 1;
    }
    Ok(())
}

// ufbx.c:17385-17403 `ufbxi_parse_hex`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn parse_hex(digits: &[u8]) -> u32 {
    let mut value: u32 = 0;

    for &c in digits {
        // C: `char c = digits[i];` — `char` is signed on the oracle targets
        // (PORTING.md char-value rule). Every range tested below is entirely
        // below 0x80, so bytes >= 0x80 fall through to `v = 0` either way.
        let c: i8 = c as i8;
        let mut v: u32 = 0;
        if c >= b'0' as i8 && c <= b'9' as i8 {
            v = (c as i32 - b'0' as i32) as u32;
        } else if c >= b'A' as i8 && c <= b'F' as i8 {
            v = (c as i32 - b'A' as i32) as u32 + 10;
        } else if c >= b'a' as i8 && c <= b'f' as i8 {
            v = (c as i32 - b'a' as i32) as u32 + 10;
        }
        value = (value << 4) | v;
    }

    value
}

// ufbx.c:17405-17444 `ufbxi_obj_parse_comment`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_parse_comment(uc: &Context) -> Result<(), Fail> {
    // C: `uc->obj.tokens[..]` — one carrier for every token read below.
    let tokens: Run<'_, String> = uc.obj().tokens_run();

    // The length guard runs first, so token 1 is in the token run.
    if uc.obj().num_tokens() >= 3 && str_equal(tokens.at(1).bytes(), b"MRGB") {
        let num_color: usize = uc.obj().vertex_count_at(ObjAttrib::Color as usize).get();

        // Pop standard vertex colors and replace them with MRGB colors
        if num_color > uc.obj().mrgb_vertex_count() {
            let num_pop: usize = num_color - uc.obj().mrgb_vertex_count();
            uc.obj().tmp_color_valid_view().pop_discard::<bool>(num_pop);
            uc.obj()
                .tmp_vertices_at(ObjAttrib::Color as usize)
                .pop_discard::<Real>(num_pop * 4);
            uc.obj()
                .vertex_count_at(ObjAttrib::Color as usize)
                .set(uc.obj().vertex_count_at(ObjAttrib::Color as usize).get() - num_pop);
        }

        // C: `ufbx_string mrgb = uc->obj.tokens[2];` — `num_tokens >= 3` past
        // the guard above, so token 2 is in the token run.
        let mrgb_bytes: &[u8] = tokens.at(2).bytes();
        // C: `for (size_t i = 0; i + 8 <= mrgb.length; i += 8)`
        let mut i: usize = 0;
        while i + 8 <= mrgb_bytes.len() {
            let p_rgba = uc
                .obj()
                .tmp_vertices_at(ObjAttrib::Color as usize)
                .push_run::<Real>(4);
            let p_valid = uc.obj().tmp_color_valid_view().push_run::<bool>(1);
            ufbxi_check!(
                uc,
                p_rgba.is_some() && p_valid.is_some(),
                "p_rgba && p_valid"
            );

            let p_rgba = p_rgba.unwrap();
            p_valid.unwrap().write_at(0, true);

            let hex: u32 = parse_hex(&mrgb_bytes[i..i + 8]);
            p_rgba.write_at(0, ((hex >> 16) & 0xff) as Real / (255.0f32 as Real));
            p_rgba.write_at(1, ((hex >> 8) & 0xff) as Real / (255.0f32 as Real));
            p_rgba.write_at(2, ((hex >> 0) & 0xff) as Real / (255.0f32 as Real));
            p_rgba.write_at(3, ((hex >> 24) & 0xff) as Real / (255.0f32 as Real));

            i += 8;
        }

        uc.obj().set_has_vertex_color(true);
    }

    if !uc.opts_view().disable_quirks() {
        if r#match(
            uc.obj().line_view().bytes(),
            b"\\s*#\\s*File exported by ZBrush.*\0",
        ) {
            if uc.obj().mesh().is_null() {
                uc.opts_view().set_obj_merge_groups(true);
            }
        }
    }

    Ok(())
}

// ufbx.c:17446-17485 `ufbxi_obj_parse_material`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_parse_material(uc: &Context) -> Result<(), Fail> {
    uc.obj().set_material_dirty(true);

    // Allow empty `usemtl` lines to specify "no material".
    if uc.obj().num_tokens() < 2 {
        uc.obj().set_usemtl_fbx_id(0);
        return Ok(());
    }

    let mut name: String = obj_span_token(uc, 1, usize::MAX);

    // Interns the span through an unaliased local.
    push_string_place_str(
        uc.string_pool_view(),
        StringView::from_mut(&mut name),
        false,
    )?;
    // Derives the synthetic id from the interned (pool-owned, NUL-terminated)
    // pointer.
    let fbx_id: u64 = synthetic_id_from_string(uc, name.data);
    ufbxi_check!(uc, fbx_id != 0, "fbx_id");

    let entry = find_fbx_id(uc, fbx_id);

    uc.obj().set_usemtl_fbx_id(fbx_id);

    if entry.is_none() {
        // C: `ufbxi_element_info info = { 0 };`
        let mut info: ElementInfo = crate::native::zeroed::zeroed();
        info.fbx_id = fbx_id;
        info.name = name;

        let material: Option<&View<Material>> =
            push_element::<Material>(uc, View::<ElementInfo>::from_mut(&mut info));
        ufbxi_check!(uc, material.is_some(), "material");
        let material: &View<Material> = material.unwrap();

        let id: usize = {
            material.set_shader_type(ShaderType::WavefrontMtl);
            material.set_shading_model_name(EMPTY_STRING.0);
            material.set_shader_prop_prefix(EMPTY_STRING.0);
            material.element().element_id() as usize
        };
        ufbxi_check!(
            uc,
            uc.grow_obj_tmp_materials(id + 1),
            "ufbxi_grow_array_size((&uc->ator_tmp), sizeof(**(&uc->obj.tmp_materials)), (&uc->obj.tmp_materials), (&uc->obj.tmp_materials_cap), (id + 1))"
        );
        // SAFETY: the grow above ensured slot `id` exists in `tmp_materials`.
        // SAFETY: the material lives in the element arena.
        uc.obj()
            .tmp_materials_run()
            .write_at(id, unsafe { material.to_ref() });
    }

    Ok(())
}

// ufbx.c:17487 `#define ufbxi_obj_cmd1(a) ((uint32_t)(a)<<24u)`
#[cfg(feature = "obj")]
#[inline(always)]
pub(crate) const fn obj_cmd1(a: u8) -> u32 {
    (a as u32) << 24
}

// ufbx.c:17488 `#define ufbxi_obj_cmd2(a,b) ((uint32_t)(a)<<24u | (uint32_t)(b)<<16)`
#[cfg(feature = "obj")]
#[inline(always)]
pub(crate) const fn obj_cmd2(a: u8, b: u8) -> u32 {
    (a as u32) << 24 | (b as u32) << 16
}

// ufbx.c:17489 `#define ufbxi_obj_cmd3(a,b,c) ((uint32_t)(a)<<24u | (uint32_t)(b)<<16 | (uint32_t)(c)<<8u)`
// C-parity: the `ufbxi_obj_cmd3` macro has zero call sites in ufbx.c (no
// dispatched OBJ keyword needs three packed bytes); kept with the other macros.
#[allow(dead_code)]
#[cfg(feature = "obj")]
#[inline(always)]
pub(crate) const fn obj_cmd3(a: u8, b: u8, c: u8) -> u32 {
    (a as u32) << 24 | (b as u32) << 16 | (c as u32) << 8
}

// ufbx.c:17491-17511 `ufbxi_obj_pop_vertices`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_pop_vertices(
    uc: &Context,
    dst: &mut List<Real>,
    attrib: u32,
    min_index: u64,
) -> Result<(), Fail> {
    let stride: usize = OBJ_ATTRIB_STRIDE[attrib as usize] as usize;
    ufbxi_check!(
        uc,
        min_index < (uc.obj().tmp_vertices_at(attrib as usize).num_items() / stride) as u64,
        "min_index < uc->obj.tmp_vertices[attrib].num_items / stride"
    );

    let count: usize =
        uc.obj().tmp_vertices_at(attrib as usize).num_items() - (min_index as usize) * stride;
    let data = uc.result_view().push_run::<Real>(count + 4);
    ufbxi_check!(uc, data.is_some(), "data");
    let data = data.unwrap();

    data.write_at(0, 0.0f32 as Real);
    data.write_at(1, 0.0f32 as Real);
    data.write_at(2, 0.0f32 as Real);
    data.write_at(3, 0.0f32 as Real);
    let data = data.subrun(4, count);

    uc.obj().tmp_vertices_at(attrib as usize).pop_run(data);

    dst.data = data.as_ptr();
    dst.count = count;
    Ok(())
}

// ufbx.c:17513-17560 `ufbxi_obj_setup_attrib`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_setup_attrib(
    uc: &Context,
    mesh: &ObjMeshView,
    tmp_indices: Run<'_, u64>,
    dst: &View<VertexAttrib>,
    data: &View<List<Real>, Const>,
    attrib: u32,
    non_disjoint: bool,
    required: bool,
) -> Result<(), Fail> {
    let num_indices: usize = mesh.num_indices();
    let stride: usize = OBJ_ATTRIB_STRIDE[attrib as usize] as usize;
    let num_values: usize = data.count() / stride;

    let mesh_min_ix: u64 = mesh.vertex_range_at(attrib as usize).min_ix();
    if num_indices == 0 || num_values == 0 || mesh_min_ix == u64::MAX {
        ufbxi_check!(
            uc,
            num_indices == 0 || !required,
            "num_indices == 0 || !required"
        );

        // Pop indices without copying if the attribute is not used
        uc.obj()
            .tmp_indices_at(attrib as usize)
            .pop_discard::<u64>(num_indices);
        return Ok(());
    }

    let min_index: u64 = if non_disjoint { 0 } else { mesh_min_ix };
    let tmp_indices = tmp_indices.subrun(0, num_indices);

    uc.obj()
        .tmp_indices_at(attrib as usize)
        .pop_run(tmp_indices);

    let tmp_indices_read = tmp_indices;

    let dst_indices_write = uc.result_view().push_run::<u32>(num_indices);
    ufbxi_check!(uc, dst_indices_write.is_some(), "dst_indices");
    let dst_indices_write = dst_indices_write.unwrap();

    // `data` is the value run the caller popped for this attribute and
    // `dst_indices` the fresh non-null `num_indices` run pushed above.
    dst.set_exists(true);

    let mut values: VoidList = dst.values();
    values.data = data.data() as *mut c_void;
    values.count = num_values;
    dst.set_values(values);

    // C: `ufbxi_nounroll for (size_t i = 0; i < num_indices; i++)`
    for i in 0..num_indices {
        let mut ix: u64 = tmp_indices_read.copy_at(i);
        if ix != u64::MAX {
            ix = ix.wrapping_sub(min_index);
            ufbxi_check!(uc, ix < u32::MAX as u64, "ix < UINT32_MAX");
        }
        if ix < num_values as u64 {
            dst_indices_write.write_at(i, ix as u32);
        } else {
            fix_index(uc, dst_indices_write.at(i), ix as u32, num_values)?;
        }
    }

    dst.indices_view().set_run(dst_indices_write);

    Ok(())
}

// ufbx.c:17562-17575 `ufbxi_obj_pad_colors`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_pad_colors(uc: &Context, num_vertices: usize) -> Result<(), Fail> {
    if uc.opts_view().ignore_geometry() {
        return Ok(());
    }

    let num_colors: usize = uc.obj().vertex_count_at(ObjAttrib::Color as usize).get();
    if num_vertices > num_colors {
        let num_pad: usize = num_vertices - num_colors;
        ufbxi_check!(
            uc,
            // Zero-fills the padding quads on the obj parser's own color
            // vertex arena.
            !uc.obj()
                .tmp_vertices_at(ObjAttrib::Color as usize)
                .push_zero::<Real>(num_pad * 4)
                .is_null(),
            "((ufbx_real*)ufbxi_push_size_zero((&uc->obj.tmp_vertices[UFBXI_OBJ_ATTRIB_COLOR]), sizeof(ufbx_real), (num_pad * 4)))"
        );
        ufbxi_check!(
            uc,
            // Matching validity flags on the obj parser's own `tmp_color_valid`
            // arena.
            !uc.obj()
                .tmp_color_valid_view()
                .push_zero::<bool>(num_pad)
                .is_null(),
            "((bool*)ufbxi_push_size_zero((&uc->obj.tmp_color_valid), sizeof(bool), (num_pad)))"
        );
        uc.obj()
            .vertex_count_at(ObjAttrib::Color as usize)
            .set(uc.obj().vertex_count_at(ObjAttrib::Color as usize).get() + num_pad);
    }

    Ok(())
}

// ufbx.c:17577-17758 `ufbxi_obj_pop_meshes`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_pop_meshes(uc: &Context) -> Result<(), Fail> {
    let num_meshes: usize = uc.obj().tmp_meshes_view().num_items();
    // Moves the obj parser's whole `tmp_meshes` run (its own item count) onto
    // uc's tmp arena.
    let meshes = uc
        .tmp_view()
        .push_pop_run::<ObjMesh>(uc.obj().tmp_meshes_view(), num_meshes);
    ufbxi_check!(uc, meshes.is_some(), "meshes");
    let meshes = meshes.unwrap();

    if uc.obj().has_vertex_color() {
        obj_pad_colors(
            uc,
            uc.obj().vertex_count_at(ObjAttrib::Position as usize).get(),
        )?;
    }

    // Pop unused fast indices
    for i in 0..OBJ_NUM_ATTRIBS {
        uc.obj()
            .tmp_indices_at(i)
            .pop_discard::<u64>(uc.obj().fast_indices_at(i).count());
    }

    // Check if the file has disjoint vertices
    let mut non_disjoint: [bool; OBJ_NUM_ATTRIBS] = [false; OBJ_NUM_ATTRIBS];
    let mut next_min: [u64; OBJ_NUM_ATTRIBS] = [0; OBJ_NUM_ATTRIBS];
    // C: `ufbx_real_list vertices[UFBXI_OBJ_NUM_ATTRIBS_EXT] = { 0 };`
    let mut vertices: [List<Real>; OBJ_NUM_ATTRIBS_EXT] = crate::native::zeroed::zeroed();
    let mut color_valid: Run<'_, bool> = Run::empty();

    let mut max_indices: usize = 0;

    // Walk the popped `meshes` run as anchored views (contiguous `push_pop`).
    for mesh in meshes.iter() {
        max_indices = max_sz(max_indices, mesh.num_indices());
        // C: `ufbxi_nounroll for (uint32_t attrib = 0; attrib < UFBXI_OBJ_NUM_ATTRIBS; attrib++)`
        for attrib in 0..OBJ_NUM_ATTRIBS {
            let min_ix: u64 = mesh.vertex_range_at(attrib).min_ix();
            let max_ix: u64 = mesh.vertex_range_at(attrib).max_ix();
            if min_ix > max_ix {
                continue;
            }
            if min_ix < next_min[attrib] {
                non_disjoint[attrib] = true;
            }
            next_min[attrib] = max_ix.wrapping_add(1);
        }
    }

    // Scratch run for the widest mesh, pushed onto uc's own tmp arena.
    let tmp_indices = uc.tmp_view().push_run::<u64>(max_indices);
    ufbxi_check!(uc, tmp_indices.is_some(), "tmp_indices");
    let tmp_indices = tmp_indices.unwrap();

    // C: `ufbxi_nounroll for (uint32_t attrib = 0; attrib < UFBXI_OBJ_NUM_ATTRIBS; attrib++)`
    for attrib in 0..OBJ_NUM_ATTRIBS {
        if !non_disjoint[attrib] {
            continue;
        }
        obj_pop_vertices(uc, &mut vertices[attrib], attrib as u32, 0)?;
    }
    if uc.obj().has_vertex_color() && non_disjoint[ObjAttrib::Position as usize] {
        obj_pop_vertices(
            uc,
            &mut vertices[ObjAttrib::Color as usize],
            ObjAttrib::Color as u32,
            0,
        )?;
        // The `color_valid` pop moves one flag per popped color quad off the
        // obj parser's own arena.
        let valid = uc.tmp_view().push_pop_run::<bool>(
            uc.obj().tmp_color_valid_view(),
            vertices[ObjAttrib::Color as usize].count / 4,
        );
        ufbxi_check!(uc, valid.is_some(), "color_valid");
        color_valid = valid.unwrap();
    }

    // C: `for (size_t i = num_meshes; i > 0; i--)`
    let mut i: usize = num_meshes;
    while i > 0 {
        let mesh: &ObjMeshView = meshes.at(i - 1);

        let fbx_mesh: &View<Mesh> = mesh.fbx_mesh_view();

        let num_faces: usize = mesh.num_faces();

        if !uc.opts_view().ignore_geometry() {
            // C: `ufbxi_nounroll for (uint32_t attrib = 0; attrib < UFBXI_OBJ_NUM_ATTRIBS; attrib++)`
            for attrib in 0..OBJ_NUM_ATTRIBS {
                if non_disjoint[attrib] {
                    continue;
                }
                let min_ix: u64 = mesh.vertex_range_at(attrib).min_ix();
                if min_ix < u64::MAX {
                    obj_pop_vertices(uc, &mut vertices[attrib], attrib as u32, min_ix)?;
                }
            }
            if uc.obj().has_vertex_color() && !non_disjoint[ObjAttrib::Position as usize] {
                let min_ix: u64 = mesh.vertex_range_at(ObjAttrib::Position as usize).min_ix();
                ufbxi_check!(uc, min_ix < u64::MAX, "min_ix < UINT64_MAX");
                obj_pop_vertices(
                    uc,
                    &mut vertices[ObjAttrib::Color as usize],
                    ObjAttrib::Color as u32,
                    min_ix,
                )?;
                // The `color_valid` pop moves one flag per popped color quad
                // off the obj parser's own arena.
                let valid = uc.tmp_view().push_pop_run::<bool>(
                    uc.obj().tmp_color_valid_view(),
                    vertices[ObjAttrib::Color as usize].count / 4,
                );
                ufbxi_check!(uc, valid.is_some(), "color_valid");
                color_valid = valid.unwrap();
            }

            // Each list `fbx_mesh` is given here is the run popped for it out
            // of the matching obj-parser arena, checked non-null right after.
            // C pushes both runs before checking either.
            let has_faces = fbx_mesh.faces_view().push_pop(
                uc.result_view(),
                uc.obj().tmp_faces_view(),
                num_faces,
            );
            let has_face_material = fbx_mesh.face_material_view().push_pop(
                uc.result_view(),
                uc.obj().tmp_face_material_view(),
                num_faces,
            );

            ufbxi_check!(uc, has_faces, "fbx_mesh->faces.data");
            ufbxi_check!(uc, has_face_material, "fbx_mesh->face_material.data");

            if uc.obj().has_face_smoothing() {
                ufbxi_check!(
                    uc,
                    fbx_mesh.face_smoothing_view().push_pop(
                        uc.result_view(),
                        uc.obj().tmp_face_smoothing_view(),
                        num_faces
                    ),
                    "fbx_mesh->face_smoothing.data"
                );
            }

            if uc.obj().has_face_group() {
                if mesh.num_groups() > 1 {
                    ufbxi_check!(
                        uc,
                        fbx_mesh.face_group_view().push_pop(
                            uc.result_view(),
                            uc.obj().tmp_face_group_view(),
                            num_faces
                        ),
                        "fbx_mesh->face_group.data"
                    );
                } else {
                    uc.obj().tmp_face_group_view().pop_discard::<u32>(num_faces);
                }
            }

            // C's `(ufbx_vertex_attrib*)&mesh->vertex_foo` casts, viewed in place.
            let position = fbx_mesh.vertex_position().attrib_view();
            let uv = fbx_mesh.vertex_uv().attrib_view();
            let normal = fbx_mesh.vertex_normal().attrib_view();
            obj_setup_attrib(
                uc,
                mesh,
                tmp_indices,
                position,
                View::<List<Real>, Const>::from_ref(&vertices[ObjAttrib::Position as usize]),
                ObjAttrib::Position as u32,
                non_disjoint[ObjAttrib::Position as usize],
                true,
            )?;

            obj_setup_attrib(
                uc,
                mesh,
                tmp_indices,
                uv,
                View::<List<Real>, Const>::from_ref(&vertices[ObjAttrib::Uv as usize]),
                ObjAttrib::Uv as u32,
                non_disjoint[ObjAttrib::Uv as usize],
                false,
            )?;

            obj_setup_attrib(
                uc,
                mesh,
                tmp_indices,
                normal,
                View::<List<Real>, Const>::from_ref(&vertices[ObjAttrib::Normal as usize]),
                ObjAttrib::Normal as u32,
                non_disjoint[ObjAttrib::Normal as usize],
                false,
            )?;

            if uc.obj().has_vertex_color() {
                ufbx_assert!(!color_valid.as_ptr().is_null());
                let mut has_color: bool = false;
                let mut all_valid: bool = true;
                let max_index: usize = fbx_mesh.vertex_position().values_view().count();
                // C: `ufbxi_for_list(uint32_t, p_ix, fbx_mesh->vertex_position.indices)`
                for p_ix in Run::from_list(fbx_mesh.vertex_position().indices_view()).iter() {
                    let ix = p_ix.copied() as usize;
                    if ix < max_index {
                        if color_valid.copy_at(ix) {
                            has_color = true;
                        } else {
                            all_valid = false;
                        }
                    }
                }

                if has_color {
                    fbx_mesh.vertex_color().set_exists(true);
                    let attrib = fbx_mesh.vertex_color().attrib_view();
                    let mut values: VoidList = attrib.values();
                    values.data = vertices[ObjAttrib::Color as usize].data as *mut c_void;
                    values.count = vertices[ObjAttrib::Color as usize].count / 4;
                    attrib.set_values(values);
                    // C: `fbx_mesh->vertex_color.indices = fbx_mesh->vertex_position.indices;`
                    fbx_mesh
                        .vertex_color()
                        .set_indices(fbx_mesh.vertex_position().indices());
                    fbx_mesh.vertex_color().set_unique_per_vertex(true);

                    if !all_valid {
                        // C: `indices = ufbxi_push_copy(...)`, published into
                        // `vertex_color.indices` after the fix-up loop.
                        let indices = fbx_mesh.vertex_color().indices_view();
                        ufbxi_check!(uc, indices.push_dup(uc.result_view()), "indices");

                        let num_values: usize = fbx_mesh.vertex_color().values_view().count();
                        // C: `ufbxi_for(uint32_t, p_ix, indices, mesh->num_indices)`
                        for p_ix in Run::from_list(indices).iter() {
                            let ix = p_ix.copied();
                            if ix as usize >= num_values || !color_valid.copy_at(ix as usize) {
                                fix_index(uc, p_ix, ix, num_values)?;
                            }
                        }
                    }
                }
            }
        }

        finalize_mesh(uc.result_view(), uc.error_view(), fbx_mesh)?;

        if uc.retain_mesh_parts() {
            let num_parts: usize = mesh.num_groups() as usize;
            ufbxi_check!(
                uc,
                fbx_mesh
                    .face_group_parts_view()
                    .push_zero(uc.result_view(), num_parts),
                "fbx_mesh->face_group_parts.data"
            );
        }

        if mesh.num_groups() > 1 {
            update_face_groups(uc.result_view(), uc.error_view(), fbx_mesh, false)?;
        } else if mesh.num_groups() == 1 {
            // SAFETY: the 1-element sentinel is only a tag: `max_zero_indices`
            // is raised to cover `num_faces` at the end of this iteration, and
            // `patch_index_pointer` (scene finalization) replaces the sentinel
            // with that zero-filled result-buffer run before any element is
            // read. Nothing between here and that patch reads `face_group`.
            unsafe {
                fbx_mesh
                    .face_group_view()
                    .set_data(SENTINEL_INDEX_ZERO.as_ptr());
                fbx_mesh.face_group_view().set_count(num_faces);
            }
            // NOTE: Consecutive and zero indices are always allocated so we can skip doing it here,
            // see HACK(consecutiv-faces)..
            if fbx_mesh.face_group_parts_view().count() > 0 {
                let part: &View<MeshPart> = fbx_mesh.face_group_parts_view().at(0);
                // C-parity: `part->num_faces` is assigned twice in a row
                // (ufbx.c:17741-17742); the second write wins. Both are kept.
                part.set_num_faces(fbx_mesh.num_faces());
                part.set_num_faces(num_faces);
                part.set_num_empty_faces(fbx_mesh.num_empty_faces());
                part.set_num_point_faces(fbx_mesh.num_point_faces());
                part.set_num_line_faces(fbx_mesh.num_line_faces());
                part.set_num_triangles(fbx_mesh.num_triangles());
                // The sentinel index arrays are static.
                // SAFETY: as for `face_group` above, but for the consecutive
                // sentinel: `max_consecutive_indices` is raised to cover
                // `num_faces` below, and scene finalization patches
                // `face_group_parts[0].face_indices` to the `0..n` run before
                // any element is read.
                unsafe {
                    part.face_indices_view()
                        .set_data(SENTINEL_INDEX_CONSECUTIVE.as_ptr());
                    part.face_indices_view().set_count(num_faces);
                }
            }
        }

        // HACK(consecutive-faces): Prepare for finalize to re-use a consecutive/zero
        // index buffer for face materials..
        uc.set_max_zero_indices(max_sz(uc.max_zero_indices(), num_faces));
        uc.set_max_consecutive_indices(max_sz(uc.max_consecutive_indices(), num_faces));

        i -= 1;
    }

    Ok(())
}

// ufbx.c:17760-17840 `ufbxi_obj_parse_file`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_parse_file(uc: &Context) -> Result<(), Fail> {
    while !uc.obj().eof() {
        obj_tokenize_line(uc)?;
        let num_tokens: usize = uc.obj().num_tokens();
        if num_tokens == 0 {
            continue;
        }

        // C: `uc->obj.tokens[..]` — one carrier for every token read in this
        // line's dispatch.
        let tokens: Run<'_, String> = uc.obj().tokens_run();
        // C: `ufbx_string cmd = uc->obj.tokens[0];` — `num_tokens > 0` past
        // the guard above, so token 0 is in the token run.
        let cmd: &View<String> = tokens.at(0);
        let key: u32 = get_name_key(cmd.bytes());
        if key == obj_cmd1(b'v') {
            obj_parse_vertex(uc, ObjAttrib::Position, 1)?;
            if num_tokens >= 7 {
                let num_vertices: usize =
                    uc.obj().vertex_count_at(ObjAttrib::Position as usize).get();
                uc.obj().set_has_vertex_color(true);
                obj_pad_colors(uc, num_vertices.wrapping_sub(1))?;
                if uc.obj().vertex_count_at(ObjAttrib::Color as usize).get() < num_vertices {
                    ufbx_assert!(
                        uc.obj().vertex_count_at(ObjAttrib::Color as usize).get()
                            == num_vertices - 1
                    );
                    obj_parse_vertex(uc, ObjAttrib::Color, 4)?;
                    ufbxi_check!(
                        uc,
                        !uc.obj()
                            .tmp_color_valid_view()
                            .push_copy_ref(&true)
                            .is_null(),
                        "valid"
                    );
                }
            }
        } else if key == obj_cmd2(b'v', b't') {
            obj_parse_vertex(uc, ObjAttrib::Uv, 1)?;
        } else if key == obj_cmd2(b'v', b'n') {
            obj_parse_vertex(uc, ObjAttrib::Normal, 1)?;
        } else if key == obj_cmd1(b'f') {
            obj_parse_indices(uc, 1, uc.obj().num_tokens() - 1)?;
        } else if key == obj_cmd1(b'p') {
            obj_parse_multi_indices(uc, 1)?;
        } else if key == obj_cmd1(b'l') {
            obj_parse_multi_indices(uc, 2)?;
        } else if key == obj_cmd1(b's') {
            if num_tokens >= 2 {
                uc.obj().set_has_face_smoothing(true);
                // `num_tokens >= 2` here, so token 1 is in the token run.
                uc.obj()
                    .set_face_smoothing(!str_equal(tokens.at(1).bytes(), b"off"));

                // Fill in previously missed face smoothing data
                if uc.obj().tmp_face_smoothing_view().num_items() == 0
                    && uc.obj().tmp_faces_view().num_items() > 0
                {
                    ufbxi_check!(
                        uc,
                        // Zero-fills one smoothing flag per already-recorded
                        // face on the obj parser's own `tmp_face_smoothing`
                        // arena.
                        !uc.obj()
                            .tmp_face_smoothing_view()
                            .push_zero::<bool>(uc.obj().tmp_faces_view().num_items())
                            .is_null(),
                        "((bool*)ufbxi_push_size_zero((&uc->obj.tmp_face_smoothing), sizeof(bool), (uc->obj.tmp_faces.num_items)))"
                    );
                }
            }
        } else if key == obj_cmd1(b'o') {
            if num_tokens >= 2 {
                uc.obj().set_object(obj_span_token(uc, 1, usize::MAX));
                push_string_place_str(uc.string_pool_view(), uc.obj().object_view(), false)?;
                uc.obj().set_object_dirty(true);
            }
        } else if key == obj_cmd1(b'g') {
            if num_tokens >= 2 {
                uc.obj().set_group(obj_span_token(uc, 1, usize::MAX));
                push_string_place_str(uc.string_pool_view(), uc.obj().group_view(), false)?;
                uc.obj().set_group_dirty(true);
            } else {
                uc.obj().set_group(EMPTY_STRING.0);
                uc.obj().set_group_dirty(true);
            }
        } else if key == obj_cmd1(b'#') {
            obj_parse_comment(uc)?;
        // `cmd` is token 0's own span, read through the token run.
        } else if str_equal(cmd.bytes(), b"mtllib") {
            ufbxi_check!(uc, uc.obj().num_tokens() >= 2, "uc->obj.num_tokens >= 2");
            let lib: String = obj_span_token(uc, 1, usize::MAX);
            // SAFETY: a token span is followed by at least the line's '\n', so
            // `length + 1` bytes are readable.
            let data = unsafe { uc.tmp_view().push_copy_raw::<u8>(lib.length + 1, lib.data) };
            ufbxi_check!(uc, !data.is_null(), "lib.data");
            let mut lib: Blob = Blob::from_string(lib);
            lib.data = data;
            uc.obj().mtllib_relative_path_view().set(lib);
        // As for the `mtllib` comparison above.
        } else if str_equal(cmd.bytes(), b"usemtl") {
            obj_parse_material(uc)?;
        } else if !uc.opts_view().disable_quirks() && key == 0 {
            // ZBrush exporter seems to end the files with '\0', sometimes..
        } else {
            ufbxi_check!(
                uc,
                ufbxi_warnf!(
                    uc,
                    WarningType::UnknownObjDirective,
                    "Unknown .obj directive, skipped line"
                )
                .is_ok(),
                "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_UNKNOWN_OBJ_DIRECTIVE, ~0u, \"Unknown .obj directive, skipped line\")"
            );
        }
    }

    obj_flush_mesh(uc)?;
    obj_pop_meshes(uc)?;

    Ok(())
}

// ufbx.c:17842-17854 `ufbxi_obj_flush_material`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_flush_material(uc: &Context) -> Result<(), Fail> {
    if uc.obj().usemtl_fbx_id() == 0 {
        return Ok(());
    }

    let entry = find_fbx_id(uc, uc.obj().usemtl_fbx_id());
    ufbx_assert!(entry.is_some());
    let entry = entry.unwrap();
    let material: Ref<Material> = uc
        .obj()
        .tmp_materials_run()
        .copy_at(entry.get().element_id as usize);
    let material: &MaterialView = material.view();

    let num_props: usize = uc.obj().tmp_props_view().num_items();
    obj_pop_props(uc, material.props_view().props_view(), num_props)?;

    Ok(())
}

// ufbx.c:17856-17929 `ufbxi_obj_parse_prop`
//
// # Safety
// `name` must be a valid `ufbx_string`: `data .. data + length` readable for
// the whole call, since the name is stored into the pushed prop and then
// interned (read and hashed) by `push_string_place_str` — a readability
// contract the `String` POD cannot carry.
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_parse_prop(
    uc: &Context,
    name: String,
    start: usize,
    include_rest: bool,
    p_next: Option<&mut usize>,
) -> Result<(), Fail> {
    if start >= uc.obj().num_tokens() {
        if let Some(p_next) = p_next {
            *p_next = start;
        }
        return Ok(());
    }

    let prop = uc.obj().tmp_props_view().push_zero_one::<Prop>();
    ufbxi_check!(uc, prop.is_some(), "prop");
    let prop = prop.unwrap();
    prop.set_name(name);

    // Interns the prop's own `name` field into uc's string pool.
    push_string_place_str(uc.string_pool_view(), prop.name_view(), false)?;

    let mut flags: u32 = PropFlags::VALUE_STR.raw();

    // C-parity: `prop->value_real_arr[]` is the `ufbx_prop` value union's
    // 4-real view (ufbx.h); the generated struct keeps only the `value_vec4`
    // member (PORTING.md union table). The reinterpreted `value_vec4` field is
    // four contiguous `Real`s.
    let value_real_arr = prop.value_vec4_view().reals();

    // C: `uc->obj.tokens[..]` — one carrier for both token walks below.
    let tokens: Run<'_, String> = uc.obj().tokens_run();

    let mut num_reals: usize = 0;
    while num_reals < 4 {
        if start + num_reals >= uc.obj().num_tokens() {
            break;
        }
        // `start + num_reals < num_tokens` (guard above), so it indexes the
        // token run and yields that token's own readable span.
        let input: &[u8] = tokens.at(start + num_reals).bytes();

        // C: `char *end; // ufbxi_uninit`
        let mut end: *const u8 = core::ptr::null();
        let val: f64 = parse_double(input, &mut end, uc.double_parse_flags());
        if end != input.as_ptr().wrapping_add(input.len()) {
            break;
        }

        value_real_arr.write_at(num_reals, val as Real);
        if num_reals == 0 {
            prop.set_value_int(f64_to_i64(val));
            flags |= PropFlags::VALUE_INT.raw();
        }

        num_reals += 1;
    }

    let mut num_args: usize = 0;
    if !include_rest {
        while start + num_args < uc.obj().num_tokens() - 1 {
            // `start + num_args < num_tokens - 1` (loop condition), so it
            // indexes the token run and yields that token's own bytes.
            if r#match(
                tokens.at(start + num_args).bytes(),
                b"-[A-Za-z][\\-A-Za-z0-9_]*\0",
            ) {
                break;
            }
            num_args += 1;
        }
    }

    if num_args > 0 || include_rest {
        let span: String = obj_span_token(
            uc,
            start,
            if include_rest {
                usize::MAX
            } else {
                start + num_args - 1
            },
        );
        // `span` is the token span `obj_span_token` returned for the same
        // token run.
        prop.set_value_str(span);
        let mut value_blob: Blob = prop.value_blob();
        value_blob.data = span.data;
        value_blob.size = span.length;
        prop.set_value_blob(value_blob);

        // Interns the prop's own `value_str` field into uc's string pool.
        push_string_place_str(uc.string_pool_view(), prop.value_str_view(), false)?;
        push_string_place_blob(uc.string_pool_view(), prop.value_blob_view(), true)?;
    } else {
        let mut value_str: String = prop.value_str();
        value_str.data = EMPTY_CHAR.as_ptr();
        prop.set_value_str(value_str);
    }

    if num_reals > 0 {
        flags = PropFlags::VALUE_REAL.raw() << (num_reals - 1);
    } else {
        if c_strcmp(prop.value_str_view().bytes(), b"on") == 0 {
            prop.set_value_int(1);
            // C: `prop->value_real = 1.0f;` — the first `ufbx_real` of the
            // value union (`value_vec4.x` in the generated struct).
            let mut value_vec4: Vec4 = prop.value_vec4();
            value_vec4.x = 1.0f32 as Real;
            prop.set_value_vec4(value_vec4);
            flags |= PropFlags::VALUE_INT.raw();
        } else if c_strcmp(prop.value_str_view().bytes(), b"off") == 0 {
            prop.set_value_int(0);
            let mut value_vec4: Vec4 = prop.value_vec4();
            value_vec4.x = 0.0f32 as Real;
            prop.set_value_vec4(value_vec4);
            flags |= PropFlags::VALUE_INT.raw();
        }
    }

    prop.set_flags(PropFlags::from_raw(flags));

    if let Some(p_next) = p_next {
        *p_next = start + num_args;
    }

    Ok(())
}

// ufbx.c:17931-17981 `ufbxi_obj_parse_mtl_map`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_parse_mtl_map(uc: &Context, prefix_len: usize) -> Result<(), Fail> {
    if uc.obj().num_tokens() < 2 {
        return Ok(());
    }

    // C: `uc->obj.tokens[..]` — one carrier for every token read below.
    let tokens: Run<'_, String> = uc.obj().tokens_run();

    let mut num_props: usize = 1;
    obj_parse_prop(uc, str_c(c"obj|args"), 1, true, None)?;

    let mut start: usize = 1;
    // C: `for (; start + 1 < uc->obj.num_tokens; )`
    while start + 1 < uc.obj().num_tokens() {
        // `start + 1 < num_tokens` (loop condition), so token `start` is in
        // the token run and yields that token's own bytes.
        let tok: &[u8] = tokens.at(start).bytes();
        if r#match(tok, b"-[A-Za-z][\\-A-Za-z0-9_]*\0") {
            // C: `tok.data++; tok.length--;` — the match guarantees at least
            // two bytes, so dropping the leading '-' keeps the span inside the
            // token's own bytes.
            let tok: String = tokens.at(start).substr(1, tok.len() - 1);
            obj_parse_prop(uc, tok, start + 1, false, Some(&mut start))?;
            num_props += 1;
        } else {
            break;
        }
    }

    let mut tex_str: String = obj_span_token(uc, start, usize::MAX);
    let mut tex_raw: Blob = Blob::from_string(tex_str);

    // Interns the texture path into uc's own string pool through an unaliased
    // local.
    push_string_place_str(
        uc.string_pool_view(),
        StringView::from_mut(&mut tex_str),
        false,
    )?;
    push_string_place_blob(
        uc.string_pool_view(),
        BlobView::from_mut(&mut tex_raw),
        true,
    )?;

    let mut fbx_id: u64 = 0;
    let texture: Option<&View<Texture>> = push_synthetic_element::<Texture>(
        uc,
        ScalarView::from_mut(&mut fbx_id),
        None,
        EMPTY_STRING.0,
    );
    ufbxi_check!(uc, texture.is_some(), "texture");
    let texture: &View<Texture> = texture.unwrap();

    texture.set_filename(EMPTY_STRING.0);
    texture.set_absolute_filename(EMPTY_STRING.0);
    texture.set_uv_set(EMPTY_STRING.0);

    texture.set_relative_filename(tex_str);
    texture.set_raw_relative_filename(tex_raw);

    obj_pop_props(uc, texture.element().props().props_view(), num_props)?;

    // C: `ufbx_string prop = uc->obj.tokens[0];` — `num_tokens >= 2` past the
    // guard above, so token 0 is in the token run, and
    // `prop.length >= prefix_len` (asserted, and guaranteed by the callers'
    // own prefix tests) keeps the trimmed span inside that token. `prop` is an
    // unaliased local.
    let prop: String = {
        let cmd: &[u8] = tokens.at(0).bytes();
        ufbx_assert!(cmd.len() >= prefix_len);
        let mut prop: String = tokens.at(0).substr(prefix_len, cmd.len() - prefix_len);
        push_string_place_str(
            uc.string_pool_view(),
            StringView::from_mut(&mut prop),
            false,
        )?;
        prop
    };

    if uc.obj().usemtl_fbx_id() != 0 {
        connect_op(uc, fbx_id, uc.obj().usemtl_fbx_id(), prop)?;
    }

    Ok(())
}

// ufbx.c:17983-18013 `ufbxi_obj_parse_mtl`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_parse_mtl(uc: &Context) -> Result<(), Fail> {
    uc.obj().set_mesh(core::ptr::null_mut());
    uc.obj().set_usemtl_fbx_id(0);

    while !uc.obj().eof() {
        obj_tokenize_line(uc)?;
        let num_tokens: usize = uc.obj().num_tokens();
        if num_tokens == 0 {
            continue;
        }

        let cmd: &StringView = uc.obj().tokens_run().at(0);
        let cmd_bytes = cmd.bytes();
        if str_equal(cmd_bytes, b"newmtl") {
            // HACK: Reuse mesh material parsing, but don't allow for empty material name
            ufbxi_check!(uc, uc.obj().num_tokens() >= 2, "uc->obj.num_tokens >= 2");
            obj_flush_material(uc)?;
            obj_parse_material(uc)?;
        } else if cmd.length() > 4 && memcmp(&cmd_bytes[..4], b"map_") == 0 {
            obj_parse_mtl_map(uc, 4)?;
        } else if cmd.length() == 4
            && (memcmp(cmd_bytes, b"bump") == 0
                || memcmp(cmd_bytes, b"disp") == 0
                || memcmp(cmd_bytes, b"norm") == 0)
        {
            obj_parse_mtl_map(uc, 0)?;
        } else if cmd.length() == 1 && cmd_bytes[0] == b'#' {
            // Implement .mtl magic comment handling here if necessary
        } else {
            obj_parse_prop(uc, cmd.value(), 1, true, None)?;
        }
    }

    obj_flush_material(uc)?;

    Ok(())
}

// ufbx.c:18015-18106 `ufbxi_obj_load_mtl`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_load_mtl(uc: &Context) -> Result<(), Fail> {
    uc.close_stream();

    uc.set_read_fn(None);
    uc.set_close_fn(None);
    uc.set_read_user(core::ptr::null_mut());
    uc.split_yield(0);
    uc.clear_window();
    uc.set_eof(false);
    uc.obj().set_eof(false);

    if uc.opts_view().obj_mtl_data_view().size() > 0 {
        let mtl_data = uc.opts_view().obj_mtl_data_view();
        // SAFETY: the user's bytes, live and unwritten for the whole load.
        unsafe { uc.set_window(mtl_data.data(), mtl_data.size()) };
        obj_parse_mtl(uc)?;
        return Ok(());
    }

    // C: `ufbx_stream stream = { 0 };`
    let mut stream: RawStream = crate::native::zeroed::zeroed();
    let mut has_stream: bool = false;
    let mut needs_stream: bool = false;
    // C: `ufbx_blob stream_path = { 0 };`
    let mut stream_path: Blob = crate::native::zeroed::zeroed();

    if uc.opts_view().open_file_cb_view().fn_().is_some() {
        if uc.opts_view().obj_mtl_path_view().length() > 0 {
            // SAFETY: the user's `obj_mtl_path` option, vouched for by the caller of the
            // public entry point as a NUL-terminated string.
            let mtl_path: String = unsafe {
                String::new_c(
                    uc.opts_view().obj_mtl_path_view().data(),
                    uc.opts_view().obj_mtl_path_view().length(),
                )
            };
            has_stream = open_file::<_, Mut>(
                uc.opts_view().open_file_cb_view(),
                crate::prelude::RawStreamView::from_mut(&mut stream),
                mtl_path,
                None,
                Some(uc.ator_tmp_view()),
                OpenFileType::ObjMtl,
            );
            stream_path = Blob::from_string(mtl_path);
            needs_stream = true;
            if !has_stream {
                ufbxi_check!(
                    uc,
                    ufbxi_warnf!(
                        uc,
                        WarningType::MissingExternalFile,
                        "Could not open .mtl file: %s",
                        StringView::from_mut(&mut { mtl_path }).bytes()
                    )
                    .is_ok(),
                    "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_MISSING_EXTERNAL_FILE, ~0u, \"Could not open .mtl file: %s\", uc->opts.obj_mtl_path.data)"
                );
            }
        }

        if !has_stream
            && uc.opts_view().load_external_files()
            && uc.obj().mtllib_relative_path_view().size() > 0
        {
            // C: `ufbx_blob dst; // ufbxi_uninit`
            let mut dst: Blob = crate::native::zeroed::zeroed(); // ufbxi_uninit
            let p_src: &View<Strblob> = uc.obj().mtllib_relative_path_view().strblob_view();
            resolve_relative_filename(
                uc,
                BlobView::from_mut(&mut dst).strblob_view(),
                p_src,
                true,
            )?;
            let mut path: String = String::empty();
            path.data = dst.data;
            path.length = dst.size;
            has_stream = open_file(
                uc.opts_view().open_file_cb_view(),
                crate::prelude::RawStreamView::from_mut(&mut stream),
                path,
                Some(uc.obj().mtllib_relative_path_view()),
                Some(uc.ator_tmp_view()),
                OpenFileType::ObjMtl,
            );
            stream_path = uc.obj().mtllib_relative_path();
            needs_stream = true;
            if !has_stream {
                ufbxi_check!(
                    uc,
                    ufbxi_warnf!(
                        uc,
                        WarningType::MissingExternalFile,
                        "Could not open .mtl file: %s",
                        BlobView::from_mut(&mut dst).bytes()
                    )
                    .is_ok(),
                    "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_MISSING_EXTERNAL_FILE, ~0u, \"Could not open .mtl file: %s\", dst.data)"
                );
            }
        }

        let path: String = uc.scene_view().metadata_view().filename();
        if !has_stream
            && uc.opts_view().load_external_files()
            && uc.opts_view().obj_search_mtl_by_filename()
            && path.length > 4
        {
            // C: `ufbx_string ext = { path.data + path.length - 4, 4 };`
            let path: &StringView = uc.scene_view().metadata_view().filename_view();
            let ext: &[u8] = &path.bytes()[path.length() - 4..];
            if r#match(ext, b"\\c.obj\0") {
                ufbxi_analysis_assert!(path.length() < usize::MAX - 1);
                // SAFETY: a string is readable through its NUL terminator.
                let copy = unsafe {
                    uc.tmp_view()
                        .push_copy_raw::<u8>(path.length() + 1, path.data())
                };
                ufbxi_check!(uc, !copy.is_null(), "copy");
                // SAFETY: the `length + 1` bytes just pushed.
                let copy: Run<'_, u8> = unsafe { Run::from_raw_parts(copy, path.length() + 1) };
                for (i, upper, lower) in [(3, b'O', b'M'), (2, b'B', b'T'), (1, b'J', b'L')] {
                    let ix = path.length() - i;
                    copy.write_at(
                        ix,
                        if copy.copy_at(ix) == upper {
                            lower
                        } else {
                            lower.to_ascii_lowercase()
                        },
                    );
                }
                has_stream = open_file::<_, Mut>(
                    uc.opts_view().open_file_cb_view(),
                    crate::prelude::RawStreamView::from_mut(&mut stream),
                    String::from_run(copy, path.length()),
                    None,
                    Some(uc.ator_tmp_view()),
                    OpenFileType::ObjMtl,
                );
                if has_stream {
                    ufbxi_check!(
                        uc,
                        ufbxi_warnf!(
                            uc,
                            WarningType::ImplicitMtl,
                            "Opened .mtl file derived from .obj filename: %s",
                            StringView::from_mut(&mut String::from_run(copy, path.length())).bytes()
                        )
                        .is_ok(),
                        "ufbxi_warnf_imp(&uc->warnings, UFBX_WARNING_IMPLICIT_MTL, ~0u, \"Opened .mtl file derived from .obj filename: %s\", copy)"
                    );
                }
            }
        }
    }

    if has_stream {
        // Adopt `stream` to ufbx read callbacks
        uc.set_read_fn(stream.read_fn);
        uc.set_close_fn(stream.close_fn);
        uc.set_read_user(stream.user);

        let ok: Result<(), Fail> = obj_parse_mtl(uc);

        uc.close_stream();
        uc.set_read_fn(None);
        uc.set_close_fn(None);
        uc.set_read_user(core::ptr::null_mut());

        ok?;
    } else if needs_stream && !uc.opts_view().ignore_missing_external_files() {
        set_err_info(
            Some(uc.error_view()),
            BlobView::from_mut(&mut stream_path).bytes(),
        );
        ufbxi_fail_msg!(uc, "ufbxi_obj_load_mtl()", "External file not found");
    }

    Ok(())
}

// ufbx.c:18108-18116 `ufbxi_obj_load`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn obj_load(uc: &Context) -> Result<(), Fail> {
    obj_init(uc)?;
    obj_parse_file(uc)?;
    init_file_paths(uc)?;
    obj_load_mtl(uc)?;

    Ok(())
}

// ufbx.c:18118-18125 `ufbxi_mtl_load`
#[cfg(feature = "obj")]
#[inline(never)]
pub(crate) fn mtl_load(uc: &Context) -> Result<(), Fail> {
    obj_init(uc)?;
    init_file_paths(uc)?;
    obj_parse_mtl(uc)?;

    Ok(())
}

// ufbx.c:18128-18132 `ufbxi_obj_load` (`#else` branch — feature disabled)
#[cfg(not(feature = "obj"))]
#[inline(always)]
pub(crate) fn obj_load(uc: &Context) -> Result<(), Fail> {
    ufbxi_fmt_err_info!(Some(uc.error_view()), "UFBX_ENABLE_FORMAT_OBJ");
    ufbxi_fail_msg!(uc, "UFBXI_FEATURE_FORMAT_OBJ", "Feature disabled");
}

// ufbx.c:18134-18138 `ufbxi_mtl_load` (`#else` branch — feature disabled)
#[cfg(not(feature = "obj"))]
#[inline(always)]
pub(crate) fn mtl_load(uc: &Context) -> Result<(), Fail> {
    ufbxi_fmt_err_info!(Some(uc.error_view()), "UFBX_ENABLE_FORMAT_OBJ");
    ufbxi_fail_msg!(uc, "UFBXI_FEATURE_FORMAT_OBJ", "Feature disabled");
}

// ufbx.c:18140-18142 `ufbxi_obj_free` (`#else` branch — feature disabled)
#[cfg(not(feature = "obj"))]
#[inline(always)]
pub(crate) fn obj_free(uc: &Context) {
    let _ = uc;
}
