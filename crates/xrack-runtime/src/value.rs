//! Values carried by live properties, callbacks and scene nodes.
use crate::*;

// Keep expression results, compact scene writes and borrowed scene data in
// the same declaration. No Value is allocated just to read a typed field.
// The cold storage form packs a declared field's ID next to its type
// tag. Large payloads keep their existing shared ownership. Only names
// outside the intrinsic vocabulary need the extension representation.
macro_rules! stored_inputs {
    ($($tag:ident($ty:ty),)*) => {
        #[derive(Clone,Debug,PartialEq)]
        pub(crate) enum StoredInput {
            $($tag(PropertyId,$ty),)*
            Extension(Rc<(OwnedPropertyKey,PropertyValue)>),
        }

        impl StoredInput {
            pub(crate) fn new(key:&OwnedPropertyKey,value:PropertyValue)->Self {
                let Some(id)=key.borrowed().id() else {
                    return Self::Extension(Rc::new((key.clone(),value)));
                };
                match value {
                    $(PropertyValue::$tag(value)=>Self::$tag(id,value),)*
                }
            }
            #[inline]
            pub(crate) fn key(&self)->PropertyKey<'_>{
                match self {
                    $(Self::$tag(id,_) => (*id).into(),)*
                    Self::Extension(pair)=>pair.0.borrowed(),
                }
            }
            pub(crate) fn into_input(self)->PropertyValue{
                match self {
                    $(Self::$tag(_,v)=>PropertyValue::$tag(v),)*
                    Self::Extension(pair)=>Rc::unwrap_or_clone(pair).1,
                }
            }
        }
    };
}

