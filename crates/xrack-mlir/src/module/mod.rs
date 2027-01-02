use crate::OperationKind;
use crate::ffi;
use std::{
    cell::Cell,
    collections::BTreeSet,
    ffi::c_void,
    fmt,
    hash::{Hash, Hasher},
    marker::PhantomData,
    rc::Rc,
};
use xrack_syntax::ast::{Parameter, Span, Type};
use xrack_syntax::builtins::ItemKind;

pub(crate) const SOURCE_MODULE: &str = "xr.source_module";
const MEDIA_SOURCE_FILE: &str = "xr.media_source_file";
const HOST_STORAGE: &str = "xr.host_storage";

pub mod builder;
mod component_passes;
pub use component_passes::ComponentPassCache;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pipeline {
    Full,
    Components,
    Planning,
}

struct Context(ffi::MlirContext);

impl Context {
    fn bare() -> Self {
        // Diagnostics are collected synchronously on the calling thread.
        Self(unsafe { ffi::mlirContextCreateWithThreading(false) })
    }

    fn new() -> Self {
        let context = Self::bare();
        unsafe { ffi::mlirDialectHandleLoadDialect(ffi::mlirGetDialectHandle__xr__(), context.0) };
        context
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // The module is destroyed before its context.
        unsafe { ffi::mlirContextDestroy(self.0) };
    }
}

struct PassManager(ffi::MlirPassManager);

impl Drop for PassManager {
    fn drop(&mut self) {
        // The manager is scoped to the call that borrows its context.
        unsafe { ffi::mlirPassManagerDestroy(self.0) };
    }
}

pub(crate) type CheckedBodies =
    Rc<std::collections::BTreeMap<String, xrack_ir::semantic::CheckedComponent>>;

/// An owned MLIR module. Read-only handles borrow it and cannot survive a pass run.
pub struct Module {
    raw: ffi::MlirModule,
    context: Rc<Context>,
    verified: Cell<bool>,
    // Exact frontend identities for a freshly lowered module in this context.
    // Arbitrary MLIR rewrites, parsing and bytecode transfers cannot carry them.
    pub(crate) lowered: Cell<Option<CheckedBodies>>,
    visual_cache_plan: bool,
    _retained_bytecode: Option<Vec<u8>>,
}

/// One previously optimized, verified generation. Compare the complete
/// raw bytecode *after* text embedding. A match requires identical resources,
/// source locations, records and bodies. No untrusted bytecode is imported.
#[derive(Default)]
pub struct OptimizationCache {
    entry: Option<(Vec<u8>, PreparedModule)>,
    hit: bool,
}

impl OptimizationCache {
    /// Start a request that may fail before reaching optimization.
    pub fn reset_hit(&mut self) {
        self.hit = false;
    }

    pub fn hit(&self) -> bool {
        self.hit
    }

    pub fn optimize(&mut self, module: Module) -> Result<Module, String> {
        self.optimize_with(module, |module| module.run_pipeline(false, None))
    }

    pub fn optimize_components(
        &mut self,
        module: Module,
        passes: &mut ComponentPassCache,
    ) -> Result<Module, String> {
        passes.reset();
        self.optimize_with(module, |module| passes.optimize(module))
    }

    fn optimize_with(
        &mut self,
        module: Module,
        optimize: impl FnOnce(Module) -> Result<Module, String>,
    ) -> Result<Module, String> {
        self.hit = false;
        let key = module.prepare_transfer()?.bytecode;
        if let Some((previous, ir)) = &self.entry
            && previous == &key
        {
            self.hit = true;
            return ir.clone().open();
        }
        let optimized = optimize(module)?;
        self.entry = Some((key, optimized.prepare_transfer()?));
        Ok(optimized)
    }
}

/// An in-process transfer of verified IR to a context on another thread.
#[doc(hidden)]
#[derive(Clone)]
pub struct PreparedModule {
    bytecode: Vec<u8>,
    visual_cache_plan: bool,
}

impl PreparedModule {
    pub fn open(self) -> Result<Module, String> {
        let mut module = Module::parse_bytes(&self.bytecode)?;
        // Only Module::prepare_transfer can produce this value. Its bytecode
        // represents the already verified IR, including any trusted plans.
        module.verified.set(true);
        module.visual_cache_plan = self.visual_cache_plan;
        module._retained_bytecode = Some(self.bytecode);
        Ok(module)
    }
}

impl fmt::Debug for Module {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Module").finish_non_exhaustive()
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        // The module is owned by Rust. Its context remains alive here.
        unsafe { ffi::mlirModuleDestroy(self.raw) };
    }
}

impl Module {
    fn invalidate_source(&self) {
        self.verified.set(false);
        self.lowered.take();
    }

    pub(crate) fn empty() -> Self {
        Self::in_context(Rc::new(Context::new()))
    }

    pub(crate) fn empty_sibling(&self) -> Self {
        Self::in_context(self.context.clone())
    }

    fn in_context(context: Rc<Context>) -> Self {
        let raw = unsafe { ffi::mlirModuleCreateEmpty(ffi::mlirLocationUnknownGet(context.0)) };
        Self {
            raw,
            context,
            verified: Cell::new(false),
            visual_cache_plan: false,
            _retained_bytecode: None,
            lowered: Cell::default(),
        }
    }

    /// Copy the freshly lowered IR before resource embedding and passes.
    /// The two owned modules share only their interned context.
    pub(crate) fn copy_raw(&self) -> Self {
        debug_assert!(self._retained_bytecode.is_none());
        let raw = unsafe {
            ffi::mlirModuleFromOperation(ffi::mlirOperationClone(ffi::mlirModuleGetOperation(
                self.raw,
            )))
        };
        Self {
            raw,
            context: self.context.clone(),
            verified: Cell::new(false),
            visual_cache_plan: false,
            _retained_bytecode: None,
            lowered: Cell::default(),
        }
    }

