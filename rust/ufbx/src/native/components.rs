//! Rust-port infrastructure (not a ufbx.c section): the component overlays of
//! the vector and matrix structs.
//!
//! C reaches the components of `ufbx_vec3`, `ufbx_quat`, `ufbx_matrix`, ... by
//! name or through the union arms `v[N]` and `cols[4]`, and reads `ufbx_vec3`
//! as the prefix of `ufbx_vec4`. The generated structs keep only the named
//! fields (PORTING.md "Unions and flexible array members"); [`Reals`] states
//! once per struct that it is a flat run of `ufbx_real`s, and the views below
//! spell the overlays on top of it.

use crate::generated::*;
use crate::native::view::{Mode, Mut, Run, View};
use crate::prelude::Real;

/// # Safety
/// `Self` must be `#[repr(C)]` and consist of exactly [`N`](Reals::N) `Real`s,
/// with no padding.
pub(crate) unsafe trait Reals: Copy {
    const N: usize;
}

macro_rules! reals {
    ($($ty:ident { $($field:ident)* })*) => {$(
        const _: () = {
            // Names every field, so one that is not a `Real` fails to compile.
            const fn fields(v: &$ty) -> [&Real; [$(stringify!($field)),*].len()] {
                let $ty { $($field),* } = v;
                [$($field),*]
            }
            let _ = fields;
            assert!(size_of::<$ty>() == [$(stringify!($field)),*].len() * size_of::<Real>());
            assert!(align_of::<$ty>() == align_of::<Real>());
        };
        // SAFETY: a generated `#[repr(C)]` struct whose fields are all `Real`s
        // and fill it completely (checked above).
        unsafe impl Reals for $ty {
            const N: usize = [$(stringify!($field)),*].len();
        }
    )*};
}

reals! {
    Vec2 { x y }
    Vec3 { x y z }
    Vec4 { x y z w }
    Quat { x y z w }
    Matrix { m00 m10 m20 m01 m11 m21 m02 m12 m22 m03 m13 m23 }
}

impl<T: Reals, M: Mode> View<T, M> {
    /// C: the `ufbx_real v[N]` union arm.
    #[inline(always)]
    pub(crate) fn reals(&self) -> Run<'_, Real, M> {
        // SAFETY: the viewed struct is `N` contiguous `Real`s (`Reals`), and
        // the run covers exactly it with the view's own provenance.
        unsafe { Run::mint(self.as_ptr() as *mut Real, T::N) }
    }
}

#[cfg(feature = "subdivision")]
impl<'a, M: Mode> Run<'a, u8, M> {
    /// C: `(T*)ptr` for bytes that hold one `T`; its size and alignment are checked.
    #[inline(always)]
    pub(crate) fn cast_reals<T: Reals>(self) -> &'a View<T, M> {
        assert!(self.len() == size_of::<T>() && self.as_ptr().cast::<T>().is_aligned());
        // SAFETY: the run covers one aligned `T` (checked above), which any bytes are
        // valid for (`Reals`).
        let one: Run<'a, T, M> = unsafe { Run::mint(self.as_ptr() as *mut T, 1) };
        one.at(0)
    }
}

#[cfg(feature = "geometry-cache")]
impl<'a, T: Reals, M: Mode> Run<'a, T, M> {
    /// C: `(ufbx_real*)data`, `N` reals per element.
    #[inline(always)]
    pub(crate) fn reals(self) -> Run<'a, Real, M> {
        // SAFETY: each element is `N` contiguous `Real`s (`Reals`), so the run
        // covers exactly this run's own bytes.
        unsafe { Run::mint(self.as_ptr() as *mut Real, self.len() * T::N) }
    }
}

impl<T: Reals, M: Mode> View<T, M> {
    /// C: `(ufbx_vec3*)p`, the three leading components.
    #[inline(always)]
    pub(crate) fn xyz_view(&self) -> &View<Vec3, M> {
        const { assert!(T::N >= 3) };
        // SAFETY: the viewed struct starts with at least three flat `Real`s
        // (`Reals`), i.e. a `Vec3`.
        unsafe { View::mint(self.as_ptr() as *mut Vec3) }
    }
}

impl<M: Mode> View<Vec4, M> {
    /// C: the `value_real` arm overlaying the first component.
    #[inline(always)]
    pub(crate) fn x(&self) -> Real {
        self.copied().x
    }
}

impl View<Vec4, Mut> {
    #[inline(always)]
    pub(crate) fn set_x(&self, value: Real) {
        self.reals().write_at(0, value);
    }
    #[inline(always)]
    pub(crate) fn set_y(&self, value: Real) {
        self.reals().write_at(1, value);
    }
    #[inline(always)]
    pub(crate) fn set_z(&self, value: Real) {
        self.reals().write_at(2, value);
    }
    #[inline(always)]
    pub(crate) fn set_w(&self, value: Real) {
        self.reals().write_at(3, value);
    }
}

impl<M: Mode> View<Matrix, M> {
    /// C: `m->cols[index]`.
    #[inline(always)]
    pub(crate) fn col(&self, index: usize) -> &View<Vec3, M> {
        assert!(index < 4);
        // SAFETY: a `Matrix` is twelve flat `Real`s (`Reals`), i.e. four
        // consecutive `Vec3`s, and the assertion keeps `index` inside it.
        unsafe { View::mint((self.as_ptr() as *mut Vec3).add(index)) }
    }
}

impl View<Vec3, Mut> {
    /// C: `v->x *= scale; v->y *= scale; v->z *= scale;`
    #[inline(always)]
    pub(crate) fn scale_by(&self, scale: Real) {
        self.set_x(self.x() * scale);
        self.set_y(self.y() * scale);
        self.set_z(self.z() * scale);
    }
}
