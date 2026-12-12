use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use std::path::PathBuf;
use xrack_runtime as rt;

struct_value!(Font {
    family: String,
    size: Length,
    weight: i64,
    italic: bool
});

owned_value!(Length, rt::Length);

#[pymethods]
impl Length {
    #[new]
    fn new(px: f64) -> Self {
        Self(rt::Length(px))
    }

    #[getter]
    fn px(&self) -> f64 {
        self.0.0
    }
}

owned_value!(Percent, rt::Percent);

#[pymethods]
impl Percent {
    #[new]
    fn new(percent: f64) -> Self {
        Self(rt::Percent(percent / 100.0))
    }

    #[getter]
    fn percent(&self) -> f64 {
        self.0.0 * 100.0
    }
}

owned_value!(Color, rt::Color);

#[pymethods]
impl Color {
    #[new]
    #[pyo3(signature = (red, green, blue, alpha = 255))]
    fn new(red: u8, green: u8, blue: u8, alpha: u8) -> Self {
        Self(rt::Color(u32::from_be_bytes([red, green, blue, alpha])))
    }

    #[staticmethod]
    fn from_hex(value: &str) -> PyResult<Self> {
        rt::Color::parse_hex_literal(value)
            .map(Self)
            .ok_or_else(|| PyValueError::new_err("expected an XRack hex color"))
    }

    #[getter]
    fn rgba(&self) -> (u8, u8, u8, u8) {
        let [red, green, blue, alpha] = self.0.0.to_be_bytes();
        (red, green, blue, alpha)
    }

    fn __str__(&self) -> String {
        format!("#{:08x}", self.0.0)
    }
}

struct_value!(GradientStop {
    color: Color,
    offset: f64
});
owned_value!(Brush, rt::Brush);

#[pymethods]
impl Brush {
    #[new]
    fn new(color: Color) -> Self {
        Self(rt::Brush::Solid(color.0))
    }

    #[staticmethod]
    fn linear(angle: f64, stops: Vec<PyRef<'_, GradientStop>>) -> PyResult<Self> {
        if !angle.is_finite() {
            return Err(PyValueError::new_err("gradient angle must be finite"));
        }
        Ok(Self(rt::Brush::Linear {
            angle_degrees: angle,
            stops: gradient_stops(stops)?,
        }))
    }

    #[staticmethod]
    fn radial(stops: Vec<PyRef<'_, GradientStop>>) -> PyResult<Self> {
        Ok(Self(rt::Brush::Radial {
            stops: gradient_stops(stops)?,
        }))
    }

    #[getter]
    fn kind(&self) -> &'static str {
        match self.0 {
            rt::Brush::Solid(_) => "solid",
            rt::Brush::Linear { .. } => "linear",
            rt::Brush::Radial { .. } => "radial",
        }
    }

    #[getter]
    fn color(&self) -> Option<Color> {
        match self.0 {
            rt::Brush::Solid(color) => Some(Color(color)),
            _ => None,
        }
    }

    #[getter]
    fn angle(&self) -> Option<f64> {
        match self.0 {
            rt::Brush::Linear { angle_degrees, .. } => Some(angle_degrees),
            _ => None,
        }
    }

    #[getter]
    fn stops(&self) -> Vec<GradientStop> {
        match &self.0 {
            rt::Brush::Solid(_) => Vec::new(),
            rt::Brush::Linear { stops, .. } | rt::Brush::Radial { stops } => {
                stops.iter().copied().map(GradientStop).collect()
            }
        }
    }
}

fn gradient_stops(
    stops: Vec<PyRef<'_, GradientStop>>,
) -> PyResult<std::sync::Arc<[rt::GradientStop]>> {
    let stops: Vec<_> = stops.iter().map(|stop| stop.0).collect();
    if stops.len() < 2
        || stops.iter().any(|stop| !(0.0..=1.0).contains(&stop.offset))
        || stops.windows(2).any(|pair| pair[0].offset > pair[1].offset)
    {
        return Err(PyValueError::new_err(
            "gradient requires two or more ordered stops in [0, 1]",
        ));
    }
    Ok(stops.into())
}

owned_value!(Date, rt::Date);
owned_value!(Time, rt::Time);

#[pymethods]
impl Date {
    #[new]
    fn new(year: i64, month: i64, day: i64) -> PyResult<Self> {
        rt::Date::new(year, month, day)
            .map(Self)
            .ok_or_else(|| PyValueError::new_err("invalid date"))
    }

    #[getter]
    fn year(&self) -> i64 {
        self.0.year
    }
    #[getter]
    fn month(&self) -> i64 {
        self.0.month
    }
    #[getter]
    fn day(&self) -> i64 {
        self.0.day
    }
    fn __str__(&self) -> String {
        self.0.to_string()
    }
}

#[pymethods]
impl Time {
    #[new]
    #[pyo3(signature = (hour, minute, second = 0))]
    fn new(hour: i64, minute: i64, second: i64) -> PyResult<Self> {
        rt::Time::new(hour, minute, second)
            .map(Self)
            .ok_or_else(|| PyValueError::new_err("invalid time"))
    }

    #[getter]
    fn hour(&self) -> i64 {
        self.0.hour
    }
    #[getter]
    fn minute(&self) -> i64 {
        self.0.minute
    }
    #[getter]
    fn second(&self) -> i64 {
        self.0.second
    }
    fn __str__(&self) -> String {
        self.0.to_string()
    }
}

owned_value!(StyledText, rt::StyledText);

#[pymethods]
impl StyledText {
    #[new]
    fn new(text: String) -> Self {
        Self(rt::StyledText::from_plain_text(text))
    }

    #[staticmethod]
    fn from_markdown(source: &str) -> PyResult<Self> {
        rt::StyledText::from_markdown(source)
            .map(Self)
            .map_err(as_value_error)
    }

    #[getter]
    fn text(&self) -> &str {
        self.0.text()
    }

    #[getter]
    fn links(&self) -> Vec<(usize, usize, String)> {
        self.0
            .links()
            .iter()
            .map(|link| (link.start, link.end, link.href.to_string()))
            .collect()
    }
}

#[pyclass(frozen, eq, unsendable, skip_from_py_object, module = "xrack._native")]
#[derive(Clone, PartialEq)]
pub(super) struct Image(pub(super) rt::ImageAsset);

#[pymethods]
impl Image {
    #[new]
    fn new() -> Self {
        Self(rt::ImageAsset::default())
    }

    #[staticmethod]
    fn from_file(path: PathBuf) -> PyResult<Self> {
        let format = match path.extension().and_then(|ext| ext.to_str()) {
            Some(ext) if ext.eq_ignore_ascii_case("png") => rt::ImageFormat::Png,
            Some(ext) if ext.eq_ignore_ascii_case("svg") => rt::ImageFormat::Svg,
            _ => return Err(PyValueError::new_err("expected a PNG or SVG file")),
        };
        let bytes = std::fs::read(path)?;
        let size = xrack_assets::image_size(format, &bytes).map_err(as_value_error)?;
        Ok(Self(rt::ImageAsset::Loaded(rt::LoadedImage::new(
            format, bytes, size,
        ))))
    }

    #[getter]
    fn size(&self) -> (u32, u32) {
        let [width, height] = self.0.size();
        (width, height)
    }

    #[getter]
    fn frame_count(&self) -> usize {
        self.0.frame_count()
    }
}

fn as_value_error(error: impl std::fmt::Display) -> PyErr {
    PyValueError::new_err(error.to_string())
}