    pub(crate) fn append_component(&mut self, op: OperationRef<'_>) {
        // Only complete isolated components are copied. No operand can
        // point into the previous generation or into another context.
        assert_eq!(op.kind(), OperationKind::Component);
        let (context, body) = self.builder_handles();
        unsafe {
            assert_eq!(context.ptr, ffi::mlirOperationGetContext(op.raw).ptr);
            ffi::mlirBlockAppendOwnedOperation(body, ffi::mlirOperationClone(op.raw));
        }
    }

    pub(crate) fn builder_handles(&mut self) -> (ffi::MlirContext, ffi::MlirBlock) {
        self.invalidate_source();
        (self.context.0, unsafe { ffi::mlirModuleGetBody(self.raw) })
    }

    fn parse_bytes(source: &[u8]) -> Result<Self, String> {
        let context = Context::new();
        let raw = capture_diagnostics(&context, || {
            // Source may be MLIR bytecode. Its bytes are borrowed by the parser
            // for the duration of the call.
            let source = ffi::MlirStringRef {
                data: source.as_ptr().cast(),
                length: source.len(),
            };
            let raw = unsafe { ffi::mlirModuleCreateParse(context.0, source) };
            if raw.ptr.is_null() {
                return Err("failed to parse MLIR module");
            }
            Ok(raw)
        })?;
        Ok(Self {
            raw,
            context: Rc::new(context),
            verified: Cell::new(false),
            visual_cache_plan: false,
            _retained_bytecode: None,
            lowered: Cell::default(),
        })
    }

    /// Parse and verify XR IR without running its optimization pipeline.
    pub fn parse(source: &str) -> Result<Self, String> {
        let mut module = Self::parse_bytes(source.as_bytes())?;
        // Convert the legacy textual kind at the module boundary.
        unsafe { ffi::xrackMlirNormalizeElementKinds(module.raw) };
        module.verify()?;
        module.normalize_element_keys();
        module.verify()?;
        Ok(module)
    }

    fn normalize_element_keys(&mut self) {
        fn collect<'m>(
            parent: OperationRef<'m>,
            used: &mut BTreeSet<String>,
            missing_keys: &mut Vec<OperationRef<'m>>,
            root_to_normalize: &mut Option<OperationRef<'m>>,
        ) {
            for op in parent.children() {
                if !matches!(op.kind(), OperationKind::Element | OperationKind::Instance) {
                    continue;
                }
                let key = op.attribute("key").or_else(|| op.attribute("id"));
                let is_root = parent.kind() == OperationKind::Component;
                if is_root {
                    // The dialect resolves root references through the component.
                    if key != Some("root") {
                        *root_to_normalize = Some(op);
                    }
                } else if let Some(key) = key.filter(|key| !key.is_empty()) {
                    used.insert(key.to_owned());
                } else {
                    missing_keys.push(op);
                }
                collect(op, used, missing_keys, root_to_normalize);
            }
        }

