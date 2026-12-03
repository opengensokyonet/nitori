//! Collect missing declarations across independent expansions.

use std::cell::RefCell;

use syn::{Error, Path, Result};

/// An expansion can continue with the next independent plan when a callback
/// is missing. Revisit deferred plans once the composition has their answers.
pub(super) struct CallbackBatch<'a> {
    requests: &'a RefCell<Vec<Path>>,
    deferred: Option<Error>,
}

impl<'a> CallbackBatch<'a> {
    pub(super) fn new(requests: &'a RefCell<Vec<Path>>) -> Self {
        Self {
            requests,
            deferred: None,
        }
    }

    pub(super) fn expand<T>(&mut self, expand: impl FnOnce() -> Result<T>) -> Result<Option<T>> {
        let before = self.requests.borrow().len();
        match expand() {
            Ok(generated) => Ok(Some(generated)),
            Err(error) if self.requests.borrow().len() > before => {
                self.deferred.get_or_insert(error);
                Ok(None)
            }
            // An earlier deferred plan can still yield the first diagnostic.
            Err(error) => Err(self.deferred.take().unwrap_or(error)),
        }
    }

    pub(super) fn complete(self) -> Result<()> {
        self.deferred.map_or(Ok(()), Err)
    }
}
