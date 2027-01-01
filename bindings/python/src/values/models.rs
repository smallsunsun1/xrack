use super::PythonValue;
use crate::runtime_error;
use pyo3::exceptions::{PyIndexError, PyKeyError, PyTypeError};
use pyo3::prelude::*;
use std::collections::BTreeMap;
use xrack_interpreter::{Instance, RecordRowEdit, ReloadableInstance};
use xrack_runtime as rt;

#[pyclass(frozen, eq, unsendable, skip_from_py_object, module = "xrack._native")]
#[derive(Clone, PartialEq)]
pub(super) struct Record(pub(super) rt::RecordValue);

#[pymethods]
impl Record {
    #[new]
    #[pyo3(signature = (name, fields, *, int_lists=None, list_types=None))]
    fn new(
        name: String,
        mut fields: BTreeMap<String, PythonValue>,
        int_lists: Option<Vec<String>>,
        list_types: Option<BTreeMap<String, String>>,
    ) -> PyResult<Self> {
        use xrack_compiler::ast::Type;
        // Python's [] has no element type. Recover it from the declaration
        // even when the field is inside a record or an enum variant.
        let mut lists = list_types.unwrap_or_default();
        for key in int_lists.into_iter().flatten() {
            lists.entry(key).or_insert_with(|| "[int]".into());
        }
        for (key, spelling) in lists {
            let Some(value) = fields.get_mut(&key) else {
                continue;
            };
            if matches!(&value.0, rt::Value::StringList(items) if items.is_empty()) {
                value.0 = match Type::parse(&spelling) {
                    Some(Type::IntList) => rt::Value::IntList(Vec::new()),
                    Some(Type::DateList) => rt::Value::DateList(Vec::new()),
                    Some(Type::StringList) => continue,
                    _ => {
                        return Err(PyTypeError::new_err(format!(
                            "unsupported scalar list {spelling}"
                        )));
                    }
                };
            }
        }
        Ok(Self(rt::RecordValue::new(
            name,
            fields
                .into_iter()
                .map(|(name, value)| (name, value.0))
                .collect(),
        )))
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

/// Live models re-resolve the owner on each access. Replacing a whole property
/// or accepting a reload cannot leave a writer attached to a detached list.
#[pyclass(frozen, unsendable, module = "xrack._native")]
pub(crate) struct RecordModel {
    owner: rt::WeakComponent<ReloadableInstance>,
    property: String,
}

impl RecordModel {
    pub(crate) fn new(owner: &ReloadableInstance, property: &str) -> Self {
        Self {
            owner: owner.as_weak(),
            property: property.into(),
        }
    }
    fn target(&self) -> PyResult<(Instance, &str)> {
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(|| runtime_error("XRack component was closed"))?;
        owner
            .current()
            .host_member(&self.property)
            .map_err(runtime_error)
    }
    fn list(&self) -> PyResult<rt::RecordList> {
        let (owner, name) = self.target()?;
        owner.record_model(name).map_err(runtime_error)
    }
    fn edit(&self, edit: RecordRowEdit) -> PyResult<()> {
        let (owner, name) = self.target()?;
        owner.edit_record_rows(name, edit).map_err(runtime_error)
    }
}

#[pymethods]
impl RecordModel {
    fn __len__(&self) -> PyResult<usize> {
        Ok(self.list()?.model().len())
    }

    fn __getitem__(&self, index: i64) -> PyResult<Record> {
        let list = self.list()?;
        let model = list.model();
        model
            .row_at(row_index(model, index)? as i64)
            .map(Record)
            .ok_or_else(row_error)
    }

    fn __setitem__(&self, index: i64, row: PyRef<'_, Record>) -> PyResult<()> {
        let index = row_index(self.list()?.model(), index)?;
        self.edit(RecordRowEdit::Replace(index, row.0.clone()))
    }

    fn __delitem__(&self, index: i64) -> PyResult<()> {
        let index = row_index(self.list()?.model(), index)?;
        self.edit(RecordRowEdit::Remove(index))
    }

    fn append(&self, row: PyRef<'_, Record>) -> PyResult<()> {
        self.insert(self.__len__()?, row)
    }

    fn insert(&self, index: usize, row: PyRef<'_, Record>) -> PyResult<()> {
        self.edit(RecordRowEdit::Insert(index, row.0.clone()))
    }

    fn move_row(&self, source: i64, destination: i64) -> PyResult<()> {
        let list = self.list()?;
        let (from, to) = (
            row_index(list.model(), source)?,
            row_index(list.model(), destination)?,
        );
        self.edit(RecordRowEdit::Move { from, to })
    }

    fn key(&self, index: i64) -> PyResult<(u64, u64, u64)> {
        let (owner, name) = self.target()?;
        let index = row_index(
            owner.record_model(name).map_err(runtime_error)?.model(),
            index,
        )?;
        Ok(owner
            .record_model_row_key(name, index)
            .map_err(runtime_error)?
            .into_parts()
            .into())
    }

    fn index_of(&self, key: (u64, u64, u64)) -> PyResult<Option<usize>> {
        let (owner, name) = self.target()?;
        owner
            .record_model_row_index(name, rt::RowKey::from_parts(key.into()))
            .map_err(runtime_error)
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