        for component in self
            .operations()
            .filter(|op| op.kind() == OperationKind::Component)
        {
            let mut used = BTreeSet::from(["root".to_owned()]);
            let mut missing_keys = Vec::new();
            let mut root_to_normalize = None;
            collect(
                component,
                &mut used,
                &mut missing_keys,
                &mut root_to_normalize,
            );
            let candidates = (0..).map(|index| format!("__xr_anon_{index}"));
            let generated = missing_keys
                .into_iter()
                .zip(candidates.filter(|candidate| !used.contains(candidate)));
            for (op, key) in root_to_normalize
                .into_iter()
                .map(|op| (op, "root".to_owned()))
                .chain(generated)
            {
                self.invalidate_source();
                let selector = op
                    .children()
                    .find(|child| child.kind() == OperationKind::StateSelect);
                // The key and the local selector's owner are verified together.
                // Both attributes belong to the module and are updated before it is shared.
                unsafe {
                    let value = ffi::mlirStringAttrGet(self.context.0, string_ref(&key));
                    ffi::mlirOperationSetInherentAttributeByName(op.raw, string_ref("key"), value);
                    if let Some(selector) = selector {
                        ffi::mlirOperationSetInherentAttributeByName(
                            selector.raw,
                            string_ref("owner"),
                            value,
                        );
                    }
                }
            }
        }
    }

    /// Verify the ODS operations and XR's module-wide constraints.
    pub fn verify(&self) -> Result<(), String> {
        if self.verified.get() {
            return Ok(());
        }
        capture_diagnostics(&self.context, || {
            let op = unsafe { ffi::mlirModuleGetOperation(self.raw) };
            if !unsafe { ffi::mlirOperationVerify(op) }
                || !unsafe { ffi::xrackMlirVerifyModule(self.raw) }
            {
                return Err("XR module verification failed");
            }
            Ok(())
        })?;
        crate::visual::verify_element_interfaces(self)?;
        self.verified.set(true);
        Ok(())
    }

    /// Consume the module before running mutating passes, invalidating old borrows.
    pub fn optimize(self) -> Result<Self, String> {
        self.run_pipeline(true, None)
    }

    /// Opt-in only. The normal compiler, preview and runtime pay no snapshot cost.
    pub fn optimize_with_report(self) -> Result<(Self, serde_json::Value), String> {
        let mut output = Vec::new();
        let module = self.run_pipeline(true, Some(&mut output))?;
        let passes = serde_json::Deserializer::from_slice(&output)
            .into_iter::<serde_json::Value>()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("invalid MLIR report: {e}"))?;
        let report = module.optimization_report(passes);
        Ok((module, report))
    }

    fn run_pipeline(
        mut self,
        verify_each: bool,
        report: Option<&mut Vec<u8>>,
    ) -> Result<Self, String> {
        self.verify()?;
        self.run_passes(Pipeline::Full, verify_each, report)?;
        self.finish_pipeline()
    }

    fn run_passes(
        &mut self,
        stage: Pipeline,
        verify_each: bool,
        report: Option<&mut Vec<u8>>,
    ) -> Result<(), String> {
        self.invalidate_source();
        capture_diagnostics(&self.context, || {
            let manager = PassManager(unsafe { ffi::mlirPassManagerCreate(self.context.0) });
            // The operation, manager and dialect all belong to this context.
            unsafe {
                ffi::mlirPassManagerEnableVerifier(manager.0, verify_each);
                match stage {
                    Pipeline::Full => ffi::xrackMlirAddPipeline(manager.0),
                    Pipeline::Components => ffi::xrackMlirAddComponentPipeline(manager.0),
                    Pipeline::Planning => ffi::xrackMlirAddPlanningPipeline(manager.0),
                }
                // The manager and its synchronous instrumentation are dropped
                // before this exclusive output buffer leaves the closure.
                if let Some(output) = report {
                    ffi::xrackMlirEnablePassReport(manager.0, Some(append_bytes), data(output));
                }
                let result =
                    ffi::mlirPassManagerRunOnOp(manager.0, ffi::mlirModuleGetOperation(self.raw));
                // Mirrors mlirLogicalResultIsSuccess, a static inline C helper.
                if result.value == 0 {
                    return Err("XR optimization pipeline failed");
                }
                // Iteration retains full input and output verification, but
                // avoids verifying every intermediate representation.
                if stage != Pipeline::Components
                    && ((!verify_each
                        && !ffi::mlirOperationVerify(ffi::mlirModuleGetOperation(self.raw)))
                        || !ffi::xrackMlirVerifyModule(self.raw))
                {
                    return Err("optimized XR module verification failed");
                }
            }
            Ok(())
        })
    }

    fn finish_pipeline(mut self) -> Result<Self, String> {
        crate::visual::verify_element_interfaces(&self)?;
        self.verified.set(true);
        self.visual_cache_plan = true;
        Ok(self)
    }

    /// Only use visual annotations created by this module's optimization pipeline.
    pub fn has_visual_cache_plan(&self) -> bool {
        self.visual_cache_plan
    }

    pub fn operations(&self) -> impl Iterator<Item = OperationRef<'_>> {
        // The module body always exists and is owned by the module.
        BlockRef {
            raw: unsafe { ffi::mlirModuleGetBody(self.raw) },
            owner: PhantomData,
        }
        .operations()
    }

    fn visit_operations(
        &self,
        mut visitor: impl FnMut(OperationRef<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        fn visit(
            op: OperationRef<'_>,
            visitor: &mut impl FnMut(OperationRef<'_>) -> Result<(), String>,
        ) -> Result<(), String> {
            visitor(op)?;
            for child in op.children() {
                visit(child, visitor)?;
            }
            Ok(())
        }

        self.invalidate_source();
        for op in self.operations() {
            visit(op, &mut visitor)?;
        }
        Ok(())
    }

    /// Embed text assets before optimization. Already embedded text is independent of its source file.
    pub fn embed_text_files(
        self,
        mut load: impl FnMut(OperationRef<'_>) -> Result<String, String>,
    ) -> Result<Self, String> {
        let verified = self.verified.get();
        let mut lowered = self.lowered.take();
        let mut modified = false;
        self.visit_operations(|op| {
            if op.kind() == OperationKind::TextFile && op.attribute("contents").is_none() {
                let contents = load(op)?;
                modified = true;
                // Embedded bytes are external to semantic analysis. Exclude
                // just this body from identity-based reuse, even if its text
                // changed in a request that failed before running passes.
                if let Some(bodies) = &mut lowered {
                    let owner = std::iter::successors(op.parent(), |op| op.parent())
                        .find(|op| op.kind() == OperationKind::Component)
                        .and_then(|op| op.attribute("sym_name"));
                    if let Some(name) = owner {
                        Rc::make_mut(bodies).remove(name);
                    } else {
                        lowered = None;
                    }
                }
                // The consumed module owns the context and every text-file operation.
                unsafe {
                    let value = ffi::mlirStringAttrGet(self.context.0, string_ref(&contents));
                    ffi::mlirOperationSetInherentAttributeByName(
                        op.raw,
                        string_ref("contents"),
                        value,
                    );
                }
            }
            Ok(())
        })?;
        if !modified {
            self.verified.set(verified);
        }
        self.lowered.set(lowered);
        Ok(self)
    }

    /// Rewrite the file-relative paths carried by fonts, images and catalogs.
    pub fn map_file_resource_paths(
        self,
        mut map: impl FnMut(&str) -> Result<String, String>,
    ) -> Result<Self, String> {
        self.visit_operations(|op| {
            let attribute = match op.kind() {
                OperationKind::Font | OperationKind::TranslationCatalog => Some("path"),
                OperationKind::ImageUrl
                | OperationKind::MeshUrl
                | OperationKind::MeshLodUrl
                | OperationKind::MeshLightmapUrl
                | OperationKind::MeshLodLightmapUrl
                | OperationKind::InstanceTableUrl
                | OperationKind::TextureUrl
                | OperationKind::TextureMipUrl
                | OperationKind::ShaderUrl
                | OperationKind::MaterialShaderUrl
                | OperationKind::SkyShaderUrl
                | OperationKind::EnvironmentUrl
                | OperationKind::ParticleShapeUrl => Some("value"),
                _ => None,
            };
            if let Some(attribute) = attribute {
                let path = op.attr(attribute)?;
                if !path.is_empty() {
                    let mapped = if matches!(
                        op.kind(),
                        OperationKind::TextureUrl | OperationKind::TextureMipUrl
                    ) {
                        xrack_syntax::texture_source::map_paths(path, &mut map)?
                    } else {
                        map(path)?
                    };
                    if mapped != path {
                        // The consumed module owns the operation and its context.
                        unsafe {
                            let value = ffi::mlirStringAttrGet(self.context.0, string_ref(&mapped));
                            ffi::mlirOperationSetInherentAttributeByName(
                                op.raw,
                                string_ref(attribute),
                                value,
                            );
                        }
                    }
                }
            }
            Ok(())
        })?;
        Ok(self)
    }

    /// Mark storage restored by an embedding host before optimization.
    /// A host write is observable even when there is no assignment in source.
    /// This does not change XRack visibility, types or binding semantics.
    pub fn with_host_storage(self, component: &str, fields: &[&str]) -> Result<Self, String> {
        self.invalidate_source();
        let owner = self
            .operations()
            .find(|op| {
                op.kind() == OperationKind::Component && op.attribute("sym_name") == Some(component)
            })
            .ok_or_else(|| format!("Unknown storage component {component}"))?;
        let mut pending = fields.iter().copied().collect::<BTreeSet<_>>();
        if pending.len() != fields.len() {
            return Err("Duplicate host storage field".into());
        }
        for property in owner.children_of(OperationKind::Property) {
            let name = property.attr("name")?;
            if !pending.remove(name) {
                continue;
            }
            if !matches!(property.attribute("mode"), None | Some("once" | "stored"))
                || property.attribute("alias") == Some("true")
                || !matches!(
                    property.operand(0).and_then(|v| v.xr_type().ok()),
                    Some(Type::Bool | Type::Int | Type::Float | Type::String | Type::Vector3D)
                )
            {
                return Err(format!(
                    "{component}.{name} is not a stored scalar property"
                ));
            }
            // The module is consumed. The operation and the interned
            // attribute are owned by the same context for this traversal.
            unsafe {
                let value = ffi::mlirStringAttrGet(self.context.0, string_ref("true"));
                ffi::mlirOperationSetDiscardableAttributeByName(
                    property.raw,
                    string_ref(HOST_STORAGE),
                    value,
                );
            }
        }
        if let Some(field) = pending.first() {
            return Err(format!("Unknown storage field {component}.{field}"));
        }
        Ok(self)
    }

    /// Record the paths of file-backed runtime declarations relative to exported MLIR.
    pub fn map_runtime_asset_source_files(
        self,
        mut map: impl FnMut(OperationRef<'_>) -> Result<String, String>,
    ) -> Result<Self, String> {
        self.visit_operations(|op| {
            if op.kind() == OperationKind::SourceDirectory
                || (op.kind() == OperationKind::Element
                    && matches!(
                        op.item_kind(),
                        Some(
                            ItemKind::MediaPlayer | ItemKind::SoundEffect | ItemKind::MeshLoader3D
                        )
                    ))
            {
                let path = map(op)?;
                // The module owns the operation and string attribute.
                unsafe {
                    let value = ffi::mlirStringAttrGet(self.context.0, string_ref(&path));
                    ffi::mlirOperationSetDiscardableAttributeByName(
                        op.raw,
                        string_ref(MEDIA_SOURCE_FILE),
                        value,
                    );
                }
            }
            Ok(())
        })?;
        Ok(self)
    }

    /// Change source filenames after resolving resources. Preserve authored
    /// ranges, call sites and fused locations, including block arguments.
    pub fn map_source_filenames(self, map: impl Fn(&str) -> String) -> Result<Self, String> {
        let mut cache = std::collections::HashMap::new();
        let mut remap = |loc| map_location(loc, &map, &mut cache, 0);
        // Locations are immutable, interned in this module's context. Updating
        // an operation or argument location does not invalidate the traversal.
        unsafe {
            let root = ffi::mlirModuleGetOperation(self.raw);
            ffi::mlirOperationSetLocation(root, remap(ffi::mlirOperationGetLocation(root))?);
        }
        self.visit_operations(|op| {
            unsafe {
                ffi::mlirOperationSetLocation(
                    op.raw,
                    remap(ffi::mlirOperationGetLocation(op.raw))?,
                );
                for block in op.regions().flat_map(|region| region.blocks()) {
                    for i in 0..ffi::mlirBlockGetNumArguments(block.raw) {
                        let arg = ffi::mlirBlockGetArgument(block.raw, i);
                        ffi::mlirBlockArgumentSetLocation(
                            arg,
                            remap(ffi::mlirValueGetLocation(arg))?,
                        );
                    }
                }
            }
            Ok(())
        })?;
        Ok(self)
    }

    /// Serialize verified IR for an in-process handoff. The native context
    /// and all borrowed operation handles remain on their originating thread.
    #[doc(hidden)]
    pub fn prepare_transfer(&self) -> Result<PreparedModule, String> {
        self.verify()?;
        let mut bytecode = Vec::new();
        // The bytecode writer calls the append callback synchronously.
        unsafe {
            ffi::mlirOperationWriteBytecode(
                ffi::mlirModuleGetOperation(self.raw),
                Some(append_bytes),
                data(&mut bytecode),
            );
        }
        Ok(PreparedModule {
            bytecode,
            visual_cache_plan: self.visual_cache_plan,
        })
    }

    pub fn to_mlir(&self) -> String {
        let mut output = Vec::new();
        // Printing invokes the callback synchronously and does not mutate IR.
        unsafe {
            let flags = ffi::mlirOpPrintingFlagsCreate();
            ffi::mlirOpPrintingFlagsEnableDebugInfo(flags, true, false);
            ffi::mlirOperationPrintWithFlags(
                ffi::mlirModuleGetOperation(self.raw),
                flags,
                Some(append_bytes),
                data(&mut output),
            );
            ffi::mlirOpPrintingFlagsDestroy(flags);
        }
        String::from_utf8_lossy(&output).into_owned()
    }
}

pub fn process(source: &str) -> Result<Module, String> {
    Module::parse(source)?.optimize()
}

/// Decode the finite floating-point spellings accepted by the XR dialect.
pub fn parse_float_literal(spelling: &str) -> Option<f64> {
    let mut value = 0.0;
    let parsed = unsafe { ffi::xrackMlirParseFloatLiteral(string_ref(spelling), &mut value) };
    parsed.then_some(value)
}

pub(crate) fn string_ref(text: &str) -> ffi::MlirStringRef {
    ffi::MlirStringRef {
        data: text.as_ptr().cast(),
        length: text.len(),
    }
}

// Caller supplies the lifetime of the native owner of this string.
unsafe fn bytes<'a>(text: ffi::MlirStringRef) -> &'a [u8] {
    if text.length == 0 {
        return &[];
    }
    // A nonempty MlirStringRef points to initialized bytes owned by MLIR.
    unsafe { std::slice::from_raw_parts(text.data.cast(), text.length) }
}

fn data(output: &mut Vec<u8>) -> *mut c_void {
    (output as *mut Vec<u8>).cast()
}

unsafe extern "C" fn append_bytes(text: ffi::MlirStringRef, output: *mut c_void) {
    // The caller supplies an exclusive, live buffer for this synchronous callback.
    unsafe { &mut *output.cast::<Vec<u8>>() }.extend_from_slice(unsafe { bytes(text) });
}

unsafe extern "C" fn collect_diagnostic(
    diag: ffi::MlirDiagnostic,
    output: *mut c_void,
) -> ffi::MlirLogicalResult {
    // Printing consumes the diagnostic before the handler returns.
    unsafe { ffi::mlirDiagnosticPrint(diag, Some(append_bytes), output) };
    unsafe { &mut *output.cast::<Vec<u8>>() }.push(b'\n');
    // Mirrors the inline mlirLogicalResultSuccess helper.
    ffi::MlirLogicalResult { value: 1 }
}

fn capture_diagnostics<T>(
    context: &Context,
    call: impl FnOnce() -> Result<T, &'static str>,
) -> Result<T, String> {
    struct Attachment<'a> {
        context: &'a Context,
        id: ffi::MlirDiagnosticHandlerID,
        buffer: *mut Vec<u8>,
    }
    impl Drop for Attachment<'_> {
        fn drop(&mut self) {
            // Detach before releasing the callback's user data.
            unsafe {
                ffi::mlirContextDetachDiagnosticHandler(self.context.0, self.id);
                drop(Box::from_raw(self.buffer));
            }
        }
    }
    let buffer = Box::into_raw(Box::new(Vec::<u8>::new()));
    // The attachment owns this allocation until the callback is detached.
    let id = unsafe {
        ffi::mlirContextAttachDiagnosticHandler(
            context.0,
            Some(collect_diagnostic),
            buffer.cast(),
            None,
        )
    };
    let attachment = Attachment {
        context,
        id,
        buffer,
    };
    call().map_err(|fallback| {
        // The synchronous operation and all its diagnostic callbacks have returned.
        let diagnostics = unsafe { &*attachment.buffer };
        if diagnostics.is_empty() {
            fallback.to_owned()
        } else {
            String::from_utf8_lossy(diagnostics).into_owned()
        }
    })
}

#[derive(Clone, Copy, Debug)]
pub struct OperationRef<'m> {
    raw: ffi::MlirOperation,
    owner: PhantomData<&'m Module>,
}

