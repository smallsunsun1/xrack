import QtQuick
import QtQuick3D
import "assets/Road" as RoadAsset
import "assets/Trajectory" as RouteAsset
import "assets/Vehicle" as CarAsset

View3D {
    property alias perspective: perspective
    property alias orthographic: orthographic
    property alias sun: sun
    property alias fill: fill
    property alias corridor: corridor

    renderMode: View3D.Offscreen
    camera: perspective
    environment: SceneEnvironment {
        backgroundMode: SceneEnvironment.Color
        clearColor: "#d3e3dd"
        antialiasingMode: SceneEnvironment.MSAA
        antialiasingQuality: SceneEnvironment.High
        tonemapMode: SceneEnvironment.TonemapModeLinear
    }

    PerspectiveCamera { id: perspective; fieldOfViewOrientation: PerspectiveCamera.Vertical }
    OrthographicCamera { id: orthographic }
    DirectionalLight { id: sun }
    DirectionalLight { id: fill }

    RoadAsset.Road { objectName: "road" }
    CarAsset.Vehicle { objectName: "ego"; tint: "#effff8" }
    CarAsset.Vehicle { objectName: "lead"; tint: "#9aaeb4" }
    CarAsset.Vehicle { objectName: "left"; tint: "#b1a6a0" }
    CarAsset.Vehicle { objectName: "right"; tint: "#9ba6b4" }
    CarAsset.Vehicle { objectName: "passing"; tint: "#83ada2" }
    RouteAsset.Trajectory { id: corridor; objectName: "corridor" }
}
