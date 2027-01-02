//! Load optimized XR dialect IR and execute its UI on the XRack runtime.
#![deny(clippy::expect_used, clippy::unwrap_used)]
mod action;
mod calendar;
pub mod debugger;
mod evaluate;
mod external_loader;
pub use external_loader::install_external_loader;
mod gesture;
mod group;
mod host;
pub use host::RecordRowEdit;
#[cfg(feature = "live-reload")]
pub mod live;
#[cfg(all(feature = "live-reload", unix))]
mod live_attach;
#[cfg(all(
    feature = "live-reload",
    any(target_os = "linux", target_os = "macos", windows)
))]
mod live_bridge;
#[cfg(all(feature = "live-reload", unix))]
mod live_editor;
#[cfg(all(feature = "live-reload", any(unix, windows)))]
mod live_inspect;
#[cfg(all(feature = "live-reload", any(unix, windows)))]
mod live_query;
#[cfg(all(feature = "live-reload", any(unix, windows)))]
mod live_trace;
mod load;
mod native_dialog;
mod picker;
mod pointer;
mod range;
mod reload;
mod repeat;
mod secondary_window;
mod split;
mod stack;
mod table;
mod table_edit;
#[cfg(test)]
mod tests;
mod timer;
mod tree;
mod viewport;

mod visual_cache;

use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};
use xrack_runtime::{
    Animation, ImageAsset, LoadedFonts, LoadedVectorPath, LocaleContext, Node, RecordList,
    RecordRowValidator, RecordValue, TouchPoints, TranslationCatalog, Value,
};

use load::FieldReader;
pub use load::load_mlir;
pub use reload::ReloadableInstance;
#[doc(hidden)]
pub use reload::{LiveComponent, LiveUi};
use xrack_mlir::{BinaryOperator, RowSceneCache, UnaryOperator, VisualCacheGroup, VisualCacheKey};
use xrack_resources::EmbeddedTranslations;
#[doc(hidden)]
pub use xrack_runtime as __live_runtime;
pub use xrack_runtime::Value as HostValue;
use xrack_syntax::builtins::SpatialBoundsProperty;

/// Load XR dialect IR and resolve its resources relative to the MLIR file.
pub fn load_mlir_file(path: impl AsRef<Path>) -> Result<Program> {
    load_mlir_file_inner(path.as_ref(), None)
}

/// Load a compiled module and check the generated host interface before instantiation.
pub fn load_checked_mlir_file(path: impl AsRef<Path>, expected: &str) -> Result<Program> {
    load_mlir_file_inner(path.as_ref(), Some(expected))
}

fn load_mlir_file_inner(path: &Path, expected: Option<&str>) -> Result<Program> {
    let source = std::fs::read_to_string(path)
        .map_err(|error| Error::Invalid(format!("{}: {error}", path.display())))?;
    let (module, translations) = xrack_resources::prepare_mlir(&source, path)
        .map_err(|error| Error::Invalid(error.to_string()))?;
    // Reject mismatched bindings before resolving resources. Retain the
    // checked interface for later state restoration and live reload.
    let interface = xrack_mlir::HostInterface::from_module(&module).map_err(Error::Invalid)?;
    if let Some(expected) = expected {
        interface
            .check(expected)
            .map_err(|error| Error::Invalid(format!("{}: {error}", path.display())))?;
    }
    let assets =
        Program::resolve_file_resources(&module, path, translations.catalog.as_ref(), None)?;
    Program::load_resolved_resources(
        &module,
        path,
        translations.catalog,
        assets,
        None,
        Some(interface),
    )
    .map(|(program, _)| program)
}

/// Load the interpreter artifact and the resources of a packaged XRack module.
pub fn load_module_package(root: impl AsRef<Path>) -> Result<Program> {
    use xrack_syntax::module_manifest::{MANIFEST_FILE, ModuleManifest};

    let root = root.as_ref();
    let path = ModuleManifest::resolve(root, Path::new(MANIFEST_FILE)).map_err(Error::Invalid)?;
    let manifest = xrack_ir::modules::read_package_manifest(&path).map_err(Error::Invalid)?;
    let mlir = ModuleManifest::resolve(root, &manifest.mlir).map_err(Error::Invalid)?;
    let inputs = manifest
        .inputs
        .iter()
        .map(|path| ModuleManifest::resolve(root, path))
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Error::Invalid)?;
    let text = std::fs::read_to_string(&mlir)
        .map_err(|error| Error::Invalid(format!("{}: {error}", mlir.display())))?;
    let module = xrack_mlir::Module::parse(&text).map_err(Error::Invalid)?;
    let (module, translations) =
        xrack_resources::prepare_module(module, &mlir, Some(&inputs), &BTreeMap::new())
            .map_err(|error| Error::Invalid(error.to_string()))?;
    let (program, _) = Program::from_module_with_declared_resources(
        &module,
        &mlir,
        translations.catalog,
        Some(&inputs),
    )?;
    let declared: BTreeSet<_> = manifest.components.iter().map(String::as_str).collect();
    if program.exported_components().collect::<BTreeSet<_>>() != declared {
        return Err(Error::Invalid(
            "module manifest exports do not match the IR".into(),
        ));
    }
    Ok(program)
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Unsupported(String),
    #[error("{0}")]
    Evaluation(String),
}

type Result<T> = std::result::Result<T, Error>;
type StaticCache<T> = Rc<OnceCell<Result<T>>>;

#[derive(Clone)]
pub struct Program {
    interface: Rc<xrack_mlir::HostInterface>,
    debugger: Option<Rc<debugger::Debugger>>,
    #[cfg(all(feature = "live-reload", any(unix, windows)))]
    update_plan: Rc<serde_json::Value>,
    components: Rc<BTreeMap<String, Result<Definition>>>,
    initialize_once: bool,
    exports: Rc<BTreeSet<String>>,
    globals: Rc<BTreeMap<String, bool>>,
    records: Rc<RecordSchemas>,
    record_validator: Rc<RecordRowValidator>,
    translations: Option<Rc<TranslationCatalog>>,
    fonts: Option<LoadedFonts>,
    scene_assets: Rc<xrack_resources::SceneAssets>,
    scene_projections: Rc<xrack_runtime::scene3d::SceneProjectionCache>,
}

impl Program {
    #[doc(hidden)]
    pub fn host_interface(&self) -> &xrack_mlir::HostInterface {
        &self.interface
    }

    fn material_style(&self, value: &Value) -> Option<xrack_runtime::scene3d::SceneMaterial> {
        xrack_runtime::scene3d::SceneMaterial::from_value(
            value,
            &|key| self.scene_assets.textures.get(key).cloned(),
            &|key| self.scene_assets.material_shaders.get(key).cloned(),
            &|key| self.scene_assets.environments.get(key).cloned(),
        )
    }

