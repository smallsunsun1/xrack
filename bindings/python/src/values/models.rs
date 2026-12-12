use super::PythonValue;
use pyo3::exceptions::{PyIndexError, PyKeyError, PyTypeError};
use pyo3::prelude::*;
use std::collections::BTreeMap;
use xrack_runtime as rt;

#[pyclass(frozen, eq, unsendable, skip_from_py_object, module = "xrack._native")]
#[derive(Clone, PartialEq)]
pub(super) struct Record(pub(super) rt::RecordValue);

#[pymethods]
impl Record {
    #[new]
    #[pyo3(signature = (name, fields, *, int_lists=None))]
    fn new(
        name: String,
        mut fields: BTreeMap<String, PythonValue>,
        int_lists: Option<Vec<String>>,
    ) -> Self {
        // Python's [] has no element type. Generated record codecs have the
        // field declarations even when the record is nested in a variant.
        for key in int_lists.into_iter().flatten() {
            if let Some(value) = fields.get_mut(&key)
                && matches!(&value.0, rt::Value::StringList(items) if items.is_empty())
            {
                value.0 = rt::Value::IntList(Vec::new());
            }
        }
        Self(rt::RecordValue::new(
            name,
            fields
                .into_iter()
                .map(|(name, value)| (name, value.0))
                .collect(),
        ))
    }

    #[getter]
    fn name(&self) -> &str {
        self.0.name()
    }

    fn __getitem__(&self, field: &str) -> PyResult<PythonValue> {
        self.0
            .field(field)
            .cloned()
            .map(PythonValue)
            .ok_or_else(|| PyKeyError::new_err(field.to_owned()))
    }

    fn fields(&self) -> BTreeMap<String, PythonValue> {
        self.0
            .fields()
            .map(|(name, value)| (name.to_owned(), PythonValue(value.clone())))
            .collect()
    }
}

#[pyclass(frozen, unsendable, skip_from_py_object, module = "xrack._native")]
#[derive(Clone)]
pub(super) struct RecordList(pub(super) rt::RecordList);

type ValidateRow = dyn Fn(&rt::RecordValue) -> PyResult<()>;

#[pyclass(frozen, unsendable, module = "xrack._native")]
pub(crate) struct RecordModel {
    model: rt::RecordList,
    validate: Box<ValidateRow>,
}

impl RecordModel {
    pub(crate) fn new(
        model: rt::RecordList,
        validate: impl Fn(&rt::RecordValue) -> PyResult<()> + 'static,
    ) -> Self {
        Self {
            model,
            validate: Box::new(validate),
        }
    }
}

#[pymethods]
impl RecordModel {
    fn __len__(&self) -> usize {
        self.model.model().len()
    }

    fn __getitem__(&self, index: i64) -> PyResult<Record> {
        let model = self.model.model();
        model
            .row_at(row_index(model, index)? as i64)
            .map(Record)
            .ok_or_else(row_error)
    }

    fn __setitem__(&self, index: i64, row: PyRef<'_, Record>) -> PyResult<()> {
        let model = self.model.model();
        let index = row_index(model, index)?;
        (self.validate)(&row.0)?;
        model.set_row(index, row.0.clone());
        Ok(())
    }

    fn __delitem__(&self, index: i64) -> PyResult<()> {
        let model = self.model.model();
        model.remove(row_index(model, index)?);
        Ok(())
    }

    fn append(&self, row: PyRef<'_, Record>) -> PyResult<()> {
        (self.validate)(&row.0)?;
        self.model.model().push(row.0.clone());
        Ok(())
    }
}

#[pymethods]
impl RecordList {
    #[new]
    fn new(name: String, rows: Vec<PyRef<'_, Record>>) -> PyResult<Self> {
        if rows.iter().any(|row| row.0.name() != name) {
            return Err(PyTypeError::new_err(format!(
                "all rows must be records of type {name}"
            )));
        }
        Ok(Self(rt::RecordList::new(
            name,
            rows.iter().map(|row| row.0.clone()).collect(),
        )))
    }

    #[getter]
    fn name(&self) -> &str {
        self.0.name()
    }

    fn __len__(&self) -> usize {
        self.0.model().len()
    }

    fn __getitem__(&self, index: i64) -> PyResult<Record> {
        let index = row_index(self.0.model(), index)?;
        self.0
            .model()
            .row_at(index as i64)
            .map(Record)
            .ok_or_else(row_error)
    }
}

#[pyclass(frozen, unsendable, skip_from_py_object, module = "xrack._native")]
#[derive(Clone)]
pub(crate) struct StringModel(pub(crate) rt::VecModel<String>);

#[pymethods]
impl StringModel {
    #[new]
    fn new(rows: Vec<String>) -> Self {
        Self(rows.into())
    }

    fn __len__(&self) -> usize {
        self.0.len()
    }

    fn __getitem__(&self, index: i64) -> PyResult<String> {
        let index = row_index(&self.0, index)?;
        self.0.row_at(index as i64).ok_or_else(row_error)
    }

    fn __setitem__(&self, index: i64, value: String) -> PyResult<()> {
        let index = row_index(&self.0, index)?;
        self.0.set_row(index, value);
        Ok(())
    }

    fn __delitem__(&self, index: i64) -> PyResult<()> {
        let index = row_index(&self.0, index)?;
        self.0.remove(index);
        Ok(())
    }

    fn append(&self, value: String) {
        self.0.push(value);
    }

    fn snapshot(&self) -> Vec<String> {
        self.0.snapshot()
    }
}

fn row_index<T: Clone + PartialEq + 'static>(
    model: &rt::VecModel<T>,
    index: i64,
) -> PyResult<usize> {
    let len = model.len() as i64;
    let index = if index < 0 { len + index } else { index };
    if (0..len).contains(&index) {
        Ok(index as usize)
    } else {
        Err(row_error())
    }
}

fn row_error() -> PyErr {
    PyIndexError::new_err("XRack model index out of range")
}
