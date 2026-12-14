fn main() -> std::io::Result<()> {
    xrack_build::widgets(&[
        "AdaptiveListDetail",
        "FloatTrack",
        "FollowCamera3D",
        "GameCommandReplay",
        "GameHealth",
        "GameInput",
        "GameRandom",
        "GameReplay",
        "GameSceneTransition",
        "GameSplitScreen",
        "GameTickScheduler",
        "LineChart",
        "OrbitCameraController",
        "TouchActionButton2D",
    ])
}