/// A declaration's data without locations, SSA numbering or nested bodies.
#[derive(PartialEq, Eq)]
pub struct Declaration {
    name: String,
    attributes: Vec<(Vec<u8>, Vec<u8>)>,
    inputs: Vec<String>,
}

impl<'m> OperationRef<'m> {
    pub fn declaration(self) -> Declaration {
        // Printing individual operation bodies would number SSA values
        // throughout the enclosing region once for every declaration.
        let mut attributes = Vec::new();
        // The module owns every attribute. Copy both name and value while
        // that module is borrowed and the synchronous callback is active.
        unsafe {
            for index in 0..ffi::mlirOperationGetNumAttributes(self.raw) {
                let attr = ffi::mlirOperationGetAttribute(self.raw, index);
                let name = bytes(ffi::mlirIdentifierStr(attr.name)).to_vec();
                let mut value = Vec::new();
                ffi::mlirAttributePrint(attr.attribute, Some(append_bytes), data(&mut value));
                attributes.push((name, value));
            }
        }
        Declaration {
            name: self.name().to_owned(),
            attributes,
            inputs: (0..self.operand_count())
                .filter_map(|i| self.operand(i))
                .map(|v| v.type_name())
                .collect(),
        }
    }

    /// Exact in-process comparison of isolated top-level XR operations.
    /// Include regions and diagnostic locations. These bytes are never loaded.
    pub fn definition_bytes(self) -> Vec<u8> {
        assert!(matches!(
            self.kind(),
            OperationKind::Component | OperationKind::RecordDecl
        ));
        let mut output = Vec::new();
        // The writer borrows the operation and output synchronously.
        unsafe {
            ffi::mlirOperationWriteBytecode(self.raw, Some(append_bytes), data(&mut output));
        }
        output
    }

