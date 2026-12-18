import QtQuick
import QtQuick3D
import QtQuick.Shapes
import "assets/Block" as BlockAsset
import "assets/Cyclist" as CycleAsset
import "assets/Pedestrian" as PersonAsset
import "assets/Vehicle" as CarAsset

Item {
    id: root
    required property var objects
    required property bool splitView
    required property bool instanceVehicles
    property bool reviewCockpit: false
    property bool parkingCockpit: false
    readonly property bool fullCockpit: reviewCockpit || parkingCockpit
    property var reviewEvents: []
    property var review: ({tick: 0, end: 179, speed: 0, running: false})
    property var parkingState: ({running: false})
    readonly property bool replayRunning: parkingCockpit ? parkingState.running : review.running
    readonly property int reviewMarker: {
        for (let i = reviewEvents.length - 1; i >= 0; --i) {
            if (review.tick >= reviewEvents[i].tick)
                return i
        }
        return -1
    }
    readonly property string reviewChapter: reviewMarker < 0 ? "Approaching junction" : reviewEvents[reviewMarker].label

    function replayTime(tick: int): string {
        return (tick * 0.05).toFixed(2) + " s"
    }
    property alias primary: primary
    property alias secondary: secondary
    property alias perspective: perspective
    property alias orthographic: orthographic
    property alias secondPerspective: secondPerspective
    property alias secondOrthographic: secondOrthographic
    property alias sun: sun
    property alias fill: fill

    Component { id: block; BlockAsset.Block {} }
    Component { id: vehicle; CarAsset.Vehicle {} }
    Component { id: person; PersonAsset.Pedestrian {} }
    Component { id: cycle; CycleAsset.Cyclist {} }

    Node {
        id: world
        PerspectiveCamera { id: perspective; fieldOfViewOrientation: PerspectiveCamera.Vertical }
        OrthographicCamera { id: orthographic }
        PerspectiveCamera { id: secondPerspective; fieldOfViewOrientation: PerspectiveCamera.Vertical }
        OrthographicCamera { id: secondOrthographic }
        DirectionalLight { id: sun }
        DirectionalLight { id: fill }
    }

    Component.onCompleted: {
        if (instanceVehicles)
            vehicle.createObject(world, {objectName: "vehicle-prototype", tint: "#ffffff"})
        for (const object of objects) {
            if (instanceVehicles && object.asset === "vehicle")
                continue
            const template = object.asset === "vehicle" ? vehicle
                : object.asset === "person" ? person : object.asset === "cycle" ? cycle : block
            const properties = {objectName: object.id}
            if (object.asset === "vehicle" || object.asset === "block")
                properties.tint = object.tint
            template.createObject(world, properties)
        }
    }

    component ReplayView: View3D {
        importScene: world
        renderMode: View3D.Offscreen
        environment: SceneEnvironment {
            backgroundMode: SceneEnvironment.Color
            clearColor: "#d3e3dd"
            antialiasingMode: SceneEnvironment.MSAA
            antialiasingQuality: SceneEnvironment.High
            tonemapMode: SceneEnvironment.TonemapModeLinear
        }
    }

    Rectangle {
        anchors.fill: parent
        visible: root.fullCockpit
        color: "#f2f5f1"
    }

    Rectangle {
        x: 32; y: 86; width: 1176; height: 552; radius: 28
        visible: root.fullCockpit
        color: "#d8e5df"
        border.color: "#cfddd5"
    }

    ReplayView {
        id: primary
        x: root.fullCockpit ? 33 : 0
        y: root.fullCockpit ? 87 : 0
        width: root.fullCockpit ? (root.splitView ? 587 : 1174) : root.splitView ? root.width / 2 : root.width
        height: root.fullCockpit ? 550 : root.height
        camera: perspective
    }

    ReplayView {
        id: secondary
        x: primary.x + primary.width
        y: primary.y
        width: primary.width
        height: primary.height
        visible: root.splitView
        camera: secondOrthographic
    }
    // Read-only cockpit used by the deterministic Qt replay harness.
    component Label: Text {
        color: "#31594e"
        font.pixelSize: 13
    }

    component Key: Rectangle {
        property alias text: caption.text
        property bool active: false
        property bool featured: false
        height: 44
        radius: 12
        color: featured ? "#163f3a" : active ? "#d9eee7" : "#f9fbfa"
        border.color: featured ? "#163f3a" : "#d9e4e0"
        Label {
            id: caption
            anchors.centerIn: parent
            color: parent.featured ? "#f4fffb" : parent.enabled ? "#21443d" : "#79918a"
            font.weight: Font.DemiBold
        }
    }

    Item {
        anchors.fill: parent
        visible: root.fullCockpit
        Rectangle {
            x: 32; y: 24; width: 42; height: 42; radius: 14; color: "#163f3a"
            Rectangle { x: 12; y: 10; width: 4; height: 22; radius: 2; color: "#e4fcf5" }
            Rectangle { x: 19; y: 10; width: 11; height: 4; radius: 2; color: "#a8e0cc" }
            Rectangle { x: 19; y: 18; width: 11; height: 4; radius: 2; color: "#a8e0cc" }
        }
        Label { x: 86; y: 19; text: "Pilot"; font.pixelSize: 30; font.weight: Font.Bold }
        Label { x: 88; y: 55; text: "Driving simulator"; font.pixelSize: 12 }
        Label {
            x: root.parkingCockpit ? 489 : 276; y: 37; width: 264
            text: root.parkingCockpit ? "Low-speed parking" : "Riverside Ave · City junction"
            horizontalAlignment: Text.AlignHCenter
        }
        Key { x: 548; y: 24; width: 96; text: "Rate 1×"; visible: root.reviewCockpit }
        Key { x: root.parkingCockpit ? 754 : 651; y: 24; width: 92; text: "Step"; enabled: !root.parkingCockpit }
        Key { x: 750; y: 24; width: 96; text: "Previous event"; visible: root.reviewCockpit; opacity: root.review.tick > 0 ? 1 : 0.55 }
        Key { x: 853; y: 24; width: 91; text: "Next event"; visible: root.reviewCockpit }
        Key { x: 950; y: 24; width: 90; text: "Heavy traffic"; visible: root.reviewCockpit }
        Key { x: 857; y: 24; width: 178; text: root.splitView ? "Rear only" : "Dual view"; visible: root.parkingCockpit }
        Rectangle {
            x: 1052; y: 28; width: 156; height: 34; radius: 17; color: "#e5eee8"
            border.color: "#d4e3da"
            Rectangle { x: 12; y: 13; width: 8; height: 8; radius: 4; color: root.replayRunning ? "#328a68" : "#a77c48" }
            Label { x: 28; anchors.verticalCenter: parent.verticalCenter; text: root.replayRunning ? "Simulating" : "Simulation paused" }
        }
        Item {
            x: 32; y: 86; width: 1176; height: 552
            visible: root.reviewCockpit
            Rectangle {
                x: 16; y: 20; width: 258; height: 244; radius: 20
                color: "#f0ecf6ef"; border.color: "#c8dbd1"
            }
            Label { x: 28; y: 31; text: "Speed"; font.pixelSize: 14; font.weight: Font.DemiBold }
            Row {
                x: 24; y: 49; spacing: 12
                Label { text: root.review.speed; font.pixelSize: 86; font.weight: Font.Bold }
                Label { y: 68; text: "km/h"; font.pixelSize: 15 }
            }
            Rectangle {
                x: 28; y: 155; width: 42; height: 42; radius: 21
                color: "#f9fbf6"; border.width: 2; border.color: "#c4675a"
                Label { anchors.centerIn: parent; text: "30"; font.pixelSize: 17; font.weight: Font.Bold }
            }
            Label { x: 84; y: 169; text: "Speed limit" }
            Rectangle {
                x: 28; y: 219; width: 164; height: 31; radius: 15
                color: "#ede8f4ea"; border.color: "#bad4c6"
                Label { anchors.centerIn: parent; text: root.review.red_light ? "Red light · Junction demo" : "Green light · Junction demo" }
            }

            Rectangle {
                x: 895; y: 22; width: 253; height: 52; radius: 16; color: "#f5f6faf6"; border.color: "#c8dbd1"
                Row {
                    x: 5; y: 5; spacing: 6
                    Key { width: 77; height: 42; text: "Follow"; active: true }
                    Key { width: 77; height: 42; text: "Top" }
                    Key { width: 77; height: 42; text: "Free" }
                }
            }
            Rectangle {
                readonly property var anchor: root.review.target_point || [0, 0]
                x: anchor[0] - 43; y: anchor[1] - 28
                width: 86; height: 24; radius: 8
                visible: root.review.selected === "city-neighbor"
                    && anchor[0] > 222 && anchor[0] < 863 && anchor[1] > 90 && anchor[1] < 432
                color: "#fff2de"; border.color: "#d7ae7f"
                Label { anchors.centerIn: parent; text: "C-01"; color: "#794c26"; font.pixelSize: 12 }
            }
            Rectangle {
                readonly property var lastSeen: root.review.last_seen_tag || [0, 0]
                x: lastSeen[0]; y: lastSeen[1]
                visible: root.review.last_seen_tag !== undefined
                width: 140; height: 24; radius: 8
                color: "#f1ede5"; border.color: "#ad977c"
                Label { anchors.centerIn: parent; text: "C-01 · Last position"; color: "#654d34"; font.pixelSize: 12; font.weight: Font.DemiBold }
            }
            Rectangle {
                x: 895; y: 96; width: 253; height: 338; radius: 22
                color: "#f7f4faf6"; border.color: "#c6dbcf"
                Label { x: 19; y: 19; text: "Next action"; font.pixelSize: 12 }
                Label { x: 18; y: 43; text: "Go straight·Riverside junction"; font.pixelSize: 19; font.weight: Font.Bold }
                Label { x: 19; y: 75; text: root.review.past_stop_line ? "Past stop line" : "To stop line " + (root.review.stop_distance || 0) + " m" }
                Rectangle { x: 18; y: 107; width: 216; height: 1; color: "#d1e3d8" }
                Label { x: 19; y: 120; text: "Suggested lane" }
                Row {
                    x: 20; y: 147; spacing: 8
                    Repeater {
                        model: [
                            "M16 21 V14 Q16 8 10 8 H4 M9 3 L4 8 L9 13",
                            "M12 21 V4 M6 10 L12 4 L18 10",
                            "M8 21 V14 Q8 8 14 8 H20 M15 3 L20 8 L15 13"
                        ]
                        Rectangle {
                            id: lane
                            required property string modelData
                            required property int index
                            readonly property bool recommended: index === 1
                            width: 66; height: 42; radius: 10; color: recommended ? "#cbeade" : "#e2ebe6"
                            Shape {
                                anchors.centerIn: parent
                                width: 24; height: 24
                                ShapePath {
                                    strokeColor: lane.recommended ? "#216854" : "#58746a"
                                    strokeWidth: 2.25
                                    capStyle: ShapePath.RoundCap
                                    joinStyle: ShapePath.RoundJoin
                                    fillColor: "transparent"
                                    PathSvg { path: lane.modelData }
                                }
                            }
                        }
                    }
                }
                Label {
                    x: 19; y: 211; text: root.review.red_light ? "Red light · Wait" : "Green light · Cross junction"
                    color: root.review.red_light ? "#9e4032" : "#236c52"; font.pixelSize: 16; font.weight: Font.DemiBold
                }
                Rectangle { x: 18; y: 242; width: 216; height: 1; color: "#d1e3d8" }
                Label { x: 19; y: 255; text: "C-01 · " + (root.review.tracking_label || ""); color: "#794c26"; font.pixelSize: 14 }
                Label { x: 19; y: 279; text: root.review.tracking_state === "occluded" ? "Distance unavailable" : "Ahead " + (root.review.target_range || 0) + " m"; font.pixelSize: 12 }
                Rectangle {
                    x: 18; y: 299; width: 116; height: 34; radius: 7; color: "#f2e7d8"
                    visible: root.review.report_age_ticks > 0
                    Label {
                        x: 7; y: 2; width: 102; height: 15; verticalAlignment: Text.AlignVCenter
                        font.pixelSize: 11; font.weight: Font.DemiBold; color: "#684a31"
                        text: "Last ahead " + (root.review.observed_range || 0) + " m"
                    }
                    Label {
                        x: 7; y: 17; width: 102; height: 15; verticalAlignment: Text.AlignVCenter
                        font.pixelSize: 11; color: "#684a31"
                        text: root.replayTime(root.review.report_age_ticks || 0) + " before"
                    }
                }
                Key { x: 147; y: 274; width: 90; text: "Selected target"; active: root.review.selected === "city-neighbor" }
            }
            Rectangle {
                x: 244; y: 443; width: 627; height: 92; radius: 16
                color: "#f7f4faf6"; border.color: "#c6dbcf"
                Label { x: 12; y: 8; width: 215; text: "Event replay · " + root.reviewChapter; font.weight: Font.DemiBold }
                Label {
                    x: 220; y: 8; width: 198; height: 18
                    text: "Ctrl+J/K/L · Previous/Play/Next"; font.pixelSize: 11
                    horizontalAlignment: Text.AlignHCenter; color: "#526f62"
                }
                Label { x: 425; y: 8; width: 190; horizontalAlignment: Text.AlignRight; text: root.replayTime(root.review.tick) + " / " + root.replayTime(root.review.end) }
                Item {
                    id: reviewScale
                    x: 10; y: 26; width: 607; height: 8
                    readonly property int endTick: root.review.end
                    readonly property int occludedFrom: root.reviewEvents.length > 4 ? root.reviewEvents[3].tick : 0
                    readonly property int occludedUntil: root.reviewEvents.length > 4 ? root.reviewEvents[4].tick : 0

                    function tickX(tick) {
                        const fraction = Math.min(1, Math.max(0, tick / Math.max(1, endTick)))
                        return 8 + (width - 16) * fraction
                    }

                    Rectangle {
                        visible: reviewScale.occludedUntil > reviewScale.occludedFrom
                        x: reviewScale.tickX(reviewScale.occludedFrom)
                        y: 5; height: 2; radius: 1
                        width: reviewScale.tickX(reviewScale.occludedUntil) - x
                        color: "#b48758"
                    }
                    Repeater {
                        model: root.reviewEvents
                        Rectangle {
                            required property var modelData
                            x: reviewScale.tickX(modelData.tick) - 1
                            width: 2; height: 5; radius: 1
                            color: modelData.tick === reviewScale.occludedFrom ? "#a36f3f" : "#678278"
                        }
                    }
                }
                Rectangle {
                    x: reviewScale.x + 8; y: 34; width: reviewScale.width - 16
                    height: 4; radius: 2; color: "#c7d9cf"
                    Rectangle { width: parent.width * root.review.tick / root.review.end; height: 4; radius: 2; color: "#328a68" }
                    Rectangle { x: parent.width * root.review.tick / root.review.end - 7; y: -5; width: 14; height: 14; radius: 7; color: "#328a68" }
                }
                Row {
                    x: 10; y: 48; spacing: 4
                    Repeater {
                        model: root.reviewEvents
                        Key {
                            required property var modelData
                            width: 98; height: 36; radius: 9; text: modelData.label
                            color: "#e5eee8"
                        }
                    }
                }
                Rectangle {
                    visible: root.reviewMarker >= 0
                    x: 45 + root.reviewMarker * 102; y: 79
                    width: 28; height: 3; radius: 1.5; color: "#328a68"
                }
            }
            Rectangle { x: 20; y: 498; width: 120; height: 31; radius: 10; color: "#ededf6f1" }
            Rectangle { x: 30; y: 513; width: 15; height: 3; radius: 2; color: "#21866b" }
            Label { x: 51; y: 504; text: "Suggested lane" }
        }
        Item {
            x: 33; y: 87; width: 1174; height: 550
            visible: root.parkingCockpit
            Rectangle {
                x: 586; width: 2; height: 550; color: "#c3d5cd"; visible: root.splitView
            }
            Rectangle {
                x: 20; y: 20; width: 132; height: 38; radius: 12; color: "#ededf6f1"
                Label { x: 13; anchors.verticalCenter: parent.verticalCenter; text: "Rear view"; color: "#193d33"; font.pixelSize: 14 }
            }
            Rectangle {
                x: 607; y: 20; width: 124; height: 38; radius: 12; color: "#ededf6f1"; visible: root.splitView
                Label { x: 13; anchors.verticalCenter: parent.verticalCenter; text: "Top view"; color: "#193d33"; font.pixelSize: 14 }
            }
            Rectangle {
                x: 20; y: 418; width: 322; height: 108; radius: 14; color: "#f7eaf3ef"
                Label {
                    x: 16; y: 12; text: root.parkingState.status || ""; color: root.parkingState.status_color || "#183b32"
                    font.pixelSize: 15; font.weight: Font.DemiBold
                }
                Rectangle { x: 16; y: 41; width: 290; height: 1; color: "#d1e3d8" }
                Repeater {
                    model: 3
                    Item {
                        id: meter
                        required property int index
                        readonly property var reading: root.parkingState.meters ? root.parkingState.meters[index] : null
                        x: [16, 105, 230][index]
                        width: [82, 112, 76][index]
                        height: 108
                        Label { y: 51; width: parent.width; text: meter.reading ? meter.reading.label : ""; font.pixelSize: 12 }
                        Rectangle {
                            y: 78; width: parent.width; height: 6; radius: 3; color: "#d8e7dd"
                            Rectangle {
                                width: meter.reading ? meter.reading.length : 0
                                height: 6; radius: 3; color: meter.reading ? meter.reading.color : "transparent"
                            }
                        }
                    }
                }
            }
        }
        Rectangle {
            x: 32; y: 656; width: 1176; height: 55; radius: 16; color: "#e6eee8"
            Label { x: 16; anchors.verticalCenter: parent.verticalCenter; text: "Drive mode" }
            Key { x: 96; y: 6; width: 104; text: "Pilot assist"; active: true; enabled: !root.parkingCockpit }
            Key { x: 208; y: 6; width: 104; text: "Lane keeping"; enabled: !root.parkingCockpit }
            Key { x: 320; y: 6; width: 104; text: "Manual view"; enabled: !root.parkingCockpit }
            Key { x: 443; y: 6; width: 94; text: "Road" }
            Key { x: 543; y: 6; width: 94; text: "City junction"; active: root.reviewCockpit }
            Key { x: 643; y: 6; width: 94; text: "Parking"; active: root.parkingCockpit }
            Key { x: 754; y: 6; width: 150; text: "Dusk" }
            Key { x: 916; y: 6; width: 94; text: "Reset" }
            Key { x: 1018; y: 6; width: 151; featured: true; text: root.parkingCockpit ? (root.parkingState.play || "") : root.replayRunning ? "Pause demo" : root.review.tick === root.review.end ? "Restart demo" : "Start demo" }
        }
    }
}
