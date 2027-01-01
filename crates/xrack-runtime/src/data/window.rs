#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowCommandMethod {
    ScrollToTop,
    Minimize,
    Maximize,
    Restore,
    ToggleMaximized,
    SetFullScreen,
    ToggleFullScreen,
}

impl WindowCommandMethod {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "scroll-to-top" => Self::ScrollToTop,
            "minimize" => Self::Minimize,
            "maximize" => Self::Maximize,
            "restore" => Self::Restore,
            "toggle-maximized" => Self::ToggleMaximized,
            "set-full-screen" => Self::SetFullScreen,
            "toggle-full-screen" => Self::ToggleFullScreen,
            _ => return None,
        })
    }
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum WindowMetric {
    Active,
    Minimized,
    MinimizedKnown,
    Maximized,
    FullScreen,
}

impl WindowMetric {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "window-active" => Self::Active,
            "minimized" => Self::Minimized,
            "minimized-known" => Self::MinimizedKnown,
            "maximized" => Self::Maximized,
            "full-screen" => Self::FullScreen,
            _ => return None,
        })
    }
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum SecondaryWindowCommand {
    Show,
    Hide,
    Close,
}

impl SecondaryWindowCommand {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "show" => Self::Show,
            "hide" => Self::Hide,
            "close" => Self::Close,
            _ => return None,
        })
    }
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerCommand {
    Start,
    Stop,
    Restart,
}

impl TimerCommand {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "start" => Self::Start,
            "stop" => Self::Stop,
            "restart" => Self::Restart,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaCommand {
    Play,
    Pause,
    Stop,
    Seek(f64),
    GoLive,
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum GeometryMetric {
    LayoutX,
    LayoutY,
    LayoutWidth,
    LayoutHeight,
    WindowX,
    WindowY,
    WindowWidth,
    WindowHeight,
    AvailableWidth,
    AvailableHeight,
    BaselineOffset,
}

impl GeometryMetric {
    #[doc(hidden)]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "layout-x" => Self::LayoutX,
            "layout-y" => Self::LayoutY,
            "layout-width" => Self::LayoutWidth,
            "layout-height" => Self::LayoutHeight,
            "window-bounds-x" => Self::WindowX,
            "window-bounds-y" => Self::WindowY,
            "window-bounds-width" => Self::WindowWidth,
            "window-bounds-height" => Self::WindowHeight,
            "available-width" => Self::AvailableWidth,
            "available-height" => Self::AvailableHeight,
            "baseline-offset" => Self::BaselineOffset,
            _ => return None,
        })
    }
}