// A projection is read-only as a field. Bindings prepare the resource
// before installation, so the field only exposes a borrowed view.
macro_rules! projections {
    ($($tag:ident($ty:ty),)*) => {
        pub mod prepared {$(pub enum $tag {})*}
        $(impl crate::FieldValue for prepared::$tag {
            type View<'a>=&'a $ty;
            #[inline]
            fn view(value:PropertyRef<'_>)->Option<Self::View<'_>>{
                if let PropertyRef::$tag(input)=value{Some(input)}else{None}
            }
            fn encode_field(self)->Option<PropertyValue>{match self {}}
        })*
    }
}

macro_rules! scene_values {
    (
        scalar { $($(#[$sa:meta])* $small:ident($s:ty),)* }
        inline { $($(#[$ha:meta])* $handle:ident($h:ty) $(=> $shared_rule:ident)?,)* }
        owned { $($(#[$oa:meta])* $owned:ident($o:ty) $(=> $owned_rule:ident)?,)* }
        prepared {
            inline { $($asset:ident($a:ty),)* }
            shared { $($projection:ident($p:ty),)* }
        }
    ) => {
        /// An expression result or value crossing a dynamic host boundary.
        #[derive(Clone, Debug, PartialEq)]
        pub enum Value {
            $($(#[$sa])* $small($s),)*
            $($(#[$ha])* $handle($h),)*
            $($(#[$oa])* $owned($o),)*
        }

        /// A prepared scene input. Cloning a set of inputs shares large
        /// payloads. Existing shared resources retain their own identity.
        #[derive(Clone, Debug, PartialEq)]
        pub enum PropertyValue {
            $($small($s),)*
            $($handle($h),)*
            $($owned(Rc<$o>),)*
            $($asset($a),)*
            $($projection(Rc<$p>),)*
            Choice(Rc<ChoiceSnapshot>),
        }

        projections! {
            $($asset($a),)*
            $($projection($p),)*
        }

        stored_inputs! {
            $($small($s),)*
            $($handle($h),)*
            $($owned(Rc<$o>),)*
            $($asset($a),)*
            $($projection(Rc<$p>),)*
            Choice(Rc<ChoiceSnapshot>),
        }

        impl StoredInput {
            pub(crate) fn read(&self)->PropertyRef<'_> {
                match self {
                    $(Self::$small(_,x)=>PropertyRef::$small(*x),)*
                    $(Self::$handle(_,x)=>PropertyRef::$handle(x),)*
                    $(Self::$owned(_,x)=>PropertyRef::$owned(x),)*
                    $(Self::$asset(_,x)=>PropertyRef::$asset(x),)*
                    $(Self::$projection(_,x)=>PropertyRef::$projection(x),)*
                    Self::Choice(_,v)=>PropertyRef::Choice(v),
                    Self::Extension(pair)=>pair.1.as_ref()
                }
            }
        }

        /// A short-lived view of an input. Read scalars by value and borrow
        /// text, model projections and resources from the same snapshot.
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub enum PropertyRef<'a> {
            $($small($s),)*
            $($handle(&'a $h),)*
            $($owned(&'a $o),)*
            $($asset(&'a $a),)*
            $($projection(&'a $p),)*
            Choice(&'a ChoiceSnapshot),
        }

        impl PropertyValue {
            #[inline]
            pub fn as_ref(&self) -> PropertyRef<'_> {
                match self {
                    $(Self::$small(x) => PropertyRef::$small(*x),)*
                    $(Self::$handle(x) => PropertyRef::$handle(x),)*
                    $(Self::$owned(x) => PropertyRef::$owned(x),)*
                    $(Self::$asset(x) => PropertyRef::$asset(x),)*
                    $(Self::$projection(x) => PropertyRef::$projection(x),)*
                    Self::Choice(snapshot) => PropertyRef::Choice(snapshot),
                }
            }

            pub(crate) fn is_expression_input(&self) -> bool {
                !matches!(self,Self::Choice(_) $(| Self::$asset(_))* $(| Self::$projection(_))*)
            }

            /// Prepared scene resources are never expression results.
            pub fn into_value(self) -> Option<Value> {
                Some(match self {
                    $(Self::$small(x) => Value::$small(x),)*
                    $(Self::$handle(x) => Value::$handle(x),)*
                    $(Self::$owned(x) => Value::$owned(Rc::unwrap_or_clone(x)),)*
                    Self::Choice(snapshot) => return snapshot.dynamic_value(),
                    $(Self::$asset(_) => return None,)*
                    $(Self::$projection(_) => return None,)*
                })
            }
        }

        impl PropertyValue {
            // The expression boundary must first check the declared receiver.
            // Prepared APIs intentionally cannot accept Value via Into.
            pub(crate) fn from_expression(value: Value) -> Self {
                if let Value::Brush(brush)=value{return brush.into()}
                match value.into_list_snapshot() {
                    $(Value::$small(x) => Self::$small(x),)*
                    $(Value::$handle(x) => Self::$handle(x),)*
                    $(Value::$owned(x) => Self::$owned(Rc::new(x)),)*
                }
            }
        }

        impl Value {
            pub fn property_ref(&self) -> PropertyRef<'_> {
                match self {
                    $(Self::$small(x) => PropertyRef::$small(*x),)*
                    $(Self::$handle(x) => PropertyRef::$handle(x),)*
                    $(Self::$owned(x) => PropertyRef::$owned(x),)*
                }
            }
        }

        impl PropertyRef<'_> {
            pub fn to_input(self) -> PropertyValue {
                match self {
                    $(Self::$small(x) => PropertyValue::$small(x),)*
                    $(Self::$handle(x) => PropertyValue::$handle(x.clone()),)*
                    $(Self::$owned(x) => PropertyValue::$owned(Rc::new(x.clone())),)*
                    $(Self::$asset(x) => PropertyValue::$asset(x.clone()),)*
                    $(Self::$projection(x) => PropertyValue::$projection(Rc::new(x.clone())),)*
                    Self::Choice(snapshot) => PropertyValue::Choice(Rc::new(snapshot.clone())),
                }
            }

            pub fn to_value(self) -> Option<Value> {
                Some(match self {
                    $(Self::$small(x) => Value::$small(x),)*
                    $(Self::$handle(x) => Value::$handle(x.clone()),)*
                    $(Self::$owned(x) => Value::$owned(x.clone()),)*
                    Self::Choice(snapshot) => return snapshot.dynamic_value(),
                    $(Self::$asset(_) => return None,)*
                    $(Self::$projection(_) => return None,)*
                })
            }
        }

        $(scene_values!(@host $small $s);)*
        $(scene_values!(@host $handle $h $(=> $shared_rule)?);)*
        $(scene_values!(@host $owned $o $(=> $owned_rule)?);)*

        $(impl From<$s> for PropertyValue {
            fn from(value: $s) -> Self { Self::$small(value) }
        })*
        $(impl From<$h> for PropertyValue {
            fn from(value: $h) -> Self { Self::$handle(value) }
        })*
        $(scene_values!(@owned $owned $o);)*
        $(impl From<$a> for PropertyValue {
            fn from(value:$a)->Self{Self::$asset(value)}
        })*
        $(scene_values!(@owned $projection $p);)*
    };
    // Model snapshots, resources and protocol events require explicit
    // dynamic conversion. Ordinary inputs receive both From implementations.
    (@host $variant:ident $ty:ty => explicit) => {};
    (@host $variant:ident $ty:ty) => {
        impl From<$ty> for Value {
            fn from(value:$ty)->Self{Self::$variant(value)}
        }
    };
    (@owned Brush $ty:ty) => {};
    (@owned IntModel $ty:ty) => {scene_values!(@list $ty);};
    (@owned StringModel $ty:ty) => {scene_values!(@list $ty);};
    (@owned DateModel $ty:ty) => {scene_values!(@list $ty);};
    (@list $ty:ty) => {
        impl From<$ty> for PropertyValue {
            fn from(value:$ty)->Self{value.into_snapshot().into()}
        }
    };
    (@owned $variant:ident $ty:ty) => {
        impl From<$ty> for PropertyValue {
            fn from(value:$ty)->Self{ Self::$variant(Rc::new(value)) }
        }
    };
}

scene_values! {
    scalar {
        Int(i64),
        Float(f64),
        Bool(bool),
        Length(Length),
        Percent(Percent),
        Color(Color),
    }
    inline {
        // Small enums and existing shared handles are borrowed
        // from the slot itself. They need no extra allocation.
        LogLevel(LogLevel),
        ImageFit(ImageFit),
        ImageTileMode(ImageTileMode),
        ImageHorizontalAlignment(ImageHorizontalAlignment),
        ImageVerticalAlignment(ImageVerticalAlignment),
        ImageRendering(ImageRendering),
        ButtonDisplay(ButtonDisplay),
        LayoutAlignment(LayoutAlignment),
        CrossAxisAlignment(CrossAxisAlignment),
        Orientation(Orientation),
        FlickDirection(FlickDirection),
        FlickBoundsBehavior(FlickBoundsBehavior),
        FlickBoundsMovement(FlickBoundsMovement),
        LayoutDirection(LayoutDirection),
        FlexboxLayoutDirection(FlexboxLayoutDirection),
        FlexboxLayoutWrap(FlexboxLayoutWrap),
        DialInputMode(DialInputMode),
        ScrollBarPolicy(ScrollBarPolicy),
        ScrollSnapMode(ScrollSnapMode),
        ScrollAlignment(ScrollAlignment),
        TextWrap(TextWrap),
        MouseSelectionMode(MouseSelectionMode),
        InputValidity(InputValidity),
        TextHorizontalAlignment(TextHorizontalAlignment),
        TextVerticalAlignment(TextVerticalAlignment),
        TextOverflow(TextOverflow),
        InputType(InputType),
        InputPurpose(InputPurpose),
        KeyboardCapitalization(KeyboardCapitalization),
        ReturnKey(ReturnKey),
        AccessibleLive(AccessibleLive),
        CursorShape(CursorShape),
        PointerEventKind(PointerEventKind),
        PointerButton(PointerButton),
        PointerButtons(PointerButtons),
        ColorScheme(ColorScheme),
        ApplicationState(ApplicationState),
        SceneToneMap(SceneToneMap),
        FileDialogMode(FileDialogMode),
        MessageLevel(MessageLevel),
        MessageButtons(MessageButtons),
        CheckState(CheckState),
        DialogRole(DialogRole),
        StandardButtonKind(StandardButtonKind),
        SwipeSide(SwipeSide),
        DragAction(DragAction),
        DrawerEdge(DrawerEdge),
        PopupPlacement(PopupPlacement),
        SelectionTarget(SelectionTarget),
        SelectionGesture(SelectionGesture),
        /// Prepared object data for a SceneView3D node.
        #[doc(hidden)]
        SceneObjects(Arc<scene3d::SceneModel>),
        // Mesh metadata is rare in ordinary scenes. Keep it out of the inline
        // storage of every scalar property and share it across frame snapshots.
        MeshNode3D(Arc<MeshNode3D>) => explicit,
        Transform3D(Arc<Transform3D>) => explicit,
    }
    owned {
        Date(Date),
        Time(Time),
        EventResult(EventResult) => explicit,
        FocusReason(FocusReason) => explicit,
        KeyEvent(KeyEvent) => explicit,
        WheelEvent(WheelEvent) => explicit,
        PointerEvent(PointerEvent) => explicit,
        TouchPoint(TouchPoint) => explicit,
        TouchPoints(TouchPoints) => explicit,
        KeyModifiers(KeyModifiers) => explicit,
        String(String),
        StyledText(StyledText),
        IntList(Vec<i64>) => explicit,
        /// A live integer list whose bindings share the same row identities.
        IntModel(VecModel<i64>) => explicit,
        DateList(Vec<Date>) => explicit,
        DateModel(VecModel<Date>) => explicit,
        StringList(Vec<String>),
        /// A live string list whose row identities are shared by its bindings.
        StringModel(VecModel<String>) => explicit,
        Record(RecordValue) => explicit,
        RecordList(RecordList) => explicit,
        Point2D(Point2D),
        Point3D(Point3D),
        Vector3D(Vector3D),
        Quaternion3D(Quaternion3D),
        RotationTrack3D(RotationTrack3D),
        Hit3D(Hit3D),
        Hit3DList(VecModel<Hit3D>),
        PhysicsContact3D(PhysicsContact3D),
        PhysicsContact3DList(VecModel<PhysicsContact3D>),
        PhysicsHit3D(PhysicsHit3D),
        PhysicsHit3DList(VecModel<PhysicsHit3D>),
        ProjectedPoint3D(ProjectedPoint3D),
        SurfaceAnchor3D(SurfaceAnchor3D),
        ViewRay3D(ViewRay3D),
        Bounds2D(Bounds2D),
        RenderStats3D(RenderStats3D),
        Instance3D(Instance3D),
        InstanceTable3D(InstanceTable3D),
        MeshAsset3D(MeshAsset3D),
        TextureData2D(TextureData2D),
        TextureData3D(TextureData3D),
        MeshMaterial3D(MeshMaterial3D),
        Bounds3D(Bounds3D),
        WalkResult3D(WalkResult3D),
        PhysicsWorld3D(PhysicsWorld3D),
        Vector2D(Vector2D),
        Transform2D(Transform2D),
        Brush(Brush) => explicit,
        Image(Image),
        ImageAsset(ImageAsset) => explicit,
        Font(Font),
    }
    // The host, interpreter expressions and record fields never carry these
    // prepared resources. Only scene inputs and their borrowed views do.
    prepared {
        inline {
            SceneLights(Arc<scene3d::SceneLightModel>),
            SpatialAnimationLayers(Arc<[scene3d::MeshAnimationLayer]>),
            SpatialAnimationOverrides(Arc<[scene3d::MeshAnimationNodeOverride]>),
            SpatialImportedCameras(Arc<[scene3d::ImportedCameraOverride]>),
            SpatialImportedLights(Arc<[scene3d::ImportedLightOverride]>),
            SpatialMaterialSlots(Arc<[scene3d::SceneMaterialBinding]>),
            SceneSky(Arc<scene3d::SkyProgram>),
            SceneReflections(Arc<[scene3d::ReflectionProbe]>),
            SceneFogVolumes(Arc<[scene3d::FogVolume3D]>),
            SceneSectionPlanes(Arc<scene3d::SectionPlanes>),
            SceneEffects(Arc<scene3d::effect::Chain>),
            ScenePreloadTextures(Arc<scene3d::effect::PreloadTextures>),
            SceneCaptures(Arc<scene3d::effect::Captures>),
            SceneParticleEmitters(Arc<[scene3d::ParticleEmitter]>),
            SceneParticleInstanceModels(Arc<[scene3d::ParticleInstanceModel]>),
            SceneParticleAffectors(Arc<[scene3d::ParticleAffector]>),
            SpatialMaterial(Option<Arc<scene3d::SceneMaterial>>),
            SpatialSkinJoints(Option<Arc<[scene3d::SceneSkinJoint]>>),
            SceneEnvironment(Option<Arc<scene3d::EnvironmentProbe>>),
            SceneCubemap(Option<Arc<scene3d::CubeTexture3D>>),
            CanvasPaint(Box<CanvasPaintData>),
            CanvasDashPattern(Box<[f32]>),
            ProjectedCanvasDash(Box<ProjectedCanvasDash>),
        }
        shared {
            SpatialGeometry(Option<scene3d::SpatialGeometry>),
            PhysicsDebugLines(PhysicsDebugLines),
            SceneParticleTrack(Option<scene3d::ParticleEmissionTrack>),
            ScenePathPoints(scene3d::ScenePathPoints),
            ScenePreloadMeshes(scene3d::SceneMeshPreload),
            SceneRenderModels(scene3d::effect::CaptureModels),
        }
    }
}

impl From<MeshNode3D> for PropertyValue {
    fn from(value: MeshNode3D) -> Self {
        Self::MeshNode3D(Arc::new(value))
    }
}
impl From<Transform3D> for PropertyValue {
    fn from(value: Transform3D) -> Self {
        Self::Transform3D(Arc::new(value))
    }
}

impl From<&str> for PropertyValue {
    fn from(text: &str) -> Self {
        Self::from(text.to_owned())
    }
}
impl From<Brush> for PropertyValue {
    fn from(value: Brush) -> Self {
        match value {
            Brush::Solid(color) => Self::Color(color),
            gradient => Self::Brush(Rc::new(gradient)),
        }
    }
}

impl PropertyRef<'_> {
    /// Strict scalar comparison for retaining a published node. A matching
    /// model or handle must still install the incoming object's identity.
    pub(crate) fn can_retain(self, other: Self) -> bool {
        match (self, other) {
            (Self::Float(a), Self::Float(b))
            | (Self::Length(Length(a)), Self::Length(Length(b)))
            | (Self::Percent(Percent(a)), Self::Percent(Percent(b))) => a.to_bits() == b.to_bits(),
            (Self::Point3D(a), Self::Point3D(b)) => {
                [a.x, a.y, a.z].map(f64::to_bits) == [b.x, b.y, b.z].map(f64::to_bits)
            }
            (Self::Vector3D(a), Self::Vector3D(b)) => {
                [a.x, a.y, a.z].map(f64::to_bits) == [b.x, b.y, b.z].map(f64::to_bits)
            }
            (Self::Quaternion3D(a), Self::Quaternion3D(b)) => {
                a.components().map(f64::to_bits) == b.components().map(f64::to_bits)
            }
            (
                Self::Int(_)
                | Self::Bool(_)
                | Self::Color(_)
                | Self::String(_)
                | Self::Date(_)
                | Self::Time(_),
                _,
            ) => self == other,
            _ => false,
        }
    }
}

impl Value {
    /// Snapshot a list result at a host or scene boundary. Record models
    /// and resources have their own identity and preparation protocols.
    #[doc(hidden)]
    pub fn into_list_snapshot(self) -> Self {
        match self {
            Value::StringModel(model) => Value::StringList(model.into_snapshot()),
            Value::IntModel(model) => Value::IntList(model.into_snapshot()),
            Value::DateModel(model) => Value::DateList(model.into_snapshot()),
            Value::Hit3DList(model) => Value::Hit3DList(model.into_snapshot().into()),
            Value::PhysicsContact3DList(model) => {
                Value::PhysicsContact3DList(model.into_snapshot().into())
            }
            Value::PhysicsHit3DList(model) => Value::PhysicsHit3DList(model.into_snapshot().into()),
            value => value,
        }
    }

    /// Compare scalar values when deciding whether to invalidate a property.
    #[doc(hidden)]
    pub fn same_property_value(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Float(left), Self::Float(right)) => same_float_bits(left, right),
            (Self::Length(left), Self::Length(right)) => same_float_bits(&left.0, &right.0),
            (Self::Percent(left), Self::Percent(right)) => same_float_bits(&left.0, &right.0),
            _ => self.eq_with_image_assets(other),
        }
    }

    /// Compare a host image and an image asset using their shared image semantics.
    #[doc(hidden)]
    pub fn eq_with_image_assets(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Image(embedded), Self::ImageAsset(asset))
            | (Self::ImageAsset(asset), Self::Image(embedded)) => {
                ImageAsset::from(embedded.clone()) == *asset
            }
            _ => self == other,
        }
    }
}

impl From<VecModel<String>> for Value {
    fn from(model: VecModel<String>) -> Self {
        Self::StringList(model.into_snapshot())
    }
}
impl From<VecModel<i64>> for Value {
    fn from(model: VecModel<i64>) -> Self {
        Self::IntList(model.into_snapshot())
    }
}

impl From<VecModel<Date>> for Value {
    fn from(model: VecModel<Date>) -> Self {
        Self::DateList(model.into_snapshot())
    }
}

impl From<MeshNode3D> for Value {
    fn from(value: MeshNode3D) -> Self {
        Self::MeshNode3D(Arc::new(value))
    }
}

impl From<Transform3D> for Value {
    fn from(value: Transform3D) -> Self {
        Self::Transform3D(Arc::new(value))
    }
}

impl From<Brush> for Value {
    fn from(value: Brush) -> Self {
        match value {
            Brush::Solid(color) => Self::Color(color),
            gradient => Self::Brush(gradient),
        }
    }
}

impl Value {
    /// Return a typed Rust image for host inputs and file-backed UI assets.
    /// A loaded animation retains its complete timeline across the boundary.
    #[doc(hidden)]
    pub fn host_image(&self) -> Option<Image> {
        match self {
            Self::Image(image) => Some(image.clone()),
            Self::ImageAsset(asset) => Some(asset.clone().into()),
            _ => None,
        }
    }
}
