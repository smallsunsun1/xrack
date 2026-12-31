//! Python representations of public interpreter values.

use pyo3::{
    PyTypeInfo,
    exceptions::PyTypeError,
    inspect::PyStaticExpr,
    prelude::*,
    type_hint_identifier, type_hint_subscript,
    types::{PyBool, PyFloat, PyInt, PyList, PyString},
};
use xrack_interpreter::{HostValue, ValueType};
use xrack_runtime as rt;

pub(super) struct PythonValue(pub(super) HostValue);

impl PythonValue {
    pub(super) fn into_for(self, ty: &ValueType) -> PyResult<HostValue> {
        let value = match (ty, self.0) {
            (ValueType::Float, HostValue::Int(value)) => HostValue::Float(value as f64),
            (ValueType::Hit3DList, HostValue::StringList(value)) if value.is_empty() => {
                HostValue::Hit3DList(rt::VecModel::default())
            }
            (ValueType::PhysicsContact3DList, HostValue::StringList(value)) if value.is_empty() => {
                HostValue::PhysicsContact3DList(rt::VecModel::default())
            }
            (ValueType::PhysicsHit3DList, HostValue::StringList(value)) if value.is_empty() => {
                HostValue::PhysicsHit3DList(rt::VecModel::default())
            }
            (ValueType::IntList, HostValue::StringList(value)) if value.is_empty() => {
                HostValue::IntList(Vec::new())
            }
            (ValueType::DateList, HostValue::StringList(value)) if value.is_empty() => {
                HostValue::DateList(Vec::new())
            }
            (_, value) => value,
        };
        if ty.matches(&value) {
            Ok(value)
        } else {
            Err(PyTypeError::new_err(format!("expected XRack {ty:?}")))
        }
    }
}

impl<'py> FromPyObject<'_, 'py> for PythonValue {
    type Error = PyErr;
    const INPUT_TYPE: PyStaticExpr = VALUE_TYPE;

    fn extract(value: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        decode(&value).map(Self)
    }
}

impl<'py> IntoPyObject<'py> for PythonValue {
    type Target = PyAny;
    type Output = Bound<'py, PyAny>;
    type Error = PyErr;
    const OUTPUT_TYPE: PyStaticExpr = VALUE_TYPE;

    fn into_pyobject(self, py: Python<'py>) -> PyResult<Self::Output> {
        encode(py, self.0)
    }
}