    pub(crate) fn identity(self) -> usize {
        self.raw.ptr as usize
    }

    pub(crate) fn parent(self) -> Option<Self> {
        // The ancestor belongs to the same borrowed module as this operation.
        Self::from_raw(unsafe { ffi::mlirOperationGetParentOperation(self.raw) })
    }

    fn from_raw(raw: ffi::MlirOperation) -> Option<Self> {
        (!raw.ptr.is_null()).then_some(Self {
            raw,
            owner: PhantomData,
        })
    }

    /// Both hosts use lazy equality validation for immutable scalar results.
    /// Models and resources can change behind a stable handle. A literal has
    /// no sources and therefore never needs an additional refresh callback.
    pub fn compares_formula_result(self, ty: &Type) -> bool {
        self.kind() == OperationKind::Property
            && self.attribute("mode") == Some("formula")
            && self.attribute("alias") != Some("true")
            && matches!(
                ty,
                Type::Int
                    | Type::Bool
                    | Type::Float
                    | Type::Length
                    | Type::Percent
                    | Type::Color
                    | Type::String
            )
            && self
                .operand(0)
                .and_then(ValueRef::defining_operation)
                .is_some_and(|op| op.kind() != OperationKind::Literal)
    }

    /// The host may checkpoint this field through its private adapter.
    pub fn host_storage(self) -> bool {
        self.kind() == OperationKind::Property && self.attribute(HOST_STORAGE) == Some("true")
    }

