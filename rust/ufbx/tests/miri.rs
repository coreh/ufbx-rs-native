// End-to-end loads through the public safe API, sized to run under Miri
// (`cargo +nightly miri test --test miri`) while staying cheap enough to also
// run as ordinary tests.
//
// The corpus is chosen for FEATURE coverage, not file size: Miri's cost tracks
// bytes inflated (a 740 KB DEFLATE-heavy scene costs ~30s), while the paths
// worth checking — NURBS tessellation, subdivision, skinning, animation
// evaluation and baking, topology and index generation — are reachable from
// compact scenes. Loading alone is not enough: the post-load APIs allocate and
// walk their own buffers, so each is exercised on a scene that actually has the
// relevant elements.
//
// The loads go through `load_memory` rather than `load_file`: the default file
// stream calls libc `fopen`, which Miri cannot emulate (`unsupported
// operation: can't call foreign function `fopen``). Reading the bytes with
// `std::fs` first keeps the whole parse/allocate/free path under Miri's
// checker. `load_file` itself is still covered by a `cfg(not(miri))` test.
//
// Geometry caches (`ufbx_load_geometry_cache`, the `load_external_files`
// path and cache sampling) open sibling files through `open_file_cb`; the
// tests below install a callback that reads each file with `std::fs` and hands
// ufbx a memory-backed `Stream`, so those paths run under Miri too. The
// threaded loader is driven by a `std::thread` pool implementing the raw
// `ufbx_thread_pool` interface, which puts the ASCII array tasks and the
// binary DEFLATE tasks under Miri's data-race detector.
//
// Miri needs `-Zmiri-disable-isolation` for the `std::fs` reads.

// These sums keep the accumulator in f64: the `.x as f64` etc. casts are no-ops
// under the default `Real = f64` but load-bearing f32->f64 widenings under `real-is-f32`.
// (The crate-internal `as_f64!` macro is not reachable from an integration test.)
#![allow(clippy::unnecessary_cast)]

use ufbx::{LoadOpts, Scene};

fn data_path(name: &str) -> std::string::String {
    format!("{}/../../data/{}", env!("CARGO_MANIFEST_DIR"), name)
}

fn read_data(name: &str) -> Vec<u8> {
    std::fs::read(data_path(name)).unwrap_or_else(|e| panic!("failed to read {}: {}", name, e))
}

fn load(name: &str) -> ufbx::SceneRoot {
    let data = read_data(name);
    ufbx::load_memory(&data, LoadOpts::default())
        .unwrap_or_else(|e| panic!("failed to load {}: {:?}", name, e))
}

/// Walk the scene: names, node transforms and mesh vertex/index data. Returns a
/// checksum-ish accumulator so nothing gets optimized away.
fn walk(scene: &Scene) -> f64 {
    let mut acc = 0.0f64;

    for node in &scene.nodes {
        acc += node.element.name.as_ref().len() as f64;
        acc += node.local_transform.translation.x as f64;
        acc += node.node_to_world.m00 as f64;
        acc += node.children.len() as f64;
    }

    for mesh in &scene.meshes {
        acc += mesh.num_vertices as f64;
        for v in &mesh.vertices {
            acc += v.x as f64 + v.y as f64 + v.z as f64;
        }
        for &i in &mesh.vertex_indices {
            acc += i as f64;
        }
        for face in &mesh.faces {
            acc += face.index_begin as f64 + face.num_indices as f64;
        }
        // Indexed vertex attributes (the `ufbx_vertex_*` accessor pattern).
        for i in 0..mesh.num_indices {
            let p = mesh.vertex_position[i];
            acc += p.x as f64 + p.y as f64 + p.z as f64;
        }
        // Attribute layers that only some exporters emit.
        for set in &mesh.uv_sets {
            for i in 0..set.vertex_uv.indices.len() {
                let uv = set.vertex_uv[i];
                acc += uv.x as f64 + uv.y as f64;
            }
        }
        for set in &mesh.color_sets {
            for i in 0..set.vertex_color.indices.len() {
                acc += set.vertex_color[i].w as f64;
            }
        }
    }

    for material in &scene.materials {
        acc += material.element.name.as_ref().len() as f64;
    }

    acc
}

fn load_and_walk(name: &str) -> f64 {
    let scene = load(name);
    assert!(!scene.nodes.is_empty(), "{} has no nodes", name);
    walk(&scene)
}

// -- Container formats and FBX versions
//
// The parsers are separate implementations (binary reader, ASCII tokenizer,
// OBJ/MTL reader) and the pre-7000 versions take the legacy `Takes` path, so
// each combination is its own load.

