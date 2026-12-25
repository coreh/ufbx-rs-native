//! Rust-port infrastructure (not a ufbx.c section): C's `T x = { 0 };` and
//! `memset(&x, 0, sizeof(x))` as a safe expression.
//!
//! [`Zeroable`] marks the types whose all-zero bytes are a valid value, and
//! [`zeroed`] is the one place that materializes them. For structs the claim is
//! not taken on trust: `zeroable_struct!` destructures the type exhaustively
//! and requires every field to be `Zeroable`, so a field added by an upstream
//! sync either is covered or stops the build. Enums name the variant they
//! expect at discriminant zero, checked at compile time.

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;

use crate::generated::*;
use crate::native::allocator::Allocator;
use crate::native::buf::Buf;
use crate::native::parse::ElementInfo;
use crate::prelude::{InlineBuf, RawBlob, RawString};

/// # Safety
/// A value of `Self` whose every byte is zero must be a valid value. Implement
/// it for structs through [`zeroable_struct`], which proves that per field.
pub(crate) unsafe trait Zeroable: Sized {}

/// C: `T x = { 0 };`
#[inline(always)]
pub(crate) const fn zeroed<T: Zeroable>() -> T {
    // SAFETY: all-zero bytes are a valid `T` (`Zeroable`).
    unsafe { core::mem::zeroed() }
}

/// Compile-time witness used by [`zeroable_struct`].
pub(crate) const fn assert_zeroable<T: Zeroable>(_: &T) {}

/// Implement [`Zeroable`] for structs, field by field. Invoke it where all the
/// fields are visible. Tuple structs spell their fields `{ 0: name }`.
macro_rules! zeroable_struct {
    ($($ty:ident { $($field:tt $(: $name:ident)?),* $(,)? })*) => {$(
        const _: () = {
            // An exhaustive pattern (no `..`): a missing field is an error.
            #[allow(dead_code)]
            fn check(value: &$ty) {
                let $ty { $($field $(: $name)?),* } = value;
                $($crate::native::zeroed::zeroable_struct!(@field $field $($name)?);)*
            }
        };
        // SAFETY: `check` above type-checks only if every field is `Zeroable`,
        // and a struct is valid when all its fields are.
        unsafe impl $crate::native::zeroed::Zeroable for $ty {}
    )*};
    (@field $field:ident) => { $crate::native::zeroed::assert_zeroable($field) };
    (@field $field:tt $name:ident) => { $crate::native::zeroed::assert_zeroable($name) };
}
pub(crate) use zeroable_struct;

macro_rules! zeroable_scalar {
    ($($ty:ty),* $(,)?) => {$(
        // SAFETY: zero is a valid value of every integer, float and `bool`.
        unsafe impl Zeroable for $ty {}
    )*};
}
zeroable_scalar!(bool, i8, i16, i32, i64, u8, u16, u32, u64, usize, f32, f64);

macro_rules! zeroable_enum {
    ($($ty:ident::$zero:ident),* $(,)?) => {$(
        const _: () = assert!($ty::$zero as u32 == 0);
        // SAFETY: discriminant zero is the variant asserted above.
        unsafe impl Zeroable for $ty {}
    )*};
}
zeroable_enum!(
    ErrorType::None,
    MirrorAxis::None,
    PropType::Unknown,
    CoordinateAxis::PositiveX,
    IndexErrorHandling::Clamp,
    NormalWeighting::Area,
    GeometryTransformHandling::Preserve,
    InheritModeHandling::Preserve,
    SpaceConversion::TransformRoot,
    PivotHandling::Retain,
    UnicodeErrorHandling::ReplacementCharacter,
    FileFormat::Unknown
);

macro_rules! zeroable_flags {
    ($($ty:ident),* $(,)?) => {$(
        const _: () = assert!(size_of::<$ty>() == size_of::<u32>());
        // SAFETY: a `repr(transparent)` wrapper over `u32` (the generator's
        // `emit_flag` shape), valid for any bits.
        unsafe impl Zeroable for $ty {}
    )*};
}
zeroable_flags!(PropFlags, BakedKeyFlags, TopoFlags);

