//! Rust-port infrastructure (not a ufbx.c section): the pairing between an
//! element struct and its `ufbx_element_type`.
//!
//! C passes both to `ufbxi_push_element(uc, info, type_name, type_enum)` and
//! casts fetched `ufbx_element *`s by eye. [`ElementKind`] states the pairing
//! once per struct, so the generic helpers take the enum value from the type
//! and cannot be handed a mismatched one.

use crate::generated::*;
use crate::prelude::Ref;

/// # Safety
/// `Self` must be the struct ufbx allocates for elements whose header says
/// [`TYPE`](ElementKind::TYPE), with that `Element` header at offset zero.
pub(crate) unsafe trait ElementKind: Sized {
    const TYPE: ElementType;
}

macro_rules! element_kinds {
    ($($ty:ident)*) => {$(
        const _: () = assert!(core::mem::offset_of!($ty, element) == 0);
        // SAFETY: the struct and its same-named enum value; the header offset
        // is asserted above.
        unsafe impl ElementKind for $ty {
            const TYPE: ElementType = ElementType::$ty;
        }
    )*};
}

element_kinds! {
    Unknown
    Node
    Mesh
    Light
    Camera
    Bone
    Empty
    LineCurve
    NurbsCurve
    NurbsSurface
    NurbsTrimSurface
    NurbsTrimBoundary
    ProceduralGeometry
    StereoCamera
    CameraSwitcher
    Marker
    LodGroup
    SkinDeformer
    SkinCluster
    BlendDeformer
    BlendChannel
    BlendShape
    CacheDeformer
    CacheFile
    Material
    Texture
    Video
    Shader
    ShaderBinding
    AnimStack
    AnimLayer
    AnimValue
    AnimCurve
    DisplayLayer
    SelectionSet
    SelectionNode
    Character
    Constraint
    AudioLayer
    AudioClip
    Pose
    MetadataObject
}

impl Ref<Element> {
    /// C: `(T*)element` after a type test. `None` when the element is of
    /// another type.
    #[inline(always)]
    pub(crate) fn downcast<T: ElementKind>(self) -> Option<Ref<T>> {
        if self.view::<crate::native::view::Mut>().type_() != T::TYPE {
            return None;
        }
        // SAFETY: a stored `Ref<Element>` names a live scene element and keeps
        // its whole-object, write-capable provenance (the `Ref` invariant); the
        // header says it is a `T` (`ElementKind`).
        Some(unsafe { Ref::from_ptr(self.ptr().cast::<T>()) })
    }
}