    /// A host cannot replace formulas or values supplied by an enclosing binding.
    pub fn host_writable(self) -> bool {
        self.kind() == OperationKind::Property
            && matches!(self.attribute("visibility"), Some("in" | "in-out"))
            && !matches!(self.attribute("mode"), Some("formula" | "bound-input"))
    }

    pub fn kind(self) -> OperationKind {
        OperationKind::parse(self.name())
    }

    #[expect(
        clippy::expect_used,
        reason = "registered operation names and parsed identifiers are UTF-8"
    )]
    pub fn name(self) -> &'m str {
        // Registered operation identifiers are valid UTF-8 and live in the context.
        let name = unsafe { ffi::mlirIdentifierStr(ffi::mlirOperationGetName(self.raw)) };
        std::str::from_utf8(unsafe { bytes(name) }).expect("MLIR operation name is UTF-8")
    }

    /// The built-in type of an XR element.
    pub fn item_kind(self) -> Option<ItemKind> {
        ItemKind::from_builtin_id(unsafe { ffi::xrackMlirGetElementKind(self.raw) })
    }

    pub fn require_item_kind(self) -> Result<ItemKind, String> {
        self.item_kind()
            .ok_or_else(|| format!("{} missing or invalid built-in item kind", self.name()))
    }

    pub fn attribute(self, name: &str) -> Option<&'m str> {
        // String and symbol reference attributes are immutable context-owned values.
        let attr = unsafe { ffi::mlirOperationGetAttributeByName(self.raw, string_ref(name)) };
        if attr.ptr.is_null() {
            return None;
        }
        let text = unsafe {
            if ffi::mlirAttributeIsAString(attr) {
                ffi::mlirStringAttrGetValue(attr)
            } else if ffi::mlirAttributeIsAFlatSymbolRef(attr) {
                ffi::mlirFlatSymbolRefAttrGetValue(attr)
            } else {
                return None;
            }
        };
        std::str::from_utf8(unsafe { bytes(text) }).ok()
    }

    /// Only call for intrinsic bindings. Instance inputs, callbacks and host
    /// properties have user-defined names and remain textual.
    pub fn property_id(self) -> Option<xrack_syntax::property::PropertyId> {
        xrack_syntax::property::PropertyId::parse(self.attribute("name")?)
    }

    pub fn require_property_id(self) -> Result<xrack_syntax::property::PropertyId, String> {
        let name = self.attr("name")?;
        xrack_syntax::property::PropertyId::parse(name)
            .ok_or_else(|| format!("unknown visual property `{name}`"))
    }

    pub fn attr(self, name: &str) -> Result<&'m str, String> {
        self.attribute(name)
            .ok_or_else(|| format!("{} missing or invalid `{name}`", self.name()))
    }

    /// Decode the signature stored by an XR callback or event handler.
    pub fn parameters(self) -> Result<Vec<Parameter>, String> {
        serde_json::from_str(self.attr("parameters")?).map_err(|error| error.to_string())
    }

    pub fn string_array_attribute(self, name: &str) -> Option<Vec<&'m str>> {
        // The array and its strings are immutable and owned by the module context.
        let attr = unsafe { ffi::mlirOperationGetAttributeByName(self.raw, string_ref(name)) };
        if attr.ptr.is_null() || !unsafe { ffi::mlirAttributeIsAArray(attr) } {
            return None;
        }
        (0..unsafe { ffi::mlirArrayAttrGetNumElements(attr) })
            .map(|index| {
                let element = unsafe { ffi::mlirArrayAttrGetElement(attr, index) };
                if !unsafe { ffi::mlirAttributeIsAString(element) } {
                    return None;
                }
                let value = unsafe { ffi::mlirStringAttrGetValue(element) };
                std::str::from_utf8(unsafe { bytes(value) }).ok()
            })
            .collect()
    }

    pub fn integer_attribute(self, name: &str) -> Option<i64> {
        // Only read the value of a valid, context-owned integer attribute.
        let attr = unsafe { ffi::mlirOperationGetAttributeByName(self.raw, string_ref(name)) };
        if attr.ptr.is_null() || !unsafe { ffi::mlirAttributeIsAInteger(attr) } {
            return None;
        }
        let ty = unsafe { ffi::mlirAttributeGetType(attr) };
        if !unsafe { ffi::mlirTypeIsAInteger(ty) }
            || unsafe { ffi::mlirIntegerTypeGetWidth(ty) } > 64
        {
            return None;
        }
        Some(unsafe { ffi::mlirIntegerAttrGetValueInt(attr) })
    }

    pub fn i64_array_attribute(self, name: &str) -> Option<Vec<i64>> {
        let attr = unsafe { ffi::mlirOperationGetAttributeByName(self.raw, string_ref(name)) };
        if attr.ptr.is_null() || !unsafe { ffi::mlirAttributeIsADenseI64Array(attr) } {
            return None;
        }
        Some(
            (0..unsafe { ffi::mlirDenseArrayGetNumElements(attr) })
                .map(|index| unsafe { ffi::mlirDenseI64ArrayGetElement(attr, index) })
                .collect(),
        )
    }

    pub fn f64_array_attribute<const N: usize>(self, name: &str) -> Option<[f64; N]> {
        // Check the element type and length before reading any values.
        let attr = unsafe { ffi::mlirOperationGetAttributeByName(self.raw, string_ref(name)) };
        if attr.ptr.is_null()
            || !unsafe { ffi::mlirAttributeIsADenseF64Array(attr) }
            || unsafe { ffi::mlirDenseArrayGetNumElements(attr) } != N as isize
        {
            return None;
        }
        Some(std::array::from_fn(|index| unsafe {
            ffi::mlirDenseF64ArrayGetElement(attr, index as isize)
        }))
    }

    pub fn operand_count(self) -> usize {
        unsafe { ffi::mlirOperationGetNumOperands(self.raw) as usize }
    }

    pub fn operand(self, index: usize) -> Option<ValueRef<'m>> {
        (index < self.operand_count()).then(|| ValueRef {
            raw: unsafe { ffi::mlirOperationGetOperand(self.raw, index as isize) },
            owner: PhantomData,
        })
    }

    pub fn result_count(self) -> usize {
        unsafe { ffi::mlirOperationGetNumResults(self.raw) as usize }
    }

    pub fn result(self, index: usize) -> Option<ValueRef<'m>> {
        (index < self.result_count()).then(|| ValueRef {
            raw: unsafe { ffi::mlirOperationGetResult(self.raw, index as isize) },
            owner: PhantomData,
        })
    }

    pub fn regions(self) -> impl Iterator<Item = RegionRef<'m>> {
        let count = unsafe { ffi::mlirOperationGetNumRegions(self.raw) };
        (0..count).map(move |index| RegionRef {
            raw: unsafe { ffi::mlirOperationGetRegion(self.raw, index) },
            owner: PhantomData,
        })
    }

    /// Visit immediate children in region, block and operation order. Use
    /// `regions()` when the distinction between regions matters to the caller.
    pub fn children_of(self, kind: OperationKind) -> impl Iterator<Item = OperationRef<'m>> {
        self.children().filter(move |op| op.kind() == kind)
    }

    pub fn children(self) -> impl Iterator<Item = OperationRef<'m>> {
        self.regions()
            .flat_map(RegionRef::blocks)
            .flat_map(BlockRef::operations)
    }

    pub fn span(self) -> Span {
        // The location belongs to the context. Only access its coordinates for this kind.
        unsafe {
            let location = ffi::mlirOperationGetLocation(self.raw);
            if ffi::mlirLocationIsAFileLineColRange(location) {
                return Span {
                    line: ffi::mlirLocationFileLineColRangeGetStartLine(location) as usize,
                    column: ffi::mlirLocationFileLineColRangeGetStartColumn(location) as usize,
                    source: 0,
                };
            }
        }
        Span {
            line: 1,
            column: 1,
            source: 0,
        }
    }

    /// The declaration path recorded relative to an exported MLIR file.
    pub fn exported_runtime_asset_source_file(self) -> Option<&'m str> {
        self.attribute(MEDIA_SOURCE_FILE)
    }

    /// The logical module that declared this symbol. Entry components
    /// have no module attribute. Locations may be rewritten independently.
    pub fn source_module(self) -> Option<&'m str> {
        self.attribute(SOURCE_MODULE)
    }

    /// The primary authored location, including locations wrapped by MLIR rewrites.
    pub fn source_location(self) -> Option<(&'m str, usize, usize)> {
        // The location and filename belong to the module's context.
        let location =
            primary_file_location(unsafe { ffi::mlirOperationGetLocation(self.raw) }, 0)?;
        unsafe {
            let name =
                ffi::mlirIdentifierStr(ffi::mlirLocationFileLineColRangeGetFilename(location));
            Some((
                std::str::from_utf8(bytes(name)).ok()?,
                ffi::mlirLocationFileLineColRangeGetStartLine(location) as usize,
                ffi::mlirLocationFileLineColRangeGetStartColumn(location) as usize,
            ))
        }
    }

    pub fn source_file(self) -> Option<&'m str> {
        // File locations and their names are immutable and owned by the module context.
        let name = unsafe {
            let location = ffi::mlirOperationGetLocation(self.raw);
            if !ffi::mlirLocationIsAFileLineColRange(location) {
                return None;
            }
            ffi::mlirIdentifierStr(ffi::mlirLocationFileLineColRangeGetFilename(location))
        };
        std::str::from_utf8(unsafe { bytes(name) }).ok()
    }
}