macro_rules! owned_value {
    ($name:ident, $runtime:ty) => {
        #[pyclass(frozen, eq, from_py_object, module = "xrack._native")]
        #[derive(Clone, PartialEq)]
        pub(super) struct $name(pub(super) $runtime);

        impl From<$name> for $runtime {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl From<$runtime> for $name {
            fn from(value: $runtime) -> Self {
                Self(value)
            }
        }
    };
}

macro_rules! struct_value {
    ($name:ident { $($field:ident: $ty:ty),+ $(,)? }) => {
        owned_value!($name, rt::$name);

        #[pymethods]
        impl $name {
            #[new]
            fn new($($field: $ty),+) -> Self {
                Self(rt::$name { $($field: $field.into()),+ })
            }

            $(
                #[getter]
                fn $field(&self) -> $ty {
                    self.0.$field.to_owned().into()
                }
            )+
        }
    };
}

mod events;
mod geometry;
mod mesh;
mod models;
mod physics;
mod scene;
mod style;

use events::{
    KeyEvent, KeyModifiers, PointerButtons, PointerEvent, TouchPoint, TouchPoints, WheelEvent,
};
use geometry::{
    Bounds2D, Bounds3D, Point2D, Point3D, Quaternion3D, RotationTrack3D, Transform2D, Transform3D,
    Vector2D, Vector3D,
};
use mesh::{MeshAsset3D, MeshMaterial3D, MeshNode3D, TextureData2D, TextureData3D, load_mesh_file};
use models::{Record, RecordList};
pub(super) use models::{RecordModel, StringModel};
use physics::{PhysicsContact3D, PhysicsHit3D, PhysicsWorld3D, WalkResult3D};
use scene::{
    Hit3D, Instance3D, InstanceTable3D, ProjectedPoint3D, RenderStats3D, SceneModel3D,
    SurfaceAnchor3D, ViewRay3D,
};
use style::{Brush, Color, Date, Font, GradientStop, Image, Length, Percent, StyledText, Time};

pub(super) fn type_name(ty: ValueType) -> String {
    match ty {
        ValueType::Bool => "bool".into(),
        ValueType::Int => "int".into(),
        ValueType::Float => "float".into(),
        ValueType::String => "str".into(),
        ValueType::StringList => "list[str]".into(),
        ValueType::IntList => "list[int]".into(),
        ValueType::DateList => "list[xrack.Date]".into(),
        ValueType::Hit3DList => "list[xrack.Hit3D]".into(),
        ValueType::PhysicsContact3DList => "list[xrack.PhysicsContact3D]".into(),
        ValueType::PhysicsHit3DList => "list[xrack.PhysicsHit3D]".into(),
        ValueType::Record(_) => "xrack.Record".into(),
        ValueType::RecordList(_) => "xrack.RecordList".into(),
        _ => format!("xrack.{ty:?}"),
    }
}

fn decode_list(list: &Bound<'_, PyList>) -> PyResult<HostValue> {
    // An empty list acquires the declared element type in PythonValue::into_for.
    if list.is_empty() {
        return Ok(HostValue::StringList(Vec::new()));
    }
    if list
        .iter()
        .all(|item| item.is_instance_of::<PyInt>() && !item.is_instance_of::<PyBool>())
    {
        return Ok(HostValue::IntList(list.extract()?));
    }
    if list.iter().all(|item| item.is_instance_of::<Date>()) {
        let dates = list
            .iter()
            .map(|item| Ok(item.extract::<PyRef<'_, Date>>()?.0))
            .collect::<PyResult<Vec<_>>>()?;
        return Ok(HostValue::DateList(dates));
    }
    if list.iter().all(|item| item.is_instance_of::<Hit3D>()) {
        let hits = list
            .iter()
            .map(|item| Ok(item.extract::<PyRef<'_, Hit3D>>()?.0.clone()))
            .collect::<PyResult<Vec<_>>>()?;
        return Ok(HostValue::Hit3DList(hits.into()));
    }
    if list
        .iter()
        .all(|item| item.is_instance_of::<PhysicsContact3D>())
    {
        let contacts = list
            .iter()
            .map(|item| Ok(item.extract::<PyRef<'_, PhysicsContact3D>>()?.0))
            .collect::<PyResult<Vec<_>>>()?;
        return Ok(HostValue::PhysicsContact3DList(contacts.into()));
    }
    if list
        .iter()
        .all(|item| item.is_instance_of::<PhysicsHit3D>())
    {
        let contacts = list
            .iter()
            .map(|item| Ok(item.extract::<PyRef<'_, PhysicsHit3D>>()?.0))
            .collect::<PyResult<Vec<_>>>()?;
        return Ok(HostValue::PhysicsHit3DList(contacts.into()));
    }
    Ok(HostValue::StringList(list.extract()?))
}

macro_rules! bridge_values {
    (
        structs { $($tag:ident => $wrapper:ident),+ $(,)? }
        enums { $($name:ident { $($(#[$meta:meta])* $variant:ident),+ $(,)? }),+ $(,)? }
    ) => {
        $(
            #[pyclass(eq, frozen, from_py_object, module = "xrack._native")]
            #[derive(Clone, Copy, PartialEq)]
            enum $name { $($(#[$meta])* $variant),+ }

            impl From<$name> for rt::$name {
                fn from(value: $name) -> Self {
                    match value { $($name::$variant => Self::$variant),+ }
                }
            }

            impl From<rt::$name> for $name {
                fn from(value: rt::$name) -> Self {
                    match value { $(rt::$name::$variant => Self::$variant),+ }
                }
            }
        )+

        const VALUE_TYPE: PyStaticExpr = type_hint_subscript!(
            type_hint_identifier!("typing", "Union"),
            PyBool::TYPE_HINT,
            PyInt::TYPE_HINT,
            PyFloat::TYPE_HINT,
            PyString::TYPE_HINT,
            type_hint_subscript!(PyList::TYPE_HINT, PyString::TYPE_HINT),
            type_hint_subscript!(PyList::TYPE_HINT, PyInt::TYPE_HINT),
            type_hint_subscript!(PyList::TYPE_HINT, Date::TYPE_HINT),
            type_hint_subscript!(PyList::TYPE_HINT, Hit3D::TYPE_HINT),
            type_hint_subscript!(PyList::TYPE_HINT, PhysicsContact3D::TYPE_HINT),
            type_hint_subscript!(PyList::TYPE_HINT, PhysicsHit3D::TYPE_HINT),
            $($wrapper::TYPE_HINT,)+
            $($name::TYPE_HINT),+
        );

        fn decode(value: &Bound<'_, PyAny>) -> PyResult<HostValue> {
            if value.is_instance_of::<PyBool>() {
                return Ok(HostValue::Bool(value.extract()?));
            }
            if value.is_instance_of::<PyInt>() {
                return Ok(HostValue::Int(value.extract()?));
            }
            if value.is_instance_of::<PyFloat>() {
                return Ok(HostValue::Float(value.extract()?));
            }
            if value.is_instance_of::<PyString>() {
                return Ok(HostValue::String(value.extract()?));
            }
            if let Ok(list) = value.cast::<PyList>() {
                return decode_list(list);
            }
            $(
                if value.is_instance_of::<$wrapper>() {
                    return Ok(HostValue::$tag(value.extract::<PyRef<'_, $wrapper>>()?.0.clone()));
                }
            )+
            $(
                if value.is_instance_of::<$name>() {
                    return Ok(HostValue::$name(value.extract::<$name>()?.into()));
                }
            )+
            Err(PyTypeError::new_err("expected a Python XRack value"))
        }

        fn encode(py: Python<'_>, value: HostValue) -> PyResult<Bound<'_, PyAny>> {
            macro_rules! convert {
                ($value:expr) => {
                    Ok($value.into_pyobject(py)?.into_any())
                };
            }
            match value {
                HostValue::Bool(value) => Ok(value.into_pyobject(py)?.to_owned().into_any()),
                HostValue::Int(value) => convert!(value),
                HostValue::Float(value) => convert!(value),
                HostValue::String(value) => convert!(value),
                HostValue::StringList(value) => convert!(value),
                HostValue::IntList(value) => convert!(value),
                HostValue::IntModel(model) => convert!(model.into_snapshot()),
                HostValue::DateList(dates) => convert!(dates.into_iter().map(Date).collect::<Vec<_>>()),
                HostValue::DateModel(model) => convert!(model.into_snapshot().into_iter().map(Date).collect::<Vec<_>>()),
                HostValue::Hit3DList(model) => convert!(model.into_snapshot().into_iter().map(Hit3D).collect::<Vec<_>>()),
                HostValue::PhysicsContact3DList(model) => convert!(model.into_snapshot().into_iter().map(PhysicsContact3D).collect::<Vec<_>>()),
                HostValue::PhysicsHit3DList(model) => convert!(model.into_snapshot().into_iter().map(PhysicsHit3D).collect::<Vec<_>>()),
                HostValue::Image(value) => convert!(Image(value.into())),
                // The combo projection is renderer data and has no public ValueType.
                HostValue::ComboModel(_) => Err(PyTypeError::new_err("invalid public XRack combo projection")),
                HostValue::CanvasPaint(_) | HostValue::CanvasDashPattern(_) | HostValue::SceneLights(_)
                | HostValue::ProjectedCanvasDash(_)
                | HostValue::SpatialMaterial(_)
                | HostValue::SpatialGeometry(_)
                | HostValue::SpatialAnimationLayers(_)
                | HostValue::SpatialAnimationOverrides(_)
                | HostValue::SpatialSkinJoints(_)
                | HostValue::SpatialImportedCameras(_)
                | HostValue::SpatialImportedLights(_)
                | HostValue::SpatialMaterialSlots(_)
                | HostValue::SceneEnvironment(_)
                | HostValue::SceneCubemap(_)
                | HostValue::SceneSky(_)
                | HostValue::SceneReflections(_)
                | HostValue::PhysicsDebugLines(_)
                | HostValue::SceneFogVolumes(_)
                | HostValue::SceneSectionPlanes(_)
                | HostValue::ScenePathPoints(_)
                | HostValue::SceneEffects(_)
                | HostValue::ScenePreloadMeshes(_)
                | HostValue::ScenePreloadTextures(_)
                | HostValue::SceneCaptures(_)
                | HostValue::SceneRenderModels(_)
                | HostValue::SceneParticleEmitters(_)
                | HostValue::SceneParticleTrack(_)
                | HostValue::SceneParticleInstanceModels(_)
                | HostValue::SceneParticleAffectors(_) => {
                    Err(PyTypeError::new_err("invalid public XRack scene projection"))
                }
                $(HostValue::$tag(value) => convert!($wrapper(value)),)+
                $(HostValue::$name(value) => convert!($name::from(value)),)+
            }
        }

        #[pymodule]
        mod _native {
            #[pymodule_export]
            use super::{GradientStop, RecordModel, load_mesh_file, $($wrapper,)+ $($name),+};
            #[pymodule_export]
            use crate::{PyComponent, PyConnection, PyProgram, call_on_ui, interface_json, load_file, load_mlir_file, post};
        }
    };
}

bridge_values! {
    structs {
        Brush => Brush,
        Color => Color,
        Date => Date,
        Font => Font,
        ImageAsset => Image,
        KeyEvent => KeyEvent,
        KeyModifiers => KeyModifiers,
        Length => Length,
        Percent => Percent,
        Point2D => Point2D,
        Point3D => Point3D,
        Vector3D => Vector3D,
        Quaternion3D => Quaternion3D,
        RotationTrack3D => RotationTrack3D,
        Hit3D => Hit3D,
        Instance3D => Instance3D,
        InstanceTable3D => InstanceTable3D,
        TextureData2D => TextureData2D,
        TextureData3D => TextureData3D,
        MeshAsset3D => MeshAsset3D,
        MeshNode3D => MeshNode3D,
        MeshMaterial3D => MeshMaterial3D,
        Bounds3D => Bounds3D,
        Bounds2D => Bounds2D,
        ProjectedPoint3D => ProjectedPoint3D,
        SurfaceAnchor3D => SurfaceAnchor3D,
        ViewRay3D => ViewRay3D,
        RenderStats3D => RenderStats3D,
        WalkResult3D => WalkResult3D,
        PhysicsWorld3D => PhysicsWorld3D,
        SceneObjects => SceneModel3D,
        PhysicsContact3D => PhysicsContact3D,
        PhysicsHit3D => PhysicsHit3D,
        PointerButtons => PointerButtons,
        PointerEvent => PointerEvent,
        Record => Record,
        RecordList => RecordList,
        StringModel => StringModel,
        StyledText => StyledText,
        Time => Time,
        TouchPoint => TouchPoint,
        TouchPoints => TouchPoints,
        Transform2D => Transform2D,
        Transform3D => Transform3D,
        Vector2D => Vector2D,
        WheelEvent => WheelEvent,
    }
    enums {
        AccessibleLive { Off, Polite, Assertive },
        ApplicationState { Active, Inactive, Background },
        ButtonDisplay { IconOnly, TextOnly, TextBesideIcon, TextUnderIcon },
        CheckState { Unchecked, PartiallyChecked, Checked },
        ColorScheme { System, Light, Dark },
        SceneToneMap { #[pyo3(name = "None_")] None, Linear, Reinhard, Aces, HejlDawson, Filmic },
        CrossAxisAlignment { Auto, Stretch, Start, End, Center, Baseline },
        CursorShape { Auto, Default, Pointer, Text, Crosshair, Move, Grab, Grabbing, NotAllowed, Wait, Help, ResizeHorizontal, ResizeVertical, ZoomIn, ZoomOut },
        DialInputMode { Circular, Horizontal, Vertical },
        DialogRole { Accept, Reject },
        DragAction { #[pyo3(name = "None_")] None, Copy, Move, Link },
        DrawerEdge { Left, Right, Top, Bottom },
        EventResult { Accept, Reject },
        FileDialogMode { OpenFile, OpenFiles, SaveFile, SelectFolder, SelectFolders },
        FlexboxLayoutDirection { Row, RowReverse, Column, ColumnReverse },
        FlexboxLayoutWrap { Wrap, NoWrap, WrapReverse },
        FlickBoundsBehavior { StopAtBounds, DragOverBounds, OvershootBounds, DragAndOvershootBounds },
        FlickBoundsMovement { FollowBoundsBehavior, StopAtBounds },
        FlickDirection { Both, Horizontal, Vertical },
        FocusReason { Programmatic, TabNavigation, PointerClick, PopupActivation, WindowActivation, Accessibility, LayoutChange, KeyboardNavigation },
        ImageFit { Fill, Contain, Cover, Preserve },
        ImageHorizontalAlignment { Left, Center, Right },
        ImageRendering { Smooth, Pixelated },
        ImageTileMode { Stretch, Repeat, Round },
        ImageVerticalAlignment { Top, Center, Bottom },
        InputType { Text, Password, Number, Decimal, Search, Email, Url, Tel },
        InputPurpose {
            Auto, Username, CurrentPassword, NewPassword, OneTimeCode, Email, Tel, Name,
            GivenName, MiddleName, FamilyName, StreetAddress, AddressLine1, AddressLine2,
            AddressCity, AddressRegion, PostalCode, CountryName, AddressSublocality
        },
        KeyboardCapitalization { Auto, #[pyo3(name = "None_")] None, Words, Sentences, Characters },
        ReturnKey { Auto, Next, Done, Go, Send, Search, Previous },
        LayoutAlignment { Stretch, Center, Start, End, SpaceBetween, SpaceAround, SpaceEvenly },
        LayoutDirection { LeftToRight, RightToLeft },
        LogLevel { Trace, Debug, Info, Warn, Error },
        MessageButtons { Ok, OkCancel, YesNo, YesNoCancel },
        MessageLevel { Info, Warning, Error },
        MouseSelectionMode { Characters, Words, Caret },
        InputValidity { Invalid, Intermediate, Acceptable },
        Orientation { Horizontal, Vertical },
        PointerButton { Primary, Secondary, Middle },
        PointerEventKind { Down, Move, Up, Cancel },
        PopupPlacement { Below, Above, Left, Right, Offset },
        ScrollAlignment { Beginning, Center, End, Visible, Contain },
        ScrollBarPolicy { AsNeeded, AlwaysOn, AlwaysOff },
        ScrollSnapMode { #[pyo3(name = "None_")] None, Always, OnRelease },
        SelectionTarget { Rows, Cells, Columns },
        SelectionGesture { Auto, Drag, PressAndHold },
        StandardButtonKind { Ok, Open, Save, SaveAll, Cancel, Close, Apply, Reset, RestoreDefaults, Help, Yes, YesToAll, No, NoToAll, Abort, Retry, Ignore, Discard },
        SwipeSide { Closed, Left, Right },
        TextHorizontalAlignment { Start, End, Left, Center, Right, Justify },
        TextOverflow { Clip, Elide },
        TextVerticalAlignment { Top, Center, Bottom },
        TextWrap { WordWrap, NoWrap, CharWrap },
    }
}