macro_rules! zeroable_fn {
    ($(($($arg:ident),*))*) => {$(
        // SAFETY: the null-pointer niche makes all-zero bytes `None`.
        unsafe impl<R, $($arg),*> Zeroable for Option<unsafe extern "C" fn($($arg),*) -> R> {}
    )*};
}
zeroable_fn!((A)(A, B)(A, B, C)(A, B, C, D)(A, B, C, D, E));

// SAFETY: a null raw pointer is a valid value.
unsafe impl<T> Zeroable for *const T {}
// SAFETY: a null raw pointer is a valid value.
unsafe impl<T> Zeroable for *mut T {}
// SAFETY: an array is valid when all its elements are.
unsafe impl<T: Zeroable, const N: usize> Zeroable for [T; N] {}
// SAFETY: a tuple is valid when all its elements are.
unsafe impl<A: Zeroable, B: Zeroable> Zeroable for (A, B) {}
// SAFETY: a tuple is valid when all its elements are.
unsafe impl<A: Zeroable, B: Zeroable, C: Zeroable> Zeroable for (A, B, C) {}
// SAFETY: `MaybeUninit` is valid for any bytes.
unsafe impl<T> Zeroable for MaybeUninit<T> {}
// SAFETY: `UnsafeCell` has the validity of its content.
unsafe impl<T: Zeroable> Zeroable for UnsafeCell<T> {}

