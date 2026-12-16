//! Dialect-independent owners and typed SSA handles for TableGen front ends.
//! Each build closure has a fresh invariant lifetime, including nested modules.
//! A pass can only receive the finished module, after all handles have expired.

use super::{Context, append_bytes, capture_diagnostics, ffi, string_ref};
use std::{ffi::c_void, marker::PhantomData};

type Scope<'ir> = PhantomData<fn(&'ir ()) -> &'ir ()>;

mod private {
    pub trait Sealed {}
}

/// Rust types used as markers for MLIR's signless scalars and fixed vectors.
pub trait Type: private::Sealed + Copy + 'static {
    #[doc(hidden)]
    const INDEX: usize;
}

macro_rules! types {
    ($($ty:ty => $index:expr),* $(,)?) => {
        $(impl private::Sealed for $ty {} impl Type for $ty { const INDEX: usize = $index; })*
    };
}
types!(i32=>0, i64=>1, f32=>2, [i32;3]=>3, [f32;3]=>4, [f32;4]=>5);

/// A reusable single-threaded context. Register external dialects before
/// constructing a block; the caller keeps no ownership of the context.
pub struct Session {
    context: Context,
    location: ffi::MlirLocation,
    types: [ffi::MlirType; 6],
}

impl Session {
    pub fn new() -> Self {
        let context = Context::bare();
        // All types and locations are interned and owned by this context.
        unsafe {
            let i32_ty = ffi::mlirIntegerTypeGet(context.0, 32);
            let i64_ty = ffi::mlirIntegerTypeGet(context.0, 64);
            let fp = ffi::mlirF32TypeGet(context.0);
            let vector = |n: i64, ty| ffi::mlirVectorTypeGet(1, &n, ty);
            Self {
                location: ffi::mlirLocationUnknownGet(context.0),
                types: [
                    i32_ty,
                    i64_ty,
                    fp,
                    vector(3, i32_ty),
                    vector(3, fp),
                    vector(4, fp),
                ],
                context,
            }
        }
    }

    /// Borrow the native context for dialect registration. It must never be
    /// destroyed by the consumer or used after this session is dropped.
    pub fn as_raw(&self) -> *mut c_void {
        self.context.0.ptr
    }

    pub fn build(
        &self,
        body: impl for<'ir> FnOnce(&Block<'ir>) -> Result<(), String>,
    ) -> Result<BuiltModule<'_>, String> {
        // The module owns its block and all operations appended to that block.
        let raw = unsafe { ffi::mlirModuleCreateEmpty(self.location) };
        let module = BuiltModule { raw, session: self };
        body(&Block {
            raw: unsafe { ffi::mlirModuleGetBody(raw) },
            session: self,
            scope: PhantomData,
        })?;
        Ok(module)
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

pub struct BuiltModule<'ctx> {
    raw: ffi::MlirModule,
    session: &'ctx Session,
}

impl Drop for BuiltModule<'_> {
    fn drop(&mut self) {
        // The session is borrowed through the entire lifetime of the module.
        unsafe { ffi::mlirModuleDestroy(self.raw) }
    }
}

impl BuiltModule<'_> {
    /// For a synchronous pass pipeline. The opaque handle is borrowed;
    /// callers may mutate the IR but must not destroy or retain the module.
    pub fn as_raw_mut(&mut self) -> *const c_void {
        self.raw.ptr
    }

    pub fn verify(&self) -> Result<(), String> {
        capture_diagnostics(&self.session.context, || {
            // No mutation can run concurrently with this shared borrow.
            unsafe { ffi::mlirOperationVerify(ffi::mlirModuleGetOperation(self.raw)) }
                .then_some(())
                .ok_or("MLIR verification failed")
        })
    }

    pub fn dump(&self) -> String {
        let mut bytes = Vec::<u8>::new();
        // The printer invokes append_bytes synchronously.
        unsafe {
            ffi::mlirOperationPrint(
                ffi::mlirModuleGetOperation(self.raw),
                Some(append_bytes),
                (&raw mut bytes).cast(),
            )
        };
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Value<'ir, T> {
    raw: *const c_void,
    scope: Scope<'ir>,
    marker: PhantomData<T>,
}

impl<T: Type> Value<'_, T> {
    /// Borrowed by the generated C ABI only for the operation being built.
    pub fn as_raw(self) -> *const c_void {
        self.raw
    }

    pub fn as_raw_slice(values: &[Self]) -> *const *const c_void {
        // Value is transparent over a single opaque pointer.
        values.as_ptr().cast()
    }
}

pub struct Block<'ir> {
    session: &'ir Session,
    raw: ffi::MlirBlock,
    scope: Scope<'ir>,
}

impl<'ir> Block<'ir> {
    /// Adds a nested builtin.module with a string attribute. Its independent
    /// scope prevents passing operands between sibling kernel bodies.
    pub fn nested(
        &self,
        key: &str,
        name: &str,
        body: impl for<'inner> FnOnce(&Block<'inner>) -> Result<(), String>,
    ) -> Result<(), String> {
        // Transfer the new module's ownership to the parent before invoking
        // the closure, so an error cannot leak a detached module.
        let raw = unsafe {
            let module = ffi::mlirModuleCreateEmpty(self.session.location);
            let op = ffi::mlirModuleGetOperation(module);
            let value = ffi::mlirStringAttrGet(self.session.context.0, string_ref(name));
            ffi::mlirOperationSetAttributeByName(op, string_ref(key), value);
            ffi::mlirBlockAppendOwnedOperation(self.raw, op);
            ffi::mlirModuleGetBody(module)
        };
        body(&Block {
            session: self.session,
            raw,
            scope: PhantomData,
        })
    }

    /// Invoke the ODS constructor with the current block and its interned result type.
    ///
    /// # Safety
    /// The generated constructor must synchronously append a single-result
    /// operation of type T to this block and return that result's MLIR handle.
    pub unsafe fn result<T: Type>(
        &self,
        name: &str,
        build: impl FnOnce(*mut c_void, *const c_void) -> *const c_void,
    ) -> Result<Value<'ir, T>, String> {
        let ptr = build(self.raw.ptr, self.session.types[T::INDEX].ptr);
        if ptr.is_null() {
            return Err(format!("cannot build {name}"));
        }
        Ok(Value {
            raw: ptr,
            scope: PhantomData,
            marker: PhantomData,
        })
    }

    /// # Safety
    /// The generated constructor must synchronously append a result-free
    /// operation to this block and must not retain the borrowed handle.
    pub unsafe fn effect(
        &self,
        name: &str,
        build: impl FnOnce(*mut c_void) -> *const c_void,
    ) -> Result<(), String> {
        if build(self.raw.ptr).is_null() {
            return Err(format!("cannot build {name}"));
        }
        Ok(())
    }
}