fn map_location(
    location: ffi::MlirLocation,
    map: &impl Fn(&str) -> String,
    cache: &mut std::collections::HashMap<*const c_void, ffi::MlirLocation>,
    depth: usize,
) -> Result<ffi::MlirLocation, String> {
    if let Some(&cached) = cache.get(&location.ptr) {
        return Ok(cached);
    }
    if depth >= 64 {
        return Err("MLIR source location nesting exceeds 64 levels".into());
    }
    let mut child = |loc| map_location(loc, map, cache, depth + 1);
    // Getters require their specific location kind. Rebuild in the same
    // context so all nested locations and metadata remain valid.
    let updated = unsafe {
        let context = ffi::mlirLocationGetContext(location);
        if ffi::mlirLocationIsAFileLineColRange(location) {
            let name =
                ffi::mlirIdentifierStr(ffi::mlirLocationFileLineColRangeGetFilename(location));
            let old = std::str::from_utf8(bytes(name)).map_err(|error| error.to_string())?;
            let new = map(old);
            if old == new {
                location
            } else {
                ffi::mlirLocationFileLineColRangeGet(
                    context,
                    string_ref(&new),
                    ffi::mlirLocationFileLineColRangeGetStartLine(location) as u32,
                    ffi::mlirLocationFileLineColRangeGetStartColumn(location) as u32,
                    ffi::mlirLocationFileLineColRangeGetEndLine(location) as u32,
                    ffi::mlirLocationFileLineColRangeGetEndColumn(location) as u32,
                )
            }
        } else if ffi::mlirLocationIsAName(location) {
            ffi::mlirLocationNameGet(
                context,
                ffi::mlirIdentifierStr(ffi::mlirLocationNameGetName(location)),
                child(ffi::mlirLocationNameGetChildLoc(location))?,
            )
        } else if ffi::mlirLocationIsACallSite(location) {
            ffi::mlirLocationCallSiteGet(
                child(ffi::mlirLocationCallSiteGetCallee(location))?,
                child(ffi::mlirLocationCallSiteGetCaller(location))?,
            )
        } else if ffi::mlirLocationIsAFused(location) {
            let count = ffi::mlirLocationFusedGetNumLocations(location) as usize;
            let mut parts = vec![location; count];
            ffi::mlirLocationFusedGetLocations(location, parts.as_mut_ptr());
            for part in &mut parts {
                *part = child(*part)?;
            }
            ffi::mlirLocationFusedGet(
                context,
                count as isize,
                parts.as_ptr(),
                ffi::mlirLocationFusedGetMetadata(location),
            )
        } else {
            location
        }
    };
    cache.insert(location.ptr, updated);
    Ok(updated)
}