zeroable_struct! {
    VoidList { data, count }
    VertexAttrib { exists, values, indices, value_reals, unique_per_vertex, values_w }
    VertexVec2 { exists, values, indices, value_reals, unique_per_vertex, values_w }
    VertexVec3 { exists, values, indices, value_reals, unique_per_vertex, values_w }
    VertexVec4 { exists, values, indices, value_reals, unique_per_vertex, values_w }
    Vec3 { x, y, z }
    Vec4 { x, y, z, w }
    Quat { x, y, z, w }
    Matrix { m00, m10, m20, m01, m11, m21, m02, m12, m22, m03, m13, m23 }
    Transform { translation, rotation, scale }
    Prop { name, _internal_key, type_, flags, value_str, value_blob, value_int, value_vec4 }
    Props { props, num_animated, defaults }
    PropOverride { element_id, _internal_key, prop_name, value, value_str, value_int }
    ErrorFrame { source_line, function, description }
    Error { type_, description, stack_size, stack, info_length, info_buf }
    BakedVec3 { time, value, flags }
    RawAllocator { alloc_fn, realloc_fn, free_fn, free_allocator_fn, user }
    RawAllocatorOpts { allocator, memory_limit, allocation_limit, huge_threshold, max_chunk_size }
    RawStream { read_fn, skip_fn, size_fn, close_fn, user }
    RawVertexStream { data, vertex_count, vertex_size }
    RawOpenFileCb { fn_, user }
    RawOpenFileOpts { _begin_zero, allocator, filename_null_terminated, _end_zero }
    RawCloseMemoryCb { fn_, user }
    RawOpenMemoryOpts { _begin_zero, allocator, no_copy, close_cb, _end_zero }
    RawGeometryCacheOpts { _begin_zero, temp_allocator, result_allocator, open_file_cb, frames_per_second, mirror_axis, use_scale_factor, scale_factor, _end_zero }
    RawString { data, length }
    RawBlob { data, size }
    CoordinateAxes { right, up, front }
    RawProgressCb { fn_, user }
    RawThreadPool { init_fn, run_fn, wait_fn, free_fn, user }
    RawThreadOpts { pool, num_tasks, memory_limit }
    RawEvaluateOpts { _begin_zero, temp_allocator, result_allocator, evaluate_skinning, evaluate_caches, evaluate_flags, load_external_files, open_file_cb, normal_weighting, _end_zero }
    RawLoadOpts { _begin_zero, temp_allocator, result_allocator, thread_opts, ignore_geometry, ignore_animation, ignore_embedded, ignore_all_content, evaluate_skinning, evaluate_caches, load_external_files, ignore_missing_external_files, skip_skin_vertices, skip_mesh_parts, clean_skin_weights, use_blender_pbr_material, disable_quirks, strict, force_single_thread_ascii_parsing, allow_unsafe, index_error_handling, connect_broken_elements, allow_nodes_out_of_root, allow_missing_vertex_position, allow_empty_faces, generate_missing_normals, normal_weighting, open_main_file_with_default, path_separator, node_depth_limit, file_size_estimate, read_buffer_size, filename, raw_filename, progress_cb, progress_interval_hint, open_file_cb, geometry_transform_handling, inherit_mode_handling, space_conversion, pivot_handling, pivot_handling_retain_empties, handedness_conversion_axis, handedness_conversion_retain_winding, reverse_winding, target_axes, target_unit_meters, target_camera_axes, target_light_axes, geometry_transform_helper_name, scale_helper_name, normalize_normals, normalize_tangents, use_root_transform, root_transform, key_clamp_threshold, unicode_error_handling, retain_vertex_attrib_w, retain_dom, file_format, file_format_lookahead, no_format_from_content, no_format_from_extension, obj_search_mtl_by_filename, obj_merge_objects, obj_merge_groups, obj_split_groups, obj_mtl_path, obj_mtl_data, obj_unit_meters, obj_axes, _end_zero }
    RawGeometryCacheDataOpts { _begin_zero, open_file_cb, additive, use_weight, weight, ignore_transform, _end_zero }
    MeshPart { index, num_faces, num_triangles, num_empty_faces, num_point_faces, num_line_faces, face_indices }
    SkinVertex { weight_begin, num_weights, dq_weight }
    SkinWeight { cluster_index, weight }
    Allocator { error, current_size, max_size, num_allocs, max_allocs, huge_size, chunk_max, ator, name }
    Buf { ator, chunks, pos, size, num_items, pushed_size, unordered, clearable }
    ElementInfo { fbx_id, name, props, dom_node }
    MaterialMap { value_vec4, value_int, texture, has_value, texture_enabled, feature_disabled, value_components }
    MaterialFbxMaps { diffuse_factor, diffuse_color, specular_factor, specular_color, specular_exponent, reflection_factor, reflection_color, transparency_factor, transparency_color, emission_factor, emission_color, ambient_factor, ambient_color, normal_map, bump, bump_factor, displacement_factor, displacement, vector_displacement_factor, vector_displacement }
    MaterialPbrMaps { base_factor, base_color, roughness, metalness, diffuse_roughness, specular_factor, specular_color, specular_ior, specular_anisotropy, specular_rotation, transmission_factor, transmission_color, transmission_depth, transmission_scatter, transmission_scatter_anisotropy, transmission_dispersion, transmission_roughness, transmission_extra_roughness, transmission_priority, transmission_enable_in_aov, subsurface_factor, subsurface_color, subsurface_radius, subsurface_scale, subsurface_anisotropy, subsurface_tint_color, subsurface_type, sheen_factor, sheen_color, sheen_roughness, coat_factor, coat_color, coat_roughness, coat_ior, coat_anisotropy, coat_rotation, coat_normal, coat_affect_base_color, coat_affect_base_roughness, thin_film_factor, thin_film_thickness, thin_film_ior, emission_factor, emission_color, opacity, indirect_diffuse, indirect_specular, normal_map, tangent_map, displacement_map, matte_factor, matte_color, ambient_occlusion, glossiness, coat_glossiness, transmission_glossiness }
    MaterialFeatures { pbr, metalness, diffuse, specular, emission, transmission, coat, sheen, opacity, ambient_occlusion, matte, unlit, ior, diffuse_roughness, transmission_roughness, thin_walled, caustics, exit_to_background, internal_reflections, double_sided, roughness_as_glossiness, coat_roughness_as_glossiness, transmission_roughness_as_glossiness }
    MaterialFeatureInfo { enabled, is_explicit }
    ShaderTextureInput { name, value_vec4, value_int, value_str, value_blob, texture, texture_output_index, texture_enabled, prop, texture_prop, texture_enabled_prop }
    TopoEdge { index, next, prev, twin, face, edge, flags }
}