    fn prepare_scene(
        &self,
        model: &xrack_runtime::RecordList,
        renderables: bool,
    ) -> std::sync::Arc<xrack_runtime::scene3d::SceneModel> {
        self.prepare_scene_variant(
            model,
            renderables,
            xrack_runtime::scene3d::ScenePreparation::Geometry,
        )
    }

    fn prepare_scene_variant(
        &self,
        model: &xrack_runtime::RecordList,
        renderables: bool,
        preparation: xrack_runtime::scene3d::ScenePreparation,
    ) -> std::sync::Arc<xrack_runtime::scene3d::SceneModel> {
        let imported = |key: &str| self.scene_assets.meshes.get(key).cloned();
        if renderables {
            self.scene_projections.record_objects_as(
                model,
                imported,
                (
                    |key: &str| self.scene_assets.textures.get(key).cloned(),
                    |key: &str| self.scene_assets.material_shaders.get(key).cloned(),
                    |key: &str| self.scene_assets.environments.get(key).cloned(),
                ),
                self.fonts.as_ref().map_or(
                    xrack_runtime::scene3d::SceneTextFonts::System,
                    xrack_runtime::scene3d::SceneTextFonts::Loaded,
                ),
                preparation,
            )
        } else {
            self.scene_projections.record_cameras(model, imported)
        }
    }

    /// Copy the verified operation graph into definitions that own their data.
    pub fn from_module(module: &xrack_mlir::Module) -> Result<Self> {
        Self::from_module_with_translations(module, None)
    }

    pub fn from_module_with_translations(
        module: &xrack_mlir::Module,
        translations: Option<TranslationCatalog>,
    ) -> Result<Self> {
        Self::from_module_with_resources(module, translations, None)
    }

    pub fn from_module_with_resources(
        module: &xrack_mlir::Module,
        translations: Option<TranslationCatalog>,
        fonts: Option<LoadedFonts>,
    ) -> Result<Self> {
        Self::from_module_with_assets(module, translations, fonts, BTreeMap::new())
    }

    pub fn from_module_with_assets(
        module: &xrack_mlir::Module,
        translations: Option<TranslationCatalog>,
        fonts: Option<LoadedFonts>,
        images: BTreeMap<String, ImageAsset>,
    ) -> Result<Self> {
        module.verify().map_err(Error::Invalid)?;
        xrack_resources::validate_module_resources(
            module,
            xrack_resources::ResourceImages::Loaded(&images),
            fonts
                .as_ref()
                .map_or(&[][..], LoadedFonts::sources)
                .iter()
                .map(|font| font.as_slice()),
            translations.as_ref().map(TranslationCatalog::sources),
            true,
        )
        .map_err(Error::Invalid)?;
        let paths = xrack_resources::collect_vector_paths(module).map_err(Error::Invalid)?;
        load::program(
            module,
            translations,
            fonts,
            images,
            paths,
            xrack_resources::SceneAssets::default(),
            load::SourceContext {
                interface: None,
                filename: "",
                debugger: None,
            },
        )
    }

    /// Load file-backed images and fonts for a prepared module, using the
    /// translation catalog validated before optimization. Returns asset paths
    /// for callers that watch their inputs for changes.
    pub fn from_module_with_file_resources(
        module: &xrack_mlir::Module,
        filename: impl AsRef<Path>,
        translations: Option<EmbeddedTranslations>,
    ) -> Result<(Self, BTreeSet<PathBuf>)> {
        Self::from_module_with_declared_resources(module, filename, translations, None)
    }

    #[doc(hidden)]
    pub fn from_module_with_declared_resources(
        module: &xrack_mlir::Module,
        filename: impl AsRef<Path>,
        translations: Option<EmbeddedTranslations>,
        assets: Option<&[PathBuf]>,
    ) -> Result<(Self, BTreeSet<PathBuf>)> {
        Self::load_file_resources(module, filename.as_ref(), translations, assets, None)
    }

    /// Load a program that can pause on XR source statements.
    pub fn from_module_for_debugging(
        module: &xrack_mlir::Module,
        filename: impl AsRef<Path>,
        translations: Option<EmbeddedTranslations>,
        debugger: Rc<debugger::Debugger>,
    ) -> Result<(Self, BTreeSet<PathBuf>)> {
        Self::load_file_resources(
            module,
            filename.as_ref(),
            translations,
            None,
            Some(debugger),
        )
    }

    fn load_file_resources(
        module: &xrack_mlir::Module,
        filename: &Path,
        translations: Option<EmbeddedTranslations>,
        assets: Option<&[PathBuf]>,
        debugger: Option<Rc<debugger::Debugger>>,
    ) -> Result<(Self, BTreeSet<PathBuf>)> {
        let resources =
            Self::resolve_file_resources(module, filename, translations.as_ref(), assets)?;
        Self::load_resolved_resources(module, filename, translations, resources, debugger, None)
    }

    fn resolve_file_resources(
        module: &xrack_mlir::Module,
        filename: &Path,
        translations: Option<&EmbeddedTranslations>,
        assets: Option<&[PathBuf]>,
    ) -> Result<xrack_resources::ResolvedAssets> {
        Self::resolve_inputs(module, translations, || {
            xrack_resources::resolve_assets(module, filename, assets)
        })
    }

    fn resolve_inputs(
        module: &xrack_mlir::Module,
        translations: Option<&EmbeddedTranslations>,
        resolve: impl FnOnce() -> std::result::Result<xrack_resources::ResolvedAssets, String>,
    ) -> Result<xrack_resources::ResolvedAssets> {
        module.verify().map_err(Error::Invalid)?;
        let assets = resolve().map_err(Error::Invalid)?;
        xrack_resources::validate_module_resources(
            module,
            xrack_resources::ResourceImages::Embedded(&assets.images),
            assets.fonts.iter().map(Vec::as_slice),
            translations.map(EmbeddedTranslations::sources),
            false,
        )
        .map_err(Error::Invalid)?;
        Ok(assets)
    }

    fn load_resolved_resources(
        module: &xrack_mlir::Module,
        filename: &Path,
        translations: Option<EmbeddedTranslations>,
        assets: xrack_resources::ResolvedAssets,
        debugger: Option<Rc<debugger::Debugger>>,
        interface: Option<xrack_mlir::HostInterface>,
    ) -> Result<(Self, BTreeSet<PathBuf>)> {
        let translations = translations
            .map(|catalog| TranslationCatalog::from_owned(&catalog.default, catalog.locales))
            .transpose()
            .map_err(Error::Invalid)?;
        let fonts = (!assets.fonts.is_empty()).then(|| LoadedFonts::new(assets.fonts));
        let images = assets
            .images
            .into_iter()
            .map(|(url, image)| (url, image.into_image_asset()))
            .collect();
        let program = load::program(
            module,
            translations,
            fonts,
            images,
            assets.paths,
            assets.scene,
            load::SourceContext {
                interface,
                filename: &filename.to_string_lossy(),
                debugger,
            },
        )?;
        Ok((program, assets.inputs))
    }