fn primary_file_location(location: ffi::MlirLocation, depth: usize) -> Option<ffi::MlirLocation> {
    if depth == 16 {
        return None;
    }
    let child = |location| primary_file_location(location, depth + 1);
    // Each getter is called only after validating the corresponding location kind.
    unsafe {
        if ffi::mlirLocationIsAFileLineColRange(location) {
            Some(location)
        } else if ffi::mlirLocationIsAName(location) {
            child(ffi::mlirLocationNameGetChildLoc(location))
        } else if ffi::mlirLocationIsACallSite(location) {
            child(ffi::mlirLocationCallSiteGetCallee(location))
                .or_else(|| child(ffi::mlirLocationCallSiteGetCaller(location)))
        } else if ffi::mlirLocationIsAFused(location) {
            let count = ffi::mlirLocationFusedGetNumLocations(location) as usize;
            let mut locations = vec![location; count];
            ffi::mlirLocationFusedGetLocations(location, locations.as_mut_ptr());
            locations.into_iter().find_map(child)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ValueRef<'m> {
    raw: ffi::MlirValue,
    owner: PhantomData<&'m Module>,
}

impl PartialEq for ValueRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.raw.ptr == other.raw.ptr
    }
}
impl Eq for ValueRef<'_> {}
impl Hash for ValueRef<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.raw.ptr.hash(state);
    }
}

impl<'m> ValueRef<'m> {
    #[expect(
        clippy::expect_used,
        reason = "MLIR returns the operation containing each non-null use in the use list"
    )]
    pub(crate) fn uses(self) -> impl Iterator<Item = (OperationRef<'m>, usize)> {
        // Uses are borrowed from the module. Its operation graph cannot be mutated
        // while these handles are available.
        let first = unsafe { ffi::mlirValueGetFirstUse(self.raw) };
        std::iter::successors((!first.ptr.is_null()).then_some(first), |usage| {
            let next = unsafe { ffi::mlirOpOperandGetNextUse(*usage) };
            (!next.ptr.is_null()).then_some(next)
        })
        .map(|usage| unsafe {
            let owner = ffi::mlirOpOperandGetOwner(usage);
            let index = ffi::mlirOpOperandGetOperandNumber(usage) as usize;
            (
                OperationRef::from_raw(owner).expect("use has an owner"),
                index,
            )
        })
    }

    pub fn defining_operation(self) -> Option<OperationRef<'m>> {
        // Block arguments are values too, but have no defining operation.
        if !unsafe { ffi::mlirValueIsAOpResult(self.raw) } {
            return None;
        }
        OperationRef::from_raw(unsafe { ffi::mlirOpResultGetOwner(self.raw) })
    }

    pub fn type_name(self) -> String {
        let mut output = Vec::new();
        // The type and callback buffer remain live until printing returns.
        unsafe {
            ffi::mlirTypePrint(
                ffi::mlirValueGetType(self.raw),
                Some(append_bytes),
                data(&mut output),
            )
        };
        String::from_utf8_lossy(&output).into_owned()
    }

    pub fn xr_type(self) -> Result<Type, String> {
        let name = self.type_name();
        name.strip_prefix("!xr.")
            .and_then(Type::parse)
            .ok_or_else(|| format!("XR value type {name}"))
    }
}

#[derive(Clone, Copy)]
pub struct RegionRef<'m> {
    raw: ffi::MlirRegion,
    owner: PhantomData<&'m Module>,
}

impl<'m> RegionRef<'m> {
    pub fn blocks(self) -> impl Iterator<Item = BlockRef<'m>> {
        let first = BlockRef::from_raw(unsafe { ffi::mlirRegionGetFirstBlock(self.raw) });
        std::iter::successors(first, |block| {
            BlockRef::from_raw(unsafe { ffi::mlirBlockGetNextInRegion(block.raw) })
        })
    }
}

#[derive(Clone, Copy)]
pub struct BlockRef<'m> {
    raw: ffi::MlirBlock,
    owner: PhantomData<&'m Module>,
}

impl<'m> BlockRef<'m> {
    fn from_raw(raw: ffi::MlirBlock) -> Option<Self> {
        (!raw.ptr.is_null()).then_some(Self {
            raw,
            owner: PhantomData,
        })
    }

    pub fn operations(self) -> impl Iterator<Item = OperationRef<'m>> {
        let first = OperationRef::from_raw(unsafe { ffi::mlirBlockGetFirstOperation(self.raw) });
        std::iter::successors(first, |op| {
            OperationRef::from_raw(unsafe { ffi::mlirOperationGetNextInBlock(op.raw) })
        })
    }
}
