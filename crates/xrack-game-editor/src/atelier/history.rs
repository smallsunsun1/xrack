//! A gesture or compound edit is one undo item. Serialize only the edited
//! document. GPU resources, imported pixels and transient selection stay out.
use super::Result;
use serde::{Serialize, de::DeserializeOwned};
use std::collections::VecDeque;

const BUDGET: usize = 64 * 1024 * 1024;
pub struct History<T> {
    current: T,
    saved: Vec<u8>,
    past: VecDeque<Vec<u8>>,
    future: Vec<Vec<u8>>,
    bytes: usize,
    dirty: bool,
    revision: u64,
}
fn encode<T: Serialize>(doc: &T) -> Result<Vec<u8>> {
    let data = serde_json::to_vec(doc).map_err(|e| e.to_string())?;
    if data.len() > BUDGET {
        return Err("Document exceeds the 64 MiB authoring budget".into());
    }
    Ok(data)
}
impl<T: Serialize + DeserializeOwned + Clone> History<T> {
    pub fn new(current: T) -> Result<Self> {
        Ok(Self {
            saved: encode(&current)?,
            current,
            past: VecDeque::new(),
            future: vec![],
            bytes: 0,
            dirty: false,
            revision: 0,
        })
    }
    pub fn get(&self) -> &T {
        &self.current
    }
    pub fn dirty(&self) -> bool {
        self.dirty
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn mark_saved(&mut self) -> Result<()> {
        self.saved = encode(&self.current)?;
        self.dirty = false;
        Ok(())
    }
    pub fn edit<R>(&mut self, run: impl FnOnce(&mut T) -> Result<R>) -> Result<R> {
        let mut draft = self.current.clone();
        let value = run(&mut draft)?;
        let data = encode(&draft)?;
        let before = encode(&self.current)?;
        if data == before {
            return Ok(value);
        }
        self.future.clear();
        self.push(before);
        self.dirty = data != self.saved;
        self.current = draft;
        self.revision = self.revision.wrapping_add(1);
        Ok(value)
    }
    fn push(&mut self, data: Vec<u8>) {
        self.bytes += data.len();
        self.past.push_back(data);
        while self.bytes > BUDGET || self.past.len() > 256 {
            if let Some(old) = self.past.pop_front() {
                self.bytes -= old.len();
            }
        }
    }
    fn swap(&mut self, undo: bool) -> Result<bool> {
        let item = if undo {
            self.past.back()
        } else {
            self.future.last()
        };
        let Some(bytes) = item else { return Ok(false) };
        let dirty = *bytes != self.saved;
        let doc = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let prior = encode(&self.current)?;
        if undo {
            self.bytes -= bytes.len();
            self.past.pop_back();
            self.future.push(prior);
        } else {
            self.future.pop();
            self.push(prior);
        }
        self.dirty = dirty;
        self.revision = self.revision.wrapping_add(1);
        self.current = doc;
        Ok(true)
    }
    pub fn undo(&mut self) -> Result<bool> {
        self.swap(true)
    }
    pub fn redo(&mut self) -> Result<bool> {
        self.swap(false)
    }
}