    pub fn exported_components(&self) -> impl Iterator<Item = &str> {
        self.exports.iter().map(String::as_str)
    }

    pub fn create(&self, name: &str) -> Result<Instance> {
        self.create_with_initial_locale(name, None)
    }

    /// Create a fresh instance and grant its owner a capability to checkpoint
    /// selected scalar storage. Existing instances never confer this access.
    /// This does not make private properties part of the public interface.
    pub fn create_with_storage(
        &self,
        name: &str,
        fields: &[&str],
    ) -> Result<(Instance, Vec<StoredScalar>)> {
        let instance = self.create(name)?;
        let mut storage = Vec::with_capacity(fields.len());
        for field in fields {
            let member = Member::root(field);
            let property = instance
                .definition()
                .properties
                .get(&member)
                .filter(|p| {
                    matches!(
                        p.mode,
                        xrack_syntax::ast::PropertyMode::Stored
                            | xrack_syntax::ast::PropertyMode::Once
                    ) && matches!(p.source, PropertySource::Initial(_))
                        && matches!(
                            p.ty,
                            ValueType::Bool
                                | ValueType::Int
                                | ValueType::Float
                                | ValueType::String
                                | ValueType::Vector3D
                        )
                })
                .ok_or_else(|| {
                    Error::Invalid(format!("{field} is not a stored scalar property"))
                })?;
            storage.push(StoredScalar {
                instance: instance.clone(),
                member,
                ty: property.ty.clone(),
            });
        }
        Ok((instance, storage))
    }

    fn create_with_initial_locale(
        &self,
        name: &str,
        locale: Option<LocaleContext>,
    ) -> Result<Instance> {
        install_external_loader();
        if self.globals.contains_key(name) {
            return Err(Error::Invalid(
                "global belongs to a component instance".into(),
            ));
        }
        self.validate_dependencies(name, &mut BTreeSet::new())?;
        self.allocate_root(name, locale)
    }