/// Every element downcasts through exactly one `as_*` wrapper — the one named
/// by its `type_` discriminant — and that wrapper returns the element's own
/// allocation. Indexed by `ElementType` value.
fn assert_downcast_partition(scene: &ufbx::Scene) {
    for elem in &scene.elements {
        let e: &ufbx::Element = elem;
        let headers: [Option<*const ufbx::Element>; 42] = [
            ufbx::as_unknown(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_node(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_mesh(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_light(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_camera(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_bone(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_empty(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_line_curve(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_nurbs_curve(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_nurbs_surface(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_nurbs_trim_surface(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_nurbs_trim_boundary(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_procedural_geometry(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_stereo_camera(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_camera_switcher(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_marker(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_lod_group(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_skin_deformer(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_skin_cluster(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_blend_deformer(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_blend_channel(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_blend_shape(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_cache_deformer(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_cache_file(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_material(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_texture(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_video(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_shader(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_shader_binding(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_anim_stack(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_anim_layer(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_anim_value(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_anim_curve(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_display_layer(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_selection_set(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_selection_node(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_character(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_constraint(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_audio_layer(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_audio_clip(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_pose(e).map(|x| core::ptr::from_ref(&x.element)),
            ufbx::as_metadata_object(e).map(|x| core::ptr::from_ref(&x.element)),
        ];
        let matched: Vec<usize> = headers
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.map(|_| i))
            .collect();
        assert_eq!(
            matched.len(),
            1,
            "element {} type {:?}",
            e.element_id,
            e.type_
        );
        assert_eq!(matched[0], e.type_ as usize);
        assert!(core::ptr::eq(headers[matched[0]].expect("matched"), e));
    }
}

#[test]
fn load_cube_binary() {
    let original = load("maya_cube_7500_binary.fbx");
    let retained = original.clone();
    drop(original);

    assert!(!retained.nodes.is_empty(), "retained scene has no nodes");
    let mesh = retained.meshes.first().expect("cube mesh");
    assert_eq!(mesh.edges.len(), 12);
    assert!(mesh.edges.iter().any(|edge| (edge.a, edge.b) == (0, 1)));
    assert!(mesh.edges.iter().any(|edge| (edge.a, edge.b) == (3, 0)));
    assert_eq!(mesh.face_material.len(), mesh.num_faces);
    assert!(mesh.face_material.iter().all(|&material| material == 0));
    let part = mesh.material_parts.first().expect("cube material part");
    assert_eq!(part.face_indices.len(), mesh.num_faces);
    assert!(part
        .face_indices
        .iter()
        .enumerate()
        .all(|(index, &face)| face == index as u32));
    assert!(walk(&retained).is_finite());
    drop(retained);
}

/// Dynamic code-length repeats are rejected when their final run would exceed
/// the combined literal/length and distance symbol count.
#[test]
fn inflate_dynamic_codelen_repeat_overflow() {
    let cases: &[(u8, &[u8], isize)] = &[
        (
            16,
            b"\x78\x9c\x05\x80\x85\x0c\x00\x00\x00\xc0\xfc\xa1\x9f\xc3\x06\x05\xf5\x02\xfb",
            -18,
        ),
        (
            17,
            b"\x78\x9c\x05\xc0\xb1\x0c\x00\x00\x00\x00\x20\x7f\xe7\xbe\x26\x00\xfd\x00\xfd",
            -19,
        ),
        (
            18,
            b"\x78\x9c\x05\xc0\x81\x08\x00\x00\x00\x00\x20\x7f\xdf\x0d\x4e\x00\xf5\x00\xf5",
            -20,
        ),
    ];

    for &(repeat, source, expected) in cases {
        let input = ufbx::InflateInput {
            total_size: source.len(),
            data: source.as_ptr().cast(),
            data_size: source.len(),
            buffer: core::ptr::null_mut(),
            buffer_size: 0,
            read_fn: None,
            read_user: core::ptr::null_mut(),
            progress_cb: ufbx::RawProgressCb::default(),
            progress_interval_hint: 0,
            progress_size_before: 0,
            progress_size_after: 0,
            no_header: false,
            no_checksum: false,
            internal_fast_bits: 0,
        };
        let mut retain = ufbx::InflateRetain {
            initialized: false,
            data: [0; 1024],
        };
        let mut output = [0u8; 64];

        assert_eq!(
            ufbx::inflate(&mut output, &input, &mut retain),
            expected,
            "code-length repeat symbol {repeat}",
        );
    }
}

/// Fixed Huffman tables honor the caller-selected fast lookup width.
#[test]
fn inflate_static_huffman_fast_bits() {
    let source =
        b"\x78\x01\xcb\x48\xcd\xc9\xc9\x57\x48\xcb\xac\x48\x4d\x51\xc8\x28\x4d\x4b\xcb\x4d\xcc\x03\x00\x48\x6d\x07\x4a";
    let expected = b"hello fixed huffman";
    let input = ufbx::InflateInput {
        total_size: source.len(),
        data: source.as_ptr().cast(),
        data_size: source.len(),
        buffer: core::ptr::null_mut(),
        buffer_size: 0,
        read_fn: None,
        read_user: core::ptr::null_mut(),
        progress_cb: ufbx::RawProgressCb::default(),
        progress_interval_hint: 0,
        progress_size_before: 0,
        progress_size_after: 0,
        no_header: false,
        no_checksum: false,
        internal_fast_bits: 8,
    };
    let mut retain = ufbx::InflateRetain {
        initialized: false,
        data: [0; 1024],
    };
    let mut output = [0u8; 32];

    assert_eq!(
        ufbx::inflate(&mut output, &input, &mut retain),
        expected.len() as isize
    );
    assert_eq!(&output[..expected.len()], expected);
}

#[test]
fn load_cube_with_axis_conversion() {
    let data = read_data("maya_cube_7500_binary.fbx");
    let opts = LoadOpts {
        target_axes: ufbx::CoordinateAxes::left_handed_y_up(),
        handedness_conversion_axis: ufbx::MirrorAxis::X,
        ..Default::default()
    };
    let scene = ufbx::load_memory(&data, opts).expect("axis-converted load should succeed");
    assert!(walk(&scene).is_finite());
    assert_eq!(
        scene.metadata.handedness_conversion_axis,
        ufbx::MirrorAxis::X
    );
}

#[test]
fn load_cube_ascii() {
    assert!(load_and_walk("maya_cube_7500_ascii.fbx").is_finite());
}

/// Indexed `ByPolygon` attributes expand one repaired index across every
/// polygon vertex. Exercise both writable-local repair policies directly.
#[test]
fn load_indexed_by_polygon_invalid_index() {
    let source =
        std::string::String::from_utf8(read_data("synthetic_direct_by_polygon_7700_ascii.fbx"))
            .expect("ASCII fixture");
    let source = source.replacen(
        "ReferenceInformationType: \"Direct\"",
        "ReferenceInformationType: \"IndexToDirect\"",
        1,
    );
    let source = source.replacen(
        "\t\t}\n\t\tLayerElementUV: 0 {",
        "\t\t\tNormalsIndex: *2 {\n\t\t\t\ta: 0,99\n\t\t\t}\n\t\t}\n\t\tLayerElementUV: 0 {",
        1,
    );
    assert!(source.contains("NormalsIndex: *2"));

    for (handling, repaired) in [
        (ufbx::IndexErrorHandling::Clamp, 1),
        (ufbx::IndexErrorHandling::NoIndex, u32::MAX),
    ] {
        let scene = ufbx::load_memory(
            source.as_bytes(),
            LoadOpts {
                index_error_handling: handling,
                ..Default::default()
            },
        )
        .expect("indexed ByPolygon fixture");
        let mesh = scene.meshes.first().expect("mesh");
        let normal_indices = mesh.vertex_normal.indices.as_ref();
        assert_eq!(&normal_indices[..4], &[0, 0, 0, 0]);
        assert_eq!(
            &normal_indices[4..],
            &[repaired, repaired, repaired, repaired]
        );
    }
}

#[test]
fn load_line_curves() {
    for name in [
        "max_curve_line_7500_ascii.fbx",
        "max_curve_line_7500_binary.fbx",
    ] {
        let scene = load(name);
        assert_eq!(scene.line_curves.len(), 2);

        let mut index_counts = Vec::new();
        for line in &scene.line_curves {
            assert_eq!(line.segments.len(), 1);
            assert_eq!(line.segments[0].index_begin, 0);
            assert_eq!(
                line.segments[0].num_indices as usize,
                line.point_indices.len()
            );
            for &index in &line.point_indices {
                assert!((index as usize) < line.control_points.len());
            }
            index_counts.push(line.point_indices.len());
        }
        index_counts.sort_unstable();
        assert_eq!(index_counts, [7, 15]);
    }
}

/// A user-supplied boxed allocator drives every temp/result allocation through
/// the `allocator_imp_*` C-ABI callbacks, whose `user` pointer is the
/// `Box<Box<dyn AllocatorInterface>>` leaked by `Allocator::to_raw_mut`. This
/// covers the by-value leak: matching the variant through `&mut self` instead
/// leaks a one-word `&mut` pointee that the callbacks reinterpret as a
/// two-word fat box (out-of-bounds read, garbage vtable).
#[test]
fn load_with_boxed_allocator() {
    use std::alloc::{GlobalAlloc, Layout, System};

    struct CountingAllocator {
        allocs: usize,
    }
    impl ufbx::AllocatorInterface for CountingAllocator {
        fn alloc(&mut self, layout: Layout) -> *mut u8 {
            self.allocs += 1;
            // SAFETY: ufbx requests non-zero sizes, satisfying `alloc`.
            unsafe { System.alloc(layout) }
        }
        fn realloc(&mut self, ptr: *mut u8, old_layout: Layout, new_layout: Layout) -> *mut u8 {
            self.allocs += 1;
            // SAFETY: `ptr` came from this allocator with `old_layout`.
            unsafe { System.realloc(ptr, old_layout, new_layout.size()) }
        }
        fn free(&mut self, ptr: *mut u8, layout: Layout) {
            // SAFETY: `ptr` came from this allocator with `layout`.
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    let data = read_data("maya_cube_7500_binary.fbx");
    let mut opts = LoadOpts::default();
    opts.temp_allocator.allocator = ufbx::Allocator::Box(Box::new(CountingAllocator { allocs: 0 }));
    opts.result_allocator.allocator =
        ufbx::Allocator::Box(Box::new(CountingAllocator { allocs: 0 }));
    let scene = ufbx::load_memory(&data, opts).expect("boxed-allocator load should succeed");
    assert!(walk(&scene).is_finite());
}

#[test]
fn load_obj() {
    let data = read_data("blender_279_default.obj");
    let scene = ufbx::load_memory(
        &data,
        LoadOpts {
            retain_dom: true,
            ..Default::default()
        },
    )
    .expect("OBJ load with retained DOM");
    assert!(walk(&scene).is_finite());
    assert!(scene.metadata.creator.as_ref().is_empty());
    assert!(scene
        .dom_root
        .as_ref()
        .expect("fake OBJ DOM root")
        .name
        .as_ref()
        .is_empty());
}

/// Unknown content falls back to the final case-insensitive filename
/// extension.
#[test]
fn load_obj_from_filename_extension() {
    let scene = ufbx::load_memory(
        b"o empty\n",
        LoadOpts {
            filename: "archive.asset.OBJ".into(),
            ..Default::default()
        },
    )
    .expect("OBJ extension fallback");
    assert_eq!(scene.metadata.file_format, ufbx::FileFormat::Obj);
}

/// Pre-7000 binary: legacy `Takes` animation and the 6100-era element layout.
#[test]
fn load_legacy_6100_ascii() {
    assert!(load_and_walk("blender_279_ball_6100_ascii.fbx").is_finite());
}

/// Both modern and legacy readers repair a final polygon index whose FBX
/// end-of-face complement marker is missing in non-strict mode.
#[test]
fn load_repairs_non_negated_last_indices() {
    fn check(name: &str, needle: &[u8], replacement: &[u8], expected: u32) {
        assert_eq!(needle.len(), replacement.len());
        let original = load(name);
        let mut data = read_data(name);
        let offset = data
            .windows(needle.len())
            .position(|window| window == needle)
            .unwrap_or_else(|| panic!("missing final-index marker in {name}"));
        data[offset..offset + needle.len()].copy_from_slice(replacement);

        let scene = ufbx::load_memory(&data, LoadOpts::default())
            .unwrap_or_else(|error| panic!("failed to load modified {name}: {error:?}"));
        assert!(walk(&scene).is_finite());
        assert_eq!(scene.meshes.len(), original.meshes.len());
        for (actual, expected_mesh) in scene.meshes.iter().zip(&original.meshes) {
            assert_eq!(
                actual.vertex_indices.as_ref(),
                expected_mesh.vertex_indices.as_ref()
            );
            assert_eq!(actual.faces.len(), expected_mesh.faces.len());
            for (actual_face, expected_face) in actual.faces.iter().zip(&expected_mesh.faces) {
                assert_eq!(actual_face.index_begin, expected_face.index_begin);
                assert_eq!(actual_face.num_indices, expected_face.num_indices);
            }
        }
        assert!(scene
            .meshes
            .iter()
            .any(|mesh| mesh.vertex_indices.last().copied() == Some(expected)));
    }

    check(
        "maya_cube_7500_ascii.fbx",
        b",2,-5\n\t\t}",
        b",2, 4\n\t\t}",
        4,
    );
    check(
        "maya_cube_6100_ascii.fbx",
        b",2,-5\n\t\tEdges:",
        b",2, 4\n\t\tEdges:",
        4,
    );
}

/// Modern AllSame material mapping fills every face with the selected nonzero
/// material index.
#[cfg(not(miri))]
#[test]
fn load_nonzero_all_same_material() {
    let mut data = read_data("synthetic_empty_elements_7500_ascii.fbx");
    let materials = b"Materials: *1 {\n\t\t\t\ta: 0";
    let material_offset = data
        .windows(materials.len())
        .position(|window| window == materials)
        .expect("missing AllSame material array");
    data[material_offset + materials.len() - 1] = b'1';

    let connection = b"C: \"OO\",1,4\n";
    let connection_offset = data
        .windows(connection.len())
        .position(|window| window == connection)
        .expect("missing empty material connection anchor");
    data.splice(
        connection_offset + connection.len()..connection_offset + connection.len(),
        b"\tC: \"OO\",3,1907292239120\n".iter().copied(),
    );

    let scene = ufbx::load_memory(&data, LoadOpts::default())
        .expect("modified AllSame material scene should load");
    let mesh = scene
        .nodes
        .iter()
        .filter(|node| node.element.name.as_ref() == "pCube1")
        .find_map(|node| node.mesh.as_ref().filter(|mesh| mesh.num_faces > 0))
        .expect("missing pCube1 mesh");
    assert_eq!(mesh.materials.len(), 2);
    assert_eq!(mesh.face_material.len(), mesh.num_faces);
    assert!(mesh.face_material.iter().all(|&material| material == 1));
}

/// The pre-6000 reader retains a nonzero AllSame material index.
#[cfg(not(miri))]
#[test]
fn load_nonzero_all_same_material_legacy() {
    let scene = load("synthetic_legacy_nonzero_material_5800_ascii.fbx");
    let mesh = scene
        .find_node("Box01")
        .and_then(|node| node.mesh.as_ref())
        .expect("missing Box01 mesh");
    assert_eq!(mesh.materials.len(), 2);
    assert_eq!(mesh.face_material.as_ref(), [1]);
}

/// Legacy binary with one of nearly every node attribute type, and enough
/// compressed array data to drive the inflate fast path's 16-byte match copies
/// — including the deliberate over-read past the write cursor, which is how the
/// `copy_16_bytes` uninitialized-read bug surfaced. Miri's cost tracks inflated
/// bytes, so this is deliberately a mid-sized file rather than the largest one.
#[test]
fn load_attribute_zoo_6100_binary() {
    let scene = load("maya_node_attribute_zoo_6100_binary.fbx");
    assert_downcast_partition(&scene);
    assert!(walk(&scene).is_finite());
    let stereo = scene
        .stereo_cameras
        .first()
        .expect("attribute zoo has no stereo camera");
    let left = stereo
        .left
        .as_ref()
        .expect("stereo camera has no left camera");
    let right = stereo
        .right
        .as_ref()
        .expect("stereo camera has no right camera");
    assert_eq!(left.element.type_, ufbx::ElementType::Camera);
    assert_eq!(right.element.type_, ufbx::ElementType::Camera);
    assert_eq!(left.element.name.as_ref(), "StereoLeftShape");
    assert_eq!(right.element.name.as_ref(), "StereoRightShape");
    assert_ne!(left.element.element_id, right.element.element_id);
}

/// Finalized UV and color set lists retain every layer and their indexed data.
#[test]
fn load_uv_and_color_sets_6100_binary() {
    macro_rules! assert_vertex_attribute_header_eq {
        ($actual:expr, $expected:expr) => {{
            let actual = &$actual;
            let expected = &$expected;
            assert_eq!(actual.exists, expected.exists);
            assert_eq!(actual.values.data, expected.values.data);
            assert_eq!(actual.values.count, expected.values.count);
            assert_eq!(actual.indices.data, expected.indices.data);
            assert_eq!(actual.indices.count, expected.indices.count);
            assert_eq!(actual.value_reals, expected.value_reals);
            assert_eq!(actual.unique_per_vertex, expected.unique_per_vertex);
            assert_eq!(actual.values_w.data, expected.values_w.data);
            assert_eq!(actual.values_w.count, expected.values_w.count);
        }};
    }

    fn check(scene: &Scene, reversed_winding: bool) {
        assert!(walk(scene).is_finite());
        let mesh = scene.meshes.first().expect("missing mesh");
        let uv_names: Vec<&str> = mesh.uv_sets.iter().map(|set| set.name.as_ref()).collect();
        let color_names: Vec<&str> = mesh
            .color_sets
            .iter()
            .map(|set| set.name.as_ref())
            .collect();
        assert_eq!(uv_names, ["UVA", "UVB"]);
        assert_eq!(color_names, ["ColorA", "ColorB"]);
        for set in &mesh.uv_sets {
            assert_eq!(set.vertex_uv.value_reals, 2);
            assert_eq!(set.vertex_tangent.value_reals, 3);
            assert_eq!(set.vertex_bitangent.value_reals, 3);
        }
        for set in &mesh.color_sets {
            assert_eq!(set.vertex_color.value_reals, 4);
        }
        assert_eq!(mesh.reversed_winding, reversed_winding);
        let first_uv = &mesh.uv_sets[0];
        assert_vertex_attribute_header_eq!(mesh.vertex_uv, first_uv.vertex_uv);
        assert_vertex_attribute_header_eq!(mesh.vertex_bitangent, first_uv.vertex_bitangent);
        assert_vertex_attribute_header_eq!(mesh.vertex_tangent, first_uv.vertex_tangent);
        for edge in &mesh.edges {
            assert!(edge.a == u32::MAX || edge.a < mesh.num_indices as u32);
            assert!(edge.b == u32::MAX || edge.b < mesh.num_indices as u32);
        }
    }

    let scene = load("maya_uv_and_color_sets_6100_binary.fbx");
    check(&scene, false);

    let data = read_data("maya_uv_and_color_sets_6100_binary.fbx");
    let reversed = ufbx::load_memory(
        &data,
        LoadOpts {
            reverse_winding: true,
            ..Default::default()
        },
    )
    .expect("reverse-winding load should succeed");
    check(&reversed, true);
}

/// Legacy constraints use property connections in both directions.
#[test]
fn load_constraint_connections_6100_binary() {
    let scene = load("maya_constraint_zoo_6100_binary.fbx");
    assert_downcast_partition(&scene);
    assert!(walk(&scene).is_finite());

    assert!(scene.constraints.iter().any(|constraint| {
        constraint
            .element
            .connections_src
            .iter()
            .any(|conn| conn.src_prop.length > 0 && conn.dst.type_ == ufbx::ElementType::Node)
    }));
    assert!(scene.constraints.iter().any(|constraint| {
        constraint
            .element
            .connections_dst
            .iter()
            .any(|conn| conn.dst_prop.length > 0 && conn.src.type_ == ufbx::ElementType::Node)
    }));

    let parent = scene
        .constraints
        .iter()
        .find(|constraint| constraint.type_ == ufbx::ConstraintType::Parent)
        .expect("missing parent constraint");
    assert_eq!(
        parent
            .node
            .as_ref()
            .expect("parent constraint has no node")
            .element
            .name
            .as_ref(),
        "joint1",
    );
    assert_eq!(parent.targets.len(), 1);
    assert_eq!(parent.targets[0].node.element.name.as_ref(), "Parent");
    assert_eq!(parent.targets[0].weight, 1.0);

    let aim = scene
        .constraints
        .iter()
        .find(|constraint| {
            constraint.type_ == ufbx::ConstraintType::Aim
                && constraint
                    .node
                    .as_ref()
                    .is_some_and(|node| node.element.name.as_ref() == "joint2")
        })
        .expect("missing joint2 aim constraint");
    assert_eq!(aim.targets.len(), 1);
    assert_eq!(aim.targets[0].node.element.name.as_ref(), "Aim");
    assert_eq!(
        aim.aim_up_node
            .as_ref()
            .expect("aim constraint has no up node")
            .element
            .name
            .as_ref(),
        "Up",
    );
}

/// Smoothing masks are parsed into the temporary buffer and copied out, the
/// legacy flags are derived from them, and every normal weighting mode reads
/// the same mesh and mapping.
#[test]
fn load_smoothing_masks_and_weight_normals() {
    let scene = load("synthetic_smoothing_groups_high_bits_7400_binary.fbx");
    assert!(walk(&scene).is_finite());
    let mesh = scene.meshes.first().expect("missing mesh");
    assert_eq!(mesh.face_smoothing_mask.len(), mesh.num_faces);
    assert_eq!(mesh.face_smoothing.len(), mesh.num_faces);
    assert!(mesh.face_smoothing_mask.iter().any(|&mask| mask > 0xff));
    for (&mask, &smooth) in mesh.face_smoothing_mask.iter().zip(&mesh.face_smoothing) {
        assert_eq!(mask != 0, smooth);
    }

    let mut topo = vec![ufbx::TopoEdge::default(); mesh.num_indices];
    ufbx::compute_topology(mesh, &mut topo);
    let mut indices = vec![0u32; mesh.num_indices];
    let num_normals = ufbx::generate_normal_mapping(mesh, &topo, &mut indices, false);
    for weighting in [
        ufbx::NormalWeighting::Area,
        ufbx::NormalWeighting::Angle,
        ufbx::NormalWeighting::AngleAndArea,
        ufbx::NormalWeighting::Uniform,
    ] {
        let mut normals = vec![ufbx::Vec3::default(); num_normals];
        ufbx::compute_normals(
            mesh,
            &mesh.vertex_position,
            &indices,
            &mut normals,
            weighting,
        );
        for n in &normals {
            let len = (n.x * n.x + n.y * n.y + n.z * n.z) as f64;
            assert!((len - 1.0).abs() < 1e-5);
        }
    }

    let sub =
        ufbx::subdivide_mesh(mesh, 1, ufbx::SubdivideOpts::default()).expect("subdivision failed");
    assert_eq!(sub.face_smoothing_mask.len(), sub.num_faces);
}

/// Raw DOM strings that happen to be valid UTF-8 alias their blob.
#[test]
fn dom_raw_strings_report_valid_utf8() {
    let data = read_data("synthetic_smoothing_groups_high_bits_7400_binary.fbx");
    let opts = LoadOpts {
        retain_dom: true,
        ..Default::default()
    };
    let scene = ufbx::load_memory(&data, opts).expect("load with retain_dom");
    let mesh = scene.meshes.first().expect("missing mesh");
    let dom = mesh.element.dom_node.as_ref().expect("missing DOM node");
    let kind = dom.values.last().expect("missing object type");
    assert_eq!(kind.type_, ufbx::DomValueType::String);
    assert_eq!(kind.value_str.as_ref(), "Mesh");
    assert_eq!(kind.value_blob.as_ref(), b"Mesh");
}

/// Face-group IDs, parts, and derived mesh metrics are finalized together.
#[test]
fn load_face_group_ids_6100_ascii() {
    let scene = load("synthetic_face_group_id_6100_ascii.fbx");
    assert!(walk(&scene).is_finite());

    let node = scene
        .nodes
        .iter()
        .find(|node| node.element.name.as_ref() == "20 Sided")
        .expect("missing 20 Sided node");
    let mesh = node.mesh.as_ref().expect("20 Sided has no mesh");
    let expected = [
        (i32::MIN, 1usize),
        (-2000, 2),
        (-2, 1),
        (-1, 1),
        (0, 3),
        (1, 2),
        (2, 2),
        (10, 1),
        (20, 1),
        (30, 1),
        (40, 1),
        (50, 1),
        (3000, 2),
        (i32::MAX, 1),
    ];
    assert_eq!(mesh.face_groups.len(), expected.len());
    assert_eq!(mesh.face_group_parts.len(), expected.len());
    for ((group, part), &(id, num_faces)) in mesh
        .face_groups
        .iter()
        .zip(mesh.face_group_parts.iter())
        .zip(expected.iter())
    {
        assert_eq!(group.id, id);
        assert_eq!(part.num_faces, num_faces);
    }
    assert_eq!(mesh.num_faces, 20);
    assert_eq!(mesh.num_triangles, 20);
    assert_eq!(mesh.max_face_triangles, 1);
    assert_eq!(mesh.num_empty_faces, 0);
    assert_eq!(mesh.num_point_faces, 0);
    assert_eq!(mesh.num_line_faces, 0);
}

/// Shader-texture property prefixes are discovered from both explicit compound
/// properties and legacy names, then interned with a trailing separator.
#[test]
fn load_shader_texture_prefixes() {
    // Compile-shape regression: shader-property results borrow the owning
    // shader, while the property-name string is an independent lookup key.
    fn find_for_shader<'a>(
        shader: &'a ufbx::Shader,
        name: &str,
    ) -> (&'a str, &'a str, &'a [ufbx::ShaderPropBinding]) {
        (
            ufbx::find_shader_prop(shader, name),
            shader.find_shader_prop(name),
            ufbx::find_shader_prop_bindings(shader, name),
        )
    }

    fn check_prefix(scene: &ufbx::Scene, name: &str, expected: &str) {
        let mut num_prefixes = 0usize;
        let mut found_expected = false;
        for texture in &scene.textures {
            if let Some(shader) = texture.shader.as_ref() {
                let prefix: &str = shader.prop_prefix.as_ref();
                if !prefix.is_empty() {
                    assert!(prefix.len() > 1);
                    assert!(prefix.ends_with('|'));
                    found_expected |= prefix == expected;
                    num_prefixes += 1;
                }
            }
        }
        assert!(num_prefixes > 0, "{} has no shader-texture prefixes", name);
        assert!(found_expected, "{} is missing prefix {:?}", name, expected);
    }

    let legacy = load("max_texture_mapping_6100_binary.fbx");
    assert_downcast_partition(&legacy);
    let shader = legacy
        .shaders
        .iter()
        .find(|shader| {
            shader
                .bindings
                .iter()
                .any(|binding| !binding.prop_bindings.is_empty())
        })
        .expect("missing shader with property bindings");
    let binding = shader
        .bindings
        .iter()
        .find_map(|binding| binding.prop_bindings.first())
        .expect("missing shader property binding");
    let (free_prop, member_prop, bindings) = find_for_shader(shader, binding.shader_prop.as_ref());
    assert_eq!(free_prop, binding.material_prop.as_ref());
    assert_eq!(member_prop, free_prop);
    assert!(!bindings.is_empty());
    let (missing_free, missing_member, missing_bindings) =
        find_for_shader(shader, "__missing_shader_property__");
    assert!(missing_free.is_empty());
    assert_eq!(missing_member, missing_free);
    assert!(missing_bindings.is_empty());

    let material = legacy
        .materials
        .iter()
        .find(|material| !material.textures.is_empty())
        .expect("missing material with a property texture");
    let material_texture = &material.textures[0];
    let found = ufbx::find_prop_texture(material, material_texture.material_prop.as_ref())
        .expect("missing material property texture");
    assert!(std::ptr::eq(found, material_texture.texture.as_ref()));
    assert!(ufbx::find_prop_texture(material, "DefinitelyNotAProperty").is_none());

    let base_color = material
        .textures
        .iter()
        .find(|texture| texture.material_prop.as_ref() == "3dsMax|Parameters|base_color_map")
        .expect("missing base-color property texture");
    assert_eq!(base_color.shader_prop.as_ref(), "base_color");
    let mapped_base_color = material
        .pbr
        .base_color
        .texture
        .as_ref()
        .expect("PBR base color has no mapped texture");
    assert!(std::ptr::eq(
        mapped_base_color.as_ref(),
        base_color.texture.as_ref(),
    ));

    check_prefix(
        &legacy,
        "max_texture_mapping_6100_binary.fbx",
        "3dsMax|ai_bump2d Parameters/Connections|",
    );
    let color_tweak = (&legacy.textures)
        .into_iter()
        .find(|texture| {
            texture
                .shader
                .as_ref()
                .is_some_and(|shader| shader.shader_name.as_ref() == "ColorTweak")
        })
        .expect("missing ColorTweak shader texture");
    let shader = color_tweak
        .shader
        .as_ref()
        .expect("ColorTweak has no shader");
    let input = {
        let name = std::string::String::from("Input");
        ufbx::find_shader_texture_input(shader, &name).expect("missing Input")
    };
    let input_texture: &ufbx::Texture = input
        .texture
        .as_ref()
        .expect("Input has no texture")
        .as_ref();
    assert_eq!(input_texture.type_, ufbx::TextureType::File);
    assert_eq!(color_tweak.file_textures.len(), 1);
    assert!(std::ptr::eq(&color_tweak.file_textures[0], input_texture));

    // The OpenPBR ASCII fixture exercises the explicit Compound-property arm.
    // Stacked Borrows rejects its ASCII parser path before scene finalization,
    // so the ordinary integration corpus covers this arm while the legacy
    // binary arm runs under both Miri models.
    #[cfg(not(miri))]
    {
        let openpbr = load("max_openpbr_material_7700_ascii.fbx");
        check_prefix(
            &openpbr,
            "max_openpbr_material_7700_ascii.fbx",
            "3dsMax|parameters|",
        );

        // This ASCII fixture is the exact upstream oracle for multi-hop main
        // texture propagation and output-channel remapping.
        let graph = load("max_shadergraph_7700_ascii.fbx");
        let material = (&graph.materials)
            .into_iter()
            .find(|material| material.element.name.as_ref() == "Material #25")
            .expect("missing Material #25");
        let roughness = material
            .pbr
            .roughness
            .texture
            .as_ref()
            .expect("roughness has no texture");
        assert_eq!(roughness.file_textures.len(), 1);
        assert_eq!(
            roughness.file_textures[0].relative_filename.as_ref(),
            "textures\\checkerboard_ambient.png",
        );
        let shader = roughness.shader.as_ref().expect("roughness has no shader");
        let main = shader
            .main_texture
            .as_ref()
            .expect("roughness shader has no main texture");
        assert_eq!(shader.main_texture_output_index, 6);
        assert_eq!(main.element.name.as_ref(), "Map #30");
        let source = {
            let name = std::string::String::from("sourceMap");
            ufbx::find_shader_texture_input(shader, &name).expect("missing sourceMap input")
        };
        assert_eq!(source.texture_output_index, 6);
        assert_eq!(
            source
                .texture
                .as_ref()
                .expect("sourceMap has no texture")
                .element
                .name
                .as_ref(),
            "Map #30",
        );
    }
}

// -- Scene features exercised on load

/// LOD groups derive their level count from the first instance's children,
/// then combine zero-initialized defaults with threshold and display props.
#[test]
fn load_lod_groups() {
    fn close(actual: ufbx::Real, expected: f32) {
        let expected = expected as ufbx::Real;
        assert!(
            (actual - expected).abs() <= 0.00001f32 as ufbx::Real,
            "{actual:?} != {expected:?}",
        );
    }

    fn get<'a>(scene: &'a ufbx::Scene, name: &str) -> (&'a ufbx::Node, &'a ufbx::LodGroup) {
        let node = scene
            .find_node(name)
            .unwrap_or_else(|| panic!("missing {name}"));
        assert_eq!(node.attrib_type, ufbx::ElementType::LodGroup);
        let attrib = node.attrib.as_ref().expect("LOD node has no attrib");
        let lod = ufbx::as_lod_group(attrib.as_ref()).expect("attrib is not LodGroup");
        assert_eq!(lod.element.type_, ufbx::ElementType::LodGroup);
        let listed = scene
            .lod_groups
            .iter()
            .find(|candidate| core::ptr::eq(&candidate.element, attrib.as_ref()))
            .expect("LOD group missing from typed scene list");
        assert!(core::ptr::eq(lod, listed.as_ref()));
        assert!(ufbx::as_skin_deformer(attrib.as_ref()).is_none());
        (node, lod)
    }

    let scene = load("maya_lod_group_7500_binary.fbx");
    assert_downcast_partition(&scene);
    assert_eq!(scene.lod_groups.len(), 2);
    assert!(ufbx::as_lod_group(&scene.root_node.element).is_none());

    let (node1, lod1) = get(&scene, "LOD_Group_1");
    assert_eq!(node1.children.len(), 3);
    assert_eq!(lod1.element.instances.len(), 1);
    assert_eq!(lod1.element.instances[0].children.len(), 3);
    assert_eq!(lod1.lod_levels.len(), 3);
    assert!(lod1.relative_distances);
    assert!(!lod1.use_distance_limit);
    assert!(!lod1.ignore_parent_transform);
    close(lod1.distance_limit_min, -100.0);
    close(lod1.distance_limit_max, 100.0);
    for (level, distance) in lod1.lod_levels.iter().zip([100.0, 64.0, 32.0]) {
        assert_eq!(level.display, ufbx::LodDisplay::UseLod);
        close(level.distance, distance);
    }

    let (node2, lod2) = get(&scene, "LOD_Group_2");
    assert_eq!(node2.children.len(), 3);
    assert_eq!(lod2.element.instances.len(), 1);
    assert_eq!(lod2.element.instances[0].children.len(), 3);
    assert_eq!(lod2.lod_levels.len(), 3);
    assert!(!lod2.relative_distances);
    assert!(!lod2.use_distance_limit);
    assert!(lod2.ignore_parent_transform);
    close(lod2.distance_limit_min, -100.0);
    close(lod2.distance_limit_max, 100.0);
    let expected = [
        (0.0, ufbx::LodDisplay::UseLod),
        (4.520276, ufbx::LodDisplay::Show),
        (18.081102, ufbx::LodDisplay::Hide),
    ];
    for (level, (distance, display)) in lod2.lod_levels.iter().zip(expected) {
        assert_eq!(level.display, display);
        close(level.distance, distance);
    }
}

/// Selection-node vertex, edge and face lists are validated against their
/// target mesh before the scene publishes them.
#[test]
fn load_selection_sets() {
    let scene = load("max_selection_sets_6100_binary.fbx");
    assert_downcast_partition(&scene);
    assert_eq!(scene.selection_sets.len(), 9);
    assert_eq!(scene.selection_nodes.len(), 9);

    let mut seen = 0u16;
    for set in &scene.selection_sets {
        let downcast_set = ufbx::as_selection_set(&set.element).expect("selection set downcast");
        assert!(core::ptr::eq(downcast_set, set));
        assert_eq!(downcast_set.nodes.len(), set.nodes.len());
        assert!(ufbx::as_selection_node(&set.element).is_none());

        assert_eq!(set.nodes.len(), 1);
        let selection = &set.nodes[0];
        let downcast_node =
            ufbx::as_selection_node(&selection.element).expect("selection node downcast");
        assert!(core::ptr::eq(downcast_node, selection));
        assert_eq!(downcast_node.faces.as_ref(), selection.faces.as_ref());
        assert!(ufbx::as_selection_set(&selection.element).is_none());

        let mesh = selection
            .target_mesh
            .as_ref()
            .expect("selection has no mesh");
        assert!(selection.target_node.is_some());

        let (bit, include_node, vertices, edges, faces): (u16, bool, &[u32], &[u32], &[u32]) =
            match set.element.name.as_ref() {
                "ObjectCube" => (1 << 0, true, &[], &[], &[]),
                "Box001_TopVerts_Vertex" => (1 << 1, false, &[4, 5, 6, 7], &[], &[]),
                "Box001_BottomVerts_Vertex" => (1 << 2, false, &[0, 1, 2, 3], &[], &[]),
                "Box001_TopEdges_Edge" => (1 << 3, false, &[], &[5, 6, 8, 9], &[]),
                "Box001_BottomEdges_Edge" => (1 << 4, false, &[], &[0, 1, 3, 4], &[]),
                "Box001_TopFace_Face" => (1 << 5, false, &[], &[], &[2, 3]),
                "Box001_SideFaces_Face" => (1 << 6, false, &[], &[], &[4, 5, 6, 7, 8, 9, 10, 11]),
                "Box001_BottomFace_Face" => (1 << 7, false, &[], &[], &[0, 1]),
                "Box001_FullCube_Face" => (
                    1 << 8,
                    false,
                    &[],
                    &[],
                    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
                ),
                name => panic!("unexpected selection set {name:?}"),
            };

        assert_eq!(selection.include_node, include_node);
        assert_eq!(selection.vertices.as_ref(), vertices);
        assert_eq!(selection.edges.as_ref(), edges);
        assert_eq!(selection.faces.as_ref(), faces);
        assert!(vertices.iter().all(|&ix| (ix as usize) < mesh.num_vertices));
        assert!(edges.iter().all(|&ix| (ix as usize) < mesh.num_edges));
        assert!(faces.iter().all(|&ix| (ix as usize) < mesh.num_faces));
        assert_eq!(seen & bit, 0, "duplicate selection set");
        seen |= bit;
    }
    assert_eq!(seen, (1 << 9) - 1);
}

/// Skin deformers: clusters, weights and the bind-pose matrices.
#[test]
fn load_skinned() {
    let scene = load("blender_293_half_skinned_7400_binary.fbx");
    assert_downcast_partition(&scene);
    assert!(!scene.skin_deformers.is_empty());
    assert!(!scene.skin_clusters.is_empty());
    let mut acc = 0.0f64;
    for skin in &scene.skin_deformers {
        let downcast = ufbx::as_skin_deformer(&skin.element).expect("skin downcast");
        assert!(core::ptr::eq(downcast, skin));
        assert!(ufbx::as_skin_cluster(&skin.element).is_none());
        acc += downcast.dq_weights.len() as f64;
        for cluster in &skin.clusters {
            let downcast = ufbx::as_skin_cluster(&cluster.element).expect("cluster downcast");
            assert!(core::ptr::eq(downcast, cluster));
            assert!(ufbx::as_skin_deformer(&cluster.element).is_none());
            acc += downcast.weights.len() as f64;
            assert!(cluster.bone_node.is_some());
            acc += cluster.weights.len() as f64;
            for w in &cluster.weights {
                acc += *w as f64;
            }
        }
        for i in 0..skin.vertices.len() {
            let v = skin.vertices[i];
            acc += v.num_weights as f64;
        }
    }
    assert!(acc.is_finite());
}

/// Blend shapes: channels, keyframes and per-shape offsets.
#[test]
fn load_blend_shapes() {
    let scene = load("blender_279_shape_weights_7400_binary.fbx");
    assert!(!scene.blend_deformers.is_empty());
    assert!(!scene.blend_channels.is_empty());
    assert!(!scene.blend_shapes.is_empty());
    let mut acc = 0.0f64;
    for deformer in &scene.blend_deformers {
        let downcast = ufbx::as_blend_deformer(&deformer.element).expect("blend deformer downcast");
        assert!(core::ptr::eq(downcast, deformer));
        assert!(ufbx::as_blend_channel(&deformer.element).is_none());
        acc += downcast.channels.len() as f64;
        for channel in &deformer.channels {
            let downcast =
                ufbx::as_blend_channel(&channel.element).expect("blend channel downcast");
            assert!(core::ptr::eq(downcast, channel));
            assert!(ufbx::as_blend_shape(&channel.element).is_none());
            acc += downcast.target_shape.is_some() as u8 as f64;
            acc += channel.weight as f64;
            for keyframe in &channel.keyframes {
                let shape: &ufbx::BlendShape = keyframe.shape.as_ref();
                let downcast = ufbx::as_blend_shape(&shape.element).expect("blend shape downcast");
                assert!(core::ptr::eq(downcast, shape));
                assert!(ufbx::as_blend_deformer(&shape.element).is_none());
                acc += downcast.offset_weights.len() as f64;
                acc += keyframe.target_weight as f64;
                acc += shape.num_offsets as f64;
            }
        }
    }
    assert!(acc.is_finite());
}

/// Instancing: one attribute shared by several nodes (element/node back-refs).
#[test]
fn load_instancing() {
    let scene = load("blender_293_instancing_7400_binary.fbx");
    let mut acc = 0.0f64;
    for mesh in &scene.meshes {
        acc += mesh.element.instances.len() as f64;
    }
    assert!(acc > 0.0);
}

/// Legacy geometry transforms can be baked into each independently instanced
/// mesh without helper nodes.
#[test]
fn load_geometry_transform_modify() {
    let name = "max_geometry_transform_instances_6100_binary.fbx";
    let data = read_data(name);
    let scene = ufbx::load_memory(
        &data,
        LoadOpts {
            geometry_transform_handling: ufbx::GeometryTransformHandling::ModifyGeometry,
            ..Default::default()
        },
    )
    .unwrap_or_else(|e| panic!("failed to load {}: {:?}", name, e));

    assert_eq!(scene.meshes.len(), 4);
    assert_eq!(scene.nodes.len(), 5);
    let vertex = scene.meshes[0]
        .vertices
        .first()
        .expect("mesh has no vertices");
    let epsilon = 0.0001f32 as ufbx::Real;
    assert!((vertex.x - 30.0).abs() <= epsilon);
    assert!((vertex.y + 10.0).abs() <= epsilon);
    assert!((vertex.z + 10.0).abs() <= epsilon);
    for node in scene.nodes.iter().skip(1) {
        assert!(!node.has_geometry_transform);
        assert!(node.mesh.is_some());
        assert!(!node.is_geometry_transform_helper);
        assert!(node.geometry_transform_helper.is_none());
    }
}

/// Mesh connection fetches advance only after scanning the current element:
/// materials stop at the first instance hit, while legacy deformers continue
/// through a geometry-transform helper to its parent.
#[test]
fn mesh_connection_fetches_follow_typed_node_walk() {
    let scene = load("max_instanced_material_7700_binary.fbx");
    let red = scene.find_node("Red").expect("missing Red node");
    let green = scene.find_node("Green").expect("missing Green node");
    let blue = scene.find_node("Blue").expect("missing Blue node");
    let mesh = green.mesh.as_ref().expect("Green has no mesh");
    assert!(core::ptr::eq(
        mesh.as_ref(),
        red.mesh.as_ref().expect("Red has no mesh").as_ref()
    ));
    assert!(core::ptr::eq(
        mesh.as_ref(),
        blue.mesh.as_ref().expect("Blue has no mesh").as_ref()
    ));
    for (node, material) in [(red, "RedMat"), (green, "GreenMat"), (blue, "BlueMat")] {
        assert_eq!(node.materials.len(), 1);
        assert_eq!(node.materials[0].element.name.as_ref(), material);
    }
    assert_eq!(mesh.materials.len(), 1);
    assert_eq!(mesh.materials[0].element.name.as_ref(), "GreenMat");

    let name = "max_transformed_skin_6100_binary.fbx";
    let data = read_data(name);
    let scene = ufbx::load_memory(
        &data,
        LoadOpts {
            geometry_transform_handling: ufbx::GeometryTransformHandling::HelperNodes,
            ..Default::default()
        },
    )
    .unwrap_or_else(|e| panic!("failed to load {}: {:?}", name, e));
    let parent = scene.find_node("Box001").expect("missing Box001");
    assert!(parent.mesh.is_none());
    let helper = parent
        .geometry_transform_helper
        .as_ref()
        .expect("missing geometry-transform helper");
    assert!(helper.is_geometry_transform_helper);
    let mesh = helper.mesh.as_ref().expect("helper has no mesh");
    assert!(!mesh.skin_deformers.is_empty());
    assert_eq!(mesh.all_deformers.len(), 1);
    let skin = &mesh.skin_deformers[0];
    assert!(core::ptr::eq(&mesh.all_deformers[0], &skin.element));
}

/// Helper-node inherit handling follows parent, scale-helper and
/// inherit-scale-node links while composing transforms.
#[test]
fn load_scale_helpers() {
    fn close_vec3(actual: ufbx::Vec3, expected: [f32; 3]) {
        let expected = expected.map(|v| v as ufbx::Real);
        let epsilon = 0.00001f32 as ufbx::Real;
        assert!((actual.x - expected[0]).abs() <= epsilon);
        assert!((actual.y - expected[1]).abs() <= epsilon);
        assert!((actual.z - expected[2]).abs() <= epsilon);
    }

    let name = "maya_static_no_inherit_scale_7700_ascii.fbx";
    let data = read_data(name);
    let scene = ufbx::load_memory(
        &data,
        LoadOpts {
            inherit_mode_handling: ufbx::InheritModeHandling::HelperNodes,
            ..Default::default()
        },
    )
    .unwrap_or_else(|e| panic!("failed to load {}: {:?}", name, e));

    let joint1 = scene.find_node("joint1").expect("missing joint1");
    let helper1 = joint1.scale_helper.as_ref().expect("joint1 has no helper");
    close_vec3(helper1.local_transform.scale, [2.0, 2.0, 2.0]);
    close_vec3(
        ufbx::matrix_to_transform(&helper1.node_to_world).translation,
        [0.0, 0.0, 0.0],
    );
    close_vec3(joint1.local_transform.scale, [1.0, 1.0, 1.0]);

    let joint2 = scene.find_node("joint2").expect("missing joint2");
    let helper2 = joint2.scale_helper.as_ref().expect("joint2 has no helper");
    close_vec3(helper2.local_transform.scale, [1.0, 2.0, 2.0]);
    close_vec3(
        ufbx::matrix_to_transform(&helper2.node_to_world).translation,
        [0.0, 8.0, 0.0],
    );
    close_vec3(joint2.local_transform.scale, [1.0, 1.0, 1.0]);

    let joint3 = scene.find_node("joint3").expect("missing joint3");
    assert!(joint3.scale_helper.is_none());
    close_vec3(
        ufbx::matrix_to_transform(&joint3.node_to_world).translation,
        [0.0, 12.0, 0.0],
    );
}

/// Embedded textures: the base64/binary blob path and video elements.
#[test]
fn load_embedded_textures() {
    let scene = load("max2009_cube_texture_6100_binary.fbx");
    assert!(!scene.textures.is_empty());
    assert!(!scene.videos.is_empty());
    assert!(scene
        .textures
        .iter()
        .any(|texture| !texture.content.is_empty()));
    let mut acc = 0.0f64;
    for texture in &scene.textures {
        let downcast = ufbx::as_texture(&texture.element).expect("texture downcast");
        assert!(core::ptr::eq(downcast, texture));
        assert_eq!(downcast.uv_to_texture.m23, texture.uv_to_texture.m23);
        assert!(ufbx::as_video(&texture.element).is_none());
        acc += texture.content.len() as f64;
        acc += texture.filename.as_ref().len() as f64;
    }
    for video in &scene.videos {
        let downcast = ufbx::as_video(&video.element).expect("video downcast");
        assert!(core::ptr::eq(downcast, video));
        assert_eq!(downcast.content.len(), video.content.len());
        assert!(ufbx::as_texture(&video.element).is_none());
        acc += video.content.len() as f64;
    }
    assert!(acc.is_finite());
}

/// ASCII base64 payloads retain their ordered decoded string parts, including
/// the empty-content case.
#[test]
fn load_embedded_content_ascii() {
    let mut data = read_data("synthetic_base64_parse_7700_ascii.fbx");
    let hello = b"Content: , \"SGVsbG8gd29ybGQ=\"";
    let split_hello = b"Content: , \"SGVsbG8g\", \"d29ybGQ=\"";
    let begin = data
        .windows(hello.len())
        .position(|window| window == hello)
        .expect("missing Hello content");
    data.splice(begin..begin + hello.len(), split_hello.iter().copied());
    let scene =
        ufbx::load_memory(&data, LoadOpts::default()).expect("split ASCII content should load");

    fn content<'a>(scene: &'a Scene, name: &str) -> &'a [u8] {
        &scene
            .videos
            .iter()
            .find(|video| video.element.name.as_ref() == name)
            .unwrap_or_else(|| panic!("missing video {name:?}"))
            .content
    }

    assert_eq!(content(&scene, "Hello"), b"Hello world");
    assert_eq!(content(&scene, "Ufbx"), b"Hello ufbx");
    assert_eq!(content(&scene, "World"), b"Hello world!");
    assert_eq!(content(&scene, "Empty"), b"");
}

/// Layered textures retain the checked source texture Ref while deriving the
/// blend mode and alpha from that same texture's properties.
#[test]
fn load_texture_layers() {
    let scene = load("maya_texture_layers_7500_binary.fbx");
    let node = scene.find_node("pCube1").expect("missing pCube1");
    let mesh = node.mesh.as_ref().expect("pCube1 has no mesh");
    assert_eq!(mesh.materials.len(), 1);
    let material: &ufbx::Material = &mesh.materials[0];
    let downcast_material = ufbx::as_material(&material.element).expect("material downcast");
    assert!(core::ptr::eq(downcast_material, material));
    assert_eq!(downcast_material.textures.len(), material.textures.len());
    assert!(ufbx::as_texture(&material.element).is_none());
    assert!(ufbx::as_video(&material.element).is_none());

    let layered = material
        .fbx
        .diffuse_color
        .texture
        .as_ref()
        .expect("diffuse color has no layered texture");
    let downcast_texture = ufbx::as_texture(&layered.element).expect("layered texture downcast");
    assert!(core::ptr::eq(downcast_texture, layered.as_ref()));
    assert_eq!(
        downcast_texture.uv_to_texture.m23,
        layered.uv_to_texture.m23
    );
    assert!(ufbx::as_material(&layered.element).is_none());
    assert!(ufbx::as_video(&layered.element).is_none());
    assert_eq!(layered.type_, ufbx::TextureType::Layered);

    let expected = [
        (
            ufbx::BlendMode::Multiply,
            0.75,
            "textures\\checkerboard_weight.png",
        ),
        (
            ufbx::BlendMode::Over,
            0.5,
            "textures\\checkerboard_diffuse.png",
        ),
        (
            ufbx::BlendMode::Additive,
            1.0,
            "textures\\checkerboard_ambient.png",
        ),
    ];
    assert_eq!(layered.layers.len(), expected.len());
    assert_eq!(layered.file_textures.len(), expected.len());
    for (index, (layer, &(mode, alpha, filename))) in
        layered.layers.iter().zip(expected.iter()).enumerate()
    {
        assert_eq!(layer.blend_mode, mode);
        assert_eq!(layer.alpha as f64, alpha);
        assert_eq!(layer.texture.relative_filename.as_ref(), filename);
        assert!(core::ptr::eq(
            layer.texture.as_ref(),
            &layered.file_textures[index]
        ));
    }
}

// -- Post-load APIs
//
// Each allocates its own result buffers through the same allocator machinery as
// a load, so they need to be visited separately from any scene walk.

/// Curve evaluation, whole-scene evaluation and baking, plus the interpolation
/// modes that make the curve evaluator take every branch.
#[test]
fn evaluate_and_bake_animation() {
    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() <= 1.0e-12,
            "expected {expected}, got {actual}"
        );
    }

    let scene = load("maya_interpolation_modes_7500_binary.fbx");
    assert!(!scene.anim_stacks.is_empty());

    let mut acc = 0.0f64;
    for curve in &scene.anim_curves {
        for t in [0.0, 0.25, 0.5, 1.0, 100.0] {
            acc += ufbx::evaluate_curve(curve, t, 0.0) as f64;
        }
    }

    // Whole-scene evaluation: allocates and populates a second scene.
    let anim = &scene.anim;
    assert!(anim.time_begin > 0.0);
    assert!(anim.time_end > anim.time_begin);
    let evaluated =
        ufbx::evaluate_scene(&scene, anim, 0.5, Default::default()).expect("evaluate_scene failed");
    assert_eq!(evaluated.anim_values.len(), scene.anim_values.len());
    let mut saw_curve_axis = [false; 3];
    let mut saw_no_curves = false;
    for (source, translated) in scene.anim_values.iter().zip(&evaluated.anim_values) {
        saw_no_curves |= source.curves.iter().all(Option::is_none);
        for (axis, (source_curve, translated_curve)) in
            source.curves.iter().zip(&translated.curves).enumerate()
        {
            match (source_curve, translated_curve) {
                (None, None) => {}
                (Some(source_curve), Some(translated_curve)) => {
                    saw_curve_axis[axis] = true;
                    assert_eq!(
                        translated_curve.element.element_id,
                        source_curve.element.element_id
                    );
                    let listed = &evaluated.anim_curves[translated_curve.element.typed_id as usize];
                    assert!(core::ptr::eq(translated_curve.as_ref(), listed));
                    let key = translated_curve
                        .keyframes
                        .last()
                        .expect("translated animation curve has no keyframes");
                    acc += key.value as f64;
                }
                _ => panic!("translated animation curve nullability changed"),
            }
        }
    }
    assert!(saw_curve_axis.iter().any(|&seen| seen));
    assert!(saw_no_curves);
    acc += walk(&evaluated);

    // Baking: resamples every animated property into keyframe lists.
    let baked = ufbx::bake_anim(&scene, anim, Default::default()).expect("bake_anim failed");
    close(baked.playback_time_begin, anim.time_begin);
    close(baked.playback_time_end, anim.time_end);
    close(baked.playback_duration, anim.time_end - anim.time_begin);
    for node in &baked.nodes {
        for key in &node.translation_keys {
            acc += key.value.x as f64;
        }
        for key in &node.rotation_keys {
            acc += key.value.w as f64;
        }
    }

    // Trimming shifts baked key times while retaining the source playback span.
    let trimmed = ufbx::bake_anim(
        &scene,
        anim,
        ufbx::BakeOpts {
            trim_start_time: true,
            ..Default::default()
        },
    )
    .expect("trimmed bake_anim failed");
    close(trimmed.playback_time_begin, anim.time_begin);
    close(trimmed.playback_time_end, anim.time_end);
    close(trimmed.playback_duration, anim.time_end - anim.time_begin);

    let (keys, trimmed_keys) = baked
        .nodes
        .iter()
        .zip(&trimmed.nodes)
        .find_map(|(node, trimmed_node)| {
            (!node.translation_keys.is_empty()
                && node.element_id == trimmed_node.element_id
                && node.translation_keys.len() == trimmed_node.translation_keys.len())
            .then_some((
                node.translation_keys.as_ref(),
                trimmed_node.translation_keys.as_ref(),
            ))
        })
        .expect("fixture has no matching baked translation keys");
    close(keys.first().unwrap().time, anim.time_begin);
    close(keys.last().unwrap().time, anim.time_end);
    close(trimmed_keys.first().unwrap().time, 0.0);
    close(
        trimmed_keys.last().unwrap().time,
        anim.time_end - anim.time_begin,
    );
    assert!(acc.is_finite());
}

/// Generated baked lookup wrappers return entries owned by the baked header,
/// while the node/element arguments are lookup keys with independent borrows.
/// The calls deliberately pass `&mut` where the wrappers take `&`: that is the
/// ufbx-rust 0.11.2 call shape (COMPAT.md §2), kept here so the reborrow
/// coercion that keeps drop-in callers compiling is checked by the build.
#[test]
#[allow(clippy::unnecessary_mut_passed)]
fn public_baked_finders_from_owned_header() {
    let scene = load("maya_cube_7500_binary.fbx");
    let source_node: &ufbx::Node = scene
        .nodes
        .first()
        .expect("cube scene has no node")
        .as_ref();

    // SAFETY: `Node`/`Element` are C-compatible arena headers with no destructor
    // or ownership-bearing fields. The copied headers' stored references keep
    // pointing into `scene`, which stays live for the complete test. All-zero is
    // valid for the baked result records: their lists are null/empty pointer-count
    // pairs and every other field is a scalar, boolean, or float.
    let (node_key, element_key, mut baked_node, mut baked_element, mut bake): (
        ufbx::Node,
        ufbx::Element,
        ufbx::BakedNode,
        ufbx::BakedElement,
        ufbx::BakedAnim,
    ) = unsafe {
        (
            std::ptr::read(source_node),
            std::ptr::read(&source_node.element),
            std::mem::MaybeUninit::zeroed().assume_init(),
            std::mem::MaybeUninit::zeroed().assume_init(),
            std::mem::MaybeUninit::zeroed().assume_init(),
        )
    };

    baked_node.typed_id = source_node.element.typed_id;
    baked_node.element_id = source_node.element.element_id;
    baked_element.element_id = source_node.element.element_id;
    bake.nodes.data = &baked_node;
    bake.nodes.count = 1;
    bake.elements.data = &baked_element;
    bake.elements.count = 1;

    let found = ufbx::find_baked_node_by_typed_id(&mut bake, baked_node.typed_id)
        .expect("baked node by typed ID");
    assert!(std::ptr::eq(found, &baked_node));

    let found = {
        let mut key = node_key;
        ufbx::find_baked_node(&mut bake, &mut key).expect("baked node by node")
    };
    assert!(std::ptr::eq(found, &baked_node));

    let found = ufbx::find_baked_element_by_element_id(&mut bake, baked_element.element_id)
        .expect("baked element by element ID");
    assert!(std::ptr::eq(found, &baked_element));

    let found = {
        let mut key = element_key;
        ufbx::find_baked_element(&mut bake, &mut key).expect("baked element by element")
    };
    assert!(std::ptr::eq(found, &baked_element));
}

/// The baked finders take shared references (COMPAT.md §2): a `BakedAnimRoot`
/// deref is a valid argument, results may be held simultaneously, and the
/// 0.11.2 `&mut` call shape still compiles through reborrow coercion
/// (`public_baked_finders_from_owned_header` above passes `&mut bake`).
#[test]
fn baked_finders_shared_borrow() {
    let scene = load("maya_scale_no_inherit_step_7700_ascii.fbx");
    let baked = ufbx::bake_anim(&scene, &scene.anim, Default::default()).expect("bake_anim failed");
    let bake: &ufbx::BakedAnim = &baked;

    let first = baked.nodes.first().expect("bake has no nodes");
    let last = baked.nodes.last().expect("bake has no nodes");
    let node: &ufbx::Node = scene
        .nodes
        .iter()
        .find(|n| n.element.typed_id == first.typed_id)
        .expect("baked node has no source node")
        .as_ref();

    let by_first_id =
        ufbx::find_baked_node_by_typed_id(bake, first.typed_id).expect("first baked node");
    let by_last_id =
        ufbx::find_baked_node_by_typed_id(bake, last.typed_id).expect("last baked node");
    let by_node = ufbx::find_baked_node(bake, node).expect("baked node by node");
    let by_missing_id = ufbx::find_baked_node_by_typed_id(bake, u32::MAX);
    let by_missing_element = ufbx::find_baked_element_by_element_id(bake, u32::MAX);
    let by_element = baked.elements.first().map(|elem| {
        let source: &ufbx::Element = scene
            .elements
            .iter()
            .find(|e| e.element_id == elem.element_id)
            .expect("baked element has no source element")
            .as_ref();
        let by_id = ufbx::find_baked_element_by_element_id(bake, elem.element_id)
            .expect("baked element by id");
        let by_elem = ufbx::find_baked_element(bake, source).expect("baked element by element");
        assert!(std::ptr::eq(by_id, elem));
        assert!(std::ptr::eq(by_elem, elem));
        by_elem
    });

    // Every result is still live here while `bake` is shared.
    assert!(std::ptr::eq(by_first_id, first));
    assert!(std::ptr::eq(by_last_id, last));
    assert!(std::ptr::eq(by_node, first));
    assert!(by_missing_id.is_none());
    assert!(by_missing_element.is_none());
    if let Some(elem) = by_element {
        assert_eq!(elem.element_id, baked.elements[0].element_id);
    }
}

/// Animated layer weights are evaluated through the layer's own anim-value
/// reference before the layer is blended into each output property.
#[test]
fn bake_animated_layer_weight() {
    let scene = load("maya_anim_layer_anim_7700_ascii.fbx");
    assert!(scene
        .anim_layers
        .iter()
        .any(|layer| layer.weight_is_animated && layer.blended));

    let baked = ufbx::bake_anim(
        &scene,
        &scene.anim,
        ufbx::BakeOpts {
            resample_rate: 24.0,
            ..Default::default()
        },
    )
    .expect("bake_anim failed");
    assert_eq!(baked.nodes.len(), 1);
    assert_eq!(baked.nodes[0].translation_keys.len(), 25);
    assert_eq!(baked.nodes[0].rotation_keys.len(), 25);
    assert_eq!(baked.nodes[0].scale_keys.len(), 25);
}

/// Baking helper-node inherit modes follows parent, scale-helper and
/// inherit-scale-node references while scheduling dependent sibling nodes.
#[test]
fn bake_scale_helpers() {
    fn close(actual: ufbx::Real, expected: f32) {
        let expected = expected as ufbx::Real;
        assert!((actual - expected).abs() <= 0.00001f32 as ufbx::Real);
    }

    let name = "maya_scale_no_inherit_step_7700_ascii.fbx";
    let data = read_data(name);
    let scene = ufbx::load_memory(
        &data,
        LoadOpts {
            inherit_mode_handling: ufbx::InheritModeHandling::HelperNodes,
            ..Default::default()
        },
    )
    .unwrap_or_else(|e| panic!("failed to load {}: {:?}", name, e));

    let joint1 = scene.find_node("joint1").expect("missing joint1");
    let helper = joint1.scale_helper.as_ref().expect("joint1 has no helper");
    let joint2 = scene.find_node("joint2").expect("missing joint2");
    let baked = ufbx::bake_anim(&scene, &scene.anim, Default::default()).expect("bake_anim failed");

    let helper_keys = baked
        .nodes
        .iter()
        .find(|node| node.typed_id == helper.element.typed_id)
        .expect("helper was not baked")
        .scale_keys
        .as_ref();
    let joint2_keys = baked
        .nodes
        .iter()
        .find(|node| node.typed_id == joint2.element.typed_id)
        .expect("joint2 was not baked")
        .translation_keys
        .as_ref();

    assert_eq!(helper_keys.len(), 6);
    close(helper_keys[0].value.x, 2.0);
    close(helper_keys[5].value.x, 5.0);
    assert_eq!(joint2_keys.len(), 6);
    close(joint2_keys[0].value.x, 10.0);
    close(joint2_keys[5].value.x, 25.0);
}

/// NURBS: basis evaluation and curve tessellation into a line curve.
#[test]
fn tessellate_nurbs_curve() {
    fn check_line(curve: &ufbx::NurbsCurve, line: &ufbx::LineCurve, num_sub: usize) {
        let num_spans = curve.basis.spans.len();
        let num_indices = num_spans + (num_spans - 1) * (num_sub - 1);
        let is_open = curve.basis.topology == ufbx::NurbsTopology::Open;
        let num_vertices = num_indices - usize::from(!is_open);

        assert!(line.element.name.as_ref().is_empty());
        assert_eq!(line.control_points.len(), num_vertices);
        assert_eq!(line.point_indices.len(), num_indices);
        assert_eq!(line.segments.len(), 1);
        assert_eq!(line.segments[0].index_begin, 0);
        assert_eq!(line.segments[0].num_indices as usize, num_indices);
        for index in 0..num_vertices {
            assert_eq!(line.point_indices[index] as usize, index);
        }
        if !is_open {
            assert_eq!(line.point_indices[num_vertices], 0);
        }
    }

    let scene = load("maya_nurbs_curve_form_7700_binary.fbx");
    assert!(!scene.nurbs_curves.is_empty());
    let mut acc = 0.0f64;
    let mut topology_mask = 0u8;
    for curve in &scene.nurbs_curves {
        let downcast = ufbx::as_nurbs_curve(&curve.element).expect("NURBS curve downcast");
        assert!(core::ptr::eq(downcast, curve));
        assert_eq!(downcast.control_points.len(), curve.control_points.len());
        assert!(ufbx::as_nurbs_surface(&curve.element).is_none());

        let order = curve.basis.order as usize;
        assert!(order > 1);
        let degree = order - 1;
        let knots: &[ufbx::Real] = curve.basis.knot_vector.as_ref();
        assert!(knots.len() >= degree.wrapping_mul(2).wrapping_add(1));

        let expected_wrap = match curve.basis.topology {
            ufbx::NurbsTopology::Closed => {
                topology_mask |= 1 << 2;
                1
            }
            ufbx::NurbsTopology::Periodic => {
                topology_mask |= 1 << 1;
                curve.basis.order.wrapping_sub(1) as usize
            }
            ufbx::NurbsTopology::Open => {
                topology_mask |= 1 << 0;
                0
            }
        };
        assert_eq!(curve.basis.num_wrap_control_points, expected_wrap);
        assert_eq!(curve.basis.t_min.to_bits(), knots[degree].to_bits());
        assert_eq!(
            curve.basis.t_max.to_bits(),
            knots[knots.len() - degree - 1].to_bits()
        );

        let mut expected_spans = Vec::new();
        let mut prev = -(f64::INFINITY as ufbx::Real);
        for &knot in &knots[degree..knots.len() - degree] {
            if knot != prev {
                expected_spans.push(knot);
                prev = knot;
            }
        }
        assert_eq!(curve.basis.spans.len(), expected_spans.len());
        for (&actual, &expected) in curve.basis.spans.iter().zip(&expected_spans) {
            assert_eq!(actual.to_bits(), expected.to_bits());
        }
        assert_eq!(
            curve.basis.valid,
            !knots.windows(2).any(|pair| pair[0] > pair[1])
        );

        let sample_u = (curve.basis.t_min + curve.basis.t_max) * (0.5f32 as ufbx::Real);
        let sentinel = 1234.5f32 as ufbx::Real;
        let mut weights = vec![sentinel; order + 2];
        let mut derivatives = vec![sentinel; order + 2];
        let basis = curve
            .basis
            .evaluate(sample_u, &mut weights, &mut derivatives);
        assert_ne!(basis, usize::MAX);
        let weight_sum: ufbx::Real = weights[..order].iter().copied().sum();
        assert!((weight_sum - 1.0f32 as ufbx::Real).abs() < 0.0001f32 as ufbx::Real);
        assert!(weights[order..]
            .iter()
            .all(|value| value.to_bits() == sentinel.to_bits()));
        assert!(derivatives[order..]
            .iter()
            .all(|value| value.to_bits() == sentinel.to_bits()));

        let mut weights_without_derivatives = vec![sentinel; order];
        let basis_without_derivatives =
            curve
                .basis
                .evaluate(sample_u, &mut weights_without_derivatives, &mut []);
        assert_eq!(basis_without_derivatives, basis);
        for (with, without) in weights[..order].iter().zip(&weights_without_derivatives) {
            assert_eq!(with.to_bits(), without.to_bits());
        }

        let mut short_weights = vec![sentinel; order - 1];
        let mut untouched_derivatives = vec![sentinel; order];
        let short_basis =
            curve
                .basis
                .evaluate(sample_u, &mut short_weights, &mut untouched_derivatives);
        assert_eq!(short_basis, basis);
        assert!(short_weights
            .iter()
            .all(|value| value.to_bits() == sentinel.to_bits()));
        assert!(untouched_derivatives
            .iter()
            .all(|value| value.to_bits() == sentinel.to_bits()));

        for u in [0.0, 0.5, 1.0] {
            let point = ufbx::evaluate_nurbs_curve(curve, u);
            assert!(point.valid);
            acc += point.position.x as f64;
        }
        let line = ufbx::tessellate_nurbs_curve(curve, Default::default())
            .expect("tessellate_nurbs_curve failed");
        check_line(curve, &line, 4);
        acc += line.control_points.len() as f64;
        for &i in &line.point_indices {
            acc += i as f64;
        }

        let line_sub3 = ufbx::tessellate_nurbs_curve(
            curve,
            ufbx::TessellateCurveOpts {
                span_subdivision: 3,
                ..Default::default()
            },
        )
        .expect("tessellate_nurbs_curve with subdivision 3 failed");
        check_line(curve, &line_sub3, 3);
        acc += line_sub3.control_points.len() as f64;
    }
    assert_eq!(topology_mask, 0b111);
    assert!(acc.is_finite());
}

/// NURBS surfaces tessellate into a full mesh (a different allocator path from
/// the curve case).
#[test]
fn tessellate_nurbs_surface() {
    fn check_mesh(
        surface: &ufbx::NurbsSurface,
        mesh: &ufbx::Mesh,
        sub_u: usize,
        sub_v: usize,
    ) -> (usize, usize) {
        assert!(mesh.element.name.as_ref().is_empty());
        let spans_u = surface.basis_u.spans.len();
        let spans_v = surface.basis_v.spans.len();
        let expected_faces = spans_u
            .checked_sub(1)
            .and_then(|n| n.checked_mul(sub_u))
            .and_then(|n| {
                spans_v
                    .checked_sub(1)
                    .and_then(|m| m.checked_mul(sub_v))
                    .and_then(|m| n.checked_mul(m))
            })
            .expect("surface face count overflow");
        let samples_u = spans_u
            .checked_sub(1)
            .and_then(|n| n.checked_mul(sub_u - 1))
            .and_then(|n| spans_u.checked_add(n))
            .expect("surface U sample count overflow");
        let samples_v = spans_v
            .checked_sub(1)
            .and_then(|n| n.checked_mul(sub_v - 1))
            .and_then(|n| spans_v.checked_add(n))
            .expect("surface V sample count overflow");
        let sample_count = samples_u
            .checked_mul(samples_v)
            .expect("surface sample count overflow");

        assert_eq!(mesh.num_faces, expected_faces);
        assert_eq!(mesh.faces.len(), mesh.num_faces);
        assert_eq!(mesh.vertices.len(), mesh.num_vertices);
        assert_eq!(mesh.vertex_indices.len(), mesh.num_indices);
        assert_eq!(mesh.vertex_position.values.len(), mesh.num_vertices);
        assert_eq!(mesh.vertex_position.indices.len(), mesh.num_indices);
        assert_eq!(mesh.vertex_normal.values.len(), mesh.num_vertices);
        assert_eq!(mesh.vertex_normal.indices.len(), mesh.num_indices);
        // These value-list headers carry the corner count, while their storage
        // is the sampled parameter grid. Validate the live index lists against
        // that grid without materializing the oversized value slices.
        assert_eq!(mesh.vertex_uv.indices.len(), mesh.num_indices);
        assert_eq!(mesh.vertex_tangent.indices.len(), mesh.num_indices);
        assert_eq!(mesh.vertex_bitangent.indices.len(), mesh.num_indices);
        assert_eq!(
            mesh.vertex_position.indices.as_ref(),
            mesh.vertex_indices.as_ref()
        );
        assert_eq!(
            mesh.vertex_normal.indices.as_ref(),
            mesh.vertex_indices.as_ref()
        );
        assert_eq!(
            mesh.vertex_tangent.indices.as_ref(),
            mesh.vertex_uv.indices.as_ref()
        );
        assert_eq!(
            mesh.vertex_bitangent.indices.as_ref(),
            mesh.vertex_uv.indices.as_ref()
        );

        let mut cursor = 0usize;
        let mut triangles = 0usize;
        let mut quads = 0usize;
        for face in &mesh.faces {
            assert_eq!(face.index_begin as usize, cursor);
            let count = face.num_indices as usize;
            assert!(count == 3 || count == 4);
            let end = cursor.checked_add(count).expect("face range overflow");
            assert!(end <= mesh.num_indices);

            for index in cursor..end {
                assert!((mesh.vertex_indices[index] as usize) < mesh.num_vertices);
                assert!((mesh.vertex_uv.indices[index] as usize) < sample_count);
                assert!((mesh.vertex_tangent.indices[index] as usize) < sample_count);
                assert!((mesh.vertex_bitangent.indices[index] as usize) < sample_count);
            }

            triangles += usize::from(count == 3);
            quads += usize::from(count == 4);
            cursor = end;
        }

        assert_eq!(cursor, mesh.num_indices);
        assert_eq!(mesh.num_indices, triangles * 3 + quads * 4);
        assert_eq!(mesh.num_triangles, triangles + quads * 2);
        assert_eq!(mesh.max_face_triangles, 2);
        (triangles, quads)
    }

    let mut acc = 0.0f64;
    let mut triangles = 0usize;
    let mut quads = 0usize;
    let sphere_scene = load("maya_nurbs_low_sphere_7500_ascii.fbx");
    assert!(!sphere_scene.nurbs_surfaces.is_empty());
    for surface in &sphere_scene.nurbs_surfaces {
        let downcast = ufbx::as_nurbs_surface(&surface.element).expect("NURBS surface downcast");
        assert!(core::ptr::eq(downcast, surface));
        assert_eq!(downcast.control_points.len(), surface.control_points.len());
        assert_eq!(downcast.span_subdivision_v, surface.span_subdivision_v);
        assert_eq!(downcast.material.is_some(), surface.material.is_some());
        assert!(ufbx::as_nurbs_curve(&surface.element).is_none());

        let sample_u = (surface.basis_u.t_min + surface.basis_u.t_max) * (0.5f32 as ufbx::Real);
        let sample_v = (surface.basis_v.t_min + surface.basis_v.t_max) * (0.5f32 as ufbx::Real);
        let point = ufbx::evaluate_nurbs_surface(surface, sample_u, sample_v);
        assert!(point.valid);
        acc += point.position.x as f64
            + point.position.y as f64
            + point.position.z as f64
            + point.derivative_u.x as f64
            + point.derivative_v.y as f64;

        let mesh = ufbx::tessellate_nurbs_surface(surface, Default::default())
            .expect("tessellate_nurbs_surface failed");
        let (mesh_triangles, mesh_quads) = check_mesh(surface, &mesh, 4, 4);
        triangles += mesh_triangles;
        quads += mesh_quads;
        acc += walk_mesh(&mesh);
    }

    let mut flipped_data = read_data("maya_nurbs_surface_plane_6100_ascii.fbx");
    let needle = b"FlipNormals: 0";
    let replacement = b"FlipNormals: 1";
    let matches: Vec<usize> = flipped_data
        .windows(needle.len())
        .enumerate()
        .filter_map(|(index, window)| (window == needle).then_some(index))
        .collect();
    assert_eq!(matches.len(), 1);
    flipped_data[matches[0]..matches[0] + needle.len()].copy_from_slice(replacement);
    let flipped_scene = ufbx::load_memory(&flipped_data, LoadOpts::default())
        .expect("failed to load flipped-normal surface");
    let flipped_surface = flipped_scene
        .nurbs_surfaces
        .first()
        .expect("no flipped surface");
    assert!(flipped_surface.flip_normals);
    assert_eq!(
        flipped_surface
            .material
            .as_ref()
            .expect("flipped surface has no material")
            .element
            .name
            .as_ref(),
        "lambert1"
    );
    let flipped_mesh = ufbx::tessellate_nurbs_surface(
        flipped_surface,
        ufbx::TessellateSurfaceOpts {
            span_subdivision_u: 1,
            span_subdivision_v: 1,
            ..Default::default()
        },
    )
    .expect("flipped surface tessellation failed");
    let (plane_triangles, plane_quads) = check_mesh(flipped_surface, &flipped_mesh, 1, 1);
    triangles += plane_triangles;
    quads += plane_quads;

    // Recompute from topology, positions, and the normal mapping into an
    // independent buffer; this does not read the tessellated normal values.
    let mut unflipped_normals = vec![ufbx::Vec3::default(); flipped_mesh.num_vertices];
    ufbx::compute_normals(
        &flipped_mesh,
        &flipped_mesh.vertex_position,
        flipped_mesh.vertex_normal.indices.as_ref(),
        &mut unflipped_normals,
        ufbx::NormalWeighting::Area,
    );
    assert_eq!(
        unflipped_normals.len(),
        flipped_mesh.vertex_normal.values.len()
    );
    for (base, flipped) in unflipped_normals
        .iter()
        .zip(&flipped_mesh.vertex_normal.values)
    {
        assert_eq!(
            flipped.x.to_bits(),
            (base.x * (-1.0f32 as ufbx::Real)).to_bits()
        );
        assert_eq!(
            flipped.y.to_bits(),
            (base.y * (-1.0f32 as ufbx::Real)).to_bits()
        );
        assert_eq!(
            flipped.z.to_bits(),
            (base.z * (-1.0f32 as ufbx::Real)).to_bits()
        );
    }
    acc += walk_mesh(&flipped_mesh);

    assert!(triangles > 0);
    assert!(quads > 0);
    assert!(acc.is_finite());
}

/// Catmull-Clark subdivision: the heaviest derived-geometry path. Subdividing
/// a boundary-edge mesh two levels covers the interior, boundary and corner
/// rules on a mesh small enough for the interpreter.
#[test]
fn subdivide() {
    let scene = load("blender_293x_subsurf_boundary_7400_binary.fbx");
    let mesh = scene.meshes.first().expect("no mesh");
    let subdivided =
        ufbx::subdivide_mesh(mesh, 2, Default::default()).expect("subdivide_mesh failed");
    assert!(subdivided.num_faces > mesh.num_faces);
    assert!(walk_mesh(&subdivided).is_finite());
}

/// A closed fan of `n` triangles needs `2n + 1` subdivision inputs for its center
/// vertex, so 16 and 32 grow the input array on the very last one (the
/// `PORT DIVERGENCE` in `subdivide_layer`). C writes that input, and those of the
/// next vertex, through a stale pointer.
#[test]
fn subdivide_fan_at_input_capacity() {
    use std::fmt::Write;
    for n in [15usize, 16, 17, 32] {
        let mut obj = String::from("v 0 0 1\n");
        for i in 0..n {
            let angle = std::f64::consts::TAU * i as f64 / n as f64;
            writeln!(obj, "v {:.6} {:.6} 0", angle.cos(), angle.sin()).unwrap();
        }
        for i in 0..n {
            writeln!(obj, "f 1 {} {}", i + 2, (i + 1) % n + 2).unwrap();
        }
        let opts = LoadOpts {
            file_format: ufbx::FileFormat::Obj,
            ..Default::default()
        };
        let scene = ufbx::load_memory(obj.as_bytes(), opts).expect("fan OBJ");
        let mesh = scene.meshes.first().expect("no mesh");
        let sub = ufbx::subdivide_mesh(mesh, 1, Default::default()).expect("subdivide_mesh failed");

        // Output order: face points, edge points, then the original vertices.
        assert_eq!(sub.num_vertices, n + 2 * n + n + 1);
        let center = sub.vertices[3 * n];
        assert!(center.x.abs() < 1e-4 && center.y.abs() < 1e-4 && center.z < 1.0);
        // The rim is symmetric: its vertices stay in the plane at one radius.
        let radius = |v: &ufbx::Vec3| (v.x * v.x + v.y * v.y).sqrt();
        let rim = &sub.vertices.as_ref()[3 * n + 1..];
        for v in rim {
            assert!(v.z.abs() < 1e-4, "n={n}: {v:?}");
            assert!((radius(v) - radius(&rim[1])).abs() < 1e-4, "n={n}: {v:?}");
        }
    }
}

/// Subdivision weight propagation: source-vertex and skin-cluster weights use
/// the type-erased vertex-weight summer and publish one range per output vertex.
#[test]
fn subdivide_with_weights() {
    let scene = load("blender_293_half_skinned_7400_binary.fbx");
    assert_downcast_partition(&scene);
    let mesh = scene
        .meshes
        .iter()
        .find(|mesh| !mesh.skin_deformers.is_empty())
        .expect("no skinned mesh");
    let opts = ufbx::SubdivideOpts {
        evaluate_source_vertices: true,
        evaluate_skin_weights: true,
        ..Default::default()
    };
    let subdivided = ufbx::subdivide_mesh(mesh, 2, opts).expect("subdivide_mesh failed");
    let result = subdivided
        .subdivision_result
        .as_ref()
        .expect("no subdivision result");
    assert_eq!(result.source_vertex_ranges.len(), subdivided.num_vertices);
    assert_eq!(result.skin_cluster_ranges.len(), subdivided.num_vertices);
    assert!(!result.source_vertex_weights.is_empty());
    assert!(!result.skin_cluster_weights.is_empty());
    assert!(walk_mesh(&subdivided).is_finite());
}

/// Topology, triangulation and index generation: the three helper APIs that
/// write into caller-provided buffers.
#[test]
fn topology_triangulate_and_index_generation() {
    let scene = load("blender_293_ngon_subsurf_7400_binary.fbx");
    let mesh = scene.meshes.first().expect("no mesh");

    let mut topo = vec![ufbx::TopoEdge::default(); mesh.num_indices];
    ufbx::compute_topology(mesh, &mut topo);
    let mut acc = 0.0f64;
    for edge in &topo {
        acc += edge.index as f64 + edge.next as f64;
    }

    let mut saw_five_gon = false;
    let mut saw_larger_ngon = false;
    for face in &mesh.faces {
        let expected_tris = face.num_indices.saturating_sub(2) as usize;
        let mut indices = vec![0u32; expected_tris * 3];
        let tris = ufbx::triangulate_face(&mut indices, mesh, *face);
        assert_eq!(tris as usize, expected_tris);
        let face_begin = face.index_begin;
        let face_end = face.index_begin + face.num_indices;
        assert!(indices
            .iter()
            .all(|&index| index >= face_begin && index < face_end));
        saw_five_gon |= face.num_indices == 5;
        saw_larger_ngon |= face.num_indices >= 6;
        acc += tris as f64;
    }
    assert!(saw_five_gon);
    assert!(saw_larger_ngon);

    // Deduplicate a position stream back into an indexed mesh.
    let mut positions: Vec<ufbx::Vec3> = (0..mesh.num_indices)
        .map(|i| mesh.vertex_position[i])
        .collect();
    let mut out_indices = vec![0u32; mesh.num_indices];
    let mut streams = [ufbx::VertexStream::new(&mut positions)];
    let count = ufbx::generate_indices(&mut streams, &mut out_indices, Default::default())
        .expect("generate_indices failed");
    assert!(count > 0);
    assert!(acc.is_finite());
}

fn walk_mesh(mesh: &ufbx::Mesh) -> f64 {
    let mut acc = mesh.num_faces as f64;
    for i in 0..mesh.num_indices {
        let p = mesh.vertex_position[i];
        acc += p.x as f64 + p.y as f64 + p.z as f64;
    }
    acc
}

// `load_file` goes through the libc stdio stream, which Miri cannot execute.
#[test]
#[cfg(not(miri))]
fn load_cube_binary_from_file() {
    let scene = ufbx::load_file(&data_path("maya_cube_7500_binary.fbx"), LoadOpts::default())
        .expect("failed to load maya_cube_7500_binary.fbx");
    assert!(!scene.nodes.is_empty());
    assert!(walk(&scene).is_finite());
}

// Cyclic property connections exhaust the bounded walk and retain each local
// value because the terminal re-probe still finds another connection.
#[test]
#[cfg(not(miri))]
fn recursive_connected_property_cycles_preserve_local_values() {
    let scene = load("synthetic_recursive_connections_7700_ascii.fbx");

    for (node_name, expected) in [("pCube1", [1.0, 0.0, 0.0]), ("pCube3", [0.0, 0.0, 1.0])] {
        let node = scene.find_node(node_name).expect("missing connected node");
        let stored = node
            .element
            .props
            .find_prop("Lcl Translation")
            .expect("missing connected property");
        assert!(stored.flags.has_any(ufbx::PropFlags::CONNECTED));

        let value =
            ufbx::evaluate_prop_flags(&scene.anim, &node.element, "Lcl Translation", 0.5, 0);
        assert_eq!(
            [
                value.value_vec4.x as f64,
                value.value_vec4.y as f64,
                value.value_vec4.z as f64,
            ],
            expected
        );
    }
}

// Public-boundary provenance regression: every one of these entry points takes
// a `&`-derived pointer (SharedReadOnly provenance) into memory the internal
// view machinery navigates. They must route through read-only `Const` views —
// an interior-mutable `Mut` view mint here retags SharedReadOnly ->
// SharedReadWrite and fails Stacked Borrows even though nothing is written
// (caught 2026-08-18; the corpus previously never called the safe find
// wrappers, so the class was invisible to CI).
#[test]
fn public_find_wrappers_from_shared_refs() {
    let root = load("maya_interpolation_modes_7500_binary.fbx");
    let scene: &ufbx::Scene = &root;
    let node: &ufbx::Node = &scene.root_node;
    let props: &ufbx::Props = &node.element.props;

    // Free find_prop: hit, miss, and the defaults-chain walk.
    let hit = ufbx::find_prop(props, "Lcl Translation");
    let miss = ufbx::find_prop(props, "DoesNotExist");
    assert!(miss.is_none());
    let mut acc = hit.map_or(0.0, |p| p.value_vec4.x as f64);

    // Inherent method form and the value adapter.
    if let Some(p) = props.find_prop("Lcl Scaling") {
        acc += p.value_vec4.y as f64;
    }
    if let Some(p) = hit {
        // Exercises the value-adapter shim path (`ufbx_find_blob_len`).
        let blob = ufbx::find_blob(props, "Lcl Rotation", p.value_blob);
        acc += blob.size as f64;
    }

    // Scene-rooted finders: one hit for the generic/node pair and explicit
    // misses for every typed wrapper keep each safe-reference boundary live.
    let node_name = scene.root_node.element.name.as_ref();
    let found_element = ufbx::find_element(scene, ufbx::ElementType::Node, node_name)
        .expect("root node element lookup");
    let found_node = ufbx::find_node(scene, node_name).expect("root node lookup");
    assert!(core::ptr::eq(found_element, &scene.root_node.element));
    assert!(core::ptr::eq(found_node, scene.root_node.as_ref()));
    assert!(ufbx::find_anim_stack(scene, "__missing_anim_stack__").is_none());
    assert!(ufbx::find_material(scene, "__missing_material__").is_none());

    // Element-rooted paths (api.rs public-boundary roots).
    let prop_node = scene
        .nodes
        .iter()
        .find(|node| !node.element.props.props.is_empty())
        .expect("scene has no node with stored properties");
    let elem: &ufbx::Element = &prop_node.element;
    let props: &ufbx::Props = &elem.props;
    let prop = props.props.first().expect("node has no stored properties");
    let by_name = ufbx::find_prop_element(elem, &prop.name, ufbx::ElementType::Node);
    // Direct prop adapter and name lookup share the same Const header core.
    let direct = ufbx::get_prop_element(elem, prop, ufbx::ElementType::Node);
    assert_eq!(
        direct.map(core::ptr::from_ref),
        by_name.map(core::ptr::from_ref)
    );

    // Find a stored property with a matching object-property connection in the
    // already-loaded binary fixture. This guarantees a direct hit without
    // pulling an unrelated parser path into the boundary regression.
    let (connected_element, connected_prop, connected_type, connected_result) = scene
        .connections_dst
        .iter()
        .find_map(|connection| {
            if connection.dst_prop.length == 0 || connection.src_prop.length != 0 {
                return None;
            }
            let element: &ufbx::Element = connection.dst.as_ref();
            let prop = element.props.find_prop(connection.dst_prop.as_ref())?;
            let type_ = connection.src.type_;
            let result = ufbx::get_prop_element(element, prop, type_)?;
            Some((element, prop, type_, result))
        })
        .expect("fixture has no resolvable property connection");
    let connected_by_name = ufbx::find_prop_element(
        connected_element,
        connected_prop.name.as_ref(),
        connected_type,
    )
    .expect("missing named property connection");
    assert!(core::ptr::eq(connected_result, connected_by_name));
    assert!(ufbx::get_prop_element(
        connected_element,
        connected_prop,
        ufbx::ElementType::Unknown,
    )
    .is_none());

    // Anim-eval path: evaluate_prop_flags reads props through the same roots,
    // and evaluate_props builds a stack `Props` whose defaults chain crosses
    // back into the scene arena — find_prop must walk it read-only.
    if let Some(stack) = scene.anim_stacks.first() {
        let anim: &ufbx::Anim = &stack.anim;
        let prop = ufbx::evaluate_prop_flags(anim, elem, "Lcl Translation", 0.1, 0);
        acc += prop.value_vec4.x as f64;
    }

    for material in &scene.materials {
        let _ = ufbx::find_prop_texture(material, "DiffuseColor");
    }
    assert!(acc.is_finite());
}

// Public-boundary provenance regression #2 — downcast widening: `as_mesh(&e)`
// takes a reference whose retag covers only the `Element` header and returns a
// reference to the FULL containing struct. Safe-reference adapters and the raw
// native `as_*` family reconstitute a wide pointer via the arena allocation's
// exposed provenance (allocator.rs `expose_provenance`); the naive
// `element as *mut Mesh` cast keeps the narrowed range and reading any tail
// field is Stacked Borrows UB. Tree Borrows accepts it, so SB is the
// load-bearing gate.
#[test]
fn public_downcasts_from_narrowed_element_refs() {
    let root = load("maya_interpolation_modes_7500_binary.fbx");
    let scene: &ufbx::Scene = &root;

    let mut acc = 0.0f64;
    let mut saw_mesh = false;
    let mut saw_node = false;
    let mut saw_anim_layer = false;
    let mut saw_anim_stack = false;
    let mut saw_anim_value = false;
    let mut saw_anim_curve = false;
    for elem in &scene.elements {
        let e: &ufbx::Element = elem;
        if let Some(mesh) = ufbx::as_mesh(e) {
            acc += mesh.num_vertices as f64; // tail read, outside &Element's range
            saw_mesh = true;
        }
        if let Some(node) = ufbx::as_node(e) {
            acc += node.local_transform.translation.x as f64;
            saw_node = true;
        }
        if let Some(layer) = ufbx::as_anim_layer(e) {
            acc += layer.anim_values.len() as f64;
            saw_anim_layer = true;
        }
        if let Some(stack) = ufbx::as_anim_stack(e) {
            acc += stack.time_end;
            saw_anim_stack = true;
        }
        if let Some(value) = ufbx::as_anim_value(e) {
            acc += value.default_value.x as f64;
            saw_anim_value = true;
        }
        if let Some(curve) = ufbx::as_anim_curve(e) {
            acc += curve.keyframes.len() as f64;
            saw_anim_curve = true;
        }
    }
    assert!(saw_mesh && saw_node && saw_anim_layer);
    assert!(saw_anim_stack && saw_anim_value && saw_anim_curve);

    let node_element: &ufbx::Element = &scene.root_node.element;
    assert!(ufbx::as_mesh(node_element).is_none());
    assert!(ufbx::as_anim_layer(node_element).is_none());
    let mesh_element: &ufbx::Element = &scene.meshes.first().expect("mesh element").element;
    assert!(ufbx::as_node(mesh_element).is_none());

    let stack_element: &ufbx::Element = &scene
        .anim_stacks
        .first()
        .expect("animation stack element")
        .element;
    let value_element: &ufbx::Element = &scene
        .anim_values
        .first()
        .expect("animation value element")
        .element;
    let curve_element: &ufbx::Element = &scene
        .anim_curves
        .first()
        .expect("animation curve element")
        .element;
    assert!(ufbx::as_anim_stack(value_element).is_none());
    assert!(ufbx::as_anim_value(curve_element).is_none());
    assert!(ufbx::as_anim_curve(stack_element).is_none());

    assert!(acc.is_finite());
}

// -- Public-API provenance sweep
//
// Calls every remaining `&T`-taking public wrapper family from shared
// references rooted in the frozen scene, so the Miri SB leg checks the
// boundary provenance of each cluster instead of us reasoning about it
// (the find-family and as_* downcast regressions above were both found
// empirically, not by inspection). Values are folded into an accumulator so
// nothing is optimized away.
//
// The baked finders are covered from a real `BakedAnimRoot` in
// `baked_finders_shared_borrow` (they take `&BakedAnim`, COMPAT.md §2). A
// non-owning mesh header snapshot below supplies the `&mut Mesh` required by
// `find_face_index`.

/// DOM retention: `dom_find` navigation and the typed `dom_as_*` array reads,
/// all through `&DomNode`s reached from the scene's retained DOM root.
#[test]
fn public_dom_walkers_from_shared_refs() {
    let data = read_data("maya_cube_7500_ascii.fbx");
    let opts = LoadOpts {
        retain_dom: true,
        ..Default::default()
    };
    let root = ufbx::load_memory(&data, opts).expect("load with retain_dom");
    let scene: &Scene = &root;
    let dom_root: &ufbx::DomNode = scene.dom_root.as_ref().expect("dom_root retained").as_ref();

    let mut acc = 0.0f64;
    let objects = {
        let name = std::string::String::from("Objects");
        ufbx::dom_find(dom_root, &name).expect("Objects dom node")
    };
    for child in &objects.children {
        acc += child.name.as_ref().len() as f64;
        if ufbx::dom_is_array(child) {
            acc += ufbx::dom_array_size(child) as f64;
        }
        // The typed list readers return empty lists on type mismatch, so
        // calling each on every node is safe and cheap.
        acc += ufbx::dom_as_int32_list(child).len() as f64;
        acc += ufbx::dom_as_int64_list(child).len() as f64;
        acc += ufbx::dom_as_float_list(child).len() as f64;
        acc += ufbx::dom_as_double_list(child).len() as f64;
        acc += ufbx::dom_as_real_list(child).len() as f64;
        acc += ufbx::dom_as_blob_list(child)
            .iter()
            .map(|b| b.size)
            .sum::<usize>() as f64;
        // One per node is enough for provenance coverage.
        if let Some(grandchild) = child.children.as_ref().first() {
            let found = {
                let name = std::string::String::from(grandchild.name.as_ref());
                ufbx::dom_find(child, &name)
            };
            if let Some(found) = found {
                acc += found.values.len() as f64;
            }
        }
    }
    let leaf = objects
        .children
        .iter()
        .map(|child| child.as_ref())
        .find(|child| child.children.is_empty())
        .expect("Objects contains a DOM leaf");
    assert!(ufbx::dom_find(leaf, "__missing_dom_child__").is_none());
    assert!(acc.is_finite());
}

/// Animation evaluation from shared refs: per-value and per-prop evaluators,
/// transform evaluation over both a plain and an override-carrying anim, the
/// anim-prop finders, baked-keyframe interpolation, and the matrix/transform
/// value helpers fed from scene data.
#[test]
fn public_anim_eval_from_shared_refs() {
    // Compile-shape regression: results borrow only the owning layer, not the
    // independently borrowed element key, for both free and member forms.
    fn find_for_layer<'a>(
        layer: &'a ufbx::AnimLayer,
        element: &ufbx::Element,
        name: &str,
    ) -> (
        Option<&'a ufbx::AnimProp>,
        &'a [ufbx::AnimProp],
        Option<&'a ufbx::AnimProp>,
        &'a [ufbx::AnimProp],
    ) {
        (
            ufbx::find_anim_prop(layer, element, name),
            ufbx::find_anim_props(layer, element),
            layer.find_anim_prop(element, name),
            layer.find_anim_props(element),
        )
    }

    let root = load("maya_interpolation_modes_7500_binary.fbx");
    let scene: &Scene = &root;
    let anim: &ufbx::Anim = &scene.anim;
    let mut acc = 0.0f64;

    let (stored_element, stored) = scene
        .elements
        .iter()
        .find_map(|element| element.props.props.first().map(|prop| (element, prop)))
        .expect("fixture has no stored property");
    let hit = ufbx::evaluate_prop(anim, stored_element, stored.name.as_ref(), 0.25);
    assert!(!hit.flags.has_any(ufbx::PropFlags::NOT_FOUND));
    assert_eq!(hit.name.as_ref().as_ptr(), stored.name.as_ref().as_ptr());

    // Miss results retain the caller's original base, including a non-null
    // empty string base, instead of canonicalizing either representation.
    let owned_miss = std::string::String::from("__owned_property_miss__");
    let miss = ufbx::evaluate_prop(anim, &scene.root_node.element, &owned_miss, 0.25);
    assert!(miss.flags.has_any(ufbx::PropFlags::NOT_FOUND));
    assert_eq!(miss.name.as_ref().as_ptr(), owned_miss.as_ptr());
    assert_eq!(miss.name.length, owned_miss.len());

    let nonnull_empty = std::string::String::new();
    let empty_miss =
        ufbx::evaluate_prop_flags(anim, &scene.root_node.element, &nonnull_empty, 0.25, 0);
    assert!(empty_miss.flags.has_any(ufbx::PropFlags::NOT_FOUND));
    assert_eq!(empty_miss.name.length, 0);

    for curve in &scene.anim_curves {
        acc += ufbx::evaluate_curve(curve, 0.4, 0.0) as f64;
        acc += ufbx::evaluate_curve_flags(curve, 0.4, 0.0, 0) as f64;
    }
    for layer in &scene.anim_layers {
        for value in &layer.anim_values {
            acc += ufbx::evaluate_anim_value_real(value, 0.2) as f64;
            acc += ufbx::evaluate_anim_value_vec3(value, 0.2).x as f64;
            acc += ufbx::evaluate_anim_value_real_flags(value, 0.3, 0) as f64;
            acc += ufbx::evaluate_anim_value_vec3_flags(value, 0.3, 0).y as f64;
        }
        // Anim-prop finders navigate the layer's sorted prop table.
        for prop in layer.anim_props.as_ref().iter().take(2) {
            let elem: &ufbx::Element = prop.element.as_ref();
            let (free_prop, free_props, member_prop, member_props) =
                find_for_layer(layer, elem, prop.prop_name.as_ref());
            acc += free_props.len() as f64 + member_props.len() as f64;
            assert_eq!(
                free_prop.map(core::ptr::from_ref),
                member_prop.map(core::ptr::from_ref)
            );
            if let Some(found) = member_prop {
                acc += found.prop_name.as_ref().len() as f64;
            }
        }
    }

    // Seed non-empty output capabilities through the safe per-property API.
    // Both wrappers derive their raw capacity from a one-entry slice and return
    // a header whose animated prefix remains tied to that storage.
    let animated_prop = scene
        .anim_layers
        .iter()
        .flat_map(|layer| layer.anim_props.as_ref())
        .next()
        .expect("fixture has no animated properties");
    let animated_element: &ufbx::Element = animated_prop.element.as_ref();
    let animated = ufbx::evaluate_prop_flags(
        anim,
        animated_element,
        animated_prop.prop_name.as_ref(),
        0.25,
        0,
    );
    assert!(animated.flags.has_any(ufbx::PropFlags::ANIMATED));
    acc += animated.value_vec4.x as f64;

    {
        let seed = ufbx::evaluate_prop(
            anim,
            animated_element,
            animated_prop.prop_name.as_ref(),
            0.25,
        );
        let mut buffer = [seed];
        let props = ufbx::evaluate_props(anim, animated_element, 0.25, &mut buffer);
        assert_eq!(props.num_animated, 1);
        assert_eq!(props.props.len(), 1);
        assert!(props.defaults.is_some());
        acc += props.props[0].value_vec4.x as f64;
    }
    {
        let seed = ufbx::evaluate_prop(
            anim,
            animated_element,
            animated_prop.prop_name.as_ref(),
            0.25,
        );
        let mut buffer = [seed];
        let props = ufbx::evaluate_props_flags(anim, animated_element, 0.25, &mut buffer, 0);
        assert_eq!(props.num_animated, 1);
        assert_eq!(props.props.len(), 1);
        assert!(props.defaults.is_some());
        acc += props.props[0].value_vec4.x as f64;
    }

    if let Some(stack) = ufbx::find_anim_stack(scene, "Take 001") {
        acc += stack.time_end;
    }

    for node in scene.nodes.as_ref().iter().take(3) {
        // evaluate_transform(_flags) from &Node: the stack `Props` these seed
        // carries the caller's read-only provenance in its `defaults` chain, so
        // the internal find family must walk it through `Const` views (the SB
        // UB this once was is the regression this exercises).
        let t = ufbx::evaluate_transform(anim, node, 0.25);
        acc += t.translation.x as f64;
        acc += ufbx::evaluate_transform_flags(anim, node, 0.25, 0).scale.y as f64;
        let t = node.local_transform;

        // Value helpers on data read from the scene.
        let m = ufbx::transform_to_matrix(&t);
        let back = ufbx::matrix_to_transform(&m);
        acc += back.rotation.w as f64;
        let prod = ufbx::matrix_mul(&m, &node.node_to_world);
        acc += ufbx::matrix_determinant(&prod) as f64;
        let inv = ufbx::matrix_invert(&m);
        acc += inv.m03 as f64;
        acc += ufbx::get_compatible_matrix_for_normals(node).m00 as f64;

        // Per-prop evaluation through &Anim + &Element.
        let elem: &ufbx::Element = &node.element;
        let prop = ufbx::evaluate_prop(anim, elem, "Lcl Translation", 0.25);
        acc += prop.value_vec4.x as f64;
    }

    // Override-carrying anim: with `prop_overrides` non-empty the internal prop
    // iterator takes its slow path, which yields the iterator's own scratch
    // `tmp` prop and rewrites those bytes on the following step. The read-only
    // views the selected-prop loop mints over each yielded prop must therefore
    // stay confined to one iteration; only an anim with overrides exercises
    // that, so it is here rather than folded into the plain-anim walk above.
    // The node must be a non-root one: `ufbx_evaluate_transform` returns the
    // root's local transform without consulting props at all.
    let node = scene
        .nodes
        .as_ref()
        .iter()
        .find(|n| !n.is_root)
        .expect("non-root node");
    const EXPLICIT_INCLUDES: u32 = 0x4;
    const INCLUDE_TRANSLATION: u32 = 0x10;
    const INCLUDE_ROTATION: u32 = 0x20;
    const INCLUDE_SCALE: u32 = 0x40;

    let identity = ufbx::evaluate_transform_flags(anim, node, 0.25, EXPLICIT_INCLUDES);
    assert_eq!(identity.translation.x, 0.0);
    assert_eq!(identity.rotation.w, 1.0);
    assert_eq!(identity.scale.x, 1.0);

    let rotation =
        ufbx::evaluate_transform_flags(anim, node, 0.25, EXPLICIT_INCLUDES | INCLUDE_ROTATION);
    assert_eq!(rotation.translation.x, 0.0);
    assert_eq!(rotation.scale.x, 1.0);

    let scale = ufbx::evaluate_transform_flags(anim, node, 0.25, EXPLICIT_INCLUDES | INCLUDE_SCALE);
    assert_eq!(scale.translation.x, 0.0);
    assert_eq!(scale.rotation.w, 1.0);

    let rotation_scale = ufbx::evaluate_transform_flags(
        anim,
        node,
        0.25,
        EXPLICIT_INCLUDES | INCLUDE_ROTATION | INCLUDE_SCALE,
    );
    assert_eq!(rotation_scale.translation.x, 0.0);

    let translation =
        ufbx::evaluate_transform_flags(anim, node, 0.25, EXPLICIT_INCLUDES | INCLUDE_TRANSLATION);
    assert_eq!(translation.rotation.w, 1.0);
    assert_eq!(translation.scale.x, 1.0);

    acc += rotation.rotation.w as f64;
    acc += scale.scale.y as f64;
    acc += rotation_scale.rotation.w as f64;
    acc += translation.translation.x as f64;
    let over = ufbx::create_anim(
        scene,
        ufbx::AnimOpts {
            prop_overrides: vec![
                ufbx::PropOverrideDesc {
                    element_id: node.element.element_id,
                    prop_name: "Lcl Translation".into(),
                    value: ufbx::Vec4 {
                        x: 1.0,
                        y: 2.0,
                        z: 3.0,
                        w: 0.0,
                    },
                    ..Default::default()
                },
                ufbx::PropOverrideDesc {
                    element_id: node.element.element_id,
                    prop_name: "Lcl Scaling".into(),
                    value: ufbx::Vec4 {
                        x: 2.0,
                        y: 2.0,
                        z: 2.0,
                        w: 0.0,
                    },
                    ..Default::default()
                },
            ]
            .into(),
            ..Default::default()
        },
    )
    .expect("create_anim");
    let over_anim: &ufbx::Anim = &over;
    let t = ufbx::evaluate_transform(over_anim, node, 0.25);
    // The overridden values reaching the transform is what pins the slow path as
    // covered: were it skipped, the plain animated values would come back here.
    assert_eq!(t.translation.x as f64, 1.0);
    assert_eq!(t.scale.y as f64, 2.0);
    acc += t.translation.z as f64;
    acc += ufbx::evaluate_transform_flags(over_anim, node, 0.25, 0)
        .scale
        .y as f64;
    acc += ufbx::evaluate_prop(over_anim, &node.element, "Lcl Translation", 0.25)
        .value_vec4
        .x as f64;
    let overridden =
        ufbx::evaluate_prop_flags(over_anim, &node.element, "Lcl Translation", 0.25, 0);
    assert!(overridden.flags.has_any(ufbx::PropFlags::OVERRIDDEN));
    assert_eq!(overridden.value_vec4.x as f64, 1.0);

    // Baked-keyframe interpolation over slices from a baked result.
    let baked = ufbx::bake_anim(scene, anim, Default::default()).expect("bake_anim");
    for node in &baked.nodes {
        acc += ufbx::evaluate_baked_vec3(node.translation_keys.as_ref(), 0.3).x as f64;
        acc += ufbx::evaluate_baked_quat(node.rotation_keys.as_ref(), 0.3).w as f64;
    }
    assert!(acc.is_finite());
}

/// Custom animation layer weights are copied into the animation while the
/// selected layers remain owned by the source scene.
#[test]
fn public_anim_override_layer_weights() {
    let root = load("synthetic_rotation_order_layers_7700_ascii.fbx");

    // Keep every scene-derived reference and the custom animation inside the
    // scene root's lifetime. `AnimOpts` borrows the two local arrays only for
    // construction; the finished animation owns the copied weights.
    {
        let scene: &Scene = &root;
        // Repeating a selected layer is supported by custom animations and
        // keeps all three Visibility samples exactly one, making each later
        // override weight directly observable without approximate arithmetic.
        let names = ["BaseLayer", "Rotation", "BaseLayer"];
        let layers: [&ufbx::AnimLayer; 3] = names.map(|name| {
            (&scene.anim_layers)
                .into_iter()
                .find(|layer| layer.element.name.as_ref() == name)
                .unwrap_or_else(|| panic!("missing animation layer {name}"))
        });
        let anim = {
            let layer_ids = layers.map(|layer| layer.element.typed_id);
            let weights: [ufbx::Real; 3] = [0.125, 0.5, 0.25];
            ufbx::create_anim(
                scene,
                ufbx::AnimOpts {
                    layer_ids: layer_ids.as_slice().into(),
                    override_layer_weights: weights.as_slice().into(),
                    ..Default::default()
                },
            )
            .expect("create weighted animation")
        };

        assert_eq!(anim.layers.len(), layers.len());
        assert_eq!(anim.override_layer_weights.as_ref(), &[0.125, 0.5, 0.25]);
        for (actual, expected) in (&anim.layers).into_iter().zip(layers) {
            assert!(core::ptr::eq(actual, expected));
        }

        let node = scene.find_node("pCube1").expect("pCube1");
        for layer in layers {
            assert!(layer.additive);
            assert!(layer.blended);
            assert!(!layer.weight_is_animated);
            assert_eq!(layer.weight, 1.0);

            let prop = layer
                .find_anim_prop(&node.element, "Visibility")
                .expect("animated Visibility on each selected layer");
            assert_eq!(prop.anim_value.as_ref().evaluate_vec3(0.2).x, 1.0);
        }

        // The first layer establishes the result regardless of its override
        // weight. The two following additive layers use their matching
        // override weights: 1 + 1*0.5 + 1*0.25 = 1.75. Falling back to each
        // layer's stored weight would instead produce 3.
        let value = ufbx::evaluate_prop(&anim, &node.element, "Visibility", 0.2);
        assert!(value.flags.has_any(ufbx::PropFlags::ANIMATED));
        assert_eq!(value.value_vec4.x, 1.75);
    }
}

#[test]
fn public_matrix_value_helpers_from_shared_refs() {
    let matrix = ufbx::Matrix {
        m00: -2.0,
        m11: 4.0,
        m22: 8.0,
        m03: 10.0,
        m13: 20.0,
        m23: 30.0,
        ..Default::default()
    };
    let vector = ufbx::Vec3 {
        x: 1.0,
        y: 2.0,
        z: 3.0,
    };

    let position = ufbx::transform_position(&matrix, vector);
    assert_eq!(position.x, 8.0);
    assert_eq!(position.y, 28.0);
    assert_eq!(position.z, 54.0);

    let direction = ufbx::transform_direction(&matrix, vector);
    assert_eq!(direction.x, -2.0);
    assert_eq!(direction.y, 8.0);
    assert_eq!(direction.z, 24.0);

    assert_eq!(ufbx::matrix_determinant(&matrix), -64.0);
    let inverse = ufbx::matrix_invert(&matrix);
    assert_eq!(inverse.m00, -0.5);
    assert_eq!(inverse.m11, 0.25);
    assert_eq!(inverse.m22, 0.125);
    assert_eq!(inverse.m03, 5.0);
    assert_eq!(inverse.m13, -5.0);
    assert_eq!(inverse.m23, -3.75);

    let normals = ufbx::matrix_for_normals(&matrix);
    assert_eq!(normals.m00, -32.0);
    assert_eq!(normals.m11, 16.0);
    assert_eq!(normals.m22, 8.0);
    assert_eq!(normals.m03, 0.0);
    assert_eq!(normals.m13, 0.0);
    assert_eq!(normals.m23, 0.0);

    let squared = ufbx::matrix_mul(&matrix, &matrix);
    assert_eq!(squared.m00, 4.0);
    assert_eq!(squared.m11, 16.0);
    assert_eq!(squared.m22, 64.0);
    assert_eq!(squared.m03, -10.0);
    assert_eq!(squared.m13, 100.0);
    assert_eq!(squared.m23, 270.0);

    let translation = ufbx::Matrix {
        m00: 1.0,
        m11: 1.0,
        m22: 1.0,
        m03: 1.0,
        m13: 2.0,
        m23: 3.0,
        ..Default::default()
    };
    let scale = ufbx::Matrix {
        m00: 2.0,
        m11: 3.0,
        m22: 4.0,
        ..Default::default()
    };
    let translate_then_scale = ufbx::matrix_mul(&translation, &scale);
    assert_eq!(translate_then_scale.m03, 1.0);
    assert_eq!(translate_then_scale.m13, 2.0);
    assert_eq!(translate_then_scale.m23, 3.0);
    let scale_then_translate = ufbx::matrix_mul(&scale, &translation);
    assert_eq!(scale_then_translate.m03, 2.0);
    assert_eq!(scale_then_translate.m13, 6.0);
    assert_eq!(scale_then_translate.m23, 12.0);

    let transform = ufbx::Transform {
        translation: ufbx::Vec3 {
            x: 5.0,
            y: -6.0,
            z: 7.0,
        },
        rotation: ufbx::Quat {
            x: 0.0,
            y: 0.0,
            z: 1.0,
            w: 0.0,
        },
        scale: ufbx::Vec3 {
            x: -2.0,
            y: 3.0,
            z: 4.0,
        },
    };
    let transformed = ufbx::transform_to_matrix(&transform);
    let decomposed = ufbx::matrix_to_transform(&transformed);
    let rebuilt = ufbx::transform_to_matrix(&decomposed);
    for (actual, expected) in [
        rebuilt.m00,
        rebuilt.m10,
        rebuilt.m20,
        rebuilt.m01,
        rebuilt.m11,
        rebuilt.m21,
        rebuilt.m02,
        rebuilt.m12,
        rebuilt.m22,
        rebuilt.m03,
        rebuilt.m13,
        rebuilt.m23,
    ]
    .into_iter()
    .zip([
        transformed.m00,
        transformed.m10,
        transformed.m20,
        transformed.m01,
        transformed.m11,
        transformed.m21,
        transformed.m02,
        transformed.m12,
        transformed.m22,
        transformed.m03,
        transformed.m13,
        transformed.m23,
    ]) {
        assert!((actual - expected).abs() < 1.0e-5);
    }

    let singular = ufbx::Matrix {
        m00: 1.0,
        m11: 0.0,
        m22: 1.0,
        ..Default::default()
    };
    let zero = ufbx::matrix_invert(&singular);
    for value in [
        zero.m00, zero.m10, zero.m20, zero.m01, zero.m11, zero.m21, zero.m02, zero.m12, zero.m22,
        zero.m03, zero.m13, zero.m23,
    ] {
        assert_eq!(value, 0.0);
    }
}

/// Mesh geometry helpers from shared refs: indexed vertex-attribute getters,
/// face normals, topology edge navigation, normal mapping/accumulation, and
/// bounds rejection over caller-provided buffers.
#[test]
fn public_mesh_helpers_from_shared_refs() {
    let root = load("maya_cube_7500_binary.fbx");
    let scene: &Scene = &root;
    let mesh: &ufbx::Mesh = scene.meshes.first().expect("cube mesh").as_ref();
    let mut acc = 0.0f64;

    // `Mesh` is a non-owning C-layout header whose referenced storage belongs
    // to `root`. Keep a shallow header snapshot from being dropped while the
    // root remains live so the parity-locked `&mut Mesh` finder can be called.
    // SAFETY: this reads the initialized header without moving or writing the
    // scene-owned original; all referenced storage stays live and read-only
    // for the calls below.
    let mut mesh_header = core::mem::ManuallyDrop::new(unsafe { core::ptr::read(mesh) });
    let first_face = mesh.faces.first().expect("cube face");
    assert_eq!(
        ufbx::find_face_index(&mut mesh_header, first_face.index_begin as usize),
        0
    );
    assert_eq!(
        ufbx::find_face_index(
            &mut mesh_header,
            first_face
                .index_begin
                .wrapping_add(first_face.num_indices)
                .wrapping_sub(1) as usize,
        ),
        0
    );
    assert_eq!(
        ufbx::find_face_index(&mut mesh_header, mesh.num_indices),
        u32::MAX
    );
    #[cfg(target_pointer_width = "64")]
    assert_eq!(
        ufbx::find_face_index(&mut mesh_header, u32::MAX as usize + 1),
        u32::MAX
    );

    for i in 0..mesh.num_indices.min(8) {
        acc += ufbx::get_vertex_vec3(&mesh.vertex_position, i).x as f64;
        acc += ufbx::get_vertex_w_vec3(&mesh.vertex_position, i) as f64;
        if !mesh.vertex_uv.indices.is_empty() {
            acc += ufbx::get_vertex_vec2(&mesh.vertex_uv, i).x as f64;
        }
        if !mesh.vertex_crease.indices.is_empty() {
            acc += ufbx::get_vertex_real(&mesh.vertex_crease, i) as f64;
        }
        if !mesh.vertex_color.indices.is_empty() {
            acc += ufbx::get_vertex_vec4(&mesh.vertex_color, i).w as f64;
        }
    }
    for face in &mesh.faces {
        acc += ufbx::get_weighted_face_normal(&mesh.vertex_position, *face).y as f64;
    }
    if let Some(face) = mesh.faces.first().copied() {
        let mut triangles = vec![0u32; face.num_indices.saturating_sub(2) as usize * 3];
        acc += ufbx::triangulate_face(&mut triangles, mesh, face) as f64;
    }

    // These fixtures guarantee that the less common generated vertex wrappers
    // execute instead of being conditionally skipped by the plain cube.
    let attribute_root = load("maya_uv_and_color_sets_6100_binary.fbx");
    let mut saw_uv = false;
    let mut saw_color = false;
    for attribute_mesh in &attribute_root.meshes {
        if !attribute_mesh.vertex_uv.indices.is_empty() {
            acc += ufbx::get_vertex_vec2(&attribute_mesh.vertex_uv, 0).x as f64;
            saw_uv = true;
        }
        if !attribute_mesh.vertex_color.indices.is_empty() {
            acc += ufbx::get_vertex_vec4(&attribute_mesh.vertex_color, 0).w as f64;
            saw_color = true;
        }
    }
    assert!(saw_uv && saw_color);

    let crease_root = load("maya_vertex_crease_6100_binary.fbx");
    let mut saw_crease = false;
    for crease_mesh in &crease_root.meshes {
        if !crease_mesh.vertex_crease.indices.is_empty() {
            acc += ufbx::get_vertex_real(&crease_mesh.vertex_crease, 0) as f64;
            saw_crease = true;
        }
    }
    assert!(saw_crease);

    let mut topo = vec![ufbx::TopoEdge::default(); mesh.num_indices];
    ufbx::compute_topology(mesh, &mut topo);
    acc += ufbx::topo_next_vertex_edge(&topo, 0) as f64;
    acc += ufbx::topo_prev_vertex_edge(&topo, 0) as f64;
    let mapping_tail = 0x1234_5678;
    let mut normal_indices = vec![mapping_tail; mesh.num_indices + 2];
    let num_normals = ufbx::generate_normal_mapping(mesh, &topo, &mut normal_indices, false);
    assert!(normal_indices[mesh.num_indices..]
        .iter()
        .all(|&index| index == mapping_tail));
    acc += num_normals as f64;

    let mut short_mapping = vec![0x1234_5678; mesh.num_indices - 1];
    let short_mapping_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ufbx::generate_normal_mapping(mesh, &topo, &mut short_mapping, false);
    }));
    assert!(short_mapping_result.is_err());
    assert!(short_mapping.iter().all(|&index| index == 0x1234_5678));

    let normal_tail = ufbx::Vec3 {
        x: 4.0,
        y: 5.0,
        z: 6.0,
    };
    let mut normals = vec![normal_tail; num_normals + 2];
    ufbx::compute_normals(
        mesh,
        &mesh.vertex_position,
        &normal_indices,
        &mut normals,
        ufbx::NormalWeighting::Area,
    );
    assert!(normals[num_normals..]
        .iter()
        .all(|normal| normal.x == 0.0 && normal.y == 0.0 && normal.z == 0.0));
    for normal in &normals[..num_normals] {
        acc += normal.x as f64 + normal.y as f64 + normal.z as f64;
    }

    let mut untouched_normals = vec![
        ufbx::Vec3 {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        };
        num_normals
    ];
    let short_normals_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ufbx::compute_normals(
            mesh,
            &mesh.vertex_position,
            &normal_indices[..mesh.num_indices - 1],
            &mut untouched_normals,
            ufbx::NormalWeighting::Area,
        );
    }));
    assert!(short_normals_result.is_err());
    assert!(untouched_normals
        .iter()
        .all(|normal| normal.x == 1.0 && normal.y == 2.0 && normal.z == 3.0));

    // Every mapped normal index must address the caller-provided output run.
    let invalid_indices = vec![num_normals as u32; mesh.num_indices];
    let mut invalid_output = vec![
        ufbx::Vec3 {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        };
        num_normals
    ];
    let invalid_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ufbx::compute_normals(
            mesh,
            &mesh.vertex_position,
            &invalid_indices,
            &mut invalid_output,
            ufbx::NormalWeighting::Area,
        );
    }));
    assert!(invalid_result.is_err());
    assert!(invalid_output
        .iter()
        .all(|normal| normal.x == 0.0 && normal.y == 0.0 && normal.z == 0.0));

    assert!(acc.is_finite());
}

/// Deformer helpers from shared refs: skin vertex matrices, blend-shape
/// offset lookups, blend-weight evaluation and bind-pose queries.
#[test]
fn public_deform_helpers_from_shared_refs() {
    fn matrix_fields(matrix: &ufbx::Matrix) -> [ufbx::Real; 12] {
        [
            matrix.m00, matrix.m10, matrix.m20, matrix.m01, matrix.m11, matrix.m21, matrix.m02,
            matrix.m12, matrix.m22, matrix.m03, matrix.m13, matrix.m23,
        ]
    }

    // Compile-shape regression: the returned entry belongs to `pose`; `node`
    // is only an independently borrowed search key.
    fn find_for_pose<'a>(pose: &'a ufbx::Pose, node: &ufbx::Node) -> Option<&'a ufbx::BonePose> {
        ufbx::get_bone_pose(pose, node)
    }

    fn weighted_shape_offset(shape: &ufbx::BlendShape, vertex: usize) -> ufbx::Vec3 {
        let index = ufbx::get_blend_shape_offset_index(shape, vertex);
        if index == u32::MAX {
            return ufbx::Vec3::default();
        }
        let mut offset = ufbx::get_blend_shape_vertex_offset(shape, vertex);
        let weight = shape
            .offset_weights
            .get(index as usize)
            .copied()
            .unwrap_or(1.0);
        offset.x *= weight;
        offset.y *= weight;
        offset.z *= weight;
        offset
    }

    let mut acc = 0.0f64;

    let root = load("blender_293_half_skinned_7400_binary.fbx");
    let scene: &Scene = &root;
    let skin: &ufbx::SkinDeformer = scene
        .skin_deformers
        .first()
        .expect("missing skin deformer")
        .as_ref();
    assert_eq!(skin.vertices.len(), 4);
    assert_eq!(skin.vertices[0].num_weights, 1);
    assert_eq!(skin.vertices[2].num_weights, 0);

    let fallback = ufbx::Matrix {
        m00: 2.0,
        m10: 3.0,
        m20: 4.0,
        m01: 5.0,
        m11: 6.0,
        m21: 7.0,
        m02: 8.0,
        m12: 9.0,
        m22: 10.0,
        m03: 11.0,
        m13: 12.0,
        m23: 13.0,
    };
    let weighted = ufbx::get_skin_vertex_matrix(skin, 0, &fallback);
    assert_ne!(matrix_fields(&weighted), matrix_fields(&fallback));
    let copied = ufbx::get_skin_vertex_matrix(skin, 2, &fallback);
    assert_eq!(matrix_fields(&copied), matrix_fields(&fallback));

    let mut raw_panic = ufbx::Panic::default();
    let no_fallback = unsafe {
        ufbx::ufbx_catch_get_skin_vertex_matrix(&mut raw_panic, skin, 2, core::ptr::null())
    };
    assert!(!raw_panic.did_panic);
    assert_eq!(
        matrix_fields(&no_fallback),
        [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]
    );

    let oob = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ufbx::get_skin_vertex_matrix(skin, skin.vertices.len(), &fallback)
    }));
    assert!(oob.is_err());

    for skin in &scene.skin_deformers {
        for vertex in 0..skin.vertices.len().min(4) {
            acc += ufbx::get_skin_vertex_matrix(skin, vertex, &fallback).m00 as f64;
        }
    }
    for pose in &scene.poses {
        for bone_pose in pose.bone_poses.as_ref().iter().take(2) {
            let node: &ufbx::Node = bone_pose.bone_node.as_ref();
            if let Some(found) = find_for_pose(pose, node) {
                acc += found.bone_to_world.m00 as f64;
            }
        }
    }

    let pose_root = load("maya_poses_7700_ascii.fbx");
    assert_downcast_partition(&pose_root);
    let pose_scene: &Scene = &pose_root;
    let pose = pose_scene.poses.first().expect("missing pose");
    let bone_pose = pose.bone_poses.first().expect("missing bone pose");
    let found =
        find_for_pose(pose, bone_pose.bone_node.as_ref()).expect("missing indexed bone pose");
    assert!(std::ptr::eq(found, bone_pose));

    let root = load("blender_279_shape_weights_7400_binary.fbx");
    let scene: &Scene = &root;
    let anim: &ufbx::Anim = &scene.anim;
    for deformer in &scene.blend_deformers {
        let sentinel = ufbx::Vec3 {
            x: 1.0,
            y: -2.0,
            z: 3.0,
        };
        let mut vertices = [sentinel; 8];
        let blend_weight = 0.75;
        let expected: Vec<ufbx::Vec3> = (0..vertices.len())
            .map(|vertex| {
                let mut offset = ufbx::Vec3::default();
                for channel in &deformer.channels {
                    for keyframe in &channel.keyframes {
                        if keyframe.effective_weight == 0.0 {
                            continue;
                        }
                        let key_offset = weighted_shape_offset(keyframe.shape.as_ref(), vertex);
                        offset.x += key_offset.x * keyframe.effective_weight;
                        offset.y += key_offset.y * keyframe.effective_weight;
                        offset.z += key_offset.z * keyframe.effective_weight;
                    }
                }
                ufbx::Vec3 {
                    x: sentinel.x + offset.x * blend_weight,
                    y: sentinel.y + offset.y * blend_weight,
                    z: sentinel.z + offset.z * blend_weight,
                }
            })
            .collect();
        ufbx::add_blend_vertex_offsets(deformer, &mut vertices, blend_weight);
        for (actual, expected) in vertices.iter().zip(expected) {
            assert!((actual.x - expected.x).abs() < 1.0e-5);
            assert!((actual.y - expected.y).abs() < 1.0e-5);
            assert!((actual.z - expected.z).abs() < 1.0e-5);
        }
        let unchanged = vertices;
        ufbx::add_blend_vertex_offsets(deformer, &mut vertices, 0.0);
        for (actual, expected) in vertices.iter().zip(unchanged) {
            assert_eq!(
                (actual.x, actual.y, actual.z),
                (expected.x, expected.y, expected.z)
            );
        }
        ufbx::add_blend_vertex_offsets(deformer, &mut [], 1.0);

        for vertex in 0..4 {
            acc += ufbx::get_blend_vertex_offset(deformer, vertex).x as f64;
        }
        for channel in &deformer.channels {
            acc += ufbx::evaluate_blend_weight(anim, channel, 0.5) as f64;
            acc += ufbx::evaluate_blend_weight_flags(anim, channel, 0.5, 0) as f64;
            for shape in &channel.keyframes {
                let s: &ufbx::BlendShape = shape.shape.as_ref();
                acc += ufbx::get_blend_shape_offset_index(s, 0) as f64;
                acc += ufbx::get_blend_shape_vertex_offset(s, 0).x as f64;

                let mut shape_vertices = [sentinel; 8];
                let shape_weight = 0.5;
                let shape_expected: Vec<ufbx::Vec3> = (0..shape_vertices.len())
                    .map(|vertex| {
                        let offset = weighted_shape_offset(s, vertex);
                        ufbx::Vec3 {
                            x: sentinel.x + offset.x * shape_weight,
                            y: sentinel.y + offset.y * shape_weight,
                            z: sentinel.z + offset.z * shape_weight,
                        }
                    })
                    .collect();
                ufbx::add_blend_shape_vertex_offsets(s, &mut shape_vertices, shape_weight);
                for (actual, expected) in shape_vertices.iter().zip(shape_expected) {
                    assert!((actual.x - expected.x).abs() < 1.0e-5);
                    assert!((actual.y - expected.y).abs() < 1.0e-5);
                    assert!((actual.z - expected.z).abs() < 1.0e-5);
                }
                ufbx::add_blend_shape_vertex_offsets(s, &mut [], 1.0);
            }
        }
    }
    assert!(acc.is_finite());
}

// -- Geometry caches (memory-backed file callback)

/// `open_file_cb` that serves every requested file from memory: ufbx's default
/// stream calls libc `fopen`, which Miri cannot emulate.
fn open_from_memory(name: &str, _info: &ufbx::OpenFileInfo) -> Option<ufbx::Stream> {
    let data = std::fs::read(name).ok()?;
    Some(ufbx::Stream::Read(Box::new(std::io::Cursor::new(data))))
}

unsafe extern "C" fn mark_broken_stream_closed(user: *mut std::ffi::c_void) {
    // SAFETY: `broken_open_file` installs the pointer to its caller-owned
    // `AtomicBool`, which remains live for the synchronous cache load.
    unsafe { &*(user as *const std::sync::atomic::AtomicBool) }
        .store(true, std::sync::atomic::Ordering::Relaxed);
}

unsafe extern "C" fn broken_open_file(
    user: *mut std::ffi::c_void,
    stream: *mut ufbx::RawStream,
    _filename: *const u8,
    _filename_len: usize,
    _info: *const ufbx::OpenFileInfo,
) -> bool {
    // SAFETY: ufbx supplies a live out-parameter for one `RawStream`.
    unsafe {
        (*stream).close_fn = Some(mark_broken_stream_closed);
        (*stream).user = user;
    }
    true
}

#[test]
fn geometry_cache_rejects_stream_without_read_callback() {
    let closed = std::sync::atomic::AtomicBool::new(false);
    let raw = ufbx::RawOpenFileCb {
        fn_: Some(broken_open_file),
        user: (&closed as *const std::sync::atomic::AtomicBool)
            .cast_mut()
            .cast(),
    };
    let result = ufbx::load_geometry_cache(
        "broken.xml",
        ufbx::GeometryCacheOpts {
            // SAFETY: the callback writes only the live `RawStream` out-parameter;
            // its user pointer remains valid for this synchronous call.
            open_file_cb: ufbx::OpenFileCb::Raw(unsafe { ufbx::Unsafe::new(raw) }),
            ..Default::default()
        },
    );
    let error = match result {
        Ok(_) => panic!("a stream without read_fn must fail"),
        Err(error) => error,
    };
    assert_eq!(error.type_, ufbx::ErrorType::Io);
    assert!(closed.load(std::sync::atomic::Ordering::Relaxed));
}

#[test]
fn geometry_cache_xml_token_publication() {
    let cache = ufbx::load_geometry_cache(
        &data_path("caches/sine_xml_parse/cache.xml"),
        ufbx::GeometryCacheOpts {
            open_file_cb: ufbx::OpenFileCb::Ref(&open_from_memory),
            ..Default::default()
        },
    )
    .expect("XML cache fixture");

    assert_eq!(cache.extra_info.len(), 2);
    assert_eq!(
        cache.extra_info[0].as_ref(),
        "cdata! \"'&<><--&lt;&#x61;<tag></tag>-->!CDATA[]>aβカ😂]]"
    );
    assert_eq!(cache.extra_info[1].as_ref(), "\"'&<>aaaβββカカカ😂😂😂");

    assert_eq!(cache.channels.len(), 2);
    assert_eq!(cache.channels[0].name.as_ref(), "pCubeShape1");
    assert_eq!(cache.channels[1].name.as_ref(), "pCubeShape2");
    assert_eq!(
        cache.channels[0].interpretation,
        ufbx::CacheInterpretation::Unknown
    );
    assert_eq!(
        cache.channels[1].interpretation,
        ufbx::CacheInterpretation::Unknown
    );
    assert_eq!(
        cache.channels[0].interpretation_name.as_ref(),
        "<!--\"positions\"-->"
    );
    assert_eq!(
        cache.channels[1].interpretation_name.as_ref(),
        "<![CDATA[<positions>]]>"
    );
}

/// Mirrors `ufbxt_test_sine_cache` (test_cache.h): the `pCubeShape1` channel
/// of each sine cache, sampled at 1/240s steps, follows a known sine.
fn check_sine_cache(path: &str, begin: f64, end: f64, err_threshold: f64) {
    let cache = ufbx::load_geometry_cache(
        &data_path(path),
        ufbx::GeometryCacheOpts {
            open_file_cb: ufbx::OpenFileCb::Ref(&open_from_memory),
            ..Default::default()
        },
    )
    .unwrap_or_else(|e| panic!("failed to load cache {}: {:?}", path, e));
    assert_eq!(cache.channels.len(), 2);

    let mut found_cube1 = false;
    for channel in &cache.channels {
        assert_eq!(
            channel.interpretation,
            ufbx::CacheInterpretation::VertexPosition
        );
        if channel.name.as_ref() != "pCubeShape1" {
            continue;
        }
        found_cube1 = true;

        let mut pos = [ufbx::Vec3::default(); 64];
        let mut time = begin;
        while time <= end + 0.0001 {
            let num_verts = ufbx::sample_geometry_cache_vec3(
                channel,
                time,
                &mut pos,
                ufbx::GeometryCacheDataOpts {
                    open_file_cb: ufbx::OpenFileCb::Ref(&open_from_memory),
                    ..Default::default()
                },
            );
            assert_eq!(num_verts, 36);

            let t = (time - 1.0 / 24.0) / (29.0 / 24.0) * 4.0;
            let pi2 = std::f64::consts::PI * 2.0;
            for v in &pos[..num_verts] {
                let sx = ((v.y as f64 + t * 0.5) * pi2).sin() * 0.25;
                let mut vx = v.x as f64;
                vx += if vx > 0.0 { -0.5 } else { 0.5 };
                assert!(
                    (vx - sx).abs() <= err_threshold,
                    "{}: t={} vx={} sx={}",
                    path,
                    time,
                    vx,
                    sx
                );
            }
            time += 0.1 / 24.0;
        }
    }
    assert!(found_cube1);
}

#[test]
fn geometry_cache_sine_regular() {
    check_sine_cache(
        "caches/sine_mxsf_regular/cache.xml",
        1.0 / 24.0,
        29.0 / 24.0,
        0.008,
    );
}

#[test]
fn geometry_cache_sine_undersample() {
    check_sine_cache(
        "caches/sine_mcmf_undersample/cache.xml",
        1.0 / 24.0,
        29.0 / 24.0,
        0.04,
    );
}

/// The scene-side path: `load_external_files` resolves the cache next to the
/// FBX through the callback, `evaluate_caches` applies it to the skinned
/// vertices, and `evaluate_scene` re-samples it at another time.
#[test]
fn geometry_cache_through_scene() {
    let name = "maya_cache_sine_6100_binary.fbx";
    let path = data_path(name);
    let data = read_data(name);
    let root = ufbx::load_memory(
        &data,
        LoadOpts {
            filename: ufbx::StringOpt::Ref(&path),
            load_external_files: true,
            evaluate_caches: true,
            open_file_cb: ufbx::OpenFileCb::Ref(&open_from_memory),
            ..Default::default()
        },
    )
    .unwrap_or_else(|e| panic!("failed to load {}: {:?}", name, e));
    let scene: &Scene = &root;

    assert!(!scene.cache_deformers.is_empty());
    for deformer in &scene.cache_deformers {
        let downcast_deformer =
            ufbx::as_cache_deformer(&deformer.element).expect("cache deformer downcast");
        assert!(core::ptr::eq(downcast_deformer, deformer));
        assert_eq!(
            downcast_deformer.external_channel.is_some(),
            deformer.external_channel.is_some()
        );
        assert!(ufbx::as_cache_file(&deformer.element).is_none());

        let file = deformer
            .file
            .as_ref()
            .expect("cache deformer resolves its file");
        let downcast_file = ufbx::as_cache_file(&file.element).expect("cache file downcast");
        assert!(core::ptr::eq(downcast_file, file.as_ref()));
        assert_eq!(downcast_file.format, ufbx::CacheFileFormat::Mc);
        assert_eq!(
            downcast_file.external_cache.is_some(),
            file.external_cache.is_some()
        );
        assert!(ufbx::as_cache_deformer(&file.element).is_none());
        assert!(
            downcast_file.external_cache.is_some(),
            "external cache loaded through the callback"
        );
        assert!(downcast_deformer.external_cache.is_some());
    }

    let mut acc = 0.0f64;
    for mesh in &scene.meshes {
        if mesh.cache_deformers.is_empty() {
            continue;
        }
        for i in 0..mesh.num_indices {
            let p = mesh.skinned_position[i];
            acc += p.x as f64 + p.y as f64 + p.z as f64;
        }
    }
    assert!(acc.is_finite());

    let evaluated = ufbx::evaluate_scene(
        scene,
        &scene.anim,
        0.5,
        ufbx::EvaluateOpts {
            evaluate_caches: true,
            load_external_files: true,
            open_file_cb: ufbx::OpenFileCb::Ref(&open_from_memory),
            ..Default::default()
        },
    )
    .expect("evaluate_scene with caches");
    let mut acc2 = 0.0f64;
    for mesh in &evaluated.meshes {
        for i in 0..mesh.num_indices {
            let p = mesh.skinned_position[i];
            acc2 += p.x as f64 + p.y as f64 + p.z as f64;
        }
    }
    assert!(acc2.is_finite());
}

#[test]
fn geometry_cache_retries_absolute_filename() {
    let name = "maya_cache_sine_6100_binary.fbx";
    let path = data_path(name);
    let data = read_data(name);
    let mut requests = Vec::new();
    let mut open_missing = |filename: &str, _info: &ufbx::OpenFileInfo| {
        requests.push(filename.to_owned());
        None
    };
    let result = ufbx::load_memory(
        &data,
        LoadOpts {
            filename: ufbx::StringOpt::Ref(&path),
            load_external_files: true,
            open_file_cb: ufbx::OpenFileCb::Mut(&mut open_missing),
            ..Default::default()
        },
    );
    let error = match result {
        Ok(_) => panic!("missing geometry cache must fail"),
        Err(error) => error,
    };

    assert_eq!(error.type_, ufbx::ErrorType::ExternalFileNotFound);
    assert_eq!(requests.len(), 2);
    assert!(requests[0].ends_with(".xml"));
    assert_ne!(requests[0], requests[1]);
    assert!(requests[1].starts_with(r"D:\Dev\clean\ufbx\data\"));
    assert_eq!(error.info(), requests[1]);
}

// -- Threaded loader (std::thread pool over the raw `ufbx_thread_pool` interface)

/// One `std::thread` per `run_fn` batch, joined by `wait_fn`. The task indices
/// of a batch run sequentially on that thread; what Miri checks is that the
/// per-task buffers ufbx hands the pool are disjoint from the loader thread's.
#[derive(Default)]
struct TestThreadPool {
    groups: Vec<Vec<std::thread::JoinHandle<()>>>,
    tasks_run: u32,
}

unsafe extern "C" fn test_pool_run(
    user: *mut std::ffi::c_void,
    ctx: ufbx::ThreadPoolContext,
    group: u32,
    start_index: u32,
    count: u32,
) {
    // SAFETY: `user` is the `TestThreadPool` the test owns for the whole load,
    // and ufbx calls the pool from the loader thread only.
    let pool = unsafe { &mut *(user as *mut TestThreadPool) };
    pool.tasks_run += count;
    let group = group as usize;
    if pool.groups.len() <= group {
        pool.groups.resize_with(group + 1, Vec::new);
    }
    pool.groups[group].push(std::thread::spawn(move || {
        for index in start_index..start_index + count {
            // SAFETY: `ctx` is the live pool context ufbx passed to `run_fn`, and
            // `index` is inside the batch it asked us to run.
            unsafe { ufbx::thread_pool_run_task(ctx, index) };
        }
    }));
}

unsafe extern "C" fn test_pool_wait(
    user: *mut std::ffi::c_void,
    _ctx: ufbx::ThreadPoolContext,
    group: u32,
    _max_index: u32,
) {
    // SAFETY: as in `test_pool_run`.
    let pool = unsafe { &mut *(user as *mut TestThreadPool) };
    if let Some(handles) = pool.groups.get_mut(group as usize) {
        for handle in handles.drain(..) {
            handle.join().expect("ufbx task thread panicked");
        }
    }
}

unsafe extern "C" fn test_pool_free(user: *mut std::ffi::c_void, _ctx: ufbx::ThreadPoolContext) {
    // SAFETY: as in `test_pool_run`.
    let pool = unsafe { &mut *(user as *mut TestThreadPool) };
    for handles in &mut pool.groups {
        for handle in handles.drain(..) {
            handle.join().expect("ufbx task thread panicked");
        }
    }
}

fn load_threaded(name: &str) -> f64 {
    let data = read_data(name);
    let mut pool = TestThreadPool::default();
    let raw_pool = ufbx::RawThreadPool {
        init_fn: None,
        run_fn: Some(test_pool_run),
        wait_fn: Some(test_pool_wait),
        free_fn: Some(test_pool_free),
        user: &raw mut pool as *mut std::ffi::c_void,
    };
    let root = ufbx::load_memory(
        &data,
        LoadOpts {
            thread_opts: ufbx::ThreadOpts {
                // SAFETY: the callbacks above implement the `ufbx_thread_pool`
                // contract (every index in a batch runs exactly once, `wait_fn`
                // blocks until the batch is done) and `pool` outlives the load.
                pool: ufbx::ThreadPool::Raw(unsafe { ufbx::Unsafe::new(raw_pool) }),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap_or_else(|e| panic!("failed to load {} threaded: {:?}", name, e));
    assert!(
        pool.groups.iter().all(|g| g.is_empty()),
        "every batch was waited for"
    );
    assert!(
        pool.tasks_run > 0,
        "{}: the loader never handed the pool a task",
        name
    );
    walk(&root)
}

/// The ASCII parser hands array parsing to the pool.
#[test]
fn threaded_load_ascii() {
    let threaded = load_threaded("maya_cube_7500_ascii.fbx");
    let plain = walk(&load("maya_cube_7500_ascii.fbx"));
    assert_eq!(threaded.to_bits(), plain.to_bits());
}

/// The binary parser hands DEFLATE-compressed arrays (256+ encoded bytes,
/// `UFBXI_MIN_THREADED_DEFLATE_BYTES`) to the pool; this file has six such.
#[test]
fn threaded_load_binary() {
    let threaded = load_threaded("blender_293_instancing_7400_binary.fbx");
    let plain = walk(&load("blender_293_instancing_7400_binary.fbx"));
    assert_eq!(threaded.to_bits(), plain.to_bits());
}