// SAFETY: the content is `MaybeUninit`, valid for any bytes.
unsafe impl<T> Zeroable for InlineBuf<T> {}

/// An enum whose variants number `0..ALL.len()` in order. C converts an integer
/// to these with a plain cast; [`enum_from_raw`] looks the variant up instead.
pub(crate) trait RawEnum: Copy + 'static {
    const ALL: &'static [Self];
}

/// C: `(E)value`. Panics if `value` is not one of the enum's values, which every
/// C call site has already ruled out.
#[inline(always)]
pub(crate) fn enum_from_raw<E: RawEnum>(value: i64) -> E {
    E::ALL[value as usize]
}

// Every variant must be listed (the `match` is exhaustive) at the index equal to
// its value (the `const` assertion).
macro_rules! raw_enum {
    ($name:ident { $($variant:ident),+ $(,)? }) => {
        impl RawEnum for crate::generated::$name {
            const ALL: &'static [Self] = &[$(Self::$variant),+];
        }
        const _: () = {
            let all = <crate::generated::$name as RawEnum>::ALL;
            let mut i = 0;
            while i < all.len() {
                match all[i] {
                    $(crate::generated::$name::$variant => {})+
                }
                assert!(all[i] as usize == i);
                i += 1;
            }
        };
    };
}

raw_enum!(ApertureFormat {
    Custom,
    E16MmTheatrical,
    Super16Mm,
    E35MmAcademy,
    E35MmTvProjection,
    E35MmFullAperture,
    E35Mm185Projection,
    E35MmAnamorphic,
    E70MmProjection,
    Vistavision,
    Dynavision,
    Imax
});
raw_enum!(ApertureMode {
    HorizontalAndVertical,
    Horizontal,
    Vertical,
    FocalLength
});
raw_enum!(AspectMode {
    WindowSize,
    FixedRatio,
    FixedResolution,
    FixedWidth,
    FixedHeight
});
raw_enum!(BlendMode {
    Translucent,
    Additive,
    Multiply,
    Multiply2X,
    Over,
    Replace,
    Dissolve,
    Darken,
    ColorBurn,
    LinearBurn,
    DarkerColor,
    Lighten,
    Screen,
    ColorDodge,
    LinearDodge,
    LighterColor,
    SoftLight,
    HardLight,
    VividLight,
    LinearLight,
    PinLight,
    HardMix,
    Difference,
    Exclusion,
    Subtract,
    Divide,
    Hue,
    Saturation,
    Color,
    Luminosity,
    Overlay
});
raw_enum!(ConstraintAimUpType {
    Scene,
    ToNode,
    AlignNode,
    Vector,
    None
});
raw_enum!(FileFormat {
    Unknown,
    Fbx,
    Obj,
    Mtl
});
raw_enum!(GateFit {
    None,
    Vertical,
    Horizontal,
    Fill,
    Overscan,
    Stretch
});
raw_enum!(LightAreaShape { Rectangle, Sphere });
raw_enum!(LightDecay {
    None,
    Linear,
    Quadratic,
    Cubic
});
raw_enum!(LightType {
    Point,
    Directional,
    Spot,
    Area,
    Volume
});
raw_enum!(ProjectionMode {
    Perspective,
    Orthographic
});
raw_enum!(RotationOrder {
    Xyz,
    Xzy,
    Yzx,
    Yxz,
    Zxy,
    Zyx,
    Spheric
});
raw_enum!(ShaderTextureType {
    Unknown,
    SelectOutput,
    Osl
});
raw_enum!(SnapMode {
    None,
    Snap,
    Play,
    SnapAndPlay
});
raw_enum!(TimeMode {
    Default,
    E120Fps,
    E100Fps,
    E60Fps,
    E50Fps,
    E48Fps,
    E30Fps,
    E30FpsDrop,
    NtscDropFrame,
    NtscFullFrame,
    Pal,
    E24Fps,
    E1000Fps,
    FilmFullFrame,
    Custom,
    E96Fps,
    E72Fps,
    E5994Fps
});
raw_enum!(TimeProtocol {
    Smpte,
    FrameCount,
    Default
});
raw_enum!(WrapMode { Repeat, Clamp });
