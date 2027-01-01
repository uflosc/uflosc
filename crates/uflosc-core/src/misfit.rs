// SPDX-License-Identifier: AGPL-3.0-or-later
//! Why a change does not fit, and which part of it: a form shows the reason where it was typed.

use crate::DomainError;

/// Why a change does not fit the cloud.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{error}")]
pub struct Misfit {
    /// What in the change is not right, as the API calls it: `name`, or `ways.0.name` for the first of several. None: it is
    /// not about one part.
    pub field: Option<String>,
    /// Why.
    pub error: DomainError,
}

impl From<DomainError> for Misfit {
    fn from(error: DomainError) -> Self {
        Misfit { field: None, error }
    }
}

/// Says what in a change an error is about.
pub(crate) fn misfit<T>(field: impl Into<String>, error: DomainError) -> Result<T, Misfit> {
    Err(Misfit { field: Some(field.into()), error })
}

/// The same for what came out of a check.
pub(crate) trait At<T> {
    fn at(self, field: &str) -> Result<T, Misfit>;
}

impl<T, E: Into<Misfit>> At<T> for Result<T, E> {
    fn at(self, field: &str) -> Result<T, Misfit> {
        self.map_err(|error| Misfit { field: Some(field.to_owned()), ..error.into() })
    }
}
