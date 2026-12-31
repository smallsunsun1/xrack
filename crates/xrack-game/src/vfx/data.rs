//! Typed host data. The simulation accepts immutable writes at tick
//! boundaries and never retains or serializes a provider or an OS handle.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sampling {
    Index,
    Nearest,
    Linear,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataGrid {
    pub size: [u32; 3],
    pub element: FieldType,
    pub sampling: Sampling,
    pub values: Vec<V4>,
}
fn count(size: [u32; 3]) -> Result<usize, String> {
    size.iter().try_fold(1usize, |a, &n| {
        a.checked_mul(n as usize)
            .filter(|&k| k > 0 && k <= 1_048_576)
            .ok_or_else(|| "Grid requires 1..1048576 cells".into())
    })
}
impl DataGrid {
    pub fn filled(size: [u32; 3], sampling: Sampling, value: Datum) -> Result<Self, String> {
        let n = count(size)?;
        let grid = Self {
            size,
            sampling,
            element: value.kind(),
            values: vec![value.values(); n],
        };
        grid.validate()?;
        Ok(grid)
    }
    pub fn validate(&self) -> Result<(), String> {
        check(
            count(self.size)? == self.values.len(),
            "Grid dimensions do not match sample count",
        )?;
        check(
            self.sampling != Sampling::Linear
                || !matches!(self.element, FieldType::Flag | FieldType::Integer),
            "Integer and flag grids require discrete sampling",
        )?;
        for &v in &self.values {
            check(
                self.element.read(v)?.values() == v,
                "Noncanonical grid sample",
            )?;
        }
        Ok(())
    }
    pub fn sample(&self, coord: V4) -> V4 {
        if count(self.size).ok() != Some(self.values.len())
            || coord[..3].iter().any(|v| !v.is_finite())
        {
            return [0.; 4];
        }
        if self.sampling == Sampling::Index {
            return self.values[(coord[0] as usize).min(self.values.len() - 1)];
        }
        let dim = self.size.map(|v| v as usize);
        let mut p = [0.; 3];
        for i in 0..3 {
            p[i] = coord[i].clamp(0., 1.) * (dim[i] - 1) as f32;
        }
        let fetch = |x: usize, y: usize, z: usize| {
            self.values
                .get(x + dim[0] * (y + dim[1] * z))
                .copied()
                .unwrap_or_default()
        };
        if self.sampling == Sampling::Nearest {
            return fetch(
                (p[0] + 0.5) as usize,
                (p[1] + 0.5) as usize,
                (p[2] + 0.5) as usize,
            );
        }
        let [x, y, z] = p.map(|q| q as usize);
        let [a, b, c] = p.map(|v| v.fract());
        let blend = |v: V4, u: V4, t: f32| std::array::from_fn(|i| v[i] + (u[i] - v[i]) * t);
        let row = |y, z| blend(fetch(x, y, z), fetch((x + 1).min(dim[0] - 1), y, z), a);
        let slice = |z| blend(row(y, z), row((y + 1).min(dim[1] - 1), z), b);
        blend(slice(z), slice((z + 1).min(dim[2] - 1)), c)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataWrite {
    pub name: String,
    pub first: u32,
    pub values: Vec<Datum>,
}
pub struct DataRequest<'a> {
    pub name: &'a str,
    pub tick: u64,
    pub element: FieldType,
    pub size: [u32; 3],
    pub sampling: Sampling,
}
/// Providers can supply particles from another system, gameplay transforms,
/// sampled spline or volume data, without a renderer or a callback in a take.
pub trait DataInterface {
    fn read(&mut self, request: DataRequest<'_>) -> Result<(u32, Vec<Datum>), String>;
}
impl<F> DataInterface for F
where
    F: FnMut(DataRequest<'_>) -> Result<(u32, Vec<Datum>), String>,
{
    fn read(&mut self, request: DataRequest<'_>) -> Result<(u32, Vec<Datum>), String> {
        self(request)
    }
}
impl DataWrite {
    pub fn validate(&self, grid: &DataGrid) -> Result<(), String> {
        check(
            !self.values.is_empty()
                && (self.first as usize)
                    .checked_add(self.values.len())
                    .is_some_and(|n| n <= grid.values.len()),
            "Data update outside the grid",
        )?;
        for &v in &self.values {
            check(
                v.kind() == grid.element && grid.element.read(v.values())? == v,
                "Data interface value has the wrong type",
            )?;
        }
        Ok(())
    }
    pub fn apply(&self, grid: &mut DataGrid) -> Result<(), String> {
        self.validate(grid)?;
        let start = self.first as usize;
        for (i, v) in self.values.iter().enumerate() {
            grid.values[start + i] = v.values();
        }
        Ok(())
    }
}
impl Compiled {
    pub fn grid(&self, name: &str) -> Result<(usize, &DataGrid), String> {
        let index = self
            .table_names
            .binary_search_by(|v| v.as_str().cmp(name))
            .map_err(|_| format!("Unknown table '{name}'"))?;
        let Some(Table::Data(grid)) = self.tables.get(index) else {
            return Err(format!("'{name}' is not a data interface"));
        };
        Ok((index, grid))
    }
    pub fn read_data(
        &self,
        name: &str,
        tick: u64,
        provider: &mut (impl DataInterface + ?Sized),
    ) -> Result<DataWrite, String> {
        let (_, grid) = self.grid(name)?;
        let (first, values) = provider.read(DataRequest {
            name,
            tick,
            element: grid.element,
            size: grid.size,
            sampling: grid.sampling,
        })?;
        let update = DataWrite {
            name: name.to_owned(),
            first,
            values,
        };
        update.validate(grid)?;
        Ok(update)
    }
}