    /// Create a component whose translations share the supplied locale context.
    pub fn create_with_locale(&self, name: &str, context: LocaleContext) -> Result<Instance> {
        self.create_with_initial_locale(name, Some(context))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ValueType {
    EventResult,
    FocusReason,
    DialogRole,
    StandardButtonKind,
    DrawerEdge,
    FileDialogMode,
    MessageLevel,
    MessageButtons,
    KeyEvent,
    WheelEvent,
    PointerEvent,
    PointerEventKind,
    PointerButton,
    PointerButtons,
    CursorShape,
    SwipeSide,
    DragAction,
    TouchPoint,
    TouchPoints,
    KeyModifiers,
    Bool,
    Int,
    Float,
    Length,
    Point2D,
    Point3D,
    Vector3D,
    Quaternion3D,
    RotationTrack3D,
    Hit3D,
    Hit3DList,
    PhysicsContact3D,
    PhysicsHit3D,
    PhysicsContact3DList,
    PhysicsHit3DList,
    ProjectedPoint3D,
    SurfaceAnchor3D,
    ViewRay3D,
    Bounds2D,
    RenderStats3D,
    Instance3D,
    InstanceTable3D,
    TextureData2D,
    TextureData3D,
    MeshAsset3D,
    MeshNode3D,
    MeshMaterial3D,
    Bounds3D,
    WalkResult3D,
    PhysicsWorld3D,
    SceneModel3D,
    Vector2D,
    Transform2D,
    Transform3D,
    Percent,
    Color,
    Brush,
    String,
    StringList,
    IntList,
    DateList,
    Record(Rc<str>),
    RecordList(Rc<str>),
    Date,
    Time,
    Font,
    CheckState,
    StyledText,
    LayoutAlignment,
    Orientation,
    ScrollSnapMode,
    ScrollAlignment,
    SelectionTarget,
    SelectionGesture,
    ScrollBarPolicy,
    FlickDirection,
    FlickBoundsBehavior,
    FlickBoundsMovement,
    PopupPlacement,
    LayoutDirection,
    FlexboxLayoutDirection,
    FlexboxLayoutWrap,
    CrossAxisAlignment,
    TextWrap,
    MouseSelectionMode,
    InputValidity,
    TextHorizontalAlignment,
    TextVerticalAlignment,
    TextOverflow,
    ColorScheme,
    ApplicationState,
    SceneToneMap,
    InputType,
    InputPurpose,
    KeyboardCapitalization,
    ReturnKey,
    AccessibleLive,
    DialInputMode,
    Image,
    LogLevel,
    ImageFit,
    ImageTileMode,
    ImageHorizontalAlignment,
    ImageVerticalAlignment,
    ImageRendering,
    ButtonDisplay,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Member {
    owner: String,
    name: String,
}

impl Member {
    fn new(owner: &str, name: &str) -> Self {
        Self {
            owner: owner.into(),
            name: name.into(),
        }
    }

    fn root(name: &str) -> Self {
        Self::new("root", name)
    }

    fn path(endpoints: Vec<xrack_mlir::PropertyEndpoint<'_>>) -> Vec<Self> {
        endpoints
            .into_iter()
            .map(|(owner, name)| Self::new(owner, name))
            .collect()
    }
}

type Expr = Rc<Expression>;

#[derive(Clone)]
enum TextPart {
    Static(Rc<str>),
    Dynamic(Expr),
}
#[derive(Clone, Copy)]
struct VisualSlot {
    index: usize,
    group: Option<VisualCacheGroup>,
}

impl VisualSlot {
    fn uses_component_scope(self) -> bool {
        self.group
            .is_some_and(|group| VisualCacheKey::<usize>::Planned(group).uses_component_scope())
    }
}

#[derive(Clone)]
enum ModelNumberField {
    Value(Vec<String>),
    Count(Vec<String>),
    Nested(Vec<String>, Vec<String>),
}

impl ModelNumberField {
    fn parse(path: &str) -> Self {
        fn fields(path: &str) -> Vec<String> {
            path.split('.').map(str::to_owned).collect()
        }
        if let Some(model) = path.strip_suffix("[]") {
            Self::Count(fields(model))
        } else if let Some((model, value)) = path.split_once("[].") {
            Self::Nested(fields(model), fields(value))
        } else {
            Self::Value(fields(path))
        }
    }

    fn read(
        &self,
        row: &RecordValue,
        nested: impl FnOnce(&xrack_runtime::RecordList, &[String]) -> f64,
    ) -> f64 {
        match self {
            Self::Value(path) => model_number(row, path),
            Self::Count(path) => match row.field_path(path) {
                Some(Value::RecordList(rows)) => rows.model().len() as f64,
                _ => f64::NAN,
            },
            Self::Nested(model, path) => match row.field_path(model) {
                Some(Value::RecordList(rows)) => nested(rows, path),
                _ => f64::NAN,
            },
        }
    }
}

fn model_number(row: &RecordValue, field: &[String]) -> f64 {
    match row.field_path(field) {
        Some(Value::Float(value)) => *value,
        Some(Value::Int(value)) => *value as f64,
        _ => f64::NAN,
    }
}

#[derive(Clone)]
struct SceneMountArguments {
    transform: [Expr; 4],
    appearance: Option<[Expr; 2]>,
}

#[derive(Clone)]
enum Expression {
    Literal(Value),
    CachedVisual(VisualSlot, Expr),
    CachedInitializer(VisualSlot, Expr),
    Read(Member),
    ReadRoot(Member, usize),
    Param(usize),
    RowParam(String),
    SplitHandleParam(split::Parameter),
    ListSectionParam(xrack_runtime::ListSectionParameter),
    ComboOptionParam(xrack_runtime::ComboOptionParameter),
    CalendarCellParam(calendar::Parameter),
    Unary(UnaryOperator, Expr),
    Binary(BinaryOperator, Expr, Expr),
    Concat(Vec<TextPart>),
    Select(Expr, Expr, Expr),
    MatchEnum(Expr, Vec<Expr>),
    ModelLambda {
        method: String,
        model: Expr,
        body: Expr,
        fallback: Option<Expr>,
    },
    EnumMatch {
        name: Rc<str>,
        subject: Expr,
        cases: Vec<EnumCase>,
    },
    Cast(Expr),
    Round(Expr),
    MathFunction(xrack_syntax::builtins::MathFunction, Vec<Expr>),
    SpatialNorm(&'static [usize], Expr, Option<Expr>),
    SpatialFinite(&'static [usize], Expr),
    GeometryFunction(xrack_syntax::builtins::GeometryFunction, Vec<Expr>),
    PhysicsFunction(
        xrack_syntax::builtins::PhysicsFunction,
        Vec<Expr>,
        Option<i64>,
    ),
    SpatialBatch {
        rows: Expr,
        field: String,
        empty: bool,
        inputs: Vec<Expr>,
    },
    PhysicsHitOr(Expr, Expr),
    StringFunction(xrack_syntax::builtins::StringFunction, Vec<Expr>),
    SceneMeasurePath(Expr, Expr),
    ModelProjection {
        model: Expr,
        field: Vec<String>,
        option: Expr,
        filter: bool,
        exact: bool,
    },
    ModelCount(Expr),
    ModelIsEmpty(Expr),
    ModelNumericBound {
        model: Expr,
        field: ModelNumberField,
        fallback: Expr,
        upper: Expr,
    },
    ModelNearestIndex(Expr, ModelNumberField, Expr),
    ModelIndexOf {
        model: Expr,
        field: Rc<[String]>,
        indexed_path: Option<String>,
        key: Expr,
        fallback: Option<Expr>,
    },
    ModelAt(Expr, Expr, Expr),
    ModelSumPrefix {
        model: Expr,
        field: ModelNumberField,
        end: Expr,
        sign: Expr,
    },
    ColorFunction(xrack_syntax::builtins::ColorFunction, Vec<Expr>),
    Locale,
    SystemAppearance(xrack_syntax::builtins::SystemAppearanceProperty),
    FormatNumber(Expr, Expr),
    ParseNumber(Expr, Expr),
    FormatFixed(Expr, usize),
    Stringify(Expr),
    SolidBrush(Expr),
    ImageDimension(Expr, usize),
    ImagePlaybackRead(Member),
    MediaRead(Member),
    TextAccepts(String),
    TextValidity(String),
    GeometryRead(String, Option<xrack_runtime::GeometryMetric>),
    SceneTextureSize(String, usize),
    SpatialPoseRead(String, String),
    Camera2DCenter(String),
    Camera2DQuery(String, bool, Vec<Expr>),
    TextQuery(String, String, Vec<Expr>),
    CharacterStateRead(String, String),
    Trigger3DRead(String, String),
    SpatialBoundsRead(String, SpatialBoundsProperty),
    SpatialPoseQuery(String, String, Vec<Expr>),
    ScenePreloadReady(String),
    SceneViewQuery(String, String, Vec<Expr>),
    ViewportRead(String, viewport::Metric),
    ListSelectionRead(String),
    ListRowSelected(String, Expr),
    ViewCount {
        owner: String,
        source: bool,
    },
    ViewIndex(String, Expr, xrack_runtime::ViewIndex),
    ViewIndexForKey(String, Expr),
    TreeQuery(String, tree::Query, Expr),
    SelectionKeys(String),
    SplitSave(String),
    LoaderMounted(String, Expr),
    Dynamic(String, Vec<String>, Vec<Expr>),
    LoaderExternalStatus(String, Expr),
    LoaderExternalScene(String, Expr, Option<Box<SceneMountArguments>>),
    LoaderScene(String, Expr, Option<Box<SceneMountArguments>>),
    Loader3DProgress(String, Expr),
    Repeater3DScene(String, Option<Box<SceneMountArguments>>),
    StackRead(String, xrack_mlir::StackRead),
    SplitResizing(String),
    TableRead(String, xrack_mlir::TableRead),
    FocusRead(Member),
    GameClockTick(String),
    Area2DRead(String, String),
    GameActionRead(String, String, Vec<Expr>),
    ComboPopupRead(String, bool),
    ButtonPressed(String),
    ButtonChecked(String),
    RadioChecked {
        target: String,
        group: String,
    },
    NavigationActive {
        target: String,
        group: String,
    },
    NavigationIndex(String),
    NavigationCount(String),
    ToggleStateRead(Member),
    NumericValueRead(Member),
    ComboStateRead(Member, Value),
    RangePositionRead(Member),
    TextSelectionRead(Member),
    TextCommandAvailable(Member),
    HoverRead(String, pointer::HoverRead),
    GestureRead(String, gesture::Metric),
    PointerRead(String, pointer::Read),
    PointerButtons(Vec<Expr>),
    ActionGroupRead(String),
    NativeDialogRead(String, native_dialog::Read),
    MeshLoaderRead(String, String, Option<Box<SceneMountArguments>>),
    WindowRead(xrack_runtime::WindowMetric),
    WindowGeometryRead(xrack_runtime::WindowGeometryProperty),
    WindowApplicationState,
    ScrollControlRead(Member),
    NineSlice(Expr, xrack_runtime::NineSlice),
    Gradient {
        angle: Option<Expr>,
        stops: Vec<(Expr, Expr)>,
        cache: Option<StaticCache<Value>>,
    },
    StateSelect(usize),
    Translate {
        id: String,
        arguments: Vec<(String, Expr)>,
    },
    Array(Vec<Expr>),
    IntArray(Vec<Expr>),
    DateArray(Vec<Expr>),
    Hit3DArray(Vec<Expr>),
    PhysicsContact3DArray(Vec<Expr>),
    PhysicsHit3DArray(Vec<Expr>),
    Record {
        name: Rc<str>,
        layout: Rc<xrack_runtime::RecordLayout>,
        values: Vec<Expr>,
    },
    RecordUpdate {
        fields: Vec<(String, Expr)>,
        base: Expr,
    },
    RecordArray(Rc<str>, Vec<Expr>),
    RecordField(Expr, String),
    BuiltinField(Expr, FieldReader),
    MakeWalkResult3D([Expr; 2]),
    MakeDate([Expr; 3]),
    DateIsValid(Expr),
    DateWeekday(Expr),
    DateMonths(Expr, Expr),
    DateMonthIndex(Expr, Expr, Expr),
    DateParseIso(Expr, Expr),
    DateIsSelectable(Vec<Expr>),
    DateAddDays(Expr, Expr, Expr),
    DateAddMonths(Expr, Expr, Expr),
    MakeTime([Expr; 3]),
    TimeParseIso(Expr, Expr),
    TimeIsValidIso(Expr),
    TimeFormatIso(Expr, Expr),
    TimeInRange(Expr, Expr, Expr),
    MakeFont([Expr; 4]),
    Call(Member, Vec<Expr>, CallSite),
}

impl Expression {
    fn fixed_literal(&self) -> Option<&Value> {
        let expression = match self {
            Self::CachedInitializer(_, value) | Self::CachedVisual(_, value) => value.as_ref(),
            expression => expression,
        };
        match expression {
            Self::Literal(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Clone)]
enum Statement {
    Located(Box<debugger::LocatedStatement>),
    Local(Expr),
    Variable(Expr),
    StoreLocal(usize, Expr),
    Break,
    Continue,
    EarlyReturn(Option<Expr>),
    If {
        condition: Expr,
        yes: Vec<Statement>,
        no: Vec<Statement>,
    },
    For {
        model: Expr,
        spatial_snapshot: bool,
        indexed: bool,
        body: Vec<Statement>,
    },
    Assign(Member, Expr),
    Evaluate(Expr),
    Call(Member, Vec<Expr>, CallSite),
    Log {
        level: Expr,
        message: Expr,
        file: String,
        span: xrack_syntax::ast::Span,
    },
    Scroll(String, xrack_runtime::ScrollCommandMethod, Vec<Expr>),
    SceneTouch(String, [Expr; 4]),
    SceneHitTouch(String, [Expr; 3]),
    PositionChild {
        view: String,
        target: String,
        alignments: [Expr; 2],
    },
    SelectSource(String, Expr, Option<Expr>),
    SelectKey(String, Expr),
    SelectViewKeys(String, Expr),
    Table(String, table::Command, Vec<Expr>),
    ModelEdit(Expr, xrack_syntax::builtins::ModelEditKind, Vec<Expr>),
    MoveNavigationItem(String, [Expr; 2]),
    Focus(String, xrack_runtime::FocusCommandMethod, Vec<Expr>),
    ButtonClick(String, bool),
    ButtonToggle(String),
    Tree(String, xrack_runtime::TreeCommandMethod, Expr, Option<Expr>),
    SplitRestore(String, Expr),
    SwipeCancel(String),
    SetCheckGroup(String, Expr),
    StackNavigate(String, xrack_runtime::StackNavigationMethod, Vec<Expr>),
    Timer(String, xrack_runtime::TimerCommand),
    Media(String, xrack_resources::visual::MediaEffect<Expr>),
    Popup(String, bool),
    NativeDialogOpen(String),
    WindowClose,
    SecondaryWindow(String, xrack_runtime::SecondaryWindowCommand),
    WindowCommand(xrack_runtime::WindowCommandMethod, Option<Expr>),
    Return(Expr),
}

#[derive(Clone)]
struct CallSite(
    #[cfg(all(feature = "live-reload", any(unix, windows)))] Option<Rc<live_inspect::Source>>,
);

impl CallSite {
    fn from_operation(op: xrack_mlir::OperationRef<'_>) -> Self {
        #[cfg(all(feature = "live-reload", any(unix, windows)))]
        return Self(live_inspect::Source::from_operation(op).map(Rc::new));
        #[cfg(not(all(feature = "live-reload", any(unix, windows))))]
        {
            let _ = op;
            Self()
        }
    }
}

#[derive(Clone)]
struct Function {
    signal: bool,
    method: bool,
    observation: Option<String>,
    private: bool,
    debug_name: Option<String>,
    #[cfg(all(feature = "live-reload", any(unix, windows)))]
    name: String,
    #[cfg(all(feature = "live-reload", any(unix, windows)))]
    location: Option<live_inspect::Source>,
    #[cfg(all(feature = "live-reload", any(unix, windows)))]
    parameter_names: Vec<String>,
    parameters: Vec<ValueType>,
    result: Option<ValueType>,
    body: Vec<Statement>,
    pure: bool,
    cache_default: bool,
    inline_default: bool,
    alias: Option<Member>,
}

struct PropertyDef {
    compare_result: bool,
    item_input: bool,
    item_writable: bool,
    #[cfg(all(feature = "live-reload", any(unix, windows)))]
    location: Option<live_inspect::Source>,
    #[cfg(all(feature = "live-reload", any(unix, windows)))]
    visibility: String,
    ty: ValueType,
    source: PropertySource,
    mode: xrack_syntax::ast::PropertyMode,
    public: bool,
    writable: bool,
}

enum PropertySource {
    Initial(Expr),
    Alias(Member),
}

struct RecordField {
    name: String,
    ty: ValueType,
}

#[derive(Clone)]
struct EnumCase {
    fields: Vec<String>,
    result: Expr,
}

struct RecordVariant {
    name: String,
    fields: Vec<RecordField>,
}

struct RecordSchema {
    declaration_name: Option<String>,
    fields: Vec<RecordField>,
    variants: Vec<RecordVariant>,
}

type RecordSchemas = BTreeMap<String, RecordSchema>;

struct Definition {
    render_slots: usize,
    #[cfg(all(feature = "live-reload", any(unix, windows)))]
    source: Option<live_inspect::Source>,
    properties: BTreeMap<Member, Rc<PropertyDef>>,
    callbacks: BTreeMap<Member, Function>,
    callback_defaults: BTreeMap<Vec<Member>, Member>,
    root: Element,
    layout_slots: Vec<xrack_resources::LayoutSlot>,
    selectors: Vec<StateSelector>,
    geometry_targets: BTreeSet<String>,
    area_2d_targets: BTreeSet<String>,
    scene_view_targets: BTreeSet<String>,
    scene_item_targets: BTreeSet<String>,
    scene_texture_size_targets: BTreeSet<String>,
    text_view_targets: BTreeMap<String, xrack_syntax::text_query::Requirements>,
    spatial_pose_targets: BTreeSet<String>,
    camera_2d_targets: BTreeSet<String>,
    physics_body_targets: BTreeSet<String>,
    spatial_bounds_targets: BTreeMap<String, BTreeSet<SpatialBoundsProperty>>,
    render_stats_targets: BTreeSet<String>,
    viewport_targets: BTreeSet<String>,
    source_scroll_targets: BTreeSet<String>,
    key_scroll_targets: BTreeSet<String>,
    focus_targets: BTreeSet<String>,
    button_press_targets: BTreeSet<String>,
    combo_popup_targets: BTreeSet<String>,
    range_position_targets: BTreeSet<String>,
    button_animation_targets: BTreeSet<String>,
    text_selection_targets: BTreeSet<String>,
    text_command_targets: BTreeSet<String>,
    timer_order: Vec<(String, bool)>,
    action_keys: BTreeSet<String>,
    native_dialog_keys: BTreeSet<String>,
    button_groups: BTreeMap<String, group::Members>,
}

struct Element {
    key: String,
    action_source: Option<xrack_runtime::action_trace::ActionSourceRef>,
    #[cfg(all(feature = "live-reload", any(unix, windows)))]
    source: Option<live_inspect::Source>,
    media_source_file: Option<String>,
    spatial_editor_source: Option<(Arc<str>, usize, usize)>,
    id: Arc<str>,
    repeat: Option<Repeat>,
    delegate: bool,
    record_combo: Option<RecordCombo>,
    standard_list: Option<StandardList>,
    table: Option<table::Definition>,
    tree: Option<tree::Definition>,
    split: Option<split::Definition>,
    stack_routes: Option<Box<[String]>>,
    day_cell: Option<Box<Element>>,
    section_header: Option<Box<Element>>,
    combo_option: Option<Box<Element>>,
    clipboard_paste: Option<table_edit::ClipboardPaste>,
    clipboard_text: Option<table::ClipboardText>,
    contains_delegate: bool,
    visible_field: Option<Rc<[String]>>,
    height_field: Option<Rc<[String]>>,
    section_field: Option<Rc<[String]>>,
    typeahead_field: Option<Rc<[String]>>,
    row_key_field: Option<Rc<[String]>>,
    instance_handlers: BTreeMap<Vec<Member>, Vec<Function>>,
    visual: Visual,
    grid_plan: Option<Arc<[xrack_runtime::GridCellSlot]>>,
    layout_dependencies: Option<xrack_runtime::LayoutDependencies>,
    render_slot: Option<usize>,
    render_plan: Option<xrack_runtime::RenderPlan>,
    paint_plan: Option<Arc<[usize]>>,
    static_subtree: Option<StaticCache<Node>>,
    fixed_instance_placement: bool,
    instance_fill: bool,
    update_plan: xrack_runtime::UpdatePlan,
    literal_properties: Option<Box<xrack_runtime::PreparedInputs>>,
    static_hidden: bool,
    bindings: Vec<Binding>,
    read_only_bindings: BTreeSet<&'static str>,
    controls: Box<[Control]>,
    offsets: Vec<(xrack_runtime::Orientation, viewport::Offset)>,
    scroll_target: Option<String>,
    accessible_label: Option<String>,
    initial_focus: Option<String>,
    action: Option<String>,
    action_group: Option<action::Membership>,
    button_group: Option<group::Membership>,
    non_exclusive: bool,
    render_selector: Option<usize>,
    state_bindings: BTreeMap<&'static str, Vec<StateCase>>,
    animations: Vec<(&'static str, AnimationSpec)>,
    state_timings: BTreeMap<&'static str, Vec<StateTimingSpec>>,
    conditions: Vec<Expr>,
    handlers: BTreeMap<String, Function>,
    links: BTreeMap<&'static str, Member>,
    row_links: BTreeMap<&'static str, RowField>,
    children: Vec<Element>,
    timers: Vec<Element>,
    sound_effects: Vec<Element>,
    commands: Vec<Element>,
    native_dialogs: Vec<Element>,
    objects: Vec<Element>,
    mesh_loaders: Vec<Element>,
    scene_repeaters: Vec<Element>,
    scene_loaders: Vec<Element>,
    has_scene_loaders: bool,
    secondary_windows: Vec<Element>,
}

struct Control {
    name: &'static str,
    default: xrack_resources::visual::ControlDefault<Value>,
    omit_default: bool,
}

struct StandardList {
    model: Option<Expr>,
    label: Vec<String>,
}

struct RecordCombo {
    model: Expr,
    label: Vec<String>,
    value: Vec<String>,
    enabled: Option<Vec<String>>,
}

struct Repeat {
    loader: Option<(String, usize)>,
    scene_repeater: Option<String>,
    model: Expr,
    item: String,
    index: Option<String>,
    positioned: bool,
    empty: bool,
    static_count: Option<i64>,
    scene_cache: Option<RowSceneCache>,
    uses_row_identity: bool,
}

enum Visual {
    Builtin(xrack_runtime::ItemKind),
    Instance {
        component: String,
        inputs: BTreeMap<String, Input>,
    },
}

struct Binding {
    plan: xrack_syntax::item_schema::BindingPlan,
    input: xrack_runtime::InputField,
    expression: Expr,
    prepared_literal: bool,
    vector_path: Option<LoadedVectorPath>,
}

struct AnimationSpec {
    timing: Animation,
    enabled: Option<Expr>,
}

struct StateSelector {
    owner: String,
    conditions: Vec<Expr>,
    persistent: bool,
}

struct StateTimingSpec {
    selector: usize,
    index: i64,
    enter: bool,
    animation: AnimationSpec,
}

#[derive(Clone)]
struct StateCase {
    selector: usize,
    index: i64,
    value: Expr,
}

#[derive(Clone)]
struct Input {
    endpoint: Vec<Member>,
    source: Option<InputSource>,
    cases: Vec<StateCase>,
}

impl Input {
    fn new(endpoint: Vec<xrack_mlir::PropertyEndpoint<'_>>) -> Self {
        Self {
            endpoint: Member::path(endpoint),
            source: None,
            cases: Vec::new(),
        }
    }
}

#[derive(Clone)]
enum InputSource {
    Binding { expression: Expr, initial: bool },
    Linked(Member),
    RowLink(RowField),
}

#[derive(Clone)]
struct RowField {
    item: String,
    path: Vec<String>,
}

pub type Callback = Rc<dyn Fn(&[Value]) -> std::result::Result<Option<Value>, String>>;

#[derive(Clone)]
pub struct Instance(Rc<evaluate::State>, Option<Rc<evaluate::Globals>>);

/// A storage slot owned by the creator of an instance. The owner must keep
/// the handle private and serialize only values, never callbacks or models.
pub struct StoredScalar {
    instance: Instance,
    member: Member,
    ty: ValueType,
}

impl StoredScalar {
    pub fn capture(&self) -> Result<Value> {
        self.instance.read(&self.member)
    }
    pub fn restore(&self, value: Value) -> Result<()> {
        self.instance.program().validate_host_value(
            &self.ty,
            &value,
            format_args!("saved property {}", self.member.name),
        )?;
        self.instance.write(&self.member, value)
    }
}

impl Instance {
    /// Capture this instance in a callback without keeping the component alive.
    pub(crate) fn from_state(state: Rc<evaluate::State>) -> Self {
        Self(state, None)
    }

    pub fn as_weak(&self) -> xrack_runtime::WeakComponent<Self> {
        xrack_runtime::WeakComponent::new(&self.0, &self.0.binding_lifetime, |state| {
            let registry = match &state.globals {
                evaluate::GlobalContext::Member(registry) => registry.upgrade(),
                evaluate::GlobalContext::Owner(_) => None,
            };
            Self(state, registry)
        })
    }

    /// Resolve either a root member or a public Global.member in this tree.
    /// A caller that retains a live binding must resolve the name again after reload.
    pub fn host_member<'a>(&self, key: &'a str) -> Result<(Instance, &'a str)> {
        let (owner, name) = self
            .host_interface()
            .member_path(key)
            .map_err(Error::Invalid)?;
        Ok((
            match owner {
                Some(global) => self.global(global)?,
                None => self.clone(),
            },
            name,
        ))
    }

    /// Get an exported global in this component tree.
    pub fn global(&self, name: &str) -> Result<Instance> {
        if self.program().globals.get(name) != Some(&true) {
            return Err(Error::Invalid(format!("unknown exported global {name}")));
        }
        let mut global = self.shared_global(name)?;
        global.1 = Some(self.0.globals.registry()?);
        Ok(global)
    }

    pub fn properties(&self) -> impl Iterator<Item = (&str, ValueType, bool)> {
        self.definition()
            .properties
            .iter()
            .filter(|(_, property)| property.public)
            .map(|(member, property)| {
                (member.name.as_str(), property.ty.clone(), property.writable)
            })
    }

    /// Inspect a materialized integer on a named child, optionally inside a
    /// public record. Never evaluate lazy inputs or expose the record itself.
    #[doc(hidden)]
    pub fn cached_preview_child_integer(
        &self,
        id: &str,
        name: &str,
        field: Option<&str>,
    ) -> Option<i64> {
        let child = self.children().get(id)?;
        let member = Member::root(name);
        child.require_public(&member, false).ok()?;
        let cached = child.cached_property(&member)?;
        let value = match (field, &cached) {
            (None, value) => value,
            (Some(key), Value::Record(record)) => record.field(key)?,
            _ => return None,
        };
        match value {
            Value::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// Inspect only materialized root properties. Reading a paused simulation
    /// must never evaluate a lazy binding or call back into application code.
    #[doc(hidden)]
    pub fn cached_preview_values(&self, include_text: bool) -> Vec<(String, String)> {
        self.properties()
            .filter(|(_, kind, _)| {
                matches!(
                    kind,
                    ValueType::Bool
                        | ValueType::Int
                        | ValueType::Float
                        | ValueType::Length
                        | ValueType::Point2D
                        | ValueType::Point3D
                        | ValueType::Vector2D
                        | ValueType::Vector3D
                        | ValueType::Quaternion3D
                        | ValueType::Transform2D
                        | ValueType::Transform3D
                        | ValueType::Percent
                        | ValueType::Color
                ) || (include_text && *kind == ValueType::String)
                    || matches!(kind, ValueType::Record(name) if self.program().is_enum_record(name))
            })
            .filter_map(|(name, _, _)| {
                let value = self.cached_property(&Member::root(name))?;
                let description = if let Value::Record(record) = &value {
                    // Only expose the tag. Variant payloads can contain private text.
                    let schema = self.program().records.get(record.name())?;
                    let variant = schema.variants.get(host::enum_index(record)?)?;
                    debugger::describe_variant(record.name(), &variant.name)
                } else {
                    debugger::describe(&value)
                };
                Some((name.to_owned(), description))
            })
            .take(128)
            .collect()
    }

    /// Public events, separate from the callable methods and replaceable callbacks.
    pub fn signals(&self) -> impl Iterator<Item = (&str, &[ValueType])> {
        self.definition()
            .callbacks
            .iter()
            .filter(|(member, function)| member.owner == "root" && function.signal)
            .map(|(member, function)| (member.name.as_str(), function.parameters.as_slice()))
    }

    pub fn callbacks(&self) -> impl Iterator<Item = (&str, &[ValueType], Option<ValueType>)> {
        self.definition()
            .callbacks
            .iter()
            .filter(|(member, function)| {
                member.owner == "root" && !function.private && !function.signal
            })
            .map(|(member, function)| {
                (
                    member.name.as_str(),
                    function.parameters.as_slice(),
                    function.result.clone(),
                )
            })
    }

    #[doc(hidden)]
    pub fn host_interface(&self) -> &xrack_mlir::HostInterface {
        self.program().host_interface()
    }

    /// Verify a generated binding against the exact program backing this instance.
    pub fn check_host_interface(&self, expected: &str) -> Result<()> {
        self.program()
            .interface
            .check(expected)
            .map_err(Error::Invalid)
    }

    fn read_public_value(&self, name: &str) -> Result<Value> {
        let member = Member::root(name);
        let property = self.require_public(&member, false)?;
        let mut value = self.read(&member)?;
        self.program()
            .observe_host_value(&property.ty, &value, format_args!("property {name}"))?;
        if !property.writable {
            value.make_read_only();
        }
        Ok(value)
    }

    /// Read a public property. Record and touch lists retain their model handles.
    pub fn get(&self, name: &str) -> Result<Value> {
        self.read_public_value(name).map(Value::into_list_snapshot)
    }

    /// Read a public property by value, as generated Rust getters do.
    ///
    /// Lists are detached from the live model. Reading a snapshot in a binding
    /// tracks row edits, insertions, removals and reordering.
    pub fn get_snapshot(&self, name: &str) -> Result<Value> {
        let value = self.read_public_value(name)?;
        Ok(match value {
            Value::StringModel(_) | Value::IntModel(_) | Value::DateModel(_) => {
                value.into_list_snapshot()
            }
            value => evaluate::callback_value(value),
        })
    }

    /// Get the shared hit-list model without replacing its row identities.
    pub fn hit3d_model(&self, name: &str) -> Result<xrack_runtime::VecModel<xrack_runtime::Hit3D>> {
        match self.read_public_value(name)? {
            Value::Hit3DList(model) => Ok(model),
            _ => Err(Error::Evaluation(format!(
                "property {name} is not a hit list"
            ))),
        }
    }

    /// Get the shared physics contact model without replacing its row identities.
    pub fn physics_contact3d_model(
        &self,
        name: &str,
    ) -> Result<xrack_runtime::VecModel<xrack_runtime::PhysicsContact3D>> {
        match self.read_public_value(name)? {
            Value::PhysicsContact3DList(model) => Ok(model),
            _ => Err(Error::Evaluation(format!(
                "property {name} is not a physics contact list"
            ))),
        }
    }

    pub fn physics_hit3d_model(
        &self,
        name: &str,
    ) -> Result<xrack_runtime::VecModel<xrack_runtime::PhysicsHit3D>> {
        match self.read_public_value(name)? {
            Value::PhysicsHit3DList(model) => Ok(model),
            _ => Err(Error::Evaluation(format!(
                "property {name} is not a physics hit list"
            ))),
        }
    }

    /// Get the shared string model without taking a snapshot or replacing row identities.
    pub fn string_model(&self, name: &str) -> Result<xrack_runtime::VecModel<String>> {
        match self.read_public_value(name)? {
            Value::StringModel(model) => Ok(model),
            _ => Err(Error::Evaluation(format!(
                "property {name} is not a string list"
            ))),
        }
    }

    /// Get the shared integer model, preserving live row identities.
    pub fn int_model(&self, name: &str) -> Result<xrack_runtime::VecModel<i64>> {
        match self.read_public_value(name)? {
            Value::IntModel(model) => Ok(model),
            _ => Err(Error::Evaluation(format!(
                "property {name} is not an int list"
            ))),
        }
    }

    /// Get the shared date model, preserving live row identities.
    pub fn date_model(&self, name: &str) -> Result<xrack_runtime::VecModel<xrack_runtime::Date>> {
        match self.read_public_value(name)? {
            Value::DateModel(model) => Ok(model),
            _ => Err(Error::Evaluation(format!(
                "property {name} is not a date list"
            ))),
        }
    }

    /// Get the shared record model, validating its current rows against the declared schema.
    pub fn record_model(&self, name: &str) -> Result<RecordList> {
        let Value::RecordList(model) = self.read_public_value(name)? else {
            return Err(Error::Evaluation(format!(
                "property {name} is not a record list"
            )));
        };
        Ok(model)
    }

    /// Check the schema of a row before a host modifies a writable model.
    pub fn validate_record_row(&self, name: &str, row: &RecordValue) -> Result<()> {
        let member = Member::root(name);
        let property = self.require_public(&member, true)?;
        let ValueType::RecordList(record) = &property.ty else {
            return Err(Error::Evaluation(format!(
                "property {name} is not a record list"
            )));
        };
        self.program().validate_host_value(
            &ValueType::Record(record.clone()),
            &Value::Record(row.clone()),
            format_args!("property {name} row"),
        )
    }

    /// Get the shared read-only touch model without copying its rows.
    pub fn touch_points_model(&self, name: &str) -> Result<TouchPoints> {
        let member = Member::root(name);
        self.require_public(&member, false)?;
        match self.read(&member)? {
            Value::TouchPoints(model) => Ok(model),
            _ => Err(Error::Evaluation(format!(
                "property {name} is not a touch-point list"
            ))),
        }
    }

    pub fn reset(&self, name: &str) -> Result<()> {
        let member = Member::root(name);
        self.require_public(&member, true)?;
        self.reset_member(&member)
    }

    pub fn set(&self, name: &str, value: Value) -> Result<()> {
        let member = Member::root(name);
        let property = self.require_public(&member, true)?;
        self.program().validate_host_value(
            &property.ty,
            &value,
            format_args!("property {name}"),
        )?;
        self.write(&member, value)
    }

    /// Emit a signal declared by this root component. The host holds the
    /// component itself, not just a receiver. Use the DSL delivery path so
    /// argument checks, local handlers, reentrancy and ordering agree.
    pub fn emit_signal(&self, name: &str, arguments: &[Value]) -> Result<()> {
        let member = Member::root(name);
        if !self
            .definition()
            .callbacks
            .get(&member)
            .is_some_and(|info| info.signal && !info.private)
        {
            return Err(Error::Evaluation(format!("unknown root signal {name}")));
        }
        let args = arguments
            .iter()
            .cloned()
            .map(evaluate::callback_value)
            .collect();
        self.call(&member, args).map(|_| ())
    }

    /// Subscribe to a component signal without granting permission to emit it.
    /// The payload uses the same host values as a callback argument list.
    pub fn signal(&self, name: &str) -> Result<xrack_runtime::SignalReceiver<Vec<Value>>> {
        let member = Member::root(name);
        if !self
            .definition()
            .callbacks
            .get(&member)
            .is_some_and(|info| info.signal)
        {
            return Err(Error::Evaluation(format!("unknown signal {name}")));
        }
        Ok(self.signal_source(&member).receiver())
    }

    pub fn connect(
        &self,
        name: &str,
        slot: impl Fn(&[Value]) + 'static,
    ) -> Result<xrack_runtime::Connection> {
        Ok(self.signal(name)?.connect(move |args| slot(args)))
    }

    /// Bind a fallible foreign slot. Delivery continues after a failed listener.
    /// Hosts retrieve errors through the same channel as other UI events.
    pub fn connect_host(&self, name: &str, slot: Callback) -> Result<xrack_runtime::Connection> {
        let owner = self.as_weak();
        self.connect(name, move |args| {
            if let Some(instance) = owner.upgrade() {
                let result = slot(args).map_err(Error::Evaluation).and_then(|value| {
                    if value.is_some() {
                        Err(Error::Evaluation(
                            "a signal listener must return void".into(),
                        ))
                    } else {
                        Ok(())
                    }
                });
                instance.capture_result(result);
            }
        })
    }

    fn public_callback(&self, name: &str) -> Result<(Member, &Function)> {
        let member = Member::root(name);
        let function = self
            .definition()
            .callbacks
            .get(&member)
            .ok_or_else(|| Error::Evaluation(format!("unknown callback root.{name}")))?;
        if function.signal {
            return Err(Error::Evaluation(format!(
                "signal {name} can only be observed with connect"
            )));
        }
        if function.private {
            return Err(Error::Evaluation(format!("private function {name}")));
        }
        Ok((member, function))
    }

    pub fn on(&self, name: &str, callback: Callback) -> Result<()> {
        self.register_callback(name, callback)
    }

    /// Install a handler with mutable captured state for a non-pure callback.
    ///
    /// Calls to the same handler cannot reenter it. A handler may replace itself
    /// before invoking the callback again.
    pub fn on_mut(
        &self,
        name: &str,
        callback: impl FnMut(&[Value]) -> std::result::Result<Option<Value>, String> + 'static,
    ) -> Result<()> {
        self.register_mut_callback(name, callback)
    }

    pub fn invoke(&self, name: &str, arguments: &[Value]) -> Result<Option<Value>> {
        let (member, _) = self.public_callback(name)?;
        let arguments: Vec<_> = arguments
            .iter()
            .cloned()
            .map(evaluate::callback_value)
            .collect();
        Ok(self
            .call(&member, arguments)?
            .map(Value::into_list_snapshot))
    }

    pub fn try_render(&self) -> Result<Rc<Node>> {
        self.render_scene()
    }

    /// Get an evaluation error raised from an event handled through Component.
    pub fn take_error(&self) -> Option<Error> {
        self.0.error.take()
    }
}
